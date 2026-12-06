//! `cursor`, `pointer-events`, `:hover`, `:active`, `:link` / `:any-link` and the document's
//! interaction state.

use lode_css::*;
use lode_dom::{Attribute, Document, Mutation, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// html > body > (a[href] > span, a, div).
struct Page {
    doc: Document,
    body: NodeId,
    link: NodeId,
    span: NodeId,
    anchor: NodeId,
    div: NodeId,
}

fn page() -> Page {
    let mut doc = Document::new();
    let root = doc.root();
    let html = el(&mut doc, root, "html", &[]);
    let body = el(&mut doc, html, "body", &[]);
    let link = el(&mut doc, body, "a", &[("href", "/x")]);
    let span = el(&mut doc, link, "span", &[]);
    let anchor = el(&mut doc, body, "a", &[("name", "n")]);
    let div = el(&mut doc, body, "div", &[("style", "cursor: crosshair")]);
    Page {
        doc,
        body,
        link,
        span,
        anchor,
        div,
    }
}

fn styles(d: &Document, css: &str) -> StyledDocument {
    let s = parse_stylesheet(css, Origin::Author);
    compute_styles(d, &[user_agent_stylesheet(), &s])
}

fn color(st: &StyledDocument, n: NodeId) -> Color {
    st.get(n).unwrap().background_color
}

#[test]
fn cursor_and_pointer_events_parse_inherit_and_reject_invalid() {
    let p = page();
    let st = styles(&p.doc, "");
    // The user-agent sheet gives links a pointer; it is inherited.
    assert_eq!(st.get(p.link).unwrap().cursor, Cursor::Pointer);
    assert_eq!(st.get(p.span).unwrap().cursor, Cursor::Pointer);
    assert_eq!(st.get(p.anchor).unwrap().cursor, Cursor::Auto);
    assert_eq!(st.get(p.div).unwrap().cursor, Cursor::Crosshair);
    assert_eq!(st.get(p.link).unwrap().pointer_events, PointerEvents::Auto);

    let st = styles(
        &p.doc,
        "body{pointer-events:none;cursor:grab} span{pointer-events:auto;cursor:inherit} \
         div{cursor:url(a.png),pointer;pointer-events:visiblePainted}",
    );
    assert_eq!(st.get(p.body).unwrap().pointer_events, PointerEvents::None);
    assert_eq!(
        st.get(p.anchor).unwrap().pointer_events,
        PointerEvents::None
    );
    assert_eq!(st.get(p.span).unwrap().pointer_events, PointerEvents::Auto);
    // `a[href]`'s `cursor: pointer` has the same origin and more specificity than `body`.
    assert_eq!(st.get(p.link).unwrap().cursor, Cursor::Pointer);
    assert_eq!(st.get(p.anchor).unwrap().cursor, Cursor::Grab);
    // The invalid `cursor` (a url list) and `pointer-events` (an SVG keyword) are dropped: the
    // inline `crosshair` stays, and the inherited `none` stays.
    assert_eq!(st.get(p.div).unwrap().cursor, Cursor::Crosshair);
    assert_eq!(st.get(p.div).unwrap().pointer_events, PointerEvents::None);

    for bad in [
        "cursor: 3px",
        "cursor: pointer pointer",
        "cursor:",
        "cursor: Bogus",
    ] {
        let st = styles(&p.doc, &format!("a{{{bad}}}"));
        assert_eq!(st.get(p.anchor).unwrap().cursor, Cursor::Auto, "{bad}");
    }
    let st = styles(&p.doc, "a{cursor: POINTER}");
    assert_eq!(st.get(p.anchor).unwrap().cursor, Cursor::Pointer);
}

#[test]
fn link_matches_anchors_with_href_only() {
    let p = page();
    for sel in ["a:link", "a:any-link", ":link"] {
        let st = styles(&p.doc, &format!("{sel}{{background-color:#ff0000}}"));
        assert_eq!(color(&st, p.link), Color::rgb(255, 0, 0), "{sel}");
        assert_ne!(color(&st, p.anchor), Color::rgb(255, 0, 0), "{sel}");
        assert_ne!(color(&st, p.div), Color::rgb(255, 0, 0), "{sel}");
    }
}

#[test]
fn hover_and_active_follow_the_document_state_and_its_ancestors() {
    let mut p = page();
    let css = "a:hover{background-color:#00ff00} body:active{background-color:#0000ff} \
               a:hover>span{background-color:#ff0000}";
    let none = Color::rgb(0, 255, 0);
    assert_ne!(color(&styles(&p.doc, css), p.link), none);

    // Hovering the span hovers its parent link too.
    assert!(p.doc.set_hover(Some(p.span)));
    assert!(!p.doc.set_hover(Some(p.span)), "unchanged");
    let st = styles(&p.doc, css);
    assert_eq!(color(&st, p.link), none);
    assert_eq!(color(&st, p.span), Color::rgb(255, 0, 0));
    assert_ne!(color(&st, p.anchor), none);

    assert!(p.doc.set_hover(Some(p.div)));
    assert_ne!(color(&styles(&p.doc, css), p.link), none);

    assert!(p.doc.set_active(Some(p.div)));
    let st = styles(&p.doc, css);
    assert_eq!(color(&st, p.body), Color::rgb(0, 0, 255));
    assert_eq!(color(&st, p.link), Color::TRANSPARENT);
}

#[test]
fn state_changes_are_logged_for_the_elements_whose_state_changed() {
    let mut p = page();
    p.doc.enable_mutation_log();
    p.doc.set_hover(Some(p.span));
    let b = p.doc.take_mutations();
    let nodes: Vec<NodeId> = b
        .records
        .iter()
        .map(|m| match m {
            Mutation::State { node } => *node,
            other => panic!("{other:?}"),
        })
        .collect();
    // span, its link, body, html and the document node entered the chain.
    assert_eq!(nodes.len(), 5, "{nodes:?}");
    assert!(nodes.contains(&p.span) && nodes.contains(&p.link) && nodes.contains(&p.body));
    // Moving to a sibling: only the nodes that differ.
    p.doc.set_hover(Some(p.anchor));
    let b = p.doc.take_mutations();
    assert_eq!(b.records.len(), 3, "{:?}", b.records); // span, link out; anchor in
    p.doc.set_hover(None);
    assert_eq!(p.doc.take_mutations().records.len(), 4);
    assert!(!p.doc.set_hover(None));
    assert!(!p.doc.has_pending_mutations());
}

#[test]
fn stylesheets_report_whether_they_use_the_pointer() {
    let uses = |css: &str| parse_stylesheet(css, Origin::Author).uses_pointer_state();
    assert!(uses("a:hover{color:red}"));
    assert!(uses("div:active{color:red}"));
    assert!(uses("p:is(.x, a:hover){color:red}"));
    assert!(uses("p:not(:hover){color:red}"));
    assert!(uses("div:has(a:hover){color:red}"));
    assert!(uses("@media screen{a:hover{color:red}}"));
    assert!(!uses("a:link{color:red} a{color:blue} .hover{color:red}"));
    assert!(!uses(""));
    // Specificity counts a state pseudo-class like any other.
    let st = {
        let mut p = page();
        p.doc.set_hover(Some(p.link));
        styles(
            &p.doc,
            "a:hover{background-color:#00ff00} a{background-color:#ff0000}",
        )
        .get(p.link)
        .unwrap()
        .background_color
    };
    assert_eq!(st, Color::rgb(0, 255, 0), "(0,1,1) beats a later (0,0,1)");
}
