//! End to end: `font-variant-caps`, `font-variant` and the `font` shorthand through the HTML
//! parser, the cascade, layout (real fonts) and paint. Small capitals are synthesized: lowercase
//! letters are uppercased and drawn at 0.7x the font size.

use lode_layout::{LayoutBox, Size};
use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn layout_tree(css: &str, body: &str) -> lode_layout::LayoutTree {
    let doc = lode_html::parse(&format!("<!DOCTYPE html><body>{body}"));
    let author = lode_css::parse_stylesheet(css, lode_css::Origin::Author);
    let styles = lode_css::compute_styles(&doc, &[lode_css::user_agent_stylesheet(), &author]);
    let fonts = lode_text::FontContext::with_bundled_fonts();
    lode_layout::layout(
        &doc,
        &styles,
        &fonts,
        Size {
            width: 800.0,
            height: 600.0,
        },
    )
}

/// `(text, font size, width)` of every text fragment of the page, in tree order.
fn fragments(css: &str, body: &str) -> Vec<(String, f32, f32)> {
    fn walk(b: &LayoutBox, out: &mut Vec<(String, f32, f32)>) {
        for l in &b.lines {
            for f in &l.fragments {
                out.push((f.text.clone(), f.font_size, f.width));
            }
        }
        for c in &b.children {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    if let Some(r) = &layout_tree(css, body).root {
        walk(r, &mut out);
    }
    out
}

fn width(css: &str, body: &str) -> f32 {
    fragments(css, body).iter().map(|f| f.2).sum()
}

const BASE: &str = "body{margin:0}p{margin:0;font-size:40px}";

#[test]
fn widths_lie_between_lowercase_and_uppercase() {
    // Narrow letters: small capitals are wider than the lowercase letters, but narrower than
    // full size capitals.
    let lower = width(BASE, "<p>iljt");
    let small = width(
        &format!("{BASE}p{{font-variant-caps:small-caps}}"),
        "<p>iljt",
    );
    let upper = width(&format!("{BASE}p{{text-transform:uppercase}}"), "<p>iljt");
    assert!(lower < small && small < upper, "{lower} {small} {upper}");
    // Wide ones are narrower than the full size capitals too.
    let small = width(
        &format!("{BASE}p{{font-variant-caps:small-caps}}"),
        "<p>hello",
    );
    let upper = width(&format!("{BASE}p{{text-transform:uppercase}}"), "<p>HELLO");
    assert!(small < upper, "{small} {upper}");
    // The small capitals are the uppercase letters shaped at 0.7 of the size (kerning aside).
    assert!(
        (small - 0.7 * upper).abs() < 0.04 * upper,
        "{small} {upper}"
    );
}

#[test]
fn mixed_case_uses_two_sizes_in_one_word() {
    let f = fragments(
        &format!("{BASE}p{{font-variant-caps:small-caps}}"),
        "<p>Hello World",
    );
    assert_eq!(f[0].0, "H");
    assert!((f[0].1 - 40.0).abs() < 1e-3);
    assert_eq!(f[1].0, "ELLO");
    assert!((f[1].1 - 28.0).abs() < 1e-3);
    // all-small-caps shrinks the capitals as well.
    let f = fragments(
        &format!("{BASE}p{{font-variant-caps:all-small-caps}}"),
        "<p>Hello",
    );
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].0, "HELLO");
    assert!((f[0].1 - 28.0).abs() < 1e-3);
}

#[test]
fn shorthands_and_inheritance() {
    let sizes =
        |css: &str| -> Vec<f32> { fragments(css, "<p>a<b>b</b>").iter().map(|f| f.1).collect() };
    // `font` with `small-caps`; the em-size of 40px is kept, small capitals are 28px.
    let s = sizes(&format!("{BASE}p{{font:small-caps 40px serif}}"));
    assert!(s.iter().all(|&x| (x - 28.0).abs() < 1e-3), "{s:?}");
    // `font-variant`; inherited by the <b> child.
    let s = sizes(&format!("{BASE}p{{font-variant:small-caps}}"));
    assert!(s.iter().all(|&x| (x - 28.0).abs() < 1e-3), "{s:?}");
    // The `font` shorthand without the keyword resets it.
    let s = sizes(&format!(
        "{BASE}p{{font-variant:small-caps;font:40px serif}}"
    ));
    assert!(s.iter().all(|&x| (x - 40.0).abs() < 1e-3), "{s:?}");
    // Invalid values leave the text alone.
    let s = sizes(&format!("{BASE}p{{font-variant-caps:petite-caps}}"));
    assert!(s.iter().all(|&x| (x - 40.0).abs() < 1e-3), "{s:?}");
}

#[test]
fn text_transform_applies_before_small_caps() {
    let css = format!("{BASE}p{{font-variant-caps:small-caps;text-transform:lowercase}}");
    let f = fragments(&css, "<p>HeLLo");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].0, "HELLO");
    assert!((f[0].1 - 28.0).abs() < 1e-3);
}

fn render(css: &str, body: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 400,
            height: 120,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        &format!("<!DOCTYPE html><style>{css}</style>{body}"),
        Url::parse("https://example.test/").unwrap(),
    );
    view.render()
}

/// First and last row holding dark pixels.
fn ink_rows(f: &Frame) -> (u32, u32) {
    let dark = |x: u32, y: u32| {
        let i = ((y * f.width + x) * 4) as usize;
        f.rgba[i] < 100 && f.rgba[i + 1] < 100 && f.rgba[i + 2] < 100
    };
    let rows: Vec<u32> = (0..f.height)
        .filter(|&y| (0..f.width).any(|x| dark(x, y)))
        .collect();
    (
        *rows.first().expect("text painted"),
        *rows.last().expect("text painted"),
    )
}

#[test]
fn pixels_small_capitals_are_shorter_on_the_same_baseline() {
    let css = "body{margin:0;background:#fff;color:#000}p{margin:10px;font:80px sans-serif}";
    // "HHHH" has flat bottoms, so the last ink row is the baseline.
    let full = ink_rows(&render(css, "<p>HHHH"));
    let small = ink_rows(&render(
        &format!("{css}p{{font-variant-caps:small-caps}}"),
        "<p>hhhh",
    ));
    let mixed = ink_rows(&render(
        &format!("{css}p{{font-variant-caps:small-caps}}"),
        "<p>Hhhh",
    ));
    let (full_h, small_h) = (full.1 - full.0 + 1, small.1 - small.0 + 1);
    assert_eq!(full.1, small.1, "same baseline");
    assert!(small_h < full_h, "{small_h} < {full_h}");
    let ratio = f64::from(small_h) / f64::from(full_h);
    assert!((ratio - 0.7).abs() < 0.06, "ratio {ratio}");
    // A capital among small capitals reaches the full height, on the same baseline.
    assert_eq!(mixed, full);
}
