//! A view keeps shaped text across resizes; the result must be what a fresh load shows.

use lodestone::{AllowAll, Engine, EngineConfig, Url, View, ViewConfig};

fn page() -> String {
    let mut html = String::from(
        "<style>p{margin:4px 0;text-align:justify}b{color:#a00}</style><body style='margin:6px'>",
    );
    for i in 0..60 {
        html.push_str(&format!(
            "<p>Paragraph {i} with <b>bold words</b>, some <em>emphasis</em> and a long tail of \
             ordinary words that wrap differently at every width.</p>"
        ));
    }
    html
}

fn view(engine: &Engine, width: u32) -> View {
    engine.create_view(
        ViewConfig {
            width,
            height: 500,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    )
}

fn config(width: u32) -> ViewConfig {
    ViewConfig {
        width,
        height: 500,
        scale_factor: 1.0,
    }
}

#[test]
fn resized_view_renders_like_a_fresh_load() {
    let engine = Engine::new(EngineConfig::default());
    let url = Url::parse("https://example.test/").unwrap();
    let html = page();
    let mut resized = view(&engine, 700);
    resized.load_html(&html, url.clone());
    for width in [300, 520, 700, 180, 700, 411] {
        resized.resize(config(width));
        let mut fresh = view(&engine, width);
        fresh.load_html(&html, url.clone());
        assert_eq!(
            resized.document_height(),
            fresh.document_height(),
            "height at {width}"
        );
        assert_eq!(
            resized.render().rgba,
            fresh.render().rgba,
            "pixels at {width}"
        );
    }
}

#[test]
fn reloading_a_view_starts_with_a_fresh_cache() {
    let engine = Engine::new(EngineConfig::default());
    let url = Url::parse("https://example.test/").unwrap();
    let mut v = view(&engine, 400);
    v.load_html("<p>first document with some words</p>", url.clone());
    v.resize(config(250));
    v.load_html(
        "<p>second, different text in the same places</p>",
        url.clone(),
    );
    let mut fresh = view(&engine, 250);
    fresh.load_html("<p>second, different text in the same places</p>", url);
    assert_eq!(v.render().rgba, fresh.render().rgba);
}

#[test]
fn time_resize_reports_a_cache_and_the_stages() {
    let engine = Engine::new(EngineConfig::default());
    let t = engine.time_resize(&page(), config(700), 300);
    assert!(t.cache_entries > 100 && t.cache_bytes > 0 && !t.cache_full);
    // The resize shapes (almost) nothing: the first pass did it.
    assert!(t.resize.layout.shaping < t.full.layout.shaping / 2);
    assert!(t.full.layout.total >= t.full.layout.shaping);
}
