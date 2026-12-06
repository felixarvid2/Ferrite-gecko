//! End to end: `visibility` and canvas background propagation through parse, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, InputEvent, Url, View, ViewConfig};

fn view(html: &str, w: u32, h: u32) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view
}

fn render(html: &str, w: u32, h: u32) -> Frame {
    view(html, w, h).render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn all_white(f: &Frame) -> bool {
    f.rgba.chunks(4).all(|p| p == WHITE)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn hidden_box_takes_space_but_paints_nothing() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}\
         #a{height:40px;background:red;border:5px solid blue;visibility:hidden}\
         #b{height:20px;background:green}</style><div id=a></div><div id=b></div>",
        100,
        120,
    );
    // #a is 50px tall (40 + 2 * 5 border): nothing of it shows, #b starts below it.
    assert_eq!(px(&f, 2, 2), WHITE, "hidden border");
    assert_eq!(px(&f, 50, 25), WHITE, "hidden background");
    assert_eq!(px(&f, 50, 49), WHITE);
    assert_eq!(px(&f, 50, 51), GREEN, "space was kept");
}

#[test]
fn visible_child_of_hidden_parent_paints() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}\
         #p{visibility:hidden;background:red;height:60px}\
         #c{visibility:visible;background:blue;height:20px;width:30px}\
         #d{background:green;height:10px}</style>\
         <div id=p><div id=c></div><div id=d></div></div>",
        100,
        100,
    );
    assert_eq!(px(&f, 10, 10), BLUE);
    assert_eq!(px(&f, 50, 10), WHITE, "parent background hidden");
    assert_eq!(px(&f, 10, 25), WHITE, "inherited hidden child");
    assert_eq!(px(&f, 10, 55), WHITE, "rest of the parent");
}

#[test]
fn hidden_text_is_not_drawn_and_visible_text_inside_is() {
    let blank = render(
        "<!DOCTYPE html><style>body{margin:0}</style>\
         <p style='visibility:hidden;margin:0;font-size:40px'>HHHH</p>",
        200,
        60,
    );
    assert!(all_white(&blank), "no ink");
    let shown = render(
        "<!DOCTYPE html><style>body{margin:0}</style>\
         <p style='visibility:hidden;margin:0;font-size:40px'>HH\
         <span style='visibility:visible'>HH</span></p>",
        200,
        60,
    );
    assert!(!all_white(&shown), "span text shows");
    // The hidden text still takes its width: the visible span's ink starts after the gap.
    let first_ink = (0..shown.width)
        .find(|&x| (0..shown.height).any(|y| px(&shown, x, y) != WHITE))
        .unwrap();
    assert!(
        first_ink > 20,
        "ink starts after the hidden text: {first_ink}"
    );
}

#[test]
fn hidden_inline_box_and_marker_paint_nothing() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}\
         span{visibility:hidden;background:red;border:3px solid blue;font-size:30px}</style>\
         <span>xx</span>",
        200,
        60,
    );
    assert!(all_white(&f));
    let l = render(
        "<!DOCTYPE html><style>body{margin:0}</style>\
         <ul style='visibility:hidden;margin:0'><li>item</li></ul>",
        200,
        60,
    );
    assert!(all_white(&l), "marker and text hidden");
}

#[test]
fn collapse_acts_as_hidden() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}\
         div{height:20px;background:red;visibility:collapse}</style><div></div>",
        50,
        50,
    );
    assert_eq!(px(&f, 10, 10), WHITE);
}

#[test]
fn opacity_on_a_hidden_parent_still_fades_its_visible_child() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}\
         #p{visibility:hidden;opacity:.5;height:40px;background:red}\
         #c{visibility:visible;height:20px;background:blue}</style>\
         <div id=p><div id=c></div></div>",
        100,
        100,
    );
    let p = px(&f, 10, 10);
    assert!(
        p[0] > 100 && p[0] < 150 && p[1] > 100 && p[1] < 150 && p[2] == 255,
        "{p:?}"
    );
    assert_eq!(px(&f, 10, 30), WHITE, "hidden background");
}

#[test]
fn html_background_fills_the_whole_frame() {
    let f = render(
        "<!DOCTYPE html><style>html{background:#00f}body{margin:20px;height:10px}</style>hi",
        100,
        80,
    );
    for (x, y) in [(0, 0), (99, 0), (50, 79), (0, 79), (99, 79)] {
        assert_eq!(px(&f, x, y), BLUE, "{x},{y}");
    }
}

#[test]
fn html_background_fills_the_frame_when_scrolled() {
    let mut v = view(
        "<!DOCTYPE html><style>html{background:#00f}body{margin:0}\
         body{height:300px}div{height:120px;width:40px;background:red}</style><div></div>",
        100,
        100,
    );
    v.send_input(InputEvent::Wheel { delta_y: 50.0 });
    assert!(v.scroll_y() > 0.0);
    let f = v.render();
    assert_eq!(v.scroll_y(), 50.0);
    assert_eq!(px(&f, 10, 10), RED, "content still visible at the top");
    assert_eq!(px(&f, 10, 90), BLUE, "below the content");
    assert_eq!(px(&f, 90, 10), BLUE, "right of the content");
}

#[test]
fn body_background_propagates_and_is_not_painted_twice() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:20px;background:#00f}</style>hello",
        100,
        80,
    );
    assert_eq!(px(&f, 2, 2), BLUE, "outside the body box");
    assert_eq!(px(&f, 97, 77), BLUE);
    assert_eq!(px(&f, 22, 70), BLUE, "inside the body box");
    // A translucent body colour is painted once as the canvas, not again over itself.
    let t = render(
        "<!DOCTYPE html><style>body{margin:20px;background:rgba(0,0,255,.5)}</style>x",
        100,
        80,
    );
    assert_eq!(px(&t, 2, 2), px(&t, 22, 70), "no visible body box edge");
    assert_eq!(px(&t, 2, 2), px(&t, 60, 60));
}

#[test]
fn html_background_wins_and_body_then_paints_its_own() {
    let f = render(
        "<!DOCTYPE html><style>html{background:#00f}\
         body{margin:20px;height:20px;background:red}</style>",
        100,
        80,
    );
    assert_eq!(px(&f, 2, 2), BLUE);
    assert_eq!(px(&f, 50, 30), RED, "body box");
    assert_eq!(px(&f, 50, 70), BLUE);
}

#[test]
fn no_background_leaves_the_canvas_white() {
    let f = render("<!DOCTYPE html><body style='margin:0'>x", 40, 40);
    assert_eq!(px(&f, 39, 39), WHITE);
}
