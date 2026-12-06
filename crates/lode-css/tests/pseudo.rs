//! `::before` / `::after` and `content` through the cascade.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// html > body. Returns (doc, body).
fn skeleton() -> (Document, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    (d, body)
}

fn author(css: &str) -> Stylesheet {
    parse_stylesheet(css, Origin::Author)
}

fn only(d: &Document, css: &str) -> StyledDocument {
    let s = author(css);
    compute_styles(d, &[&s])
}

fn px(v: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::Px(v)
}

/// The text of a `content` made of strings only.
fn text(items: &Option<std::sync::Arc<[ContentItem]>>) -> Option<String> {
    items.as_ref().map(|c| {
        c.iter()
            .map(|i| match i {
                ContentItem::Text(t) => t.to_string(),
                other => panic!("not a string item: {other:?}"),
            })
            .collect()
    })
}

fn content_of(css: &str, which: PseudoElement) -> Option<String> {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[("class", "x")]);
    let st = only(&d, css);
    st.pseudo(p, which).and_then(|s| text(&s.content))
}

#[test]
fn pseudo_element_boxes_need_a_string_content() {
    let b = PseudoElement::Before;
    assert_eq!(
        content_of("p::before { content: 'a' }", b).as_deref(),
        Some("a")
    );
    assert_eq!(
        content_of("p::before { content: '' }", b).as_deref(),
        Some("")
    );
    assert_eq!(
        content_of("p:before { content: \"x\" }", b).as_deref(),
        Some("x")
    );
    // Strings concatenate; CSS escapes are decoded by the tokenizer.
    assert_eq!(
        content_of("p::before { content: 'a' \"b\"'\\41 \\\\' }", b).as_deref(),
        Some("abA\\")
    );
    // No `content`, `normal` and `none` generate nothing.
    assert_eq!(content_of("p::before { color: red }", b), None);
    assert_eq!(content_of("p::before { content: normal }", b), None);
    assert_eq!(content_of("p::before { content: NONE }", b), None);
    assert_eq!(
        content_of("p::before { content: 'a'; content: none }", b),
        None
    );
    // `display: none` generates nothing either.
    assert_eq!(
        content_of("p::before { content: 'a'; display: none }", b),
        None
    );
    // The element itself is not affected, and `content` on it has no effect on its box.
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let st = only(&d, "p { content: 'zz' } p::after { content: 'q' }");
    assert!(st.pseudo(p, PseudoElement::Before).is_none());
    assert_eq!(
        text(&st.pseudo(p, PseudoElement::After).unwrap().content).as_deref(),
        Some("q")
    );
}

#[test]
fn invalid_content_values_drop_the_declaration() {
    let b = PseudoElement::Before;
    for bad in [
        "counter()",
        "counter(n, upper-greek)",
        "counter(n, decimal, x)",
        "counter(none)",
        "counters(n)",
        "counters(n, 5)",
        "counters(n, '.', nope)",
        "attr()",
        "attr(title, 'x')",
        "attr(title string)",
        "attr(title, string)",
        "attr(ns|title)",
        "url(x.png)",
        "url('x.png')",
        "linear-gradient(red, blue)",
        "open-quotes",
        "'a' none",
        "none 'a'",
        "normal normal",
        "a",
        "1",
        "'a', 'b'",
    ] {
        let css = format!("p::before {{ content: 'ok'; content: {bad} }}");
        // The invalid declaration is dropped, so the earlier valid one stays.
        assert_eq!(content_of(&css, b).as_deref(), Some("ok"), "{bad}");
    }
    let s = author("p::before { content: ; content: counter(a, nope) }");
    assert_eq!(s.diagnostics().len(), 2, "{:?}", s.diagnostics());
}

#[test]
fn pseudo_elements_inherit_from_their_element() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[("class", "x")]);
    let st = only(
        &d,
        "p { color: #123456; font-size: 20px; width: 50px; border: 1px solid red } \
         p::before { content: 'a' } p::after { content: 'b'; font-size: 10px; color: #654321 }",
    );
    let e = st.get(p).unwrap();
    let b = st.pseudo(p, PseudoElement::Before).unwrap();
    // Inherited properties come from the element, the others are initial.
    assert_eq!(b.color, Color::rgb(0x12, 0x34, 0x56));
    assert_eq!(b.font_size, 20.0);
    assert_eq!(b.width, LengthPercentageAuto::Auto);
    assert_eq!(b.border_width.top, 0.0);
    assert_eq!(b.display, Display::Inline);
    let a = st.pseudo(p, PseudoElement::After).unwrap();
    assert_eq!(a.color, Color::rgb(0x65, 0x43, 0x21));
    assert_eq!(a.font_size, 10.0);
    // `content` is not inherited.
    assert_eq!(e.content, None);
}

#[test]
fn pseudo_element_cascade_and_specificity() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[("class", "x")]);
    let st = only(
        &d,
        "p::before { content: 'a'; color: #010101 } \
         .x::before { color: #020202 } \
         p.x:before { color: #030303 } \
         p::before { color: #040404 } \
         p::before { color: #050505 !important } \
         p { color: #060606 } \
         p::after { content: 'z' } .none::after { content: 'no' }",
    );
    let b = st.pseudo(p, PseudoElement::Before).unwrap();
    assert_eq!(b.color, Color::rgb(5, 5, 5));
    // `p::before` does not style the element; its `color` rule is the element's.
    assert_eq!(st.get(p).unwrap().color, Color::rgb(6, 6, 6));
    assert_eq!(
        text(&st.pseudo(p, PseudoElement::After).unwrap().content).as_deref(),
        Some("z")
    );
    // Specificity decides between pseudo-element rules (class beats type).
    let st = only(
        &d,
        "p.x::before { content: 'a'; color: #010101 } .x::before { color: #020202 } \
         p::before { color: #030303 }",
    );
    assert_eq!(
        st.pseudo(p, PseudoElement::Before).unwrap().color,
        Color::rgb(1, 1, 1)
    );
}

#[test]
fn pseudo_element_selectors_use_the_originating_elements_context() {
    let (mut d, body) = skeleton();
    let div = el(&mut d, body, "div", &[("id", "a")]);
    let p1 = el(&mut d, div, "p", &[]);
    let p2 = el(&mut d, div, "p", &[]);
    let st = only(
        &d,
        "#a > p:first-child::before { content: 'f' } div p + p:after { content: 'l' }",
    );
    assert!(st.pseudo(p1, PseudoElement::Before).is_some());
    assert!(st.pseudo(p1, PseudoElement::After).is_none());
    assert!(st.pseudo(p2, PseudoElement::Before).is_none());
    assert!(st.pseudo(p2, PseudoElement::After).is_some());
    assert!(st.pseudo(div, PseudoElement::Before).is_none());
}

#[test]
fn pseudo_element_selectors_do_not_style_elements() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let st = only(&d, "p::before { width: 7px } ::after { height: 8px }");
    let e = st.get(p).unwrap();
    assert_eq!(e.width, LengthPercentageAuto::Auto);
    assert_eq!(e.height, LengthPercentageAuto::Auto);
}

#[test]
fn unsupported_pseudo_element_rules_are_dropped() {
    let s = author(
        "p::first-line { color: red } p::before b { color: red } p::before { content: 'a' }",
    );
    assert_eq!(s.rule_count(), 1);
    assert_eq!(s.diagnostics().len(), 2, "{:?}", s.diagnostics());
}

#[test]
fn content_strings_are_capped_and_cut_at_a_character_boundary() {
    let long = "é".repeat(MAX_CONTENT_BYTES);
    let text = content_of(
        &format!("p::before {{ content: '{long}' 'tail' }}"),
        PseudoElement::Before,
    )
    .unwrap();
    assert_eq!(text.len(), MAX_CONTENT_BYTES);
    assert!(text.chars().all(|c| c == 'é'));
    // The document-wide budget: pseudo-elements past it generate no box.
    let (mut d, body) = skeleton();
    let text = "a".repeat(MAX_CONTENT_BYTES - 1);
    let ps: Vec<NodeId> = (0..80).map(|_| el(&mut d, body, "p", &[])).collect();
    let st = only(&d, &format!("p::before {{ content: '{text}' }}"));
    let n = ps
        .iter()
        .filter(|&&p| st.pseudo(p, PseudoElement::Before).is_some())
        .count();
    assert_eq!(n, (4 << 20) / (MAX_CONTENT_BYTES - 1));
    assert!(n < 80);
}

#[test]
fn content_with_var_and_custom_properties_on_the_pseudo_element() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let st = only(
        &d,
        "p { --s: 'hi' } p::before { content: var(--s) ' there'; --c: #0a0b0c; color: var(--c) } \
         p::after { content: var(--missing) }",
    );
    let b = st.pseudo(p, PseudoElement::Before).unwrap();
    assert_eq!(text(&b.content).as_deref(), Some("hi there"));
    assert_eq!(b.color, Color::rgb(10, 11, 12));
    assert!(st.pseudo(p, PseudoElement::After).is_none());
}

#[test]
fn supports_selector_accepts_the_generated_content_pseudo_elements() {
    let s = author(
        "@supports selector(::before) { p { width: 1px } } \
         @supports selector(a::after) { p { height: 2px } } \
         @supports selector(p:before) { p { margin-top: 3px } } \
         @supports selector(::first-line) { p { margin-left: 9px } } \
         @supports selector(a::before b) { p { margin-right: 9px } }",
    );
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let st = compute_styles(&d, &[&s]);
    let c = st.get(p).unwrap();
    assert_eq!(c.width, px(1.0));
    assert_eq!(c.height, px(2.0));
    assert_eq!(c.margin.top, px(3.0));
    assert_eq!(c.margin.left, px(0.0));
    assert_eq!(c.margin.right, px(0.0));
}
