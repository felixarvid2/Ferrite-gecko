//! End to end: `position: absolute | fixed` through parse, cascade, layout and paint.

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

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

#[test]
fn absolute_box_is_placed_against_the_positioned_ancestor_and_leaves_the_flow() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #p{position:relative;margin-left:20px;margin-top:30px;width:100px;height:60px;background:blue}\
         #a{position:absolute;left:10px;top:5px;width:20px;height:10px;background:red}\
         #n{height:10px;background:green}</style>\
         <div id=p><div id=a></div><div id=n></div></div>",
        200,
        150,
    );
    let f = v.render();
    // #p covers x 20..120, y 30..90; #a sits at (30, 35) 20x10 and is not in the flow, so the
    // in-flow #n is at the top of #p (y 30..40) and #a paints over it.
    assert_eq!(
        px(&f, 25, 32),
        GREEN,
        "in-flow sibling at the top of the parent"
    );
    assert_eq!(
        px(&f, 35, 38),
        RED,
        "absolute box paints above the in-flow content"
    );
    assert_eq!(px(&f, 29, 38), GREEN);
    assert_eq!(px(&f, 55, 38), GREEN);
    assert_eq!(px(&f, 35, 50), BLUE);
    assert_eq!(px(&f, 10, 10), WHITE);
}

#[test]
fn absolute_box_without_positioned_ancestor_uses_the_viewport() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #a{position:absolute;right:10px;bottom:10px;width:30px;height:20px;background:red}\
         #w{margin:40px;height:5px}</style><div id=w></div><div id=a></div>",
        200,
        100,
    );
    let f = v.render();
    // Right edge at 190, width 30; bottom edge at 90, height 20.
    assert_eq!(px(&f, 160, 75), RED);
    assert_eq!(px(&f, 159, 75), WHITE);
    assert_eq!(px(&f, 175, 69), WHITE);
    assert_eq!(px(&f, 175, 70), RED);
    assert_eq!(px(&f, 175, 89), RED);
    assert_eq!(px(&f, 175, 90), WHITE);
}

#[test]
fn overflow_hidden_clips_only_when_it_is_the_containing_block_or_above() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #c{position:relative;width:50px;height:50px;overflow:hidden}\
         #a{position:absolute;left:30px;top:30px;width:50px;height:50px;background:red}\
         #o{overflow:hidden;width:20px;height:20px}\
         #b{position:absolute;left:60px;top:0;width:30px;height:30px;background:blue}\
         #w{position:relative;margin-top:60px}</style>\
         <div id=c><div id=a></div></div>\
         <div id=w><div id=o><div id=b></div></div></div>",
        200,
        200,
    );
    let f = v.render();
    // #a is clipped by its containing block #c (padding box 0..50).
    assert_eq!(px(&f, 40, 40), RED);
    assert_eq!(px(&f, 60, 40), WHITE, "clipped by the containing block");
    // #b's containing block is #w, outside the clipping #o: not clipped by it (#w is at y = 110).
    assert_eq!(px(&f, 70, 120), BLUE);
}

#[test]
fn fixed_box_is_placed_against_the_viewport() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #p{position:relative;margin:50px;width:40px;height:40px}\
         #f{position:fixed;left:5px;top:5px;width:10px;height:10px;background:green}</style>\
         <div id=p><div id=f></div></div>",
        150,
        150,
    );
    let f = v.render();
    assert_eq!(px(&f, 8, 8), GREEN);
    assert_eq!(px(&f, 55, 55), WHITE);
}

#[test]
fn sticky_boxes_and_absolute_boxes_scroll_with_the_page() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #s{position:sticky;top:50px;height:20px;background:blue}\
         #a{position:absolute;left:0;top:150px;width:10px;height:10px;background:red}\
         #t{height:400px}</style><div id=s></div><div id=a></div><div id=t></div>",
        100,
        100,
    );
    let f = v.render();
    // The inset 50 pushes the box down from its in-flow place (0) to 50..70.
    assert_eq!(px(&f, 5, 5), WHITE);
    assert_eq!(px(&f, 5, 60), BLUE);
    v.send_input(InputEvent::Wheel { delta_y: 100.0 });
    let f = v.render();
    assert_eq!(px(&f, 5, 55), RED, "absolute boxes scroll with the page");
}

#[test]
fn many_out_of_flow_boxes_do_not_hang() {
    let mut html = String::from(
        "<!DOCTYPE html><style>body{margin:0}div{position:absolute;left:0;top:0;width:1px;height:1px}</style>",
    );
    for _ in 0..12_000 {
        html.push_str("<div></div>");
    }
    let f = view(&html, 50, 50).render();
    assert_eq!(f.width, 50);
}
