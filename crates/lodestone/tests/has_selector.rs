//! End to end: `:has()` relative selectors through parse, style, layout and paint.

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
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// The colour of the 20px stripe number `n` (0-based), sampled at its centre.
fn stripe(f: &Frame, n: u32) -> [u8; 4] {
    px(f, 10, n * 20 + 10)
}

/// Stripes: 0 `.a` (contains a `p`), 1 `.b` (contains `p.x`), 2 `.c` (empty), 3 `.d` followed by
/// 4 `.e`, 5 `.f`.
const BODY: &str = "\
<div class=a><p></p></div>\
<div class=b><p class=x></p></div>\
<div class=c></div>\
<div class=d></div><div class=e></div>\
<div class=f></div>";

fn page(css: &str) -> String {
    format!(
        "<!DOCTYPE html><style>html,body{{margin:0;background:#fff}}\
         div,p{{display:block;margin:0;padding:0}}div{{height:20px}}p{{height:20px}}\
         p{{height:20px}}.a,.b{{height:20px}}{css}</style><body>{BODY}</body>"
    )
}

#[test]
fn has_selects_and_styles() {
    // The `p` inside makes `.a` and `.b` 20px tall (the divs' own height already is), so the
    // stripes are 0 `.a`, 1 `.b`, 2 `.c`, 3 `.d`, 4 `.e`, 5 `.f`.
    let f = render(
        &page(
            "div:has(> p){background:#f00}\
             div:has(> p.x){background:#00f}\
             .d:has(+ .e){background:#008000}\
             .e:has(+ .d){background:#f00}\
             .c:has(~ .f){background:#00f}\
             .f:has(~ .c){background:#f00}\
             div:has(:has(p)){background:#f00}",
        ),
        100,
        140,
    );
    assert_eq!(stripe(&f, 0), RED);
    // `.b` matches both rules; `:has(> p.x)` is more specific.
    assert_eq!(stripe(&f, 1), BLUE);
    // A following sibling is matched, a preceding one is not.
    assert_eq!(stripe(&f, 2), BLUE);
    assert_eq!(stripe(&f, 3), GREEN);
    assert_eq!(
        stripe(&f, 4),
        WHITE,
        "`.e:has(+ .d)`: `.d` comes before `.e`"
    );
    assert_eq!(stripe(&f, 5), WHITE, "`~` does not look backwards");
}

#[test]
fn has_with_an_invalid_argument_drops_the_rule() {
    let f = render(
        &page(
            "div:has(){background:#f00} div:has(> ){background:#f00} .a:has(p::before){background:#f00}",
        ),
        100,
        140,
    );
    for n in 0..6 {
        assert_eq!(stripe(&f, n), WHITE, "stripe {n}");
    }
}
