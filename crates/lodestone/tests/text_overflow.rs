//! End to end: `text-overflow` through parse, cascade, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 200,
            height: 60,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

/// A 100 px wide clipping block of 20px monospace text (12 px per character: 8 characters, or 7
/// plus the 12 px ellipsis).
fn page(to: &str, inner: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         div{{width:100px;overflow:hidden;white-space:nowrap;font:20px monospace;\
         text-overflow:{to}}}span{{background:#f00}}</style><div>{inner}</div>"
    )
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn is_ink(p: [u8; 4]) -> bool {
    p[0] < 128 && p[1] < 128 && p[2] < 128
}

/// First row with ink in the columns `xs`.
fn ink_top(f: &Frame, xs: std::ops::Range<u32>) -> Option<u32> {
    (0..f.height).find(|&y| xs.clone().any(|x| is_ink(px(f, x, y))))
}

fn is_red(p: [u8; 4]) -> bool {
    p == [255, 0, 0, 255]
}

#[test]
fn ellipsis_replaces_the_end_of_an_overflowing_line() {
    let text = "x".repeat(24);
    let ell = render(&page("ellipsis", &text));
    let clip = render(&page("clip", &text));
    assert_ne!(ell.rgba, clip.rgba);
    // Clipped text is ink all the way to the edge; the ellipsis ends by 96 px (7 x 12 + 12).
    assert!((90..100).any(|x| (0..60).any(|y| is_ink(px(&clip, x, y)))));
    assert!((0..60).all(|y| (97..200).all(|x| !is_ink(px(&ell, x, y)))));
    // The last 12 px hold the dots, which sit on the baseline, lower than the x glyphs' tops.
    let letters = ink_top(&ell, 0..80).unwrap();
    let dots = ink_top(&ell, 86..97).unwrap();
    assert!(dots >= letters + 5, "dots at {dots}, letters at {letters}");
    // The text before the ellipsis is the same as without it.
    for y in 0..60 {
        for x in 0..80 {
            assert_eq!(px(&ell, x, y), px(&clip, x, y), "({x}, {y})");
        }
    }
}

#[test]
fn text_that_fits_and_overflow_visible_are_untouched() {
    let ell = render(&page("ellipsis", "short"));
    let clip = render(&page("clip", "short"));
    assert_eq!(ell.rgba, clip.rgba);
    let long = "x".repeat(24);
    let visible =
        |to: &str| render(&page(to, &long).replace("overflow:hidden", "overflow:visible"));
    assert_eq!(visible("ellipsis").rgba, visible("clip").rgba);
}

#[test]
fn inline_backgrounds_end_where_the_text_ends() {
    let inner = format!("xx<span>{}</span>", "x".repeat(20));
    let red_right = |f: &Frame| {
        (0..200u32)
            .filter(|&x| (0..60).any(|y| is_red(px(f, x, y))))
            .max()
    };
    assert_eq!(red_right(&render(&page("clip", &inner))), Some(99));
    // Text ends at 7 x 12 = 84 px, the ellipsis follows it outside the span's background.
    assert_eq!(red_right(&render(&page("ellipsis", &inner))), Some(83));
}
