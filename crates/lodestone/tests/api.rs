//! Tests of the public embedding API only.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use lodestone::{
    AllowAll, EmbedderDelegate, Engine, EngineConfig, InputEvent, LoadError, NavigationCause,
    NavigationDecision, NavigationRequest, Url, View, ViewConfig, ViewEvent,
};

fn engine() -> Engine {
    Engine::new(EngineConfig::default())
}

fn view_with(engine: &Engine, width: u32, height: u32, scale: f32) -> View {
    engine.create_view(
        ViewConfig {
            width,
            height,
            scale_factor: scale,
        },
        Box::new(AllowAll),
    )
}

fn view(engine: &Engine) -> View {
    view_with(engine, 400, 300, 1.0)
}

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn pixel(frame: &lodestone::Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * frame.width + x) * 4) as usize;
    frame.rgba[i..i + 4].try_into().unwrap()
}

fn temp_file(contents: &str) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "lodestone-api-test-{}-{}.html",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, contents).unwrap();
    path
}

fn file_engine(max: u64) -> Engine {
    Engine::new(EngineConfig {
        allow_file_urls: true,
        max_document_bytes: max,
        ..EngineConfig::default()
    })
}

#[derive(Clone, Default)]
struct Recorder {
    seen: Rc<RefCell<Vec<(String, NavigationCause)>>>,
    deny: bool,
}

impl EmbedderDelegate for Recorder {
    fn navigation_request(&self, r: &NavigationRequest) -> NavigationDecision {
        self.seen.borrow_mut().push((r.url.to_string(), r.cause));
        if self.deny {
            NavigationDecision::Deny
        } else {
            NavigationDecision::Allow
        }
    }
}

const TALL: &str = "<body style='margin:0'><div style='height:1000px;background:#00f'></div>";

// ---- load_html ----

#[test]
fn load_html_event_sequence_with_title() {
    let e = engine();
    let mut v = view(&e);
    let url = u("https://example.test/page");
    let nav = v.load_html("<!DOCTYPE html><title>Hello</title><p>hi", url.clone());
    assert_eq!(
        v.drain_events(),
        vec![
            ViewEvent::NavigationStarted {
                nav,
                url: url.clone()
            },
            ViewEvent::UrlChanged {
                nav,
                url: url.clone()
            },
            ViewEvent::TitleChanged {
                title: Some("Hello".into())
            },
            ViewEvent::FrameInvalidated,
            ViewEvent::LoadFinished {
                nav,
                url: url.clone()
            },
        ]
    );
    assert_eq!(v.title().as_deref(), Some("Hello"));
    assert_eq!(v.url(), Some(&url));
    assert!(v.drain_events().is_empty());
}

#[test]
fn load_html_without_title_has_no_title_event() {
    let e = engine();
    let mut v = view(&e);
    v.load_html("<p>hi</p>", u("https://example.test/"));
    let ev = v.drain_events();
    assert!(
        !ev.iter()
            .any(|e| matches!(e, ViewEvent::TitleChanged { .. }))
    );
    assert_eq!(v.title(), None);
}

#[test]
fn diagnostics_for_malformed_html() {
    let e = engine();
    let mut v = view(&e);
    v.load_html("<p>a</b></i><div><span></div>", u("https://example.test/"));
    let ev = v.drain_events();
    let diag = ev.iter().find_map(|e| match e {
        ViewEvent::Diagnostics { html_errors, .. } => Some(*html_errors),
        _ => None,
    });
    assert!(diag.is_some_and(|n| n > 0), "events: {ev:?}");
}

#[test]
fn diagnostics_for_bad_css() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(
        "<style>p { color: ; } {{{ @@@ ??? } div { background: }</style><p>x",
        u("https://example.test/"),
    );
    let ev = v.drain_events();
    let diag = ev.iter().find_map(|e| match e {
        ViewEvent::Diagnostics { css_errors, .. } => Some(*css_errors),
        _ => None,
    });
    assert!(diag.is_some_and(|n| n > 0), "events: {ev:?}");
}

#[test]
fn clean_document_has_no_diagnostics() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(
        "<!DOCTYPE html><html><head><title>t</title><style>p{color:red}</style></head><body><p>x</p></body></html>",
        u("https://example.test/"),
    );
    assert!(
        !v.drain_events()
            .iter()
            .any(|e| matches!(e, ViewEvent::Diagnostics { .. }))
    );
}

// ---- URL loading ----

#[test]
fn about_blank_loads() {
    let e = engine();
    let mut v = view(&e);
    let nav = v.load_url("about:blank");
    let ev = v.drain_events();
    let url = u("about:blank");
    assert_eq!(
        ev,
        vec![
            ViewEvent::NavigationStarted {
                nav,
                url: url.clone()
            },
            ViewEvent::UrlChanged {
                nav,
                url: url.clone()
            },
            ViewEvent::FrameInvalidated,
            ViewEvent::LoadFinished {
                nav,
                url: url.clone()
            },
        ]
    );
    assert_eq!(v.url(), Some(&url));
    assert_eq!(v.html_source(), Some(""));
}

#[test]
fn http_is_unsupported_and_history_unchanged() {
    let e = engine();
    let mut v = view(&e);
    v.load_url("about:blank");
    v.drain_events();
    let nav = v.load_url("http://example.com");
    assert_eq!(
        v.drain_events(),
        vec![ViewEvent::LoadFailed {
            nav,
            url: "http://example.com/".into(),
            error: LoadError::UnsupportedScheme("http".into())
        }]
    );
    assert_eq!(v.url(), Some(&u("about:blank")));
    assert!(!v.can_go_back());
    assert!(!v.can_go_forward());
}

#[test]
fn unparsable_url_is_invalid() {
    let e = engine();
    let mut v = view(&e);
    v.load_url("not a url");
    let ev = v.drain_events();
    assert_eq!(ev.len(), 1);
    match &ev[0] {
        ViewEvent::LoadFailed { url, error, .. } => {
            assert_eq!(url, "not a url");
            assert!(matches!(error, LoadError::InvalidUrl(_)), "{error:?}");
        }
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(v.url(), None);
}

#[test]
fn file_urls_disabled_by_default() {
    let path = temp_file("<p>secret");
    let e = engine();
    let mut v = view(&e);
    let url = Url::from_file_path(&path).unwrap();
    let nav = v.load_url(url.as_str());
    assert_eq!(
        v.drain_events(),
        vec![ViewEvent::LoadFailed {
            nav,
            url: url.to_string(),
            error: LoadError::FileAccessDisabled
        }]
    );
    assert_eq!(v.url(), None);
    let _ = std::fs::remove_file(path);
}

#[test]
fn file_urls_load_when_enabled() {
    let path = temp_file("<!DOCTYPE html><title>From file</title><p>hello");
    let e = file_engine(1 << 20);
    let mut v = view(&e);
    let url = Url::from_file_path(&path).unwrap();
    let nav = v.load_url(url.as_str());
    assert_eq!(
        v.drain_events(),
        vec![
            ViewEvent::NavigationStarted {
                nav,
                url: url.clone()
            },
            ViewEvent::UrlChanged {
                nav,
                url: url.clone()
            },
            ViewEvent::TitleChanged {
                title: Some("From file".into())
            },
            ViewEvent::FrameInvalidated,
            ViewEvent::LoadFinished {
                nav,
                url: url.clone()
            },
        ]
    );
    assert_eq!(
        v.html_source(),
        Some("<!DOCTYPE html><title>From file</title><p>hello")
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn file_larger_than_limit_is_too_large() {
    let path = temp_file(&"x".repeat(100));
    let e = file_engine(50);
    let mut v = view(&e);
    let url = Url::from_file_path(&path).unwrap();
    let nav = v.load_url(url.as_str());
    let ev = v.drain_events();
    assert_eq!(
        ev.last(),
        Some(&ViewEvent::LoadFailed {
            nav,
            url: url.to_string(),
            error: LoadError::TooLarge { limit: 50 }
        })
    );
    assert_eq!(v.url(), None);
    let _ = std::fs::remove_file(path);
}

#[test]
fn file_exactly_at_limit_loads() {
    let path = temp_file(&"x".repeat(50));
    let e = file_engine(50);
    let mut v = view(&e);
    v.load_url(Url::from_file_path(&path).unwrap().as_str());
    assert!(
        v.drain_events()
            .iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn missing_file_is_io_error() {
    let mut path = std::env::temp_dir();
    path.push(format!(
        "lodestone-does-not-exist-{}.html",
        std::process::id()
    ));
    let e = file_engine(1 << 20);
    let mut v = view(&e);
    let url = Url::from_file_path(&path).unwrap();
    v.load_url(url.as_str());
    let ev = v.drain_events();
    match ev.last() {
        Some(ViewEvent::LoadFailed {
            error: LoadError::Io(_),
            ..
        }) => {}
        other => panic!("unexpected {other:?}"),
    }
    assert_eq!(v.url(), None);
    assert!(!v.can_go_back());
}

// ---- delegate ----

#[test]
fn denying_delegate_commits_nothing() {
    let e = engine();
    let rec = Recorder {
        deny: true,
        ..Default::default()
    };
    let mut v = e.create_view(ViewConfig::default(), Box::new(rec.clone()));
    let nav = v.load_html("<p>no", u("https://example.test/"));
    assert_eq!(
        v.drain_events(),
        vec![ViewEvent::LoadFailed {
            nav,
            url: "https://example.test/".into(),
            error: LoadError::Denied
        }]
    );
    assert_eq!(v.url(), None);
    assert_eq!(v.html_source(), None);
    assert!(!v.can_go_back());
    assert_eq!(rec.seen.borrow().len(), 1);
}

#[test]
fn delegate_sees_navigation_causes() {
    let e = engine();
    let rec = Recorder::default();
    let mut v = e.create_view(ViewConfig::default(), Box::new(rec.clone()));
    v.load_html("<p>1", u("https://example.test/1"));
    v.load_html("<p>2", u("https://example.test/2"));
    v.go_back();
    v.go_forward();
    v.reload();
    let seen = rec.seen.borrow().clone();
    assert_eq!(
        seen,
        vec![
            (
                "https://example.test/1".to_string(),
                NavigationCause::Embedder
            ),
            (
                "https://example.test/2".to_string(),
                NavigationCause::Embedder
            ),
            (
                "https://example.test/1".to_string(),
                NavigationCause::BackForward
            ),
            (
                "https://example.test/2".to_string(),
                NavigationCause::BackForward
            ),
            (
                "https://example.test/2".to_string(),
                NavigationCause::Reload
            ),
        ]
    );
}

// ---- history ----

#[test]
fn history_back_forward() {
    let e = engine();
    let mut v = view(&e);
    for i in 1..=3 {
        v.load_html(&format!("<p>{i}"), u(&format!("https://example.test/{i}")));
    }
    assert!(v.can_go_back());
    assert!(!v.can_go_forward());
    v.go_back();
    assert_eq!(v.url(), Some(&u("https://example.test/2")));
    v.go_back();
    assert_eq!(v.url(), Some(&u("https://example.test/1")));
    assert!(!v.can_go_back());
    assert!(v.can_go_forward());
    v.go_back(); // no-op
    assert_eq!(v.url(), Some(&u("https://example.test/1")));
    v.go_forward();
    assert_eq!(v.url(), Some(&u("https://example.test/2")));
    assert!(v.can_go_back() && v.can_go_forward());
    assert_eq!(v.html_source(), Some("<p>2"));
}

#[test]
fn new_load_after_back_truncates_forward_history() {
    let e = engine();
    let mut v = view(&e);
    for i in 1..=3 {
        v.load_html("<p>", u(&format!("https://example.test/{i}")));
    }
    v.go_back();
    v.go_back();
    v.load_html("<p>", u("https://example.test/new"));
    assert!(!v.can_go_forward());
    assert!(v.can_go_back());
    v.go_back();
    assert_eq!(v.url(), Some(&u("https://example.test/1")));
    assert!(!v.can_go_back());
    v.go_forward();
    assert_eq!(v.url(), Some(&u("https://example.test/new")));
    assert!(!v.can_go_forward());
}

#[test]
fn reload_keeps_index() {
    let e = engine();
    let mut v = view(&e);
    v.load_html("<p>1", u("https://example.test/1"));
    v.load_html("<p>2", u("https://example.test/2"));
    v.go_back();
    v.drain_events();
    v.reload();
    assert_eq!(v.url(), Some(&u("https://example.test/1")));
    assert!(!v.can_go_back());
    assert!(v.can_go_forward());
    let ev = v.drain_events();
    assert!(matches!(
        ev.first(),
        Some(ViewEvent::NavigationStarted { .. })
    ));
    assert!(matches!(ev.last(), Some(ViewEvent::LoadFinished { .. })));
}

#[test]
fn reload_and_traversal_without_history_do_nothing() {
    let e = engine();
    let mut v = view(&e);
    v.reload();
    v.go_back();
    v.go_forward();
    assert!(v.drain_events().is_empty());
}

#[test]
fn title_changed_event_on_back_navigation() {
    let e = engine();
    let mut v = view(&e);
    v.load_html("<title>A</title>", u("https://example.test/a"));
    v.load_html("<title>B</title>", u("https://example.test/b"));
    v.drain_events();
    v.go_back();
    assert!(v.drain_events().contains(&ViewEvent::TitleChanged {
        title: Some("A".into())
    }));
}

// ---- resize ----

#[test]
fn narrower_width_makes_document_taller() {
    let e = engine();
    let mut v = view_with(&e, 800, 600, 1.0);
    let text = "word ".repeat(300);
    v.load_html(&format!("<p>{text}</p>"), u("https://example.test/"));
    let wide = v.document_height();
    v.drain_events();
    v.resize(ViewConfig {
        width: 200,
        height: 600,
        scale_factor: 1.0,
    });
    assert!(
        v.document_height() > wide,
        "{} vs {wide}",
        v.document_height()
    );
    assert_eq!(v.drain_events(), vec![ViewEvent::FrameInvalidated]);
    assert_eq!(v.viewport().width, 200);
}

#[test]
fn identical_resize_emits_nothing() {
    let e = engine();
    let mut v = view(&e);
    v.load_html("<p>x", u("https://example.test/"));
    v.drain_events();
    v.resize(v.viewport());
    assert!(v.drain_events().is_empty());
}

#[test]
fn invalid_resize_values_do_not_panic() {
    let e = engine();
    let mut v = view(&e);
    v.load_html("<p>x", u("https://example.test/"));
    for cfg in [
        ViewConfig {
            width: 0,
            height: 0,
            scale_factor: 1.0,
        },
        ViewConfig {
            width: 100,
            height: 100,
            scale_factor: f32::NAN,
        },
        ViewConfig {
            width: 100,
            height: 100,
            scale_factor: f32::INFINITY,
        },
        ViewConfig {
            width: 100,
            height: 100,
            scale_factor: -2.0,
        },
        ViewConfig {
            width: 100,
            height: 100,
            scale_factor: 0.0,
        },
        ViewConfig {
            width: u32::MAX,
            height: u32::MAX,
            scale_factor: 1000.0,
        },
    ] {
        v.resize(cfg);
        let vp = v.viewport();
        assert!(vp.width >= 1 && vp.height >= 1);
        assert!(vp.scale_factor.is_finite() && vp.scale_factor > 0.0);
    }
    // Zero-size creation also copes.
    let mut v2 = view_with(&e, 0, 0, f32::NAN);
    assert_eq!((v2.viewport().width, v2.viewport().height), (1, 1));
    let _ = v2.render();
}

// ---- scrolling ----

#[test]
fn wheel_scrolls_and_clamps() {
    let e = engine();
    let mut v = view(&e); // 400x300
    v.load_html(TALL, u("https://example.test/"));
    assert_eq!(v.document_height(), 1000.0);
    v.drain_events();

    v.send_input(InputEvent::Wheel { delta_y: 100.0 });
    assert_eq!(v.scroll_y(), 100.0);
    assert_eq!(v.drain_events(), vec![ViewEvent::FrameInvalidated]);

    v.send_input(InputEvent::Wheel { delta_y: -500.0 });
    assert_eq!(v.scroll_y(), 0.0);
    v.drain_events();
    // At the top already: no change, no event.
    v.send_input(InputEvent::Wheel { delta_y: -5.0 });
    assert_eq!(v.scroll_y(), 0.0);
    assert!(v.drain_events().is_empty());

    v.send_input(InputEvent::Wheel { delta_y: 99999.0 });
    assert_eq!(v.scroll_y(), 700.0);
    v.drain_events();
    v.send_input(InputEvent::Wheel { delta_y: 10.0 });
    assert_eq!(v.scroll_y(), 700.0);
    assert!(v.drain_events().is_empty());
}

#[test]
fn scroll_clamped_after_resize_to_taller_viewport() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(TALL, u("https://example.test/"));
    v.send_input(InputEvent::Wheel { delta_y: 99999.0 });
    assert_eq!(v.scroll_y(), 700.0);
    v.resize(ViewConfig {
        width: 400,
        height: 900,
        scale_factor: 1.0,
    });
    assert_eq!(v.scroll_y(), 100.0);
    v.resize(ViewConfig {
        width: 400,
        height: 1200,
        scale_factor: 1.0,
    });
    assert_eq!(v.scroll_y(), 0.0);
}

#[test]
fn non_finite_wheel_delta_is_ignored() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(TALL, u("https://example.test/"));
    v.send_input(InputEvent::Wheel { delta_y: 50.0 });
    v.drain_events();
    for d in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        v.send_input(InputEvent::Wheel { delta_y: d });
    }
    assert_eq!(v.scroll_y(), 50.0);
    assert!(v.drain_events().is_empty());
}

#[test]
fn scroll_resets_on_new_load() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(TALL, u("https://example.test/a"));
    v.send_input(InputEvent::Wheel { delta_y: 200.0 });
    v.load_html(TALL, u("https://example.test/b"));
    assert_eq!(v.scroll_y(), 0.0);
}

#[test]
fn rendering_after_scroll_moves_content() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(
        "<body style='margin:0;background:#fff'><div style='height:200px;background:#f00'></div>\
         <div style='height:800px;background:#00f'></div>",
        u("https://example.test/"),
    );
    let before = v.render();
    assert_eq!(pixel(&before, 10, 150), [255, 0, 0, 255]);
    v.send_input(InputEvent::Wheel { delta_y: 100.0 });
    let after = v.render();
    assert_eq!(pixel(&after, 10, 50), [255, 0, 0, 255]);
    assert_eq!(pixel(&after, 10, 150), [0, 0, 255, 255]);
    assert_ne!(before, after);
}

// ---- render ----

#[test]
fn frame_size_matches_viewport_device_pixels() {
    let e = engine();
    let mut v = view_with(&e, 320, 200, 1.0);
    let f = v.render();
    assert_eq!((f.width, f.height), (320, 200));
    assert_eq!(f.rgba.len(), 320 * 200 * 4);
    let mut v2 = view_with(&e, 320, 200, 2.0);
    let f2 = v2.render();
    assert_eq!((f2.width, f2.height), (320, 200));
}

#[test]
fn scale_factor_two_doubles_css_px_in_frame() {
    // Viewport is in device pixels, so at scale 2 a 100x100 CSS box covers
    // 200x200 device pixels.
    let e = engine();
    let mut v = view_with(&e, 400, 300, 2.0);
    v.load_html(
        "<body style='margin:0'><div style='width:100px;height:100px;background:#f00'></div>",
        u("https://example.test/"),
    );
    let f = v.render();
    assert_eq!((f.width, f.height), (400, 300));
    assert_eq!(pixel(&f, 150, 150), [255, 0, 0, 255]);
    assert_eq!(pixel(&f, 190, 190), [255, 0, 0, 255]);
    assert_eq!(pixel(&f, 210, 150), [255, 255, 255, 255]);
    assert_eq!(pixel(&f, 150, 210), [255, 255, 255, 255]);
    let mut v1 = view_with(&e, 400, 300, 1.0);
    v1.load_html(
        "<body style='margin:0'><div style='width:100px;height:100px;background:#f00'></div>",
        u("https://example.test/"),
    );
    assert_eq!(pixel(&v1.render(), 150, 50), [255, 255, 255, 255]);
}

#[test]
fn red_body_renders_exact_pixels() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(
        "<body style=\"margin:0;background:#ff0000\">",
        u("https://example.test/"),
    );
    let f = v.render();
    assert_eq!(pixel(&f, 0, 0), [255, 0, 0, 255]);
    assert_eq!(pixel(&f, 200, 150), [255, 0, 0, 255]);
    assert_eq!(pixel(&f, 399, 299), [255, 0, 0, 255]);
}

#[test]
fn empty_view_renders_white() {
    let e = engine();
    let mut v = view(&e);
    let f = v.render();
    assert!(f.rgba.chunks_exact(4).all(|p| p == [255, 255, 255, 255]));
}

#[test]
fn about_blank_renders_white() {
    let e = engine();
    let mut v = view(&e);
    v.load_url("about:blank");
    assert!(
        v.render()
            .rgba
            .chunks_exact(4)
            .all(|p| p == [255, 255, 255, 255])
    );
}

#[test]
fn frame_to_png_has_signature() {
    let e = engine();
    let mut v = view_with(&e, 16, 16, 1.0);
    let png = v.render().to_png();
    assert!(png.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]));
}

#[test]
fn unlimited_document_size_loads_small_file() {
    let e = file_engine(u64::MAX);
    let mut v = view(&e);
    let path = temp_file("<title>big</title><p>ok");
    v.load_url(Url::from_file_path(&path).unwrap().as_str());
    let ev = v.drain_events();
    assert!(
        ev.iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. })),
        "{ev:?}"
    );
    assert_eq!(v.title().as_deref(), Some("big"));
    let _ = std::fs::remove_file(path);
}

#[test]
fn directory_is_not_loadable() {
    let e = file_engine(1024);
    let mut v = view(&e);
    let dir = std::env::temp_dir();
    v.load_url(Url::from_directory_path(&dir).unwrap().as_str());
    let ev = v.drain_events();
    assert!(
        ev.iter().any(|e| matches!(
            e,
            ViewEvent::LoadFailed { error: LoadError::Io(m), .. } if m == "not a regular file"
        )),
        "{ev:?}"
    );
    assert!(v.url().is_none());
}

#[test]
fn diagnostics_come_after_url_changed() {
    let e = engine();
    let mut v = view(&e);
    v.load_html("<p>a</b></i><div><span></div>", u("https://example.test/"));
    let ev = v.drain_events();
    let pos = |f: &dyn Fn(&ViewEvent) -> bool| ev.iter().position(f).unwrap();
    let url = pos(&|e| matches!(e, ViewEvent::UrlChanged { .. }));
    let diag = pos(&|e| matches!(e, ViewEvent::Diagnostics { .. }));
    let frame = pos(&|e| matches!(e, ViewEvent::FrameInvalidated));
    assert!(url < diag && diag < frame, "{ev:?}");
}

#[test]
fn resize_re_evaluates_media_queries() {
    let e = engine();
    let mut v = view_with(&e, 400, 300, 1.0);
    v.load_html(
        "<style>body{margin:0;background:#00f} \
         @media (min-width: 600px) { body{background:#f00} } \
         @media (orientation: portrait) { div{height:100px;background:#0f0} }</style><div></div>",
        u("https://example.test/"),
    );
    // 400x300: narrow and landscape
    assert_eq!(pixel(&v.render(), 350, 250), [0, 0, 255, 255]);
    v.resize(ViewConfig {
        width: 700,
        height: 300,
        scale_factor: 1.0,
    });
    assert_eq!(pixel(&v.render(), 650, 250), [255, 0, 0, 255]);
    // portrait: the div rule applies too
    v.resize(ViewConfig {
        width: 700,
        height: 800,
        scale_factor: 1.0,
    });
    assert_eq!(pixel(&v.render(), 10, 50), [0, 255, 0, 255]);
    // back to narrow
    v.resize(ViewConfig {
        width: 400,
        height: 300,
        scale_factor: 1.0,
    });
    assert_eq!(pixel(&v.render(), 350, 250), [0, 0, 255, 255]);
    // the scale factor changes the CSS width: 700 device px at scale 2 is 350 CSS px
    v.resize(ViewConfig {
        width: 700,
        height: 300,
        scale_factor: 2.0,
    });
    assert_eq!(pixel(&v.render(), 650, 250), [0, 0, 255, 255]);
}

#[test]
fn resize_recomputes_viewport_units() {
    let e = engine();
    let mut v = view_with(&e, 800, 600, 1.0);
    v.load_html(
        "<style>body { margin: 0 } div { height: 150vh }</style><div></div>",
        u("https://example.test/"),
    );
    assert_eq!(v.document_height(), 900.0);
    v.resize(ViewConfig {
        width: 800,
        height: 400,
        scale_factor: 1.0,
    });
    assert_eq!(v.document_height(), 600.0);
    // Device pixels / scale factor give the CSS viewport.
    v.resize(ViewConfig {
        width: 800,
        height: 400,
        scale_factor: 2.0,
    });
    assert_eq!(v.document_height(), 300.0);
}

// ---- text decoration and opacity ----

fn render_html(html: &str) -> lodestone::Frame {
    let e = engine();
    let mut v = view(&e);
    v.load_html(html, u("https://example.test/"));
    v.render()
}

/// Rows in which at least 90% of the pixels of `x0..x1` are not white.
fn solid_rows(f: &lodestone::Frame, x0: u32, x1: u32) -> Vec<u32> {
    (0..f.height)
        .filter(|&y| {
            let dark = (x0..x1)
                .filter(|&x| pixel(f, x, y) != [255, 255, 255, 255])
                .count() as u32;
            dark * 10 >= (x1 - x0) * 9
        })
        .collect()
}

const P40: &str = "<body style=\"margin:0\"><p style=\"margin:0;font-size:40px\">";

#[test]
fn underline_is_painted_below_the_text() {
    let plain = render_html(&format!("{P40}HHHH</p>"));
    assert!(solid_rows(&plain, 2, 100).is_empty());
    let under = render_html(
        "<body style=\"margin:0\"><p style=\"margin:0;font-size:40px;\
         text-decoration:underline red\">HHHH</p>",
    );
    let rows = solid_rows(&under, 2, 100);
    assert!((1..=4).contains(&rows.len()), "{rows:?}");
    // Contiguous, red, and below the glyphs' baseline (text is ~30 px tall at 40px).
    assert!(rows.windows(2).all(|w| w[1] == w[0] + 1), "{rows:?}");
    assert_eq!(pixel(&under, 50, rows[0]), [255, 0, 0, 255]);
    assert!(rows[0] >= 30, "{rows:?}");
    // The line spans the text width and stops at its end.
    assert_eq!(pixel(&under, 3, rows[0]), [255, 0, 0, 255]);
    assert_eq!(pixel(&under, 300, rows[0]), [255, 255, 255, 255]);
}

#[test]
fn line_through_is_above_the_underline_and_links_underline_by_default() {
    let del = render_html(&format!("{P40}<del>HHHH</del>"));
    let ins = render_html(&format!("{P40}<ins>HHHH</ins>"));
    let strike = solid_rows(&del, 2, 100);
    let under = solid_rows(&ins, 2, 100);
    assert!(!strike.is_empty() && !under.is_empty());
    assert!(strike[0] < under[0], "{strike:?} {under:?}");
    let link = render_html(&format!("{P40}<a href=\"/x\">HHHH</a>"));
    let rows = solid_rows(&link, 2, 100);
    assert_eq!(rows.first(), under.first());
    assert_eq!(pixel(&link, 50, rows[0]), [0, 0, 238, 255]);
    let plain_a = render_html(&format!("{P40}<a>HHHH</a>"));
    assert!(solid_rows(&plain_a, 2, 100).is_empty());
}

#[test]
fn a_descendants_none_does_not_remove_an_ancestors_underline() {
    let f = render_html(
        "<body style=\"margin:0\"><div style=\"font-size:40px;text-decoration:underline\">\
         <span style=\"text-decoration:none\">HHHH</span></div>",
    );
    assert!(!solid_rows(&f, 2, 100).is_empty());
}

fn near(a: [u8; 4], b: [u8; 4]) -> bool {
    a.iter().zip(&b).all(|(x, y)| x.abs_diff(*y) <= 2)
}

#[test]
fn opacity_blends_a_box_and_zero_hides_it_but_keeps_layout() {
    let page = |style: &str| {
        render_html(&format!(
            "<body style=\"margin:0\"><div style=\"width:100px;height:100px;\
             background:#ff0000;{style}\"></div>\
             <div style=\"height:50px;background:#0000ff\"></div>"
        ))
    };
    assert_eq!(pixel(&page(""), 50, 50), [255, 0, 0, 255]);
    let half = pixel(&page("opacity:0.5"), 50, 50);
    assert!(near(half, [255, 128, 128, 255]), "{half:?}");
    let pct = pixel(&page("opacity:25%"), 50, 50);
    assert!(near(pct, [255, 191, 191, 255]), "{pct:?}");
    assert_eq!(pixel(&page("opacity:7"), 50, 50), [255, 0, 0, 255]);
    let zero = page("opacity:0");
    assert_eq!(pixel(&zero, 50, 50), [255, 255, 255, 255]);
    // Layout is kept: the blue box still starts at y = 100.
    assert_eq!(pixel(&zero, 50, 99), [255, 255, 255, 255]);
    assert_eq!(pixel(&zero, 50, 110), [0, 0, 255, 255]);
}

#[test]
fn nested_opacity_groups_composite_once() {
    let f = render_html(
        "<body style=\"margin:0\"><div style=\"opacity:0.5;width:100px;height:100px;\
         background:#000000\"><div style=\"opacity:0.5;width:50px;height:50px;\
         background:#000000\"></div></div>",
    );
    // Outer only: 50% black over white. The inner black box over the outer's black stays black
    // inside the outer group, so the overlap is the same 50% grey (not 75%).
    let outer = pixel(&f, 80, 80);
    assert!(near(outer, [128, 128, 128, 255]), "{outer:?}");
    let inner = pixel(&f, 20, 20);
    assert!(near(inner, [128, 128, 128, 255]), "{inner:?}");
    assert_eq!(pixel(&f, 150, 150), [255, 255, 255, 255]);
}

#[test]
fn deeply_nested_opacity_page_renders() {
    let mut html = String::from("<body style=\"margin:0\">");
    for _ in 0..200 {
        html.push_str("<div style=\"opacity:0.99\">");
    }
    html.push_str("<div style=\"height:50px;background:#000\"></div>");
    let f = render_html(&html);
    let p = pixel(&f, 10, 10);
    assert_eq!(p[3], 255);
    assert!(p[0] < 255, "{p:?}");
}

#[test]
fn inline_blocks_render_side_by_side_in_a_line() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(
        "<body style='margin:0;background:#fff'><p style='margin:0'>\
         <span style='display:inline-block;width:50px;height:40px;background:#f00'></span>\
         <span style='display:inline-block;width:50px;height:40px;background:#00f'></span>\
         </p>",
        u("https://example.test/"),
    );
    let f = v.render();
    // Both boxes sit on one line; the space between them separates them.
    assert_eq!(pixel(&f, 25, 20), [255, 0, 0, 255]);
    let blue_x = (55..120)
        .find(|&x| pixel(&f, x, 20) == [0, 0, 255, 255])
        .expect("second inline-block on the same line");
    assert!(blue_x > 50, "after the first box and the space: {blue_x}");
    assert_eq!(pixel(&f, blue_x + 25, 5), [0, 0, 255, 255]);
    // Nothing on a second line.
    assert_eq!(pixel(&f, 25, 70), [255, 255, 255, 255]);
}

// ---- inline element boxes ----

/// The (min x, max x, min y, max y) of the pixels of `rgb` in `f`, if any.
fn bounds_of(f: &lodestone::Frame, rgb: [u8; 3]) -> Option<(u32, u32, u32, u32)> {
    let mut out: Option<(u32, u32, u32, u32)> = None;
    for y in 0..f.height {
        for x in 0..f.width {
            if pixel(f, x, y)[..3] == rgb {
                let (x0, x1, y0, y1) = out.unwrap_or((x, x, y, y));
                out = Some((x0.min(x), x1.max(x), y0.min(y), y1.max(y)));
            }
        }
    }
    out
}

#[test]
fn inline_element_paints_padding_border_and_background() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(
        "<body style='margin:0'><p style='margin:0'><span style='padding:6px 30px;\
         background:#f00;border:4px solid #00f'></span></p>",
        u("https://example.test/"),
    );
    let f = v.render();
    // An empty inline element still takes 2 * (30 + 4) px: blue edges, red between.
    let (bx0, bx1, ..) = bounds_of(&f, [0, 0, 255]).expect("border");
    let (rx0, rx1, ..) = bounds_of(&f, [255, 0, 0]).expect("background");
    assert_eq!((bx0, bx1), (0, 67));
    assert_eq!((rx0, rx1), (4, 63));
}

#[test]
fn inline_element_borders_are_sliced_across_lines() {
    let e = engine();
    let mut v = view(&e);
    // The span wraps over several lines in a narrow box: the left (blue) edge belongs to the
    // first fragment, the right (green) edge to the last one.
    v.load_html(
        "<body style='margin:0'><p style='margin:0;width:80px;font:20px sans-serif'>\
         <span style='border-left:5px solid #00f;border-right:5px solid #0f0'>\
         aaaa bbbb cccc dddd eeee</span></p>",
        u("https://example.test/"),
    );
    let f = v.render();
    let (.., blue_top, blue_bottom) = bounds_of(&f, [0, 0, 255]).expect("start edge");
    let (.., green_top, _) = bounds_of(&f, [0, 255, 0]).expect("end edge");
    assert!(blue_bottom < green_top, "start edge above the end edge");
    assert!(green_top > blue_top + 20, "on a later line");
}

#[test]
fn unbalanced_inline_boxes_around_blocks_and_breaks_render() {
    let e = engine();
    let mut v = view(&e);
    v.load_html(
        "<body><span style='padding:0 5px;background:#ff0'>a<div>b</div>c<br><br></span>\
         <b style='border:1px solid red'><i style='margin:0 4px'><br></i></b>\
         <span style='padding:3px'></span>",
        u("https://example.test/"),
    );
    let _ = v.render();
}

#[test]
fn white_space_pre_line_and_pre_wrap_keep_line_breaks() {
    let e = engine();
    let height = |ws: &str| {
        let mut v = view(&e);
        v.load_html(
            &format!(
                "<body style='margin:0'><div style='white-space:{ws};line-height:200px'>a\n\nb  \n   c</div>"
            ),
            u("https://example.test/"),
        );
        v.document_height()
    };
    let normal = height("normal");
    let pre_line = height("pre-line");
    let pre_wrap = height("pre-wrap");
    assert!(pre_line >= normal + 400.0, "{pre_line} vs {normal}");
    assert_eq!(pre_line, pre_wrap, "same four lines");
    assert_eq!(height("break-spaces"), pre_wrap);
}

#[test]
fn supports_rules_apply_through_the_engine() {
    let e = engine();
    let mut v = view_with(&e, 400, 300, 1.0);
    v.load_html(
        "<style>body{margin:0;background:#00f} \
         @supports (display: block) and (--x: 1) and selector(body > div) { body{background:#0f0} } \
         @supports (display: masonry) { body{background:#f00} } \
         @supports not (color: notacolor) { div{height:100px;background:#fff} } \
         @supports (color: red) and (a: b) or (c: d) { div{background:#f00} } \
         @supports selector(:frobnicate) { div{background:#f00} }</style><div></div>",
        u("https://example.test/"),
    );
    let f = v.render();
    assert_eq!(pixel(&f, 10, 50), [255, 255, 255, 255]);
    assert_eq!(pixel(&f, 350, 250), [0, 255, 0, 255]);
}

#[test]
fn cascade_layers_apply_through_the_engine() {
    let e = engine();
    let mut v = view_with(&e, 400, 300, 1.0);
    // Layer order: base < theme (statement), unlayered beats both; `!important` reverses it.
    v.load_html(
        "<style>@layer base, theme; \
         body{margin:0} \
         @layer theme { #a{height:100px;background:#0f0} #b{height:100px;background:#f00 !important} } \
         @layer base { #a{background:#f00} #b{background:#0f0 !important} #c{background:#f00} } \
         #c{height:100px;background:#00f}</style>\
         <div id=a></div><div id=b></div><div id=c></div>",
        u("https://example.test/"),
    );
    let f = v.render();
    assert_eq!(
        pixel(&f, 10, 50),
        [0, 255, 0, 255],
        "later layer beats earlier"
    );
    assert_eq!(
        pixel(&f, 10, 150),
        [0, 255, 0, 255],
        "important: earlier layer wins"
    );
    assert_eq!(
        pixel(&f, 10, 250),
        [0, 0, 255, 255],
        "unlayered beats layers"
    );
}

#[test]
fn overflow_wrap_and_word_break_wrap_long_words() {
    let e = engine();
    // Document height of a 100px wide block with a long word, one 20px line per row.
    let height = |css: &str| {
        let mut v = view_with(&e, 400, 10, 1.0);
        v.load_html(
            &format!(
                "<body style='margin:0'><div style='width:100px;font:16px monospace;line-height:20px;{css}'>{}</div>",
                "m".repeat(60)
            ),
            u("https://example.test/"),
        );
        v.document_height()
    };
    assert_eq!(height(""), 20.0, "the word overflows on one line");
    for css in [
        "overflow-wrap:break-word",
        "overflow-wrap:anywhere",
        "word-wrap:break-word",
        "word-break:break-all",
        "word-break:break-word",
    ] {
        assert!(height(css) >= 100.0, "{css}: {}", height(css));
    }
    // Inherited from an ancestor.
    let mut v = view_with(&e, 400, 10, 1.0);
    v.load_html(
        "<body style='margin:0;overflow-wrap:anywhere'><div style='width:100px;font:16px monospace;line-height:20px'>mmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmmm</div>",
        u("https://example.test/"),
    );
    assert!(v.document_height() >= 80.0);
    // No wrapping when white-space forbids it.
    assert_eq!(height("white-space:nowrap;overflow-wrap:anywhere"), 20.0);
    // An inline-block shrink-to-fits to one letter with `anywhere`, not with `break-word`.
    let ib = |ow: &str| {
        let mut v = view_with(&e, 400, 10, 1.0);
        v.load_html(
            &format!(
                "<body style='margin:0'><div style='width:5px;font:16px monospace;line-height:20px'><span style='display:inline-block;overflow-wrap:{ow}'>mmmmmmmmmm</span></div>"
            ),
            u("https://example.test/"),
        );
        v.document_height()
    };
    assert_eq!(ib("break-word"), 20.0);
    assert!(ib("anywhere") >= 200.0, "{}", ib("anywhere"));
}

#[test]
fn line_break_anywhere_end_to_end() {
    let e = engine();
    let height = |css: &str| {
        let mut v = view_with(&e, 400, 10, 1.0);
        v.load_html(
            &format!(
                "<body style='margin:0'><div style='width:100px;font:16px monospace;line-height:20px;{css}'>ab cdefghijkl mnopqr</div>"
            ),
            u("https://example.test/"),
        );
        v.document_height()
    };
    let auto = height("");
    assert_eq!(auto, height("line-break:strict"));
    assert_eq!(auto, height("line-break:loose"));
    assert_eq!(height("line-break:bogus"), auto, "invalid keeps auto");
    // 18 chars of ~9.6px: anywhere fills each 100px line completely.
    let any = height("line-break:anywhere");
    assert!(any >= 40.0 && any <= auto, "{any} vs {auto}");
    assert_eq!(height("line-break:anywhere;white-space:nowrap"), 20.0);
    // Inherited, and counted in min-content of a shrink-to-fit inline-block.
    let ib = |lb: &str| {
        let mut v = view_with(&e, 400, 10, 1.0);
        v.load_html(
            &format!(
                "<body style='margin:0;line-break:{lb}'><div style='width:5px;font:16px monospace;line-height:20px'><span style='display:inline-block'>mmmmmmmmmm</span></div>"
            ),
            u("https://example.test/"),
        );
        v.document_height()
    };
    assert_eq!(ib("auto"), 20.0);
    assert!(ib("anywhere") >= 200.0, "{}", ib("anywhere"));
}

// ---- flexbox ----

fn render_flex(body: &str) -> lodestone::Frame {
    let e = engine();
    let mut v = view(&e);
    v.load_html(
        &format!("<body style='margin:0;background:#fff'>{body}"),
        u("https://example.test/"),
    );
    v.render()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];

#[test]
fn flex_row_distributes_free_space_to_flex_grow_items() {
    let f = render_flex(
        "<div style='display:flex;width:300px'>\
         <div style='width:100px;height:40px;background:#f00'></div>\
         <div style='flex:1;height:40px;background:#0f0'></div>\
         <div style='width:50px;height:40px;background:#00f'></div></div>",
    );
    assert_eq!(pixel(&f, 50, 20), RED);
    assert_eq!(pixel(&f, 99, 20), RED);
    assert_eq!(pixel(&f, 100, 20), GREEN);
    assert_eq!(pixel(&f, 249, 20), GREEN);
    assert_eq!(pixel(&f, 250, 20), BLUE);
    assert_eq!(pixel(&f, 299, 20), BLUE);
    assert_eq!(pixel(&f, 300, 20), WHITE);
    assert_eq!(pixel(&f, 50, 40), WHITE, "the row is 40px tall");
}

#[test]
fn flex_justify_content_and_align_items_position_items() {
    let f = render_flex(
        "<div style='display:flex;width:400px;height:100px;justify-content:space-between;align-items:center'>\
         <div style='width:50px;height:20px;background:#f00'></div>\
         <div style='width:50px;height:60px;background:#00f'></div></div>",
    );
    let red = bounds_of(&f, [255, 0, 0]).unwrap();
    assert_eq!(red, (0, 49, 40, 59));
    let blue = bounds_of(&f, [0, 0, 255]).unwrap();
    assert_eq!(blue, (350, 399, 20, 79));
}

#[test]
fn flex_column_reverse_and_row_reverse_order_items_from_the_end() {
    let f = render_flex(
        "<div style='display:flex;flex-direction:row-reverse;width:200px'>\
         <div style='width:50px;height:20px;background:#f00'></div>\
         <div style='width:50px;height:20px;background:#00f'></div></div>\
         <div style='display:flex;flex-direction:column-reverse;height:100px;width:60px'>\
         <div style='height:20px;background:#0f0'></div></div>",
    );
    assert_eq!(bounds_of(&f, [255, 0, 0]).unwrap(), (150, 199, 0, 19));
    assert_eq!(bounds_of(&f, [0, 0, 255]).unwrap(), (100, 149, 0, 19));
    // The column-reverse item sits at the bottom of its 100px container (20..120).
    assert_eq!(bounds_of(&f, [0, 255, 0]).unwrap(), (0, 59, 100, 119));
}

#[test]
fn flex_auto_margin_pushes_an_item_to_the_far_side() {
    let f = render_flex(
        "<div style='display:flex;width:300px'>\
         <div style='width:50px;height:20px;background:#f00'></div>\
         <div style='width:50px;height:20px;margin-left:auto;background:#00f'></div></div>",
    );
    assert_eq!(bounds_of(&f, [0, 0, 255]).unwrap(), (250, 299, 0, 19));
}

#[test]
fn flex_text_is_an_anonymous_item_and_inline_flex_is_atomic() {
    let f = render_flex(
        "<div style='display:flex;background:#f00;width:300px;color:#000'>text\
         <span style='width:60px;height:30px;background:#00f'></span></div>\
         <p style='margin:0'>x <span style='display:inline-flex'>\
         <i style='display:block;width:20px;height:10px;background:#0f0'></i>\
         <i style='display:block;width:20px;height:10px;background:#0f0'></i></span></p>",
    );
    // The span is blockified, so its width and height apply; the text item comes first.
    let blue = bounds_of(&f, [0, 0, 255]).unwrap();
    // (The text item's width is fractional, so the left edge is anti-aliased.)
    assert!((59..=60).contains(&(blue.1 - blue.0 + 1)), "{blue:?}");
    assert_eq!(blue.3 - blue.2 + 1, 30);
    assert!(blue.0 > 0, "after the text item: {blue:?}");
    // Both inline-flex items are laid side by side on the paragraph's line.
    let green = bounds_of(&f, [0, 255, 0]).unwrap();
    assert!((39..=40).contains(&(green.1 - green.0 + 1)), "{green:?}");
    assert!((9..=10).contains(&(green.3 - green.2 + 1)), "{green:?}");
}

#[test]
fn supports_reports_flex_wrap_and_grid_but_not_ruby() {
    let f = render_flex(
        "<style>.a{color:red}@supports (display:flex){.a{background:#0f0}}\
         @supports (display:ruby){.a{background:#00f}}\
         @supports not (flex-wrap:wrap){.a{background:#f00}}\
         @supports (gap:4px) and (order:1){.b{background:#0f0}}</style>\
         <div class=a style='height:20px'></div>\
         <div class=b style='height:20px'></div>",
    );
    assert_eq!(pixel(&f, 5, 5), GREEN);
    assert_eq!(pixel(&f, 5, 25), GREEN);
}

#[test]
fn flex_wrap_gap_and_align_content_lay_out_lines() {
    // Three 60x20 boxes in a 150px wide container with a 10px column gap and a 6px row gap:
    // two fit in the first line (60 + 10 + 60), the third wraps. The container is 100px
    // tall and `align-content: flex-start` keeps the lines at the top.
    let f = render_flex(
        "<div style='display:flex;flex-wrap:wrap;width:150px;height:100px;gap:6px 10px;\
         align-content:flex-start'>\
         <div style='width:60px;height:20px;background:#f00'></div>\
         <div style='width:60px;height:20px;background:#0f0'></div>\
         <div style='width:60px;height:20px;background:#00f'></div></div>",
    );
    assert_eq!(bounds_of(&f, [255, 0, 0]).unwrap(), (0, 59, 0, 19));
    assert_eq!(bounds_of(&f, [0, 255, 0]).unwrap(), (70, 129, 0, 19));
    assert_eq!(bounds_of(&f, [0, 0, 255]).unwrap(), (0, 59, 26, 45));
    assert_eq!(pixel(&f, 65, 10), WHITE, "the column gap");
    assert_eq!(pixel(&f, 30, 22), WHITE, "the row gap");
    assert_eq!(pixel(&f, 30, 60), WHITE, "below the lines");
}

#[test]
fn flex_wrap_reverse_and_order_change_the_painted_positions() {
    let f = render_flex(
        "<div style='display:flex;flex-flow:wrap-reverse;width:150px'>\
         <div style='width:100px;height:20px;background:#f00;order:2'></div>\
         <div style='width:100px;height:20px;background:#0f0;order:1'></div>\
         <div style='width:100px;height:20px;background:#00f;order:-1'></div></div>",
    );
    // Order: blue, green, red; each is on its own line and the first line is the lowest.
    assert_eq!(bounds_of(&f, [0, 0, 255]).unwrap(), (0, 99, 40, 59));
    assert_eq!(bounds_of(&f, [0, 255, 0]).unwrap(), (0, 99, 20, 39));
    assert_eq!(bounds_of(&f, [255, 0, 0]).unwrap(), (0, 99, 0, 19));
}

#[test]
fn flex_order_sets_paint_order_and_pseudo_elements_and_absolute_children_keep_working() {
    // Overlapping items (negative margin): the later one in `order` paints on top, whatever
    // the DOM order is.
    let f = render_flex(
        "<div style='display:flex;width:200px'>\
         <div style='width:60px;height:20px;background:#f00;order:1'></div>\
         <div style='width:60px;height:20px;background:#0f0;margin-left:-30px'></div></div>",
    );
    // Green is first in `order`, so red sits to its right and paints over the overlap.
    assert_eq!(pixel(&f, 10, 10), GREEN);
    assert_eq!(pixel(&f, 70, 10), RED);
    assert_eq!(pixel(&f, 40, 10), RED);
    // `::before` / `::after` are items and take part in `order`; an absolute child is not.
    let f = render_flex(
        "<style>.c::before{content:'';display:block;width:30px;height:10px;background:#f00;order:2}\
         .c::after{content:'';display:block;width:30px;height:10px;background:#00f;order:-1}</style>\
         <div class=c style='display:flex;position:relative;width:200px;height:30px'>\
         <div style='width:30px;height:10px;background:#0f0'></div>\
         <div style='position:absolute;left:150px;top:15px;width:20px;height:10px;background:#ff0;order:-9'></div></div>",
    );
    assert_eq!(bounds_of(&f, [0, 0, 255]).unwrap(), (0, 29, 0, 9));
    assert_eq!(bounds_of(&f, [0, 255, 0]).unwrap(), (30, 59, 0, 9));
    assert_eq!(bounds_of(&f, [255, 0, 0]).unwrap(), (60, 89, 0, 9));
    assert_eq!(bounds_of(&f, [255, 255, 0]).unwrap(), (150, 169, 15, 24));
}

#[test]
fn flex_absolute_child_is_not_an_item() {
    let f = render_flex(
        "<div style='display:flex;position:relative;width:200px;height:50px'>\
         <div style='width:50px;height:10px;background:#f00'></div>\
         <div style='position:absolute;left:100px;top:20px;width:30px;height:10px;background:#00f'></div>\
         <div style='width:50px;height:10px;background:#0f0'></div></div>",
    );
    // The green item follows the red one directly: the absolute box takes no part in the row.
    assert_eq!(bounds_of(&f, [0, 255, 0]).unwrap(), (50, 99, 0, 9));
    assert_eq!(bounds_of(&f, [0, 0, 255]).unwrap(), (100, 129, 20, 29));
    // Without offsets its static position is the start of the container's content box.
    let f = render_flex(
        "<div style='display:flex;width:200px;height:50px;padding:5px'>\
         <div style='width:50px;height:10px;background:#f00'></div>\
         <div style='position:absolute;width:30px;height:10px;background:#00f'></div></div>",
    );
    assert_eq!(bounds_of(&f, [0, 0, 255]).unwrap(), (5, 34, 5, 14));
}

#[test]
fn flex_generated_content_becomes_items() {
    let f = render_flex(
        "<style>.f::before{content:'x';display:block;width:30px;height:10px;background:#00f}\
         .g::before{content:'AAAA';color:#f0f}</style>\
         <div class=f style='display:flex'>\
         <div style='width:20px;height:10px;background:#f00'></div></div>\
         <div class=g style='display:flex;margin-top:30px'>\
         <div style='width:20px;height:10px;background:#0f0'></div></div>",
    );
    // A generated block is an item before the real one.
    assert_eq!(
        bounds_of(&f, [0, 0, 255]).map(|b| (b.0, b.1)),
        Some((0, 29))
    );
    assert_eq!(
        bounds_of(&f, [255, 0, 0]).map(|b| (b.0, b.1)),
        Some((30, 49))
    );
    // Generated text is an anonymous item of its own: the green box starts after it.
    let green = bounds_of(&f, [0, 255, 0]).unwrap();
    let text = bounds_of(&f, [255, 0, 255]).expect("generated text painted");
    assert!(text.0 < text.1 && text.1 < green.0, "{text:?} {green:?}");
}

#[test]
fn white_space_collapse_longhand_and_shorthand_combinations_lay_out_through_the_engine() {
    let e = engine();
    // Four source lines of 200px line height; the height shows how many lines were made.
    let height = |css: &str| {
        let mut v = view(&e);
        v.load_html(
            &format!(
                "<body style='margin:0'><div style='{css};line-height:200px'>a\n\nb  \n   c</div>"
            ),
            u("https://example.test/"),
        );
        v.document_height()
    };
    let one_line = height("white-space-collapse: collapse");
    assert_eq!(height("white-space: normal"), one_line);
    assert_eq!(height("white-space: nowrap"), one_line);
    let four = height("white-space-collapse: preserve");
    assert!(four >= one_line + 400.0, "{four} vs {one_line}");
    assert_eq!(height("white-space: preserve nowrap"), four);
    assert_eq!(height("white-space: nowrap preserve"), four);
    assert_eq!(height("white-space: preserve-breaks"), four);
    assert_eq!(height("white-space: pre-line"), four);
    assert_eq!(height("white-space: break-spaces"), four);
    // `preserve-spaces` turns the line feeds into spaces: one line again.
    assert_eq!(height("white-space-collapse: preserve-spaces"), one_line);
    assert_eq!(height("white-space: preserve-spaces nowrap"), one_line);
    // A later longhand overrides the shorthand's collapse part.
    assert_eq!(
        height("white-space: pre; white-space-collapse: collapse"),
        one_line
    );
    assert_eq!(
        height("white-space-collapse: collapse; white-space: pre"),
        four
    );
}
