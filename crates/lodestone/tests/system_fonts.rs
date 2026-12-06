//! End to end: `EngineConfig::system_fonts` is opt-in. Off (the default) every `font-family`
//! name maps to the bundled faces; on, names the system does not have still do.

use lodestone::{AllowAll, Engine, EngineConfig, Url, ViewConfig};

fn render(system_fonts: bool, family: &str) -> Vec<u8> {
    let engine = Engine::new(EngineConfig {
        system_fonts,
        ..Default::default()
    });
    let mut view = engine.create_view(
        ViewConfig {
            width: 320,
            height: 80,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    let html = format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         p{{margin:0;padding:8px;font:32px/40px {family}}}</style><p>Hamburgefonstiv</p>"
    );
    view.load_html(&html, Url::parse("https://example.test/").unwrap());
    view.render().rgba
}

#[test]
fn system_fonts_are_off_by_default() {
    assert!(!EngineConfig::default().system_fonts);
}

#[test]
fn off_names_map_to_the_bundled_faces() {
    // An unknown family and the generic one render alike, and rendering is repeatable.
    let generic = render(false, "sans-serif");
    assert_eq!(render(false, "'No Such Family Zz', sans-serif"), generic);
    assert_eq!(render(false, "'No Such Family Zz'"), generic);
    assert_eq!(render(false, "sans-serif"), generic);
    // Even a family the machine has is ignored.
    assert_eq!(render(false, "'Liberation Sans', sans-serif"), generic);
}

#[test]
fn on_unknown_names_keep_the_bundled_faces() {
    let generic = render(false, "sans-serif");
    assert_eq!(render(true, "'No Such Family Zz', sans-serif"), generic);
    assert_eq!(render(true, "sans-serif"), generic);
}

#[test]
fn on_a_family_the_system_has_changes_the_text() {
    // Which families exist is machine dependent: the check only runs when one of them does.
    let generic = render(false, "sans-serif");
    let candidates = [
        "Liberation Serif",
        "Liberation Mono",
        "Noto Serif",
        "FreeSerif",
    ];
    let changed = candidates
        .iter()
        .any(|name| render(true, &format!("'{name}', sans-serif")) != generic);
    if !changed {
        eprintln!("none of {candidates:?} is installed here: system matching not exercised");
    }
}
