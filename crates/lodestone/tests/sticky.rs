//! End to end: `position: sticky` through parse, cascade, layout, paint and hit testing at
//! several scroll offsets.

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

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn scroll_to(v: &mut View, y: f32) {
    let d = y - v.scroll_y();
    v.send_input(InputEvent::Wheel { delta_y: d });
    assert_eq!(v.scroll_y(), y, "scroll position reached");
}

fn id(v: &View, x: f32, y: f32) -> String {
    let r = v.hit_test(x, y).expect("a hit");
    r.id.unwrap_or(r.tag)
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// A 40 px red block, then a 300 px green section holding a 20 px blue sticky header, then a
/// 100 px white tail. The document is 440 px tall; the header sits at 40..60 and may travel
/// until the section ends at 340.
const HEADER_PAGE: &str = "<!DOCTYPE html><style>body{margin:0}\
    #pre{height:40px;background:red}\
    #sec{height:300px;background:green}\
    #h{position:sticky;top:0;height:20px;background:blue}\
    #post{height:100px}</style>\
    <div id=pre></div><div id=sec><div id=h></div></div><div id=post></div>";

#[test]
fn a_sticky_header_stays_at_the_top_and_stops_at_the_end_of_its_parent() {
    let mut v = view(HEADER_PAGE, 100, 100);
    // Unscrolled: in flow at 40..60.
    let f = v.render();
    assert_eq!(px(&f, 5, 10), RED);
    assert_eq!(px(&f, 5, 45), BLUE);
    assert_eq!(px(&f, 5, 65), GREEN);
    // Scrolled past it: pinned at 0..20.
    for s in [40.0, 100.0, 250.0, 300.0] {
        scroll_to(&mut v, s);
        let f = v.render();
        assert_eq!(px(&f, 5, 5), BLUE, "scroll {s}");
        assert_eq!(px(&f, 5, 19), BLUE, "scroll {s}");
        assert_eq!(px(&f, 5, 25), GREEN, "scroll {s}");
    }
    // Scroll 330: the section ends at 340, so the header is at 320..340 = viewport -10..10.
    scroll_to(&mut v, 330.0);
    let f = v.render();
    assert_eq!(px(&f, 5, 5), BLUE);
    assert_eq!(px(&f, 5, 15), WHITE, "the section (and header) end at 10");
    // Scroll 340 (the maximum): the header is entirely above the viewport.
    scroll_to(&mut v, 340.0);
    let f = v.render();
    assert_eq!(px(&f, 5, 0), WHITE);
    // Back up: it unsticks again.
    scroll_to(&mut v, 0.0);
    assert_eq!(px(&v.render(), 5, 45), BLUE);
}

#[test]
fn hit_testing_follows_the_sticky_position() {
    let mut v = view(HEADER_PAGE, 100, 100);
    assert_eq!(id(&v, 5.0, 5.0), "pre");
    assert_eq!(id(&v, 5.0, 45.0), "h");
    scroll_to(&mut v, 150.0);
    assert_eq!(id(&v, 5.0, 5.0), "h", "pinned header is under the pointer");
    assert_eq!(id(&v, 5.0, 25.0), "sec");
    scroll_to(&mut v, 330.0);
    assert_eq!(id(&v, 5.0, 5.0), "h");
    assert_eq!(id(&v, 5.0, 15.0), "post");
    let r = v.hit_test(7.0, 5.0).unwrap();
    assert_eq!(
        (r.x, r.y),
        (7.0, 15.0),
        "local coordinates are in the moved box"
    );
}

#[test]
fn sticky_is_a_containing_block_and_moves_its_absolute_descendants() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #sec{height:300px}#pre{height:40px}\
         #h{position:sticky;top:0;height:20px;background:blue}\
         #a{position:absolute;left:50px;top:0;width:10px;height:10px;background:red}</style>\
         <div id=pre></div><div id=sec><div id=h><div id=a></div></div></div>",
        100,
        100,
    );
    assert_eq!(
        px(&v.render(), 55, 45),
        RED,
        "positioned against the sticky box"
    );
    scroll_to(&mut v, 100.0);
    let f = v.render();
    assert_eq!(px(&f, 55, 5), RED);
    assert_eq!(px(&f, 55, 15), BLUE);
    assert_eq!(id(&v, 55.0, 5.0), "a");
}

#[test]
fn an_overflow_ancestor_is_the_scrollport_with_a_zero_scroll_offset() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #o{overflow:hidden;height:80px;margin-top:30px}\
         #s{position:sticky;top:10px;height:20px;background:blue}\
         #t{height:500px}</style>\
         <div id=o><div id=s></div><div id=f style='height:200px;background:green'></div></div>\
         <div id=t></div>",
        100,
        100,
    );
    // The scrollport is #o (doc 30..110): the inset 10 pushes the header from 30 to 40, and the
    // page scrolling does not change that relative to #o.
    let f = v.render();
    assert_eq!(px(&f, 5, 35), WHITE);
    assert_eq!(px(&f, 5, 45), BLUE);
    scroll_to(&mut v, 20.0);
    let f = v.render();
    assert_eq!(px(&f, 5, 15), WHITE);
    assert_eq!(px(&f, 5, 25), BLUE);
}

#[test]
fn bottom_inset_sticks_to_the_bottom_and_auto_never_moves() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #p{height:600px}#sp{height:150px}\
         #b{position:sticky;bottom:0;height:20px;background:blue}\
         #n{position:sticky;height:20px;margin-top:40px;background:green}</style>\
         <div id=p><div id=sp></div><div id=b></div><div id=n></div></div>",
        100,
        100,
    );
    // #b is at 150..170, below the 100 px viewport: it sticks to the bottom edge.
    let f = v.render();
    assert_eq!(px(&f, 5, 85), BLUE);
    assert_eq!(px(&f, 5, 99), BLUE);
    assert_eq!(px(&f, 5, 79), WHITE);
    // #n has no insets: it stays at 210..230 (viewport 110.. is off screen at scroll 0).
    scroll_to(&mut v, 150.0);
    let f = v.render();
    assert_eq!(
        px(&f, 5, 10),
        BLUE,
        "#b natural position 150..170 at scroll 150"
    );
    assert_eq!(px(&f, 5, 70), GREEN, "#n natural position 210..230");
}

#[test]
fn resizing_keeps_sticky_boxes_placed() {
    let mut v = view(HEADER_PAGE, 100, 100);
    scroll_to(&mut v, 100.0);
    v.resize(ViewConfig {
        width: 100,
        height: 150,
        scale_factor: 1.0,
    });
    assert_eq!(px(&v.render(), 5, 5), BLUE);
    assert_eq!(id(&v, 5.0, 5.0), "h");
}

#[test]
fn hostile_insets_do_not_panic() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         div{position:sticky;top:1e30px;bottom:-1e30px;left:calc(1e30px * 1e30);height:20px}</style>\
         <div></div><div></div><div style='height:500px'></div>",
        100,
        100,
    );
    for s in [0.0, 100.0] {
        scroll_to(&mut v, s);
        let _ = v.render();
        let _ = v.hit_test(5.0, 5.0);
    }
}
