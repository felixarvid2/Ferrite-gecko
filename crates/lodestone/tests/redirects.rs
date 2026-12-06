//! Document redirects, MIME sniffing and the built-in error page (M3.3 / M3.4 wiring into
//! `View` navigation, and the cheap part of M3.5). Uses `MockFetcher`; no sockets.

use std::sync::Arc;
use std::time::{Duration, Instant};

use lode_net::MockFetcher;
use lodestone::{
    AllowAll, EmbedderDelegate, Engine, EngineConfig, FetchError, LoadError, LoadMode,
    NavigationDecision, NavigationRequest, Url, View, ViewConfig, ViewEvent, ViewServices,
};

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn config() -> ViewConfig {
    ViewConfig {
        width: 300,
        height: 200,
        scale_factor: 1.0,
    }
}

fn immediate(engine: &Engine, mock: &Arc<MockFetcher>) -> View {
    immediate_with(engine, mock, Box::new(AllowAll))
}

fn immediate_with(
    engine: &Engine,
    mock: &Arc<MockFetcher>,
    delegate: Box<dyn EmbedderDelegate>,
) -> View {
    engine.create_view_with(
        config(),
        ViewServices {
            delegate,
            fetcher: Some(mock.clone()),
            policy: None,
        },
    )
}

fn redirect(mock: &MockFetcher, from: &str, status: u16, to: &str) {
    mock.respond(from, status, &[("Location", to)], b"");
}

fn html(mock: &MockFetcher, url: &str, body: &str) {
    mock.respond(url, 200, &[("Content-Type", "text/html")], body.as_bytes());
}

fn failure(events: &[ViewEvent]) -> Option<LoadError> {
    events.iter().find_map(|e| match e {
        ViewEvent::LoadFailed { error, .. } => Some(error.clone()),
        _ => None,
    })
}

#[test]
fn a_301_then_200_commits_the_final_url() {
    let mock = Arc::new(MockFetcher::new());
    redirect(&mock, "http://a.test/old", 301, "/new?x=1");
    html(
        &mock,
        "http://a.test/new?x=1",
        "<title>New</title><p>hi</p>",
    );
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate(&engine, &mock);
    let nav = v.load_url("http://a.test/old");
    let events = v.drain_events();
    assert!(events.contains(&ViewEvent::UrlChanged {
        nav,
        url: u("http://a.test/new?x=1")
    }));
    assert!(events.contains(&ViewEvent::LoadFinished {
        nav,
        url: u("http://a.test/new?x=1")
    }));
    assert_eq!(v.url(), Some(&u("http://a.test/new?x=1")));
    assert_eq!(v.title().as_deref(), Some("New"));
    let urls: Vec<String> = mock.calls().iter().map(|c| c.url.to_string()).collect();
    assert_eq!(urls, ["http://a.test/old", "http://a.test/new?x=1"]);
}

#[test]
fn the_history_entry_is_the_final_url() {
    let mock = Arc::new(MockFetcher::new());
    redirect(&mock, "http://a.test/old", 302, "http://b.test/final");
    html(&mock, "http://b.test/final", "<title>F</title>");
    html(&mock, "http://a.test/other", "<title>O</title>");
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate(&engine, &mock);
    v.load_url("http://a.test/old");
    v.load_url("http://a.test/other");
    v.drain_events();
    let before = mock.calls().len();
    v.go_back().unwrap();
    assert_eq!(v.url(), Some(&u("http://b.test/final")));
    // Traversal goes straight to the final URL: no second redirect.
    let calls = mock.calls();
    assert_eq!(calls.len(), before + 1);
    assert_eq!(calls[before].url, u("http://b.test/final"));
    v.reload().unwrap();
    assert_eq!(mock.calls().last().unwrap().url, u("http://b.test/final"));
}

#[test]
fn a_chain_of_redirects_is_followed_and_keeps_the_fragment() {
    let mock = Arc::new(MockFetcher::new());
    redirect(&mock, "http://a.test/1", 307, "/2");
    redirect(&mock, "http://a.test/2", 308, "/3");
    redirect(&mock, "http://a.test/3", 303, "/4#own");
    html(&mock, "http://a.test/4", "<title>Four</title>");
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate(&engine, &mock);
    v.load_url("http://a.test/1#frag");
    assert_eq!(v.url(), Some(&u("http://a.test/4#own")));
    v.load_url("http://a.test/2#frag");
    // The fragment of the request is inherited when `Location` has none; here /3 sets its own.
    assert_eq!(v.url(), Some(&u("http://a.test/4#own")));
    assert_eq!(v.title().as_deref(), Some("Four"));
}

#[test]
fn a_redirect_loop_stops_at_twenty_hops() {
    let mock = Arc::new(MockFetcher::new());
    redirect(&mock, "http://a.test/a", 302, "/b");
    redirect(&mock, "http://a.test/b", 302, "/a");
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate(&engine, &mock);
    v.load_url("http://a.test/a");
    let events = v.drain_events();
    assert_eq!(failure(&events), Some(LoadError::TooManyRedirects));
    assert_eq!(
        mock.calls().len(),
        21,
        "the first request and 20 followed hops"
    );
    assert_eq!(v.url(), None);
}

#[test]
fn a_redirect_to_a_forbidden_target_fails_without_requesting_it() {
    let mock = Arc::new(MockFetcher::new());
    redirect(&mock, "http://a.test/f", 302, "file:///etc/passwd");
    redirect(&mock, "http://a.test/d", 302, "data:text/html,<p>x</p>");
    redirect(&mock, "http://a.test/j", 302, "javascript:alert(1)");
    redirect(&mock, "http://a.test/p", 302, "http://a.test:25/");
    // Even an engine that allows file: URLs does not follow a redirect to one.
    let engine = Engine::new(EngineConfig {
        allow_file_urls: true,
        ..Default::default()
    });
    let mut v = immediate(&engine, &mock);
    for target in ["f", "d", "j", "p"] {
        v.load_url(&format!("http://a.test/{target}"));
        let events = v.drain_events();
        assert!(
            matches!(failure(&events), Some(LoadError::Blocked(_))),
            "{target}: {events:?}"
        );
    }
    assert_eq!(v.url(), None);
    assert_eq!(
        mock.calls().len(),
        4,
        "only the redirecting requests were made"
    );
}

#[test]
fn a_redirect_without_location_or_with_a_bad_one_fails() {
    let mock = Arc::new(MockFetcher::new());
    mock.respond("http://a.test/none", 302, &[], b"");
    redirect(&mock, "http://a.test/bad", 302, "http://[bad");
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate(&engine, &mock);
    for target in ["none", "bad"] {
        v.load_url(&format!("http://a.test/{target}"));
        let events = v.drain_events();
        assert!(
            matches!(failure(&events), Some(LoadError::Network(m)) if m.starts_with("bad redirect")),
            "{target}: {events:?}"
        );
    }
}

struct DenyHost(&'static str);

impl EmbedderDelegate for DenyHost {
    fn navigation_request(&self, request: &NavigationRequest) -> NavigationDecision {
        if request.url.host_str() == Some(self.0) {
            NavigationDecision::Deny
        } else {
            NavigationDecision::Allow
        }
    }
}

#[test]
fn the_delegate_decides_the_final_url_of_a_redirect() {
    let mock = Arc::new(MockFetcher::new());
    redirect(&mock, "http://a.test/go", 302, "http://tracker.test/x");
    html(&mock, "http://tracker.test/x", "<title>T</title>");
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate_with(&engine, &mock, Box::new(DenyHost("tracker.test")));
    v.load_url("http://a.test/go");
    assert_eq!(failure(&v.drain_events()), Some(LoadError::Denied));
    assert_eq!(v.url(), None);
}

#[test]
fn deferred_mode_follows_redirects_on_the_worker() {
    let mock = Arc::new(MockFetcher::new());
    redirect(&mock, "http://a.test/old", 301, "http://a.test/new");
    html(&mock, "http://a.test/new", "<title>N</title>");
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate(&engine, &mock);
    v.set_load_mode(LoadMode::Deferred);
    let nav = v.load_url("http://a.test/old");
    let end = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    while !events
        .iter()
        .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
    {
        v.pump(Instant::now());
        events.extend(v.drain_events());
        assert!(Instant::now() < end, "timed out: {events:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(events.contains(&ViewEvent::LoadFinished {
        nav,
        url: u("http://a.test/new")
    }));
    assert_eq!(v.url(), Some(&u("http://a.test/new")));
}

// ---- sniffing and text/plain ----

fn load_one(mock: &Arc<MockFetcher>, url: &str) -> (View, Vec<ViewEvent>) {
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate(&engine, mock);
    v.load_url(url);
    let events = v.drain_events();
    (v, events)
}

#[test]
fn text_plain_renders_as_escaped_preformatted_text() {
    let mock = Arc::new(MockFetcher::new());
    mock.respond(
        "http://a.test/t",
        200,
        &[("Content-Type", "text/plain; charset=utf-8")],
        b"<b>bold</b> & <script>x</script>\n  indented\nsecond",
    );
    let (mut v, events) = load_one(&mock, "http://a.test/t");
    assert_eq!(failure(&events), None);
    let src = v.html_source().unwrap().to_string();
    assert!(src.contains("<pre>&lt;b&gt;bold&lt;/b&gt; &amp; &lt;script&gt;x&lt;/script&gt;\n  indented\nsecond</pre>"), "{src}");
    // The markup in the text is text, not elements: no <b>, no <script>.
    let hit = v.hit_test(12.0, 12.0).unwrap();
    assert_eq!(hit.tag, "pre");
    assert!(
        v.document_height() > 30.0,
        "three lines of text were laid out"
    );
    let frame = v.render();
    assert!(
        frame.rgba.chunks(4).any(|p| p[0] < 128),
        "dark text pixels were painted"
    );
}

#[test]
fn text_plain_keeps_a_leading_line_feed() {
    // A tiny viewport, so the document height is the content height.
    let height_of = |body: &[u8]| {
        let mock = Arc::new(MockFetcher::new());
        mock.respond(
            "http://a.test/t",
            200,
            &[("Content-Type", "text/plain")],
            body,
        );
        let engine = Engine::new(EngineConfig::default());
        let mut v = engine.create_view_with(
            ViewConfig {
                width: 300,
                height: 4,
                scale_factor: 1.0,
            },
            ViewServices {
                delegate: Box::new(AllowAll),
                fetcher: Some(mock),
                policy: None,
            },
        );
        v.load_url("http://a.test/t");
        (v.html_source().unwrap().to_string(), v.document_height())
    };
    let (src, with_lf) = height_of(b"\nfirst");
    assert!(src.contains("<pre>\n\nfirst</pre>"), "{src}");
    let (_, without) = height_of(b"first");
    // The parser drops one line feed after `<pre>`; the second one is a visible empty line.
    assert!(with_lf > without, "{with_lf} vs {without}");
}

#[test]
fn text_plain_is_never_sniffed_as_html() {
    let mock = Arc::new(MockFetcher::new());
    mock.respond(
        "http://a.test/t",
        200,
        &[("Content-Type", "text/plain")],
        b"<!DOCTYPE html><title>No</title>",
    );
    let (v, _) = load_one(&mock, "http://a.test/t");
    assert_eq!(v.title(), None);
}

#[test]
fn a_missing_type_is_sniffed() {
    let mock = Arc::new(MockFetcher::new());
    mock.respond(
        "http://a.test/h",
        200,
        &[],
        b"  <!DOCTYPE html><title>Sniffed</title>",
    );
    mock.respond("http://a.test/t", 200, &[], b"just some words");
    mock.respond("http://a.test/b", 200, &[], b"\x00\x01\x02binary");
    mock.respond("http://a.test/i", 200, &[], b"\x89PNG\r\n\x1a\n....");
    let (v, _) = load_one(&mock, "http://a.test/h");
    assert_eq!(v.title().as_deref(), Some("Sniffed"));
    let (v, _) = load_one(&mock, "http://a.test/t");
    assert!(
        v.html_source()
            .unwrap()
            .contains("<pre>just some words</pre>")
    );
    let (_, events) = load_one(&mock, "http://a.test/b");
    assert_eq!(
        failure(&events),
        Some(LoadError::NotRenderable {
            mime: "application/octet-stream".into()
        })
    );
    // An image is not a document (images as documents are not implemented).
    let (_, events) = load_one(&mock, "http://a.test/i");
    assert_eq!(
        failure(&events),
        Some(LoadError::NotRenderable {
            mime: "image/png".into()
        })
    );
}

#[test]
fn nosniff_turns_sniffing_off() {
    let mock = Arc::new(MockFetcher::new());
    let nosniff = [("X-Content-Type-Options", "nosniff")];
    // No type and nosniff: not sniffed into HTML, not rendered.
    mock.respond(
        "http://a.test/n",
        200,
        &nosniff,
        b"<!DOCTYPE html><title>X</title>",
    );
    // A declared type is taken as declared either way.
    mock.respond(
        "http://a.test/p",
        200,
        &[
            ("Content-Type", "text/plain"),
            ("X-Content-Type-Options", "nosniff"),
        ],
        b"<title>X</title>",
    );
    mock.respond(
        "http://a.test/h",
        200,
        &[
            ("Content-Type", "text/html"),
            ("X-Content-Type-Options", "nosniff"),
        ],
        b"<title>H</title>",
    );
    mock.respond(
        "http://a.test/o",
        200,
        &[
            ("Content-Type", "application/octet-stream"),
            ("X-Content-Type-Options", "nosniff"),
        ],
        b"<title>X</title>",
    );
    let (_, events) = load_one(&mock, "http://a.test/n");
    assert_eq!(
        failure(&events),
        Some(LoadError::NotRenderable {
            mime: "application/octet-stream".into()
        })
    );
    let (v, _) = load_one(&mock, "http://a.test/p");
    assert_eq!(v.title(), None);
    assert!(v.html_source().unwrap().contains("&lt;title&gt;"));
    let (v, _) = load_one(&mock, "http://a.test/h");
    assert_eq!(v.title().as_deref(), Some("H"));
    let (_, events) = load_one(&mock, "http://a.test/o");
    assert!(matches!(
        failure(&events),
        Some(LoadError::NotRenderable { .. })
    ));
}

#[test]
fn xhtml_still_renders_and_other_types_do_not() {
    let mock = Arc::new(MockFetcher::new());
    mock.respond(
        "http://a.test/x",
        200,
        &[("Content-Type", "application/xhtml+xml")],
        b"<title>X</title><p>x</p>",
    );
    mock.respond(
        "http://a.test/j",
        200,
        &[("Content-Type", "application/json")],
        b"{}",
    );
    let (v, _) = load_one(&mock, "http://a.test/x");
    assert_eq!(v.title().as_deref(), Some("X"));
    let (_, events) = load_one(&mock, "http://a.test/j");
    assert_eq!(
        failure(&events),
        Some(LoadError::NotRenderable {
            mime: "application/json".into()
        })
    );
}

// ---- error pages ----

fn error_engine() -> Engine {
    Engine::new(EngineConfig {
        error_pages: true,
        ..Default::default()
    })
}

#[test]
fn a_failed_navigation_shows_the_error_page_when_enabled() {
    let mock = Arc::new(MockFetcher::new());
    mock.fail(
        "http://down.test/?a=1&b=2",
        FetchError::Network("<script>alert(1)</script>".into()),
    );
    let engine = error_engine();
    let mut v = immediate(&engine, &mock);
    let nav = v.load_url("http://down.test/?a=1&b=2");
    let events = v.drain_events();
    assert!(
        matches!(
            &events[..],
            [
                ViewEvent::NavigationStarted { .. },
                ViewEvent::LoadFailed {
                    error: LoadError::Network(_),
                    ..
                },
                ViewEvent::UrlChanged { .. },
                ViewEvent::TitleChanged { .. },
                ViewEvent::FrameInvalidated,
            ]
        ),
        "{events:?}"
    );
    assert!(events.contains(&ViewEvent::UrlChanged {
        nav,
        url: u("http://down.test/?a=1&b=2")
    }));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
    );
    assert_eq!(v.title().as_deref(), Some("Page failed to load"));
    assert_eq!(v.url(), Some(&u("http://down.test/?a=1&b=2")));
    let src = v.html_source().unwrap();
    assert!(src.contains("?a=1&amp;b=2"), "{src}");
    assert!(
        src.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
        "{src}"
    );
    assert!(!src.contains("<script"), "{src}");
    assert!(v.document_height() > 0.0);
}

#[test]
fn reloading_an_error_page_retries_the_real_url() {
    let mock = Arc::new(MockFetcher::new());
    mock.fail("http://flaky.test/", FetchError::TimedOut);
    let engine = error_engine();
    let mut v = immediate(&engine, &mock);
    v.load_url("http://flaky.test/");
    assert_eq!(v.title().as_deref(), Some("Page failed to load"));
    assert!(!v.can_go_back());
    html(&mock, "http://flaky.test/", "<title>Back up</title>");
    v.reload().unwrap();
    assert_eq!(v.title().as_deref(), Some("Back up"));
    assert_eq!(mock.calls().len(), 2);
}

#[test]
fn an_error_page_takes_a_history_entry_and_back_works() {
    let mock = Arc::new(MockFetcher::new());
    html(&mock, "http://a.test/", "<title>A</title>");
    redirect(&mock, "http://b.test/", 302, "file:///x");
    let engine = error_engine();
    let mut v = immediate(&engine, &mock);
    v.load_url("http://a.test/");
    v.load_url("http://b.test/");
    assert_eq!(v.title().as_deref(), Some("Page failed to load"));
    assert!(v.can_go_back());
    v.go_back().unwrap();
    assert_eq!(v.title().as_deref(), Some("A"));
}

#[test]
fn no_error_page_by_default_or_for_aborted_and_denied() {
    let mock = Arc::new(MockFetcher::new());
    mock.fail("http://down.test/", FetchError::Network("refused".into()));
    html(&mock, "http://ok.test/", "<title>Keep</title>");
    html(&mock, "http://denied.test/", "<title>D</title>");
    // Default config: the current page stays.
    let engine = Engine::new(EngineConfig::default());
    let mut v = immediate(&engine, &mock);
    v.load_url("http://ok.test/");
    v.load_url("http://down.test/");
    assert_eq!(v.title().as_deref(), Some("Keep"));
    // Enabled, but a denied navigation is the embedder's decision.
    let engine = error_engine();
    let mut v = immediate_with(&engine, &mock, Box::new(DenyHost("denied.test")));
    v.load_url("http://ok.test/");
    v.load_url("http://denied.test/");
    assert_eq!(v.title().as_deref(), Some("Keep"));
    // Enabled: an unsupported scheme and a missing fetcher show the page too.
    let mut v = engine.create_view(config(), Box::new(AllowAll));
    v.load_url("ftp://x.test/");
    assert_eq!(v.title().as_deref(), Some("Page failed to load"));
}

#[test]
fn a_superseded_navigation_shows_no_error_page() {
    let mock = Arc::new(MockFetcher::new());
    mock.fail("http://down.test/", FetchError::Network("refused".into()));
    html(&mock, "http://ok.test/", "<title>OK</title>");
    let engine = error_engine();
    let mut v = immediate(&engine, &mock);
    v.set_load_mode(LoadMode::Deferred);
    v.load_url("http://down.test/");
    v.load_url("http://ok.test/");
    let end = Instant::now() + Duration::from_secs(10);
    while v.title().is_none() {
        v.pump(Instant::now());
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(v.title().as_deref(), Some("OK"));
    assert!(
        mock.calls()
            .iter()
            .all(|c| c.url.host_str() == Some("ok.test"))
    );
}
