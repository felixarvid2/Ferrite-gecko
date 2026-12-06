//! Asynchronous `http(s)` navigation (M3.2 of `docs/design/PHASE6_NETWORK_INPUT.md`): the worker
//! pool, `pump()` commits, cancellation, `stop()`, limits and policy. Uses `MockFetcher` and a
//! fetcher that blocks until the test releases it; no sockets.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lode_net::MockFetcher;
use lodestone::{
    AllowAll, CancelToken, Destination, EmbedderDelegate, Engine, EngineConfig, FetchError,
    FetchRequest, FetchResponse, Fetcher, LoadError, LoadMode, NavigationDecision,
    NavigationRequest, Url, View, ViewConfig, ViewEvent, ViewServices,
};

const WAIT: Duration = Duration::from_secs(10);

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn config() -> ViewConfig {
    ViewConfig {
        width: 200,
        height: 100,
        scale_factor: 1.0,
    }
}

fn view_with(engine: &Engine, fetcher: Option<Arc<dyn Fetcher>>) -> View {
    let mut v = engine.create_view_with(
        config(),
        ViewServices {
            delegate: Box::new(AllowAll),
            fetcher,
            policy: None,
        },
    );
    v.set_load_mode(LoadMode::Deferred);
    v
}

/// Pumps (with short sleeps) until `done` holds for the events collected so far.
fn pump_until(v: &mut View, done: impl Fn(&[ViewEvent]) -> bool) -> Vec<ViewEvent> {
    let mut all = Vec::new();
    let end = Instant::now() + WAIT;
    loop {
        v.pump(Instant::now());
        all.extend(v.drain_events());
        if done(&all) {
            return all;
        }
        assert!(Instant::now() < end, "timed out; events: {all:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn finished(events: &[ViewEvent]) -> bool {
    events.iter().any(|e| {
        matches!(
            e,
            ViewEvent::LoadFinished { .. } | ViewEvent::LoadFailed { .. }
        )
    })
}

/// Blocks inside `fetch` until released (or, unless `ignore_cancel`, cancelled), then answers
/// from an inner `MockFetcher`. Reports "entered" and "left" on channels.
struct Blocking {
    inner: MockFetcher,
    released: AtomicBool,
    ignore_cancel: bool,
    saw_cancel: AtomicBool,
    entered: Mutex<Sender<String>>,
    left: Mutex<Sender<String>>,
}

struct BlockingHandles {
    fetcher: Arc<Blocking>,
    entered: Receiver<String>,
    left: Receiver<String>,
}

fn blocking(inner: MockFetcher, ignore_cancel: bool) -> BlockingHandles {
    let (etx, entered) = mpsc::channel();
    let (ltx, left) = mpsc::channel();
    BlockingHandles {
        fetcher: Arc::new(Blocking {
            inner,
            released: AtomicBool::new(false),
            ignore_cancel,
            saw_cancel: AtomicBool::new(false),
            entered: Mutex::new(etx),
            left: Mutex::new(ltx),
        }),
        entered,
        left,
    }
}

impl Blocking {
    fn release(&self) {
        self.released.store(true, Ordering::Release);
    }
}

impl Fetcher for Blocking {
    fn fetch(&self, req: &FetchRequest, cancel: &CancelToken) -> Result<FetchResponse, FetchError> {
        let url = req.url.to_string();
        let _ = self.entered.lock().unwrap().send(url.clone());
        let result = loop {
            if !self.ignore_cancel && cancel.is_cancelled() {
                self.saw_cancel.store(true, Ordering::Release);
                break Err(FetchError::Cancelled);
            }
            if self.released.load(Ordering::Acquire) {
                break self.inner.fetch(req, cancel);
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        let _ = self.left.lock().unwrap().send(url);
        result
    }
}

fn html_mock(url: &str, body: &str) -> MockFetcher {
    let m = MockFetcher::new();
    m.respond(
        url,
        200,
        &[("Content-Type", "text/html; charset=utf-8")],
        body.as_bytes(),
    );
    m
}

#[test]
fn deferred_http_navigation_commits_through_pump() {
    let mock = Arc::new(html_mock(
        "http://example.test/",
        "<!DOCTYPE html><title>Net</title><p>hello</p>",
    ));
    let engine = Engine::new(EngineConfig::default());
    let mut v = view_with(&engine, Some(mock.clone()));
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&wakes);
    v.set_waker(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    let nav = v.load_url("http://example.test/");
    assert_eq!(v.url(), None, "nothing runs before pump()");
    assert!(mock.calls().is_empty());
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "queueing wakes once");

    // First pump starts the navigation and hands the fetch to a worker.
    v.pump(Instant::now());
    assert_eq!(
        v.drain_events(),
        vec![ViewEvent::NavigationStarted {
            nav,
            url: u("http://example.test/")
        }]
    );
    // The worker's result calls the waker, and the next pump commits it.
    let end = Instant::now() + WAIT;
    while wakes.load(Ordering::SeqCst) < 2 {
        assert!(Instant::now() < end, "waker not called for the result");
        std::thread::sleep(Duration::from_millis(2));
    }
    v.pump(Instant::now());
    assert_eq!(
        v.drain_events(),
        vec![
            ViewEvent::UrlChanged {
                nav,
                url: u("http://example.test/")
            },
            ViewEvent::TitleChanged {
                title: Some("Net".into())
            },
            ViewEvent::FrameInvalidated,
            ViewEvent::LoadFinished {
                nav,
                url: u("http://example.test/")
            },
        ]
    );
    assert_eq!(v.title().as_deref(), Some("Net"));
    assert_eq!(v.url(), Some(&u("http://example.test/")));
    let calls = mock.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].destination, Destination::Document);
    assert_eq!(calls[0].top_level_url, Some(u("http://example.test/")));

    // History works: a second page, then back refetches.
    mock.respond("http://example.test/b", 200, &[], b"<title>B</title>");
    let nav_b = v.load_url("http://example.test/b");
    let ev = pump_until(&mut v, finished);
    assert!(ev.contains(&ViewEvent::LoadFinished {
        nav: nav_b,
        url: u("http://example.test/b")
    }));
    assert!(v.can_go_back());
    let back = v.go_back().unwrap();
    let ev = pump_until(&mut v, finished);
    assert!(
        ev.iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { nav, .. } if *nav == back))
    );
    assert_eq!(v.url(), Some(&u("http://example.test/")));
    assert!(!v.can_go_back() && v.can_go_forward());
}

#[test]
fn the_fetch_runs_on_a_named_pool_thread() {
    struct Names(Mutex<Vec<Option<String>>>);
    impl Fetcher for Names {
        fn fetch(&self, _: &FetchRequest, _: &CancelToken) -> Result<FetchResponse, FetchError> {
            self.0
                .lock()
                .unwrap()
                .push(std::thread::current().name().map(str::to_owned));
            Ok(FetchResponse::new(
                200,
                vec![],
                Box::new(std::io::Cursor::new(b"x".to_vec())),
            ))
        }
    }
    let names = Arc::new(Names(Mutex::new(Vec::new())));
    let engine = Engine::new(EngineConfig::default());
    let mut v = view_with(&engine, Some(names.clone()));
    v.load_url("http://example.test/");
    pump_until(&mut v, finished);
    let seen = names.0.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert!(
        seen[0]
            .as_deref()
            .is_some_and(|n| n.starts_with("lode-net-")),
        "{seen:?}"
    );
}

#[test]
fn immediate_mode_blocks_until_the_document_is_loaded() {
    let mock = Arc::new(html_mock("https://example.test/", "<title>Now</title>"));
    let engine = Engine::new(EngineConfig::default());
    let mut v = engine.create_view_with(
        config(),
        ViewServices {
            delegate: Box::new(AllowAll),
            fetcher: Some(mock.clone()),
            policy: None,
        },
    );
    assert_eq!(v.load_mode(), LoadMode::Immediate);
    let nav = v.load_url("https://example.test/");
    // No pump needed: the request call returned with everything done.
    assert_eq!(v.title().as_deref(), Some("Now"));
    let ev = v.drain_events();
    assert!(matches!(ev.first(), Some(ViewEvent::NavigationStarted { nav: n, .. }) if *n == nav));
    assert!(matches!(ev.last(), Some(ViewEvent::LoadFinished { nav: n, .. }) if *n == nav));
    assert_eq!(mock.calls().len(), 1);
}

#[test]
fn stop_cancels_the_load_and_keeps_the_page() {
    let h = blocking(html_mock("http://slow.test/", "<title>Slow</title>"), false);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view_with(&engine, Some(h.fetcher.clone()));
    v.load_html("<title>Old</title>", u("about:blank"));
    pump_until(&mut v, finished);
    let nav = v.load_url("http://slow.test/");
    v.pump(Instant::now());
    h.entered.recv_timeout(WAIT).expect("worker entered fetch");
    v.drain_events();

    v.stop();
    assert_eq!(
        v.drain_events(),
        vec![ViewEvent::LoadFailed {
            nav,
            url: "http://slow.test/".into(),
            error: LoadError::Aborted
        }]
    );
    h.left
        .recv_timeout(WAIT)
        .expect("fetcher saw the cancel and returned");
    assert!(h.fetcher.saw_cancel.load(Ordering::Acquire));
    v.pump(Instant::now());
    assert!(
        v.drain_events().is_empty(),
        "no second event for the stopped load"
    );
    assert_eq!(v.title().as_deref(), Some("Old"));
    assert!(!v.can_go_back());

    // stop() with nothing loading does nothing, and queued navigations are aborted too.
    v.stop();
    assert!(v.drain_events().is_empty());
    let q = v.load_html("<p>q</p>", u("about:blank"));
    v.stop();
    assert_eq!(
        v.drain_events(),
        vec![ViewEvent::LoadFailed {
            nav: q,
            url: "about:blank".into(),
            error: LoadError::Aborted
        }]
    );
}

#[test]
fn a_new_navigation_cancels_the_old_and_its_late_result_is_dropped() {
    let mock = MockFetcher::new();
    mock.respond("http://a.test/", 200, &[], b"<title>A</title>");
    // The fetcher ignores the cancel token: the old response really does arrive late.
    let h = blocking(mock, true);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view_with(&engine, Some(h.fetcher.clone()));
    let a = v.load_url("http://a.test/");
    v.pump(Instant::now());
    h.entered.recv_timeout(WAIT).unwrap();
    v.drain_events();

    let b = v.load_html("<title>B</title>", u("about:blank"));
    // The old navigation is reported right away, once.
    assert_eq!(
        v.drain_events(),
        vec![ViewEvent::LoadFailed {
            nav: a,
            url: "http://a.test/".into(),
            error: LoadError::Aborted
        }]
    );
    let ev = pump_until(&mut v, finished);
    assert!(
        ev.iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { nav, .. } if *nav == b))
    );
    assert_eq!(v.title().as_deref(), Some("B"));

    h.fetcher.release();
    h.left.recv_timeout(WAIT).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    v.pump(Instant::now());
    assert!(
        v.drain_events().is_empty(),
        "the late result changed nothing"
    );
    assert_eq!(v.title().as_deref(), Some("B"));
    assert_eq!(v.url(), Some(&u("about:blank")));
}

#[test]
fn dropping_the_view_mid_load_cancels_and_does_not_hang() {
    let h = blocking(html_mock("http://slow.test/", "x"), false);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view_with(&engine, Some(h.fetcher.clone()));
    v.load_url("http://slow.test/");
    v.pump(Instant::now());
    h.entered.recv_timeout(WAIT).unwrap();
    drop(v);
    drop(engine);
    h.left
        .recv_timeout(WAIT)
        .expect("the worker saw the cancel and finished");
    assert!(h.fetcher.saw_cancel.load(Ordering::Acquire));

    // A worker that finishes after the view is gone must not panic either.
    let h = blocking(html_mock("http://slow.test/", "x"), true);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view_with(&engine, Some(h.fetcher.clone()));
    v.load_url("http://slow.test/");
    v.pump(Instant::now());
    h.entered.recv_timeout(WAIT).unwrap();
    drop(v);
    h.fetcher.release();
    h.left.recv_timeout(WAIT).unwrap();
    // The engine (and its pool) still works for another view.
    let mock = Arc::new(html_mock("http://ok.test/", "<title>ok</title>"));
    let mut v2 = view_with(&engine, Some(mock));
    v2.load_url("http://ok.test/");
    pump_until(&mut v2, finished);
    assert_eq!(v2.title().as_deref(), Some("ok"));
}

#[test]
fn a_response_over_the_size_limit_fails_the_load() {
    let engine = Engine::new(EngineConfig {
        max_document_bytes: 50,
        ..EngineConfig::default()
    });
    let big = vec![b'a'; 100];
    let mock = MockFetcher::new();
    mock.respond("http://big.test/", 200, &[], &big);
    mock.respond(
        "http://declared.test/",
        200,
        &[("Content-Length", "100")],
        &big,
    );
    let mock = Arc::new(mock);
    let mut v = view_with(&engine, Some(mock));
    for url in ["http://big.test/", "http://declared.test/"] {
        let nav = v.load_url(url);
        let ev = pump_until(&mut v, finished);
        assert!(
            ev.contains(&ViewEvent::LoadFailed {
                nav,
                url: url.into(),
                error: LoadError::TooLarge { limit: 50 }
            }),
            "{ev:?}"
        );
    }
    assert_eq!(v.url(), None);
}

#[test]
fn without_a_fetcher_http_is_an_unsupported_scheme() {
    let engine = Engine::new(EngineConfig::default());
    let mut v = view_with(&engine, None);
    let nav = v.load_url("https://example.test/");
    v.pump(Instant::now());
    assert_eq!(
        v.drain_events(),
        vec![ViewEvent::LoadFailed {
            nav,
            url: "https://example.test/".into(),
            error: LoadError::UnsupportedScheme("https".into())
        }]
    );
}

#[test]
fn a_policy_block_never_reaches_the_fetcher() {
    let mock = Arc::new(html_mock("http://example.test:25/", "x"));
    let engine = Engine::new(EngineConfig::default());
    let mut v = engine.create_view_with(
        config(),
        ViewServices {
            delegate: Box::new(AllowAll),
            fetcher: Some(mock.clone()),
            policy: None,
        },
    );
    let nav = v.load_url("http://example.test:25/"); // SMTP: a Fetch "bad port"
    let ev = v.drain_events();
    assert!(
        matches!(&ev[..], [ViewEvent::LoadFailed { nav: n, error: LoadError::Blocked(_), .. }] if *n == nav),
        "{ev:?}"
    );
    assert!(mock.calls().is_empty(), "the fetcher was not called");
    assert_eq!(v.url(), None);

    // A delegate that denies stops the load before any request, too.
    struct Deny;
    impl EmbedderDelegate for Deny {
        fn navigation_request(&self, _: &NavigationRequest) -> NavigationDecision {
            NavigationDecision::Deny
        }
    }
    let mock = Arc::new(html_mock("http://example.test/", "x"));
    let mut v = engine.create_view_with(
        config(),
        ViewServices {
            delegate: Box::new(Deny),
            fetcher: Some(mock.clone()),
            policy: None,
        },
    );
    v.load_url("http://example.test/");
    assert!(matches!(
        &v.drain_events()[..],
        [ViewEvent::LoadFailed {
            error: LoadError::Denied,
            ..
        }]
    ));
    assert!(mock.calls().is_empty());
}

#[test]
fn redirects_content_types_and_transport_errors_fail_with_clear_errors() {
    let mock = MockFetcher::new();
    mock.respond(
        "http://r.test/",
        302,
        &[("Location", "http://r.test/x")],
        b"",
    );
    mock.respond(
        "http://img.test/",
        200,
        &[("Content-Type", "image/png")],
        b"\x89PNG",
    );
    mock.respond(
        "http://nf.test/",
        404,
        &[("Content-Type", "text/html")],
        b"<title>Gone</title>",
    );
    mock.fail("http://down.test/", FetchError::Network("refused".into()));
    mock.fail("http://slow.test/", FetchError::TimedOut);
    let engine = Engine::new(EngineConfig::default());
    let mut v = view_with(&engine, Some(Arc::new(mock)));
    let cases: [(&str, LoadError); 4] = [
        (
            "http://r.test/",
            LoadError::RedirectNotSupported { status: 302 },
        ),
        (
            "http://img.test/",
            LoadError::NotRenderable {
                mime: "image/png".into(),
            },
        ),
        ("http://down.test/", LoadError::Network("refused".into())),
        ("http://slow.test/", LoadError::TimedOut),
    ];
    for (url, error) in cases {
        let nav = v.load_url(url);
        let ev = pump_until(&mut v, finished);
        assert!(
            ev.contains(&ViewEvent::LoadFailed {
                nav,
                url: url.into(),
                error
            }),
            "{url}: {ev:?}"
        );
    }
    assert_eq!(v.url(), None);
    // An error status still renders its body, as browsers do.
    v.load_url("http://nf.test/");
    pump_until(&mut v, finished);
    assert_eq!(v.title().as_deref(), Some("Gone"));
}

#[test]
fn the_pool_and_its_queue_are_bounded() {
    let engine = Engine::new(EngineConfig::default());
    let h = blocking(html_mock("http://slow.test/", "x"), false);
    let mut views: Vec<View> = Vec::new();
    // Four workers each take one blocked fetch.
    for _ in 0..4 {
        let mut v = view_with(&engine, Some(h.fetcher.clone()));
        v.load_url("http://slow.test/");
        v.pump(Instant::now());
        views.push(v);
    }
    for _ in 0..4 {
        h.entered.recv_timeout(WAIT).expect("a worker started");
    }
    // The queue holds 16 more; the next ones fail at once instead of spawning threads.
    let mut busy = 0;
    for _ in 0..21 {
        let mut v = view_with(&engine, Some(h.fetcher.clone()));
        v.load_url("http://slow.test/");
        v.pump(Instant::now());
        if v.drain_events().iter().any(|e| {
            matches!(e, ViewEvent::LoadFailed { error: LoadError::Network(m), .. } if m.contains("busy"))
        }) {
            busy += 1;
        }
        views.push(v);
    }
    assert_eq!(busy, 5);
    h.fetcher.release();
    drop(views);
}
