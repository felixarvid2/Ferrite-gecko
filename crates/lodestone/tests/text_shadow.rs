//! End to end: `text-shadow` through parse, style, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, InputEvent, Url, ViewConfig};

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

/// Number of pixels that satisfy `pred`.
fn count(f: &Frame, pred: impl Fn([u8; 4]) -> bool) -> usize {
    (0..f.height)
        .flat_map(|y| (0..f.width).map(move |x| (x, y)))
        .filter(|&(x, y)| pred(px(f, x, y)))
        .count()
}

fn is_red(p: [u8; 4]) -> bool {
    p[0] > 200 && p[1] < 60 && p[2] < 60
}

fn page(style: &str, text: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         p{{margin:10px;font-size:40px;color:#000;{style}}}</style><p>{text}</p>"
    )
}

#[test]
fn shadow_is_painted_beside_and_below_the_text() {
    let none = render(&page("", "HH"), 200, 120);
    assert_eq!(count(&none, is_red), 0);
    let f = render(&page("text-shadow: 50px 3px red", "HH"), 200, 120);
    assert!(count(&f, is_red) > 100, "a red shadow appears");
    // The text itself is still black.
    assert!(count(&f, |p| p[0] < 40 && p[1] < 40 && p[2] < 40) > 100);
    // The layout is unchanged: the black pixels are the same.
    let black = |f: &Frame| count(f, |p| p[0] < 40 && p[1] < 40 && p[2] < 40);
    assert_eq!(black(&f), black(&none));
}

#[test]
fn shadow_is_inherited_and_none_resets_it() {
    let html = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
        div{font-size:40px;color:#000;text-shadow:60px 0 red}\
        span{text-shadow:none}</style><div><span>H</span></div>";
    let f = render(html, 200, 80);
    assert_eq!(count(&f, is_red), 0);
    let html = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
        div{font-size:40px;color:#000;text-shadow:60px 0 red}</style><div><span>H</span></div>";
    let f = render(html, 200, 80);
    assert!(count(&f, is_red) > 50);
}

#[test]
fn missing_colour_is_currentcolor() {
    let html = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
        div{font-size:40px;color:#0000ff;text-shadow:60px 0}</style><div>H</div>";
    let f = render(html, 200, 80);
    let blue = |p: [u8; 4]| p[2] > 200 && p[0] < 60 && p[1] < 60;
    // The text and its shadow are both blue, 60 px apart.
    let right = (50..200)
        .flat_map(|x| (0..80).map(move |y| (x, y)))
        .filter(|&(x, y)| blue(px(&f, x, y)))
        .count();
    assert!(right > 50);
}

#[test]
fn blur_softens_the_shadow() {
    let hard = render(&page("text-shadow: 60px 0 red", "H"), 200, 100);
    let soft = render(&page("text-shadow: 60px 0 6px red", "H"), 200, 100);
    // A blurred shadow has fewer fully saturated pixels and more partly tinted ones.
    assert!(count(&soft, is_red) < count(&hard, is_red));
    let tinted = |p: [u8; 4]| u16::from(p[0]) > u16::from(p[1]) + 10 && p[1] > 20 && p[1] == p[2];
    assert!(count(&soft, tinted) > count(&hard, tinted));
}

#[test]
fn shadow_also_covers_the_underline() {
    let f = render(
        &page(
            "text-decoration: underline; text-shadow: 0 12px red",
            "HHHH",
        ),
        240,
        120,
    );
    // The underline shadow is a horizontal red bar wider than a glyph stem.
    let mut best = 0;
    for y in 0..120 {
        let row = (0..240).filter(|&x| is_red(px(&f, x, y))).count();
        best = best.max(row);
    }
    assert!(best > 60, "a red bar of {best} px");
}

#[test]
fn shadow_of_the_ellipsis_and_opacity() {
    let html = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
        div{width:80px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis;\
        font-size:30px;color:#000;text-shadow:0 20px red;opacity:0.5}</style>\
        <div>HHHHHHHHHHHH</div>";
    let f = render(html, 120, 80);
    // Half-transparent red below the text, including below the ellipsis at the right end.
    let tinted = |p: [u8; 4]| p[0] > 230 && (100..200).contains(&p[1]) && p[1] == p[2];
    let right_half = (40..80)
        .flat_map(|x| (0..80).map(move |y| (x, y)))
        .filter(|&(x, y)| tinted(px(&f, x, y)))
        .count();
    assert!(right_half > 10, "{right_half}");
}

#[test]
fn shadow_outside_the_viewport_still_reaches_in() {
    // The text is far above the visible part of the page (scrolled); the shadow is not.
    let html = "<!DOCTYPE html><style>body{margin:0;background:#fff;height:2000px}\
        p{position:absolute;top:0;left:0;margin:0;font-size:40px;color:#000;\
        text-shadow:0 300px red}</style><p>HH</p>";
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 200,
            height: 120,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.send_input(InputEvent::Wheel { delta_y: 290.0 });
    let f = view.render();
    assert!(count(&f, is_red) > 100, "the shadow shows");
}

#[test]
fn invalid_text_shadow_is_ignored_and_supports_reports_it() {
    let f = render(&page("text-shadow: 50px red", "HH"), 200, 120);
    assert_eq!(count(&f, is_red), 0);
    let html = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
        @supports (text-shadow: 1px 1px 2px red) { p { color: #f00 } }\
        @supports (text-shadow: 1px) { p { color: #00f } }</style><p>HH</p>";
    let f = render(html, 100, 60);
    assert!(count(&f, is_red) > 20);
    assert_eq!(count(&f, |p| p[2] > 200 && p[0] < 60), 0);
}
