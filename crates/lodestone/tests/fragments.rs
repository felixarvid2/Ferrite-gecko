//! Same-document fragment navigation, scroll restore, `load_html` origin and
//! `View::load_error_page` (M3.5 of `docs/design/PHASE6_NETWORK_INPUT.md`). Uses `MockFetcher`;
//! no sockets.

use std::sync::Arc;

use lode_net::MockFetcher;
use lodestone::{
    AllowAll, EmbedderDelegate, Engine, EngineConfig, InputEvent, LoadError, Modifiers,
    NavigationDecision, NavigationRequest, PointerButton, Url, View, ViewConfig, ViewEvent,
    ViewServices,
};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

/// 300x200 viewport; every block below is 400 px tall, the link row is 20 px.
fn config() -> ViewConfig {
    ViewConfig {
        width: 300,
        height: 200,
        scale_factor: 1.0,
    }
}

const PAGE: &str = "<!DOCTYPE html><style>body{margin:0}.s{height:400px}\
    #l{display:block;height:20px}</style>\
    <a id=l href=\"#c\">go</a>\
    <div class=s id=a></div><div class=s id=b></div><div class=s id=c></div>\
    <a name=anchor></a><div class=s id=d></div>\
    <div class=s id=\"caf\u{e9}\"></div><div class=s id=\"x y\"></div>\
    <div class=s id=e></div>";
// y: l 0, a 20, b 420, c 820, anchor 1220, d 1220, caf 1620, "x y" 2020, e 2420; height 2820.

fn setup(delegate: Box<dyn EmbedderDelegate>) -> (Arc<MockFetcher>, View) {
    let mock = Arc::new(MockFetcher::new());
    for path in ["doc", "other"] {
        mock.respond(
            &format!("https://example.test/{path}"),
            200,
            &[("Content-Type", "text/html")],
            PAGE.as_bytes(),
        );
    }
    let engine = Engine::new(EngineConfig::default());
    let v = engine.create_view_with(
        config(),
        ViewServices {
            delegate,
            fetcher: Some(mock.clone()),
            policy: None,
        },
    );
    (mock, v)
}

fn loaded() -> (Arc<MockFetcher>, View) {
    let (mock, mut v) = setup(Box::new(AllowAll));
    v.load_url("https://example.test/doc");
    v.drain_events();
    (mock, v)
}

fn click_link(v: &mut View) {
    let modifiers = Modifiers::default();
    let (x, y) = (5.0, 5.0);
    v.send_input(InputEvent::PointerDown {
        x,
        y,
        button: PointerButton::Primary,
        modifiers,
    });
    v.send_input(InputEvent::PointerUp {
        x,
        y,
        button: PointerButton::Primary,
        modifiers,
    });
}

#[test]
fn a_fragment_link_click_scrolls_without_fetching_or_rebuilding() {
    let (mock, mut v) = loaded();
    let calls = mock.calls().len();
    let counters = v.debug_counters();
    click_link(&mut v);
    assert_eq!(v.scroll_y(), 820.0);
    assert_eq!(mock.calls().len(), calls, "no fetch");
    assert_eq!(
        v.debug_counters(),
        counters,
        "no restyle, relayout or paint rebuild"
    );
    assert_eq!(v.url().unwrap().as_str(), "https://example.test/doc#c");
    assert!(v.can_go_back());
}

#[test]
fn fragment_navigation_events() {
    let (_mock, mut v) = loaded();
    click_link(&mut v);
    let events = v.drain_events();
    assert!(
        events.iter().any(|e| matches!(e,
            ViewEvent::UrlChanged { url, .. } if url.as_str() == "https://example.test/doc#c")),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ViewEvent::FrameInvalidated))
    );
    assert!(!events.iter().any(|e| matches!(
        e,
        ViewEvent::NavigationStarted { .. }
            | ViewEvent::LoadFinished { .. }
            | ViewEvent::LoadFailed { .. }
    )));
}

#[test]
fn load_url_with_only_a_new_fragment_is_the_same_document() {
    let (mock, mut v) = loaded();
    let calls = mock.calls().len();
    let counters = v.debug_counters();
    let nav = v.load_url("https://example.test/doc#b");
    assert_eq!(v.scroll_y(), 420.0);
    assert_eq!(mock.calls().len(), calls);
    assert_eq!(v.debug_counters(), counters);
    let events = v.drain_events();
    assert!(events.iter().any(|e| matches!(e,
        ViewEvent::UrlChanged { nav: n, .. } if *n == nav)));
}

#[test]
fn top_empty_and_missing_fragments_scroll_to_the_top() {
    let (_mock, mut v) = loaded();
    for frag in ["#top", "#TOP", "#", "#nothing-here"] {
        v.load_url("https://example.test/doc#e");
        assert!(v.scroll_y() > 0.0);
        v.load_url(&format!("https://example.test/doc{frag}"));
        assert_eq!(v.scroll_y(), 0.0, "{frag}");
    }
}

#[test]
fn an_element_with_id_top_wins_over_the_top_of_the_document() {
    let (_mock, mut v) = setup(Box::new(AllowAll));
    v.load_html(
        "<!DOCTYPE html><style>body{margin:0}</style><div style=\"height:500px\"></div>\
         <div id=top style=\"height:500px\"></div>",
        u("https://example.test/t"),
    );
    v.load_url("https://example.test/t#top");
    assert_eq!(v.scroll_y(), 500.0);
}

#[test]
fn percent_encoded_fragments() {
    let (_mock, mut v) = loaded();
    v.load_url("https://example.test/doc#caf%C3%A9");
    assert_eq!(v.scroll_y(), 1620.0);
    v.load_url("https://example.test/doc#x%20y");
    assert_eq!(v.scroll_y(), 2020.0);
    v.load_url("https://example.test/doc#caf\u{e9}");
    assert_eq!(v.scroll_y(), 1620.0);
}

#[test]
fn a_name_anchors_work_and_ids_win_over_names() {
    let (_mock, mut v) = loaded();
    v.load_url("https://example.test/doc#anchor");
    assert_eq!(v.scroll_y(), 1220.0);

    let (_m, mut v) = setup(Box::new(AllowAll));
    v.load_html(
        "<!DOCTYPE html><style>body{margin:0}div{height:300px}</style>\
         <div></div><a name=n href=x>early</a><div></div><div id=n></div>",
        u("https://example.test/n"),
    );
    v.load_url("https://example.test/n#n");
    // The anchor's line sits at 300; the id'd div after the second block is further down.
    assert!(v.scroll_y() > 600.0, "the id, not the earlier a[name]");
}

#[test]
fn back_and_forward_between_fragment_entries_restore_scroll() {
    let (mock, mut v) = loaded();
    let calls = mock.calls().len();
    let counters = v.debug_counters();
    v.load_url("https://example.test/doc#b");
    v.load_url("https://example.test/doc#d");
    assert_eq!(v.scroll_y(), 1220.0);
    v.drain_events();
    let nav = v.go_back().unwrap();
    assert_eq!(v.scroll_y(), 420.0);
    assert_eq!(v.url().unwrap().fragment(), Some("b"));
    let events = v.drain_events();
    assert!(events.iter().any(|e| matches!(e,
        ViewEvent::UrlChanged { nav: n, .. } if *n == nav)));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
    );
    v.go_back().unwrap();
    assert_eq!(v.scroll_y(), 0.0);
    assert_eq!(v.url().unwrap().fragment(), None);
    v.go_forward().unwrap();
    v.go_forward().unwrap();
    assert_eq!(v.scroll_y(), 1220.0);
    assert!(!v.can_go_forward());
    assert_eq!(mock.calls().len(), calls);
    assert_eq!(v.debug_counters(), counters);
}

#[test]
fn back_to_a_different_document_restores_its_scroll_position() {
    let (mock, mut v) = loaded();
    v.load_url("https://example.test/doc#c");
    v.send_input(InputEvent::Wheel { delta_y: 100.0 });
    assert_eq!(v.scroll_y(), 920.0);
    v.load_url("https://example.test/other");
    assert_eq!(v.scroll_y(), 0.0);
    let calls = mock.calls().len();
    v.go_back().unwrap();
    assert_eq!(mock.calls().len(), calls + 1, "re-fetched");
    assert_eq!(v.url().unwrap().as_str(), "https://example.test/doc#c");
    assert_eq!(v.scroll_y(), 920.0);
    // The rebuilt document keeps its fragment entries together.
    v.go_back().unwrap();
    assert_eq!(v.scroll_y(), 0.0);
    assert_eq!(mock.calls().len(), calls + 1);
    v.go_forward().unwrap();
    assert_eq!(v.scroll_y(), 920.0);
    v.go_forward().unwrap();
    assert_eq!(v.url().unwrap().as_str(), "https://example.test/other");
    assert_eq!(v.scroll_y(), 0.0);
}

#[test]
fn a_fresh_load_with_a_fragment_scrolls_to_the_target() {
    let (_mock, mut v) = setup(Box::new(AllowAll));
    v.load_url("https://example.test/doc#c");
    assert_eq!(v.scroll_y(), 820.0);
    let events = v.drain_events();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
    );
    v.load_url("https://example.test/other#nothing");
    assert_eq!(v.scroll_y(), 0.0);
    // Reload starts at the fragment again.
    v.load_url("https://example.test/doc#d");
    v.send_input(InputEvent::Wheel { delta_y: 50.0 });
    v.reload().unwrap();
    assert_eq!(v.scroll_y(), 1220.0);
}

#[test]
fn a_denied_fragment_navigation_changes_nothing() {
    struct DenyFragments;
    impl EmbedderDelegate for DenyFragments {
        fn navigation_request(&self, r: &NavigationRequest) -> NavigationDecision {
            if r.url.fragment().is_some() {
                NavigationDecision::Deny
            } else {
                NavigationDecision::Allow
            }
        }
    }
    let (_mock, mut v) = setup(Box::new(DenyFragments));
    v.load_url("https://example.test/doc");
    v.drain_events();
    v.load_url("https://example.test/doc#c");
    assert_eq!(v.scroll_y(), 0.0);
    assert!(!v.can_go_back());
    let events = v.drain_events();
    assert!(events.iter().any(|e| matches!(
        e,
        ViewEvent::LoadFailed {
            error: LoadError::Denied,
            ..
        }
    )));
}

#[test]
fn the_same_fragment_url_again_scrolls_back_without_a_new_entry() {
    let (_mock, mut v) = loaded();
    click_link(&mut v);
    v.send_input(InputEvent::Wheel { delta_y: -800.0 });
    assert_eq!(v.scroll_y(), 20.0);
    v.load_url("https://example.test/doc#c");
    assert_eq!(v.scroll_y(), 820.0);
    v.go_back().unwrap();
    assert_eq!(v.url().unwrap().fragment(), None);
    assert!(!v.can_go_back());
}

#[test]
fn load_html_has_an_opaque_origin_and_urls_keep_theirs() {
    let (_mock, mut v) = loaded();
    assert!(!v.document_origin().unwrap().is_opaque());
    assert_eq!(
        v.document_origin().unwrap().ascii_serialization(),
        "https://example.test"
    );
    v.load_html("<p>x</p>", u("https://example.test/html"));
    assert!(v.document_origin().unwrap().is_opaque());
    assert_eq!(v.url().unwrap().as_str(), "https://example.test/html");
    // Back to the fetched page: its origin is the URL's again.
    v.go_back().unwrap();
    assert!(!v.document_origin().unwrap().is_opaque());
    // An html entry's fragment navigation keeps the opaque origin and the string source.
    v.go_forward().unwrap();
    v.load_url("https://example.test/html#f");
    assert!(v.document_origin().unwrap().is_opaque());
    assert!(v.html_source().unwrap().contains("<p>x</p>"));
}

#[test]
fn load_error_page_shows_the_failed_url_and_reload_retries_it() {
    let (mock, mut v) = loaded();
    let calls = mock.calls().len();
    let failed = u("https://example.test/other");
    let nav = v.load_error_page(
        "<!DOCTYPE html><title>Oops</title><p>broken</p>",
        failed.clone(),
    );
    assert_eq!(v.url(), Some(&failed));
    assert_eq!(v.title().as_deref(), Some("Oops"));
    assert!(v.document_origin().unwrap().is_opaque());
    assert_eq!(mock.calls().len(), calls, "the error page is not fetched");
    let events = v.drain_events();
    assert!(events.iter().any(|e| matches!(e,
        ViewEvent::UrlChanged { nav: n, .. } if *n == nav)));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
    );
    assert!(v.can_go_back());
    v.reload().unwrap();
    assert_eq!(mock.calls().len(), calls + 1, "reload retries the real URL");
    assert!(!v.document_origin().unwrap().is_opaque());
}
