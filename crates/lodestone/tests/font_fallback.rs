//! End to end: per-character font fallback across the bundled faces, through parse, cascade,
//! layout (real fonts) and paint. Monospace text with a character only another bundled face has
//! draws that face's glyph instead of the monospace `.notdef` box.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

/// Coptic Shei: in DejaVu Sans, not in Sans Mono or Serif (checked by `lode-text`'s own tests
/// through coverage; here the pixels prove it).
const ONLY_IN_SANS: char = '\u{3e2}';
/// A CJK ideograph no bundled face has: always tofu.
const IN_NO_FACE: char = '\u{4e2d}';

fn render(family: &str, text: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 200,
            height: 80,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        &format!(
            "<!DOCTYPE html><meta charset=utf-8><style>body{{margin:0;background:#fff}}\
             p{{margin:0;padding:10px;font:48px/60px {family}}}</style><p>{text}</p>"
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    view.render()
}

fn ink(f: &Frame) -> usize {
    f.rgba.chunks(4).filter(|p| p[0] < 128).count()
}

/// The (first, last) ink column.
fn columns(f: &Frame) -> (u32, u32) {
    let xs: Vec<u32> = (0..f.width)
        .filter(|&x| (0..f.height).any(|y| f.rgba[((y * f.width + x) * 4) as usize] < 128))
        .collect();
    (xs[0], *xs.last().unwrap())
}

#[test]
fn a_symbol_missing_from_monospace_renders_as_a_glyph_not_tofu() {
    let mono = render("monospace", &ONLY_IN_SANS.to_string());
    let sans = render("sans-serif", &ONLY_IN_SANS.to_string());
    let tofu = render("monospace", &IN_NO_FACE.to_string());
    // The fallback glyph is the very glyph Sans draws: the same ink (the baseline may sit a
    // sub-pixel apart because the line box follows the monospace face's metrics) and the same
    // horizontal extent.
    let (m, s, t) = (ink(&mono), ink(&sans), ink(&tofu));
    assert!(m > 100 && m.abs_diff(s) * 10 < s, "mono {m} sans {s}");
    assert_eq!(columns(&mono), columns(&sans));
    // Not the .notdef box a character no face has gets.
    assert!(t > 100 && m.abs_diff(t) * 20 > t, "glyph {m} tofu {t}");
}

#[test]
fn text_around_the_fallback_glyph_keeps_the_requested_face() {
    let text = format!("a{ONLY_IN_SANS}b");
    let mixed = render("monospace", &text);
    let plain = render("monospace", "ab");
    // The "a" at the left is the monospace "a", pixel for pixel.
    let left_columns = |f: &Frame| -> Vec<u8> {
        (0..80u32)
            .flat_map(|y| (10..30u32).map(move |x| (x, y)))
            .map(|(x, y)| f.rgba[((y * f.width + x) * 4) as usize])
            .collect()
    };
    assert_eq!(left_columns(&mixed), left_columns(&plain));
    assert!(ink(&mixed) > ink(&plain));
}
