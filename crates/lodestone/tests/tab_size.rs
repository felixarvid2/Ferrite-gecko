//! End to end: `tab-size` through parse, cascade, layout and paint. A red span after a tab shows
//! where the tab stop is.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 400,
            height: 100,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn first_red(f: &Frame) -> Option<u32> {
    let y = 10;
    (0..f.width).find(|&x| {
        let i = ((y * f.width + x) * 4) as usize;
        let p = &f.rgba[i..i + 4];
        p[0] > p[1].saturating_add(8)
    })
}

/// 20px monospace: about 12 px per character (the font's advance is a hair over, so a stop can
/// fall a fraction of a pixel into its pixel; the first pixel with any red tint is the stop). `style` goes on the `<pre>`, `body` is its content.
fn red_x(style: &str, body: &str) -> Option<u32> {
    first_red(&render(&format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         pre{{margin:0;font:20px monospace;{style}}}span{{background:#f00}}</style>\
         <pre>{body}</pre>"
    )))
}

#[test]
fn default_is_eight_spaces() {
    // "a" is 12 px, the tab runs to 8 x 12 = 96.
    assert_eq!(red_x("", "a\t<span> </span>"), Some(96));
}

#[test]
fn integer_form_counts_spaces() {
    assert_eq!(red_x("tab-size:4", "a\t<span> </span>"), Some(48));
    assert_eq!(red_x("tab-size:2", "abc\t<span> </span>"), Some(48));
    assert_eq!(red_x("tab-size:0", "a\t<span> </span>"), Some(12));
}

#[test]
fn length_form_is_used_directly() {
    assert_eq!(red_x("tab-size:100px", "a\t<span> </span>"), Some(100));
    assert_eq!(
        red_x("tab-size:100px", "abcdefghi\t<span> </span>"),
        Some(200)
    );
    assert_eq!(red_x("tab-size:0px", "a\t<span> </span>"), Some(12));
}

#[test]
fn works_for_pre_wrap_and_break_spaces_and_is_inherited() {
    for ws in ["pre-wrap", "break-spaces"] {
        assert_eq!(
            red_x(&format!("white-space:{ws};tab-size:3"), "a\t<span> </span>"),
            Some(36),
            "{ws}"
        );
    }
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff;tab-size:5}\
         pre{margin:0;font:20px monospace}span{background:#f00}</style>\
         <pre>a\t<span> </span></pre>",
    );
    assert_eq!(first_red(&f), Some(60));
}

#[test]
fn invalid_values_are_ignored_and_huge_ones_are_finite() {
    for bad in ["-1", "-4px", "50%", "auto", "4 4"] {
        assert_eq!(
            red_x(&format!("tab-size:4;tab-size:{bad}"), "a\t<span> </span>"),
            Some(48),
            "{bad}"
        );
    }
    // The tab runs far off the right edge: no red, and no hang.
    assert_eq!(red_x("tab-size:1e30px", "a\t<span> </span>"), None);
    assert_eq!(red_x("tab-size:99999999", "a\t<span> </span>"), None);
}
