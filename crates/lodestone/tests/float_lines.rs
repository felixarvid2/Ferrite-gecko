//! End to end: lines are shortened around floats (CSS 2.1 §9.5), checked on painted pixels:
//! text never overlaps a float's painted area, and returns to the full width below it.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 300,
            height: 260,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];

/// Whether every pixel of the rectangle `x0..x1` x `y0..y1` is `colour`.
fn solid(f: &Frame, (x0, x1): (u32, u32), (y0, y1): (u32, u32), colour: [u8; 4]) -> bool {
    (y0..y1).all(|y| (x0..x1).all(|x| px(f, x, y) == colour))
}

/// Whether any pixel of the rectangle is not white (ink).
fn has_ink(f: &Frame, (x0, x1): (u32, u32), (y0, y1): (u32, u32)) -> bool {
    (y0..y1).any(|y| (x0..x1).any(|x| px(f, x, y) != WHITE))
}

const TEXT: &str = "HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH \
                    HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH";

fn page(float: &str, extra: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         p{{margin:0;font-size:16px;line-height:20px}}\
         .f{{float:{float};width:80px;height:80px;background:#0f0}}{extra}</style>\
         <div class=f></div><p>{TEXT}</p>"
    )
}

#[test]
fn text_does_not_paint_over_a_left_float() {
    let f = render(&page("left", ""));
    assert!(solid(&f, (0, 80), (0, 80), GREEN), "the float is untouched");
    // Text is beside it...
    assert!(has_ink(&f, (80, 300), (0, 80)), "text beside the float");
    // ... and returns to the left edge below it.
    assert!(has_ink(&f, (0, 80), (80, 140)), "text below the float");
}

#[test]
fn text_does_not_paint_over_a_right_float() {
    let f = render(&page("right", ""));
    assert!(
        solid(&f, (220, 300), (0, 80), GREEN),
        "the float is untouched"
    );
    assert!(has_ink(&f, (0, 220), (0, 80)), "text beside the float");
    assert!(has_ink(&f, (220, 300), (80, 140)), "text below the float");
}

#[test]
fn a_box_with_overflow_hidden_sits_beside_the_float() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         .f{float:left;width:80px;height:80px;background:#0f0}\
         .b{overflow:hidden;height:40px;background:red}</style>\
         <div class=f></div><div class=b></div>",
    );
    // The red box starts right of the float and does not run under it.
    assert!(solid(&f, (0, 80), (0, 80), GREEN));
    assert!(solid(&f, (80, 300), (0, 40), RED));
    assert_eq!(px(&f, 100, 50), WHITE);
}

#[test]
fn an_overflow_hidden_box_that_is_too_wide_moves_below_the_float() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         .f{float:left;width:80px;height:80px;background:#0f0}\
         .b{overflow:hidden;width:250px;height:40px;background:red}</style>\
         <div class=f></div><div class=b></div>",
    );
    assert!(solid(&f, (0, 80), (0, 80), GREEN));
    assert!(solid(&f, (0, 250), (80, 120), RED));
    assert!(solid(&f, (80, 300), (0, 80), WHITE));
}

#[test]
fn a_float_in_a_nested_block_shortens_the_text_after_it() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         p{margin:0;font-size:16px;line-height:20px}\
         .f{float:left;width:80px;height:80px;background:#0f0}</style>\
         <div><div><div class=f></div></div></div>\
         <p>HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH \
         HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH HH</p>",
    );
    assert!(solid(&f, (0, 80), (0, 80), GREEN));
    assert!(has_ink(&f, (80, 300), (0, 80)));
}
