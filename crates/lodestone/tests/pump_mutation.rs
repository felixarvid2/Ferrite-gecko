//! `View::pump`, navigation ids, the waker, and the coalesced rendering update for document
//! mutations (`View::mutate`), see `docs/design/INVALIDATION_AND_NODE_IDS.md` step 2 and
//! `docs/design/PHASE6_NETWORK_INPUT.md` M3.0.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use lodestone::{
    AllowAll, DebugCounters, EmbedderDelegate, Engine, EngineConfig, Frame, LoadError, LoadMode,
    NavigationDecision, NavigationRequest, Url, View, ViewConfig, ViewEvent,
};

fn engine() -> Engine {
    Engine::new(EngineConfig::default())
}

fn config() -> ViewConfig {
    ViewConfig {
        width: 200,
        height: 100,
        scale_factor: 1.0,
    }
}

fn view(e: &Engine) -> View {
    e.create_view(config(), Box::new(AllowAll))
}

fn u(s: &str) -> Url {
    Url::parse(s).unwrap()
}

fn pixel(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    f.rgba[i..i + 4].try_into().unwrap()
}

/// A fresh view that loaded `html`, rendered: what a mutated document must look like.
fn fresh(e: &Engine, html: &str) -> Frame {
    let mut v = view(e);
    v.load_html(html, u("https://example.test/"));
    v.render()
}

fn counters(v: &View) -> DebugCounters {
    v.debug_counters()
}

fn since(v: &View, before: DebugCounters) -> (u64, u64, u64) {
    let now = v.debug_counters();
    (
        now.restyles - before.restyles,
        now.relayouts - before.relayouts,
        now.display_list_builds - before.display_list_builds,
    )
}

const PAGE: &str = "<style>.on{background:#00f}.big{font-size:40px}</style>\
    <body style='margin:0'><div id=box style='height:50px'></div>\
    <p id=p style='margin:0;font-size:30px'>ab</p>";

fn loaded(e: &Engine, html: &str) -> View {
    let mut v = view(e);
    v.load_html(html, u("https://example.test/"));
    v.drain_events();
    v
}

// ---- navigation ids ----

#[test]
fn events_carry_the_id_of_their_navigation() {
    let e = engine();
    let mut v = view(&e);
    v.set_load_mode(LoadMode::Deferred);
    let a = v.load_html("<title>A</title>", u("https://a.test/"));
    assert_eq!(v.url(), None, "nothing happens before pump()");
    assert!(v.drain_events().is_empty());
    v.pump(Instant::now());
    let b = v.load_html("<title>B</title>", u("https://b.test/"));
    assert!(b > a);
    v.pump(Instant::now());
    let navs: Vec<_> = v
        .drain_events()
        .into_iter()
        .filter_map(|e| match e {
            ViewEvent::NavigationStarted { nav, .. } => Some(("start", nav)),
            ViewEvent::UrlChanged { nav, .. } => Some(("url", nav)),
            ViewEvent::LoadFinished { nav, .. } => Some(("done", nav)),
            _ => None,
        })
        .collect();
    assert_eq!(
        navs,
        vec![
            ("start", a),
            ("url", a),
            ("done", a),
            ("start", b),
            ("url", b),
            ("done", b)
        ]
    );
}

#[test]
fn history_and_reload_get_ids_too() {
    let e = engine();
    let mut v = view(&e);
    assert_eq!(v.reload(), None, "no entry to reload");
    assert_eq!(v.go_back(), None);
    let a = v.load_html("<p>a", u("https://a.test/"));
    let b = v.load_html("<p>b", u("https://b.test/"));
    v.drain_events();
    let back = v.go_back().unwrap();
    let fwd = v.go_forward().unwrap();
    let reload = v.reload().unwrap();
    assert!(a < b && b < back && back < fwd && fwd < reload);
    let events = v.drain_events();
    let finished: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            ViewEvent::LoadFinished { nav, url } => Some((*nav, url.as_str().to_string())),
            _ => None,
        })
        .collect();
    assert_eq!(
        finished,
        vec![
            (back, "https://a.test/".to_string()),
            (fwd, "https://b.test/".to_string()),
            (reload, "https://b.test/".to_string()),
        ]
    );
}

#[test]
fn invalid_url_failure_carries_its_id() {
    let e = engine();
    let mut v = view(&e);
    let nav = v.load_url("not a url");
    match v.drain_events().as_slice() {
        [ViewEvent::LoadFailed { nav: n, .. }] => assert_eq!(*n, nav),
        other => panic!("unexpected {other:?}"),
    }
}

#[derive(Clone, Default)]
struct Seen(Rc<RefCell<Vec<String>>>);

impl EmbedderDelegate for Seen {
    fn navigation_request(&self, r: &NavigationRequest) -> NavigationDecision {
        self.0.borrow_mut().push(r.url.to_string());
        NavigationDecision::Allow
    }
}

#[test]
fn a_superseded_navigation_is_dropped() {
    let e = engine();
    let seen = Seen::default();
    let mut v = e.create_view(config(), Box::new(seen.clone()));
    v.set_load_mode(LoadMode::Deferred);
    let first = v.load_html("<title>one</title><p>1", u("https://one.test/"));
    let second = v.load_html("<title>two</title><p>2", u("https://two.test/"));
    v.pump(Instant::now());
    let events = v.drain_events();
    // The stale one is reported once and nothing of it happened.
    assert_eq!(
        events[0],
        ViewEvent::LoadFailed {
            nav: first,
            url: "https://one.test/".into(),
            error: LoadError::Aborted
        }
    );
    assert!(matches!(
        &events[1],
        ViewEvent::NavigationStarted { nav, .. } if *nav == second
    ));
    assert!(
        !events.iter().any(|e| matches!(
            e,
            ViewEvent::UrlChanged { nav, .. } | ViewEvent::LoadFinished { nav, .. } if *nav == first
        )),
        "{events:?}"
    );
    assert_eq!(*seen.0.borrow(), vec!["https://two.test/".to_string()]);
    assert_eq!(v.url(), Some(&u("https://two.test/")));
    assert_eq!(v.title().as_deref(), Some("two"));
    assert!(
        !v.can_go_back(),
        "the dropped navigation left no history entry"
    );
    // A later pump has nothing left to do.
    v.pump(Instant::now());
    assert!(v.drain_events().is_empty());
}

#[test]
fn immediate_mode_finishes_before_returning() {
    let e = engine();
    let mut v = view(&e);
    assert_eq!(v.load_mode(), LoadMode::Immediate);
    let nav = v.load_html("<title>x</title>", u("https://x.test/"));
    assert_eq!(v.url(), Some(&u("https://x.test/")));
    assert!(
        v.drain_events()
            .iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { nav: n, .. } if *n == nav))
    );
}

// ---- pump and the waker ----

#[test]
fn pump_status_and_waker() {
    let e = engine();
    let mut v = view(&e);
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = Arc::clone(&wakes);
    v.set_waker(Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    }));
    v.set_load_mode(LoadMode::Deferred);

    v.load_html(PAGE, u("https://example.test/"));
    v.load_html(PAGE, u("https://example.test/2"));
    assert_eq!(wakes.load(Ordering::SeqCst), 1, "wakes are coalesced");
    let status = v.pump(Instant::now());
    assert!(status.wants_frame);
    assert_eq!(status.next_wakeup, None);
    v.render();
    assert!(!v.pump(Instant::now()).wants_frame, "rendered");

    v.mutate(|d| {
        let p = d.element_by_id("p").unwrap();
        let t = d.children(p)[0];
        d.set_text(t, "x");
    });
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "a mutation wakes again");
    v.mutate(|d| {
        let p = d.element_by_id("p").unwrap();
        d.set_attribute(p, "class", "big");
    });
    assert_eq!(wakes.load(Ordering::SeqCst), 2, "coalesced until the pump");
    assert!(v.pump(Instant::now()).wants_frame);
    v.drain_events();
    // A no-op edit does not wake.
    v.mutate(|d| {
        let p = d.element_by_id("p").unwrap();
        d.set_attribute(p, "class", "big");
    });
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
}

// ---- coalescing ----

#[test]
fn two_mutations_in_one_pump_restyle_once() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    let before = counters(&v);
    v.mutate(|d| {
        let b = d.element_by_id("box").unwrap();
        let p = d.element_by_id("p").unwrap();
        assert!(d.set_attribute(b, "class", "on"));
        assert!(d.set_attribute(p, "class", "big"));
        let t = d.children(p)[0];
        assert!(d.set_text(t, "abc"));
        assert!(d.set_attribute(b, "title", "t"));
    });
    assert_eq!(since(&v, before), (0, 0, 0), "nothing runs before the pump");
    v.pump(Instant::now());
    assert_eq!(since(&v, before), (1, 1, 1), "one restyle, relayout, paint");
    assert!(v.drain_events().contains(&ViewEvent::FrameInvalidated));
    // The result is what loading the final document shows.
    let html = "<style>.on{background:#00f}.big{font-size:40px}</style>\
        <body style='margin:0'><div id=box class=on title=t style='height:50px'></div>\
        <p id=p class=big style='margin:0;font-size:30px'>abc</p>";
    assert_eq!(v.render(), fresh(&e, html));
}

#[test]
fn separate_mutate_calls_also_coalesce() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    let before = counters(&v);
    for i in 0..5 {
        v.mutate(|d| {
            let b = d.element_by_id("box").unwrap();
            d.set_attribute(b, "data-n", &i.to_string());
        });
    }
    v.pump(Instant::now());
    assert_eq!(since(&v, before).0, 1);
}

#[test]
fn text_change_relays_out_and_renders_the_new_text() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    let old = v.render();
    let before = counters(&v);
    v.mutate(|d| {
        let p = d.element_by_id("p").unwrap();
        let t = d.children(p)[0];
        assert!(d.set_text(t, "WWWWWW"));
    });
    v.pump(Instant::now());
    // Text alone keeps the styles: layout and paint only.
    assert_eq!(since(&v, before), (0, 1, 1));
    let new = v.render();
    assert_ne!(new, old, "the text on screen changed");
    let html = PAGE.replace(">ab<", ">WWWWWW<");
    assert_eq!(new, fresh(&e, &html), "pixel-identical to a fresh load");
    // Text widens the line: more dark pixels than before in the text row.
    let dark = |f: &Frame| {
        (0..f.width)
            .filter(|&x| pixel(f, x, 50 + 15)[0] < 128)
            .count()
    };
    assert!(dark(&new) > dark(&old));
}

#[test]
fn a_text_change_in_a_cached_paragraph_uses_the_new_text() {
    // Shape twice (a resize keeps the cache), change the text, resize again: no stale glyphs.
    let e = engine();
    let mut v = loaded(&e, PAGE);
    v.resize(ViewConfig {
        width: 150,
        ..config()
    });
    v.mutate(|d| {
        let p = d.element_by_id("p").unwrap();
        let t = d.children(p)[0];
        d.set_text(t, "mm mm mm");
    });
    v.resize(ViewConfig {
        width: 120,
        ..config()
    });
    let mut f = e.create_view(
        ViewConfig {
            width: 120,
            ..config()
        },
        Box::new(AllowAll),
    );
    f.load_html(
        &PAGE.replace(">ab<", ">mm mm mm<"),
        u("https://example.test/"),
    );
    assert_eq!(v.render(), f.render());
}

#[test]
fn class_change_restyles_and_changes_colour() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    assert_eq!(pixel(&v.render(), 10, 10), [255, 255, 255, 255]);
    let before = counters(&v);
    v.mutate(|d| {
        let b = d.element_by_id("box").unwrap();
        d.set_attribute(b, "class", "on");
    });
    v.pump(Instant::now());
    assert_eq!(since(&v, before), (1, 1, 1));
    assert_eq!(pixel(&v.render(), 10, 10), [0, 0, 255, 255]);
    // Removing it restyles back.
    v.mutate(|d| {
        let b = d.element_by_id("box").unwrap();
        assert!(d.remove_attribute(b, "class"));
    });
    v.pump(Instant::now());
    assert_eq!(pixel(&v.render(), 10, 10), [255, 255, 255, 255]);
}

#[test]
fn inserting_and_removing_nodes_updates_the_page() {
    let e = engine();
    let mut v = e.create_view(
        ViewConfig {
            height: 40,
            ..config()
        },
        Box::new(AllowAll),
    );
    v.load_html(PAGE, u("https://example.test/"));
    let h0 = v.document_height();
    assert!(h0 > 40.0, "taller than the viewport: {h0}");
    v.mutate(|d| {
        let body = d.elements_by_tag("body")[0];
        let div = d.create_element("div");
        d.set_attribute(div, "style", "height:40px;background:#0f0");
        assert!(d.append_child(body, div));
    });
    v.pump(Instant::now());
    assert!((v.document_height() - (h0 + 40.0)).abs() < 0.01);
    v.mutate(|d| {
        let body = d.elements_by_tag("body")[0];
        let last = *d.children(body).last().unwrap();
        d.detach(last);
    });
    v.pump(Instant::now());
    assert_eq!(v.document_height(), h0);
}

#[test]
fn style_element_text_change_restyles_with_the_new_sheet() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    v.mutate(|d| {
        let style = d.elements_by_tag("style")[0];
        let text = d.children(style)[0];
        assert!(d.set_text(text, "#box{background:#f00}"));
        let b = d.element_by_id("box").unwrap();
        d.set_attribute(b, "class", "on"); // the old `.on` rule is gone
    });
    v.pump(Instant::now());
    assert_eq!(pixel(&v.render(), 10, 10), [255, 0, 0, 255]);
}

#[test]
fn title_change_is_reported() {
    let e = engine();
    let mut v = loaded(&e, "<title>old</title><p>x");
    v.mutate(|d| {
        let title = d.elements_by_tag("title")[0];
        let t = d.children(title)[0];
        d.set_text(t, "new");
    });
    v.pump(Instant::now());
    assert_eq!(v.title().as_deref(), Some("new"));
    assert!(v.drain_events().contains(&ViewEvent::TitleChanged {
        title: Some("new".into())
    }));
}

#[test]
fn log_overflow_collapses_to_one_full_update() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    let before = counters(&v);
    v.mutate(|d| {
        let b = d.element_by_id("box").unwrap();
        // More records than the log keeps (1024 for a document this small).
        for i in 0..3000 {
            d.set_attribute(b, "data-i", &i.to_string());
        }
        d.set_attribute(b, "class", "on");
    });
    v.pump(Instant::now());
    assert_eq!(since(&v, before), (1, 1, 1));
    assert_eq!(pixel(&v.render(), 10, 10), [0, 0, 255, 255], "nothing lost");
}

// ---- parsing, render without pump, no-ops ----

#[test]
fn parsing_does_not_log() {
    let doc = lode_html::parse_document(PAGE).document;
    assert!(!doc.mutation_log_enabled());
    assert!(!doc.has_pending_mutations());
    // And a loaded view has nothing to flush: a pump does no work.
    let e = engine();
    let mut v = loaded(&e, PAGE);
    let before = counters(&v);
    v.pump(Instant::now());
    assert_eq!(since(&v, before), (0, 0, 0));
}

#[test]
fn render_after_a_mutation_without_pump_shows_the_new_state() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    v.mutate(|d| {
        let b = d.element_by_id("box").unwrap();
        d.set_attribute(b, "class", "on");
    });
    let before = counters(&v);
    let frame = v.render();
    assert_eq!(pixel(&frame, 10, 10), [0, 0, 255, 255]);
    assert_eq!(since(&v, before), (1, 1, 1));
    // The update was consumed: a pump afterwards has nothing to do.
    let status = v.pump(Instant::now());
    assert_eq!(since(&v, before), (1, 1, 1));
    assert!(!status.wants_frame);
}

#[test]
fn a_noop_pump_does_nothing() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    let before = counters(&v);
    for _ in 0..3 {
        v.pump(Instant::now());
    }
    assert_eq!(counters(&v), before);
    assert!(v.drain_events().is_empty());

    // Edits that change nothing, or nothing visible, do nothing either.
    v.mutate(|d| {
        let b = d.element_by_id("box").unwrap();
        d.set_attribute(b, "style", "height:50px"); // same value
        d.remove_attribute(b, "class"); // not there
        let c = d.create_text("detached");
        let s = d.create_element("span");
        d.append_child(s, c); // inside a detached subtree
        d.set_text(c, "still detached");
        d.set_attribute(s, "class", "on");
    });
    v.pump(Instant::now());
    assert_eq!(counters(&v), before, "no restyle, relayout or paint");
    assert!(v.drain_events().is_empty());
}

#[test]
fn bad_handles_never_panic() {
    let e = engine();
    let mut v = loaded(&e, PAGE);
    let mut other = loaded(&e, &"<p>x</p>".repeat(200));
    // A handle from a bigger document is out of range here.
    let far = other
        .mutate(|d| *d.elements_by_tag("p").last().unwrap())
        .unwrap();
    let before = counters(&v);
    v.mutate(|d| {
        assert!(!d.set_attribute(far, "a", "b"));
        assert!(!d.remove_attribute(far, "a"));
        assert!(!d.set_text(far, "x"));
        assert!(!d.append_child(far, far));
        let b = d.element_by_id("box").unwrap();
        assert!(!d.append_child(b, far));
        assert!(!d.insert_before(b, b, Some(far)));
        assert!(!d.append_child(b, b), "a cycle");
        d.detach(far);
        assert!(d.children(far).is_empty());
        assert_eq!(d.text_content(far), "");
    });
    v.pump(Instant::now());
    assert_eq!(counters(&v), before);
    // No document: `mutate` is None.
    let mut empty = view(&e);
    assert!(empty.mutate(|_| ()).is_none());
}
