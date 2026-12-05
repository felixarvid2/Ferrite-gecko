//! End to end: `box-shadow` through parse, style, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str, w: u32, h: u32) -> Frame {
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
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];

/// A 100x60 box at (40, 40) with `style` applied.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         div{{box-sizing:border-box;position:relative;left:40px;top:40px;width:100px;\
         height:60px;{style}}}</style><div></div>"
    )
}

#[test]
fn hard_outer_shadow_shows_beside_the_box_not_under_it() {
    let f = render(
        &page("background:rgba(0,128,0,0.5);box-shadow:20px 10px red"),
        220,
        160,
    );
    // The shadow covers x 60..160, y 50..110 minus the border box 40..140 x 40..100.
    assert_eq!(px(&f, 150, 70), RED);
    assert_eq!(px(&f, 100, 105), RED);
    // The half-transparent background shows the page, not the shadow, under it.
    let under = px(&f, 100, 70);
    assert!(
        under[0] > 100 && under[0] < 160 && under[1] > 180,
        "{under:?}"
    );
    assert_eq!(px(&f, 50, 105), WHITE);
    assert_eq!(px(&f, 170, 70), WHITE);
    assert_eq!(px(&f, 100, 120), WHITE);
}

#[test]
fn shadow_colour_defaults_to_currentcolor() {
    let f = render(&page("color:#00f;box-shadow:30px 0"), 220, 160);
    assert_eq!(px(&f, 150, 70), [0, 0, 255, 255]);
}

#[test]
fn inset_shadow_paints_over_the_background_inside_the_border() {
    let f = render(
        &page("background:green;border:4px solid #000;box-shadow:inset 10px 10px red"),
        220,
        160,
    );
    // Band of shadow along the top and left inside the border, over the green background.
    assert_eq!(px(&f, 60, 50), RED);
    assert_eq!(px(&f, 50, 70), RED);
    assert_eq!(px(&f, 100, 70), GREEN);
    // The border stays on top and nothing leaks outside.
    assert_eq!(px(&f, 41, 70), [0, 0, 0, 255]);
    assert_eq!(px(&f, 30, 70), WHITE);
    assert_eq!(px(&f, 100, 30), WHITE);
}

#[test]
fn several_shadows_stack_with_the_first_on_top() {
    let f = render(
        &page("box-shadow:0 30px 0 -10px blue, 0 30px 0 red"),
        220,
        160,
    );
    // Below the box (y 100..): the red shadow is as wide as the box, the blue one 10px
    // narrower on each side and painted over it.
    assert_eq!(px(&f, 90, 110), [0, 0, 255, 255]);
    assert_eq!(px(&f, 45, 110), RED);
}

#[test]
fn blur_spreads_the_shadow_softly_and_a_huge_blur_is_capped() {
    let f = render(&page("box-shadow:0 0 20px #000"), 220, 160);
    let a = px(&f, 90, 36)[0];
    let b = px(&f, 90, 30)[0];
    let c = px(&f, 90, 20)[0];
    assert!(a < b && b < c, "{a} {b} {c}");
    assert!(a > 60 && a < 230, "{a}");
    assert_eq!(px(&f, 90, 5), WHITE);
    // Far larger than the cap: renders without trouble and still paints a shadow.
    let g = render(&page("box-shadow:0 0 1e9px #000"), 220, 160);
    assert_ne!(px(&g, 90, 36), WHITE);
}

#[test]
fn rounded_boxes_cast_rounded_shadows() {
    let f = render(
        &page("border-radius:20px;box-shadow:30px 30px 0 red"),
        220,
        160,
    );
    // Shadow spans 70..170 x 70..130; its bottom-right corner is rounded.
    assert_eq!(px(&f, 160, 110), RED);
    assert_eq!(px(&f, 169, 129), WHITE);
}

#[test]
fn invalid_box_shadow_is_ignored_and_none_resets() {
    let f = render(&page("box-shadow:30px 0 red; box-shadow:30px"), 220, 160);
    assert_eq!(px(&f, 150, 70), RED, "the invalid declaration is dropped");
    let f = render(&page("box-shadow:30px 0 red; box-shadow:none"), 220, 160);
    assert_eq!(px(&f, 150, 70), WHITE);
    let f = render(&page("box-shadow:30px 0 -4px red"), 220, 160);
    assert_eq!(px(&f, 150, 70), WHITE, "negative blur is invalid");
}

#[test]
fn shadows_follow_opacity_and_are_not_inherited() {
    let f = render(
        "<!DOCTYPE html><style>body{margin:0}\
         #a{margin:40px;width:50px;height:50px;box-shadow:40px 0 #000;opacity:0.5}\
         #b{width:20px;height:20px}</style><div id=a><div id=b></div></div>",
        220,
        160,
    );
    let p = px(&f, 110, 60);
    assert!(p[0] > 100 && p[0] < 160, "faded shadow: {p:?}");
    // The child inherits nothing: no second shadow beside it.
    assert_eq!(px(&f, 100, 150), WHITE);
}
