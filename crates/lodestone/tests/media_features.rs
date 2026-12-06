//! End to end: the display `@media` features (`resolution`, `color`, `prefers-contrast`, ...)
//! through the public API, checked on painted pixels. The page paints the canvas red when
//! the rule applies and blue otherwise.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn config(scale: f32) -> ViewConfig {
    ViewConfig {
        width: 200,
        height: 100,
        scale_factor: scale,
    }
}

fn view(scale: f32) -> View {
    Engine::new(EngineConfig::default()).create_view(config(scale), Box::new(AllowAll))
}

fn last_pixel(f: &Frame) -> [u8; 4] {
    let i = (((f.height - 1) * f.width + f.width - 1) * 4) as usize;
    f.rgba[i..i + 4].try_into().unwrap()
}

fn page(query: &str) -> String {
    format!(
        "<style>body{{margin:0;background:#00f}} @media {query} {{ body{{background:#f00}} }}</style>"
    )
}

fn applies(query: &str, scale: f32) -> bool {
    let mut v = view(scale);
    v.load_html(&page(query), Url::parse("https://example.test/").unwrap());
    match last_pixel(&v.render()) {
        RED => true,
        BLUE => false,
        other => panic!("unexpected pixel {other:?}"),
    }
}

#[test]
fn resolution_follows_the_scale_factor() {
    assert!(!applies("(resolution >= 2dppx)", 1.0));
    assert!(applies("(resolution >= 2dppx)", 2.0));
    assert!(applies("(min-resolution: 192dpi)", 2.0));
    assert!(!applies("(min-resolution: 192dpi)", 1.0));
    assert!(applies("(resolution: 1.5x)", 1.5));
    assert!(applies("(resolution < 2dppx)", 1.0));
    assert!(!applies("(resolution < 2dppx)", 2.0));
}

#[test]
fn resize_re_evaluates_resolution() {
    let mut v = view(1.0);
    v.load_html(
        &page("(resolution >= 2dppx)"),
        Url::parse("https://example.test/").unwrap(),
    );
    assert_eq!(last_pixel(&v.render()), BLUE);
    v.resize(config(2.0));
    assert_eq!(last_pixel(&v.render()), RED);
}

#[test]
fn fixed_display_environment() {
    for q in [
        "(color)",
        "(min-color: 8)",
        "(color-gamut: srgb)",
        "(prefers-contrast: no-preference)",
        "(forced-colors: none)",
        "(inverted-colors: none)",
        "(dynamic-range: standard)",
        "(video-dynamic-range: standard)",
        "(monochrome: 0)",
        "(color-index: 0)",
    ] {
        assert!(applies(q, 1.0), "{q}");
    }
    for q in [
        "(monochrome)",
        "(color-index)",
        "(color-gamut: p3)",
        "(prefers-contrast: more)",
        "(forced-colors: active)",
        "(inverted-colors: inverted)",
        "(dynamic-range: high)",
        "(color: bogus)",
    ] {
        assert!(!applies(q, 1.0), "{q}");
    }
}
