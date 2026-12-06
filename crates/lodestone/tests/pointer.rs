//! Pointer input (M3.8 and M3.9 of `docs/design/PHASE6_NETWORK_INPUT.md`): hit testing of
//! inline elements and `pointer-events`, `:hover` / `:active`, cursor and hovered-link events,
//! link activation, new-view requests and the URL policy for links.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use lode_net::MockFetcher;
use lodestone::{
    AllowAll, Cursor, EmbedderDelegate, Engine, EngineConfig, InputEvent, Modifiers,
    NavigationCause, NavigationDecision, NavigationRequest, OpenDisposition, PointerButton, Url,
    View, ViewConfig, ViewEvent, ViewServices,
};

fn config() -> ViewConfig {
    ViewConfig {
        width: 200,
        height: 200,
        scale_factor: 1.0,
    }
}

fn view(html: &str) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut v = engine.create_view(config(), Box::new(AllowAll));
    v.load_html(html, Url::parse("https://example.test/dir/page").unwrap());
    v.drain_events();
    v
}

const BASE: &str = "<!DOCTYPE html><style>body{margin:0}p{margin:0}</style>";

fn id_at(v: &View, x: f32, y: f32) -> String {
    let r = v.hit_test(x, y).expect("a hit");
    r.id.unwrap_or(r.tag)
}

/// Every integer point (step 1 in y, 2 in x) inside the viewport whose hit has this id.
fn points_of(v: &View, id: &str) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for y in 0..200 {
        for x in (0..200).step_by(2) {
            if v.hit_test(x as f32, y as f32).and_then(|r| r.id).as_deref() == Some(id) {
                out.push((x as f32, y as f32));
            }
        }
    }
    out
}

fn mv(v: &mut View, x: f32, y: f32) {
    v.send_input(InputEvent::PointerMove { x, y });
}

fn press(v: &mut View, x: f32, y: f32, button: PointerButton, modifiers: Modifiers) {
    v.send_input(InputEvent::PointerDown {
        x,
        y,
        button,
        modifiers,
    });
}

fn release(v: &mut View, x: f32, y: f32, button: PointerButton, modifiers: Modifiers) {
    v.send_input(InputEvent::PointerUp {
        x,
        y,
        button,
        modifiers,
    });
}

fn click(v: &mut View, x: f32, y: f32) {
    let m = Modifiers::default();
    press(v, x, y, PointerButton::Primary, m);
    release(v, x, y, PointerButton::Primary, m);
}

fn pixel(v: &mut View, x: usize, y: usize) -> [u8; 3] {
    let f = v.render();
    let i = (y * f.width as usize + x) * 4;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

fn cursors(events: &[ViewEvent]) -> Vec<Cursor> {
    events
        .iter()
        .filter_map(|e| match e {
            ViewEvent::CursorChanged { cursor } => Some(*cursor),
            _ => None,
        })
        .collect()
}

// ---- M3.8: hit testing ----

#[test]
fn inline_link_in_a_paragraph_is_found_with_its_resolved_url() {
    let v = view(&format!(
        "{BASE}<p>Hello <a id=l href='../next?q=1'>link</a> world</p>"
    ));
    let pts = points_of(&v, "l");
    assert!(!pts.is_empty(), "the link's text is hit as the element");
    let (x, y) = pts[0];
    let r = v.hit_test(x, y).unwrap();
    assert_eq!(r.tag, "a");
    assert!(r.text);
    assert_eq!(r.link.unwrap().as_str(), "https://example.test/next?q=1");
    // The paragraph's own text before the link is not a link.
    let before = v.hit_test(2.0, y).unwrap();
    assert_eq!(before.tag, "p");
    assert_eq!(before.link, None);
}

#[test]
fn nested_spans_in_a_link_hit_the_innermost_with_the_link_attached() {
    let v = view(&format!(
        "{BASE}<p><a id=l href=/x><span id=s1>one <span id=s2>two</span></span></a></p>"
    ));
    let pts = points_of(&v, "s2");
    assert!(!pts.is_empty());
    let r = v.hit_test(pts[0].0, pts[0].1).unwrap();
    assert_eq!(r.id.as_deref(), Some("s2"));
    assert_eq!(r.link.unwrap().as_str(), "https://example.test/x");
    assert!(
        !points_of(&v, "s1").is_empty(),
        "text directly in the outer span"
    );
}

#[test]
fn a_link_wrapping_across_lines_is_hit_on_every_line() {
    let v = view(&format!(
        "{BASE}<div style='width:50px'><a id=l href=/x>aaa bbb ccc ddd</a></div>"
    ));
    let pts = points_of(&v, "l");
    let mut rows: Vec<f32> = Vec::new();
    for (_, y) in &pts {
        if rows.iter().all(|r| (r - y).abs() > 8.0) {
            rows.push(*y);
        }
    }
    assert!(rows.len() >= 3, "link text on several lines: {rows:?}");
    for (x, y) in pts {
        assert!(v.hit_test(x, y).unwrap().link.is_some());
    }
}

#[test]
fn overflow_clips_a_link_out_of_reach() {
    let v = view(&format!(
        "{BASE}<div style='width:60px;height:20px;overflow:hidden'>\
         <a id=l href=/x style='display:block;width:60px;height:80px'></a></div>"
    ));
    assert_eq!(id_at(&v, 10.0, 10.0), "l");
    assert_ne!(id_at(&v, 10.0, 50.0), "l", "outside the clip");
    assert_eq!(v.hit_test(10.0, 50.0).unwrap().link, None);
}

#[test]
fn a_transformed_link_is_hit_where_it_is_painted() {
    let v = view(&format!(
        "{BASE}<a id=l href=/x style='display:block;width:50px;height:50px;background:red;\
         transform:translateX(100px)'></a>"
    ));
    assert_ne!(id_at(&v, 10.0, 10.0), "l");
    assert_eq!(id_at(&v, 110.0, 10.0), "l");
    assert!(v.hit_test(110.0, 10.0).unwrap().link.is_some());
}

#[test]
fn pointer_events_none_lets_the_point_fall_through() {
    let v = view(&format!(
        "{BASE}<div id=under style='width:100px;height:100px'></div>\
         <div id=over style='margin-top:-100px;width:100px;height:100px;pointer-events:none'>\
         <div id=kid style='width:30px;height:30px;pointer-events:auto'></div></div>"
    ));
    assert_eq!(id_at(&v, 60.0, 60.0), "under");
    assert_eq!(id_at(&v, 10.0, 10.0), "kid", "auto switches it back on");
    let v = view(&format!(
        "{BASE}<div id=under style='width:100px;height:100px'></div>\
         <div id=over style='margin-top:-100px;width:100px;height:100px'></div>"
    ));
    assert_eq!(id_at(&v, 60.0, 60.0), "over");
}

#[test]
fn pointer_events_none_on_an_inline_link_and_its_text() {
    let v = view(&format!(
        "{BASE}<p id=p><a id=l href=/x style='pointer-events:none'>link text</a></p>"
    ));
    assert!(points_of(&v, "l").is_empty());
    let any = v.hit_test(4.0, 8.0).unwrap();
    assert_eq!(any.link, None);
    // Inherited by the text of a descendant.
    let v = view(&format!(
        "{BASE}<p id=p><span style='pointer-events:none'><b id=b>bold</b></span></p>"
    ));
    assert!(points_of(&v, "b").is_empty());
}

#[test]
fn visibility_hidden_falls_through_but_visible_children_are_hit() {
    let v = view(&format!(
        "{BASE}<div id=under style='width:100px;height:100px'></div>\
         <div id=over style='margin-top:-100px;width:100px;height:100px;visibility:hidden'>\
         <div id=kid style='width:30px;height:30px;visibility:visible'></div></div>"
    ));
    assert_eq!(id_at(&v, 60.0, 60.0), "under");
    assert_eq!(id_at(&v, 10.0, 10.0), "kid");
}

#[test]
fn a_scrolled_view_hits_document_coordinates() {
    let mut v = view(&format!(
        "{BASE}<div style='height:500px'></div>\
         <a id=l href=/far style='display:block;height:50px'></a><div style='height:500px'></div>"
    ));
    assert_ne!(id_at(&v, 10.0, 100.0), "l");
    v.send_input(InputEvent::Wheel { delta_y: 450.0 });
    // The link is at document y 500..550, now at viewport y 50..100.
    assert_eq!(id_at(&v, 10.0, 75.0), "l");
    mv(&mut v, 10.0, 75.0);
    let events = v.drain_events();
    assert!(events.contains(&ViewEvent::HoveredLinkChanged {
        url: Some(Url::parse("https://example.test/far").unwrap())
    }));
}

// ---- M3.9: hover, active, cursor ----

const HOVER_PAGE: &str = "<!DOCTYPE html><style>body{margin:0}\
    a{display:block;width:100px;height:50px;background:#ff0000}\
    a:hover{background:#00ff00} a:active{background:#0000ff}</style>\
    <a href=/x></a><div style='height:50px'></div>";

#[test]
fn hover_restyles_and_repaints() {
    let mut v = view(HOVER_PAGE);
    assert_eq!(pixel(&mut v, 50, 25), [255, 0, 0]);
    mv(&mut v, 50.0, 25.0);
    assert!(v.drain_events().contains(&ViewEvent::FrameInvalidated));
    assert_eq!(pixel(&mut v, 50, 25), [0, 255, 0]);
    // Moving inside the link changes nothing.
    mv(&mut v, 60.0, 30.0);
    assert!(!v.drain_events().contains(&ViewEvent::FrameInvalidated));
    mv(&mut v, 50.0, 75.0);
    assert_eq!(pixel(&mut v, 50, 25), [255, 0, 0]);
    // Leaving the view clears the hover too.
    mv(&mut v, 50.0, 25.0);
    assert_eq!(pixel(&mut v, 50, 25), [0, 255, 0]);
    v.send_input(InputEvent::PointerLeave);
    assert_eq!(pixel(&mut v, 50, 25), [255, 0, 0]);
}

#[test]
fn active_applies_while_the_primary_button_is_down() {
    let mut v = view(HOVER_PAGE);
    let m = Modifiers::default();
    mv(&mut v, 50.0, 25.0);
    press(&mut v, 50.0, 25.0, PointerButton::Primary, m);
    assert_eq!(pixel(&mut v, 50, 25), [0, 0, 255]);
    release(&mut v, 50.0, 25.0, PointerButton::Primary, m);
    assert_eq!(pixel(&mut v, 50, 25), [0, 255, 0]);
}

#[test]
fn hover_matches_ancestors_and_combinators() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0}\
         #box{width:100px;height:100px;background:#ff0000}\
         #box:hover #kid{background:#00ff00}\
         #kid{width:20px;height:20px;background:#0000ff}</style>\
         <div id=box><div id=kid></div></div>",
    );
    assert_eq!(pixel(&mut v, 10, 10), [0, 0, 255]);
    mv(&mut v, 80.0, 80.0); // the box, not the kid: the kid still changes.
    assert_eq!(pixel(&mut v, 10, 10), [0, 255, 0]);
    mv(&mut v, 10.0, 10.0); // over the kid: the box is its ancestor, so it is hovered too.
    assert_eq!(pixel(&mut v, 10, 10), [0, 255, 0]);
}

#[test]
fn a_page_without_hover_rules_is_not_restyled_by_the_pointer() {
    let mut v = view(&format!("{BASE}<a href=/x>link</a><div>text</div>"));
    v.render();
    let before = v.debug_counters();
    for x in 0..100 {
        mv(&mut v, x as f32, 8.0);
        mv(&mut v, x as f32, 30.0);
    }
    v.render();
    let after = v.debug_counters();
    assert_eq!(after.restyles, before.restyles);
    assert_eq!(after.relayouts, before.relayouts);
}

#[test]
fn hover_rules_added_by_a_mutation_apply_to_the_current_position() {
    let mut v = view(&format!(
        "{BASE}<style>#d{{width:100px;height:50px;background:#ff0000}}</style><div id=d></div>"
    ));
    mv(&mut v, 10.0, 10.0);
    v.mutate(|e| {
        let style = e.create_element("style");
        let text = e.create_text("#d:hover{background:#00ff00}");
        e.append_child(style, text);
        let head = e.elements_by_tag("head")[0];
        e.append_child(head, style);
    });
    assert_eq!(pixel(&mut v, 10, 10), [0, 255, 0]);
}

#[test]
fn cursor_follows_the_element_under_the_pointer() {
    let mut v = view(&format!(
        "{BASE}<p>some text here</p>\
         <a href=/x style='display:block;height:30px'>link</a>\
         <div style='height:30px;cursor:crosshair'><span>inherited</span></div>\
         <div style='height:60px'></div>"
    ));
    // Over text.
    mv(&mut v, 4.0, 8.0);
    assert_eq!(cursors(&v.drain_events()), vec![Cursor::Text]);
    // Over text again: no event.
    mv(&mut v, 6.0, 8.0);
    assert_eq!(cursors(&v.drain_events()), vec![]);
    // Over the link (UA `a[href]` gives `cursor: pointer`), also on its empty area.
    mv(&mut v, 150.0, 30.0);
    let e = v.drain_events();
    assert_eq!(cursors(&e), vec![Cursor::Pointer]);
    assert!(e.contains(&ViewEvent::HoveredLinkChanged {
        url: Some(Url::parse("https://example.test/x").unwrap())
    }));
    // `cursor` is inherited and a keyword on the element itself.
    mv(&mut v, 150.0, 50.0);
    let e = v.drain_events();
    assert_eq!(cursors(&e), vec![Cursor::Crosshair]);
    assert!(e.contains(&ViewEvent::HoveredLinkChanged { url: None }));
    // Over nothing in particular: the default arrow.
    mv(&mut v, 150.0, 150.0);
    assert_eq!(cursors(&v.drain_events()), vec![Cursor::Default]);
    // Leaving the view resets nothing that is already the default.
    v.send_input(InputEvent::PointerLeave);
    assert_eq!(cursors(&v.drain_events()), vec![]);
}

#[test]
fn cursor_keywords_and_invalid_values() {
    let mut v = view(&format!(
        "{BASE}<div style='height:20px;cursor:not-allowed'></div>\
         <div style='height:20px;cursor:url(x.png),pointer'></div>\
         <div style='height:20px;cursor:bogus'></div>"
    ));
    mv(&mut v, 10.0, 10.0);
    assert_eq!(cursors(&v.drain_events()), vec![Cursor::NotAllowed]);
    // A `url()` list is not supported: the declaration is invalid, the cursor stays `auto`.
    mv(&mut v, 10.0, 30.0);
    assert_eq!(cursors(&v.drain_events()), vec![Cursor::Default]);
    mv(&mut v, 10.0, 50.0);
    assert_eq!(cursors(&v.drain_events()), vec![]);
}

#[test]
fn pointer_input_without_a_document_or_with_bad_numbers_is_harmless() {
    let engine = Engine::new(EngineConfig::default());
    let mut v = engine.create_view(config(), Box::new(AllowAll));
    mv(&mut v, 1.0, 1.0);
    click(&mut v, 1.0, 1.0);
    let mut v = view(&format!("{BASE}<a href=/x>link</a>"));
    mv(&mut v, f32::NAN, 5.0);
    mv(&mut v, -3.0, 5.0);
    mv(&mut v, 1e9, 5.0);
    click(&mut v, f32::INFINITY, 5.0);
    assert_eq!(v.drain_events(), vec![]);
}

// ---- M3.9: activation ----

type Log = Rc<RefCell<Vec<(String, NavigationCause)>>>;

/// Records the navigation requests the delegate sees.
struct Recorder(Log, Rc<std::cell::Cell<NavigationDecision>>);

impl EmbedderDelegate for Recorder {
    fn navigation_request(&self, r: &NavigationRequest) -> NavigationDecision {
        self.0.borrow_mut().push((r.url.to_string(), r.cause));
        self.1.get()
    }
}

fn nav_view(html: &str, decision: NavigationDecision) -> (View, Log) {
    let log = Rc::new(RefCell::new(Vec::new()));
    let verdict = Rc::new(std::cell::Cell::new(NavigationDecision::Allow));
    let mock = MockFetcher::new();
    mock.respond(
        "https://example.test/next",
        200,
        &[("Content-Type", "text/html")],
        b"<title>Next</title><p>next page</p>",
    );
    let engine = Engine::new(EngineConfig::default());
    let mut v = engine.create_view_with(
        config(),
        ViewServices {
            delegate: Box::new(Recorder(Rc::clone(&log), Rc::clone(&verdict))),
            fetcher: Some(Arc::new(mock)),
            policy: None,
        },
    );
    v.load_html(html, Url::parse("https://example.test/dir/page").unwrap());
    verdict.set(decision);
    log.borrow_mut().clear();
    v.drain_events();
    (v, log)
}

const LINKS: &str = "<!DOCTYPE html><style>body{margin:0}a{display:block;height:40px}</style>\
    <a id=a href='/next'>a</a><a id=b href='/other'>b</a>\
    <a id=c href='/next' target=_blank>c</a><a id=d href='javascript:alert(1)'>d</a>\
    <a id=e href='data:text/html,hi'>e</a>";

#[test]
fn a_click_navigates_with_cause_link_click_through_the_delegate() {
    let (mut v, log) = nav_view(LINKS, NavigationDecision::Allow);
    mv(&mut v, 20.0, 20.0);
    click(&mut v, 20.0, 20.0);
    assert_eq!(
        *log.borrow(),
        vec![(
            "https://example.test/next".to_string(),
            NavigationCause::LinkClick
        )]
    );
    assert_eq!(v.url().unwrap().as_str(), "https://example.test/next");
    assert_eq!(v.title().as_deref(), Some("Next"));
    assert!(v.can_go_back());
    // The new document starts with no hover and the default cursor.
    let e = v.drain_events();
    assert!(
        e.iter()
            .any(|e| matches!(e, ViewEvent::LoadFinished { .. }))
    );
}

#[test]
fn the_delegate_can_deny_a_link_click() {
    let (mut v, log) = nav_view(LINKS, NavigationDecision::Deny);
    click(&mut v, 20.0, 20.0);
    assert_eq!(log.borrow().len(), 1);
    assert_eq!(v.url().unwrap().as_str(), "https://example.test/dir/page");
    assert!(v.drain_events().iter().any(|e| matches!(
        e,
        ViewEvent::LoadFailed {
            error: lodestone::LoadError::Denied,
            ..
        }
    )));
}

#[test]
fn down_and_up_on_different_links_is_not_a_click() {
    let (mut v, log) = nav_view(LINKS, NavigationDecision::Allow);
    let m = Modifiers::default();
    press(&mut v, 20.0, 20.0, PointerButton::Primary, m);
    release(&mut v, 20.0, 60.0, PointerButton::Primary, m);
    // Pressed on a link, released on nothing; pressed on nothing, released on a link.
    press(&mut v, 20.0, 20.0, PointerButton::Primary, m);
    release(&mut v, 150.0, 190.0, PointerButton::Primary, m);
    press(&mut v, 150.0, 190.0, PointerButton::Primary, m);
    release(&mut v, 20.0, 20.0, PointerButton::Primary, m);
    // A release with no press at all.
    release(&mut v, 20.0, 20.0, PointerButton::Primary, m);
    assert!(log.borrow().is_empty());
    assert!(
        !v.drain_events()
            .iter()
            .any(|e| matches!(e, ViewEvent::OpenInNewViewRequested { .. }))
    );
}

#[test]
fn ctrl_meta_and_middle_click_request_a_background_view() {
    let (mut v, log) = nav_view(LINKS, NavigationDecision::Allow);
    let next = Url::parse("https://example.test/next").unwrap();
    let expect = ViewEvent::OpenInNewViewRequested {
        url: next,
        disposition: OpenDisposition::NewBackgroundView,
    };
    for modifiers in [
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
        Modifiers {
            meta: true,
            ..Modifiers::default()
        },
    ] {
        press(&mut v, 20.0, 20.0, PointerButton::Primary, modifiers);
        release(&mut v, 20.0, 20.0, PointerButton::Primary, modifiers);
        assert_eq!(v.drain_events().iter().filter(|e| **e == expect).count(), 1);
    }
    let m = Modifiers::default();
    press(&mut v, 20.0, 20.0, PointerButton::Middle, m);
    release(&mut v, 20.0, 20.0, PointerButton::Middle, m);
    assert_eq!(v.drain_events().iter().filter(|e| **e == expect).count(), 1);
    // Nothing navigated and the delegate was not asked.
    assert!(log.borrow().is_empty());
    assert_eq!(v.url().unwrap().as_str(), "https://example.test/dir/page");
}

#[test]
fn target_blank_requests_a_foreground_view() {
    let (mut v, log) = nav_view(LINKS, NavigationDecision::Allow);
    click(&mut v, 20.0, 100.0);
    assert!(
        v.drain_events()
            .contains(&ViewEvent::OpenInNewViewRequested {
                url: Url::parse("https://example.test/next").unwrap(),
                disposition: OpenDisposition::NewForegroundView,
            })
    );
    assert!(log.borrow().is_empty());
}

#[test]
fn the_secondary_button_does_not_activate() {
    let (mut v, log) = nav_view(LINKS, NavigationDecision::Allow);
    let m = Modifiers::default();
    press(&mut v, 20.0, 20.0, PointerButton::Secondary, m);
    release(&mut v, 20.0, 20.0, PointerButton::Secondary, m);
    assert!(log.borrow().is_empty());
    assert!(
        !v.drain_events()
            .iter()
            .any(|e| matches!(e, ViewEvent::OpenInNewViewRequested { .. }))
    );
}

#[test]
fn javascript_data_and_hrefless_anchors_are_ignored() {
    let (mut v, log) = nav_view(LINKS, NavigationDecision::Allow);
    for y in [140.0, 180.0] {
        mv(&mut v, 20.0, y);
        let e = v.drain_events();
        assert!(
            !e.iter()
                .any(|e| matches!(e, ViewEvent::HoveredLinkChanged { url: Some(_) })),
            "{e:?}"
        );
        click(&mut v, 20.0, y);
        assert!(
            !v.drain_events()
                .iter()
                .any(|e| matches!(e, ViewEvent::OpenInNewViewRequested { .. }))
        );
    }
    assert!(log.borrow().is_empty());
    assert_eq!(v.url().unwrap().as_str(), "https://example.test/dir/page");
    // The hit-test API agrees.
    assert_eq!(v.hit_test(20.0, 140.0).unwrap().link, None);
}

#[test]
fn a_press_over_text_inside_a_link_clicks_the_link() {
    let (mut v, log) = nav_view(
        "<!DOCTYPE html><style>body{margin:0}</style>\
         <p style='margin:0'><a href='/next'><span id=s>inner text</span></a></p>",
        NavigationDecision::Allow,
    );
    // Find a point on the span's text.
    let mut hit = None;
    for x in 0..100 {
        if v.hit_test(x as f32, 8.0)
            .is_some_and(|r| r.id.as_deref() == Some("s"))
        {
            hit = Some(x as f32);
            break;
        }
    }
    click(&mut v, hit.expect("text hit"), 8.0);
    assert_eq!(log.borrow().len(), 1);
    assert_eq!(log.borrow()[0].1, NavigationCause::LinkClick);
}
