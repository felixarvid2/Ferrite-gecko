//! `::first-line` through the cascade: which properties apply, how elements on the first line
//! derive their style, and the caps.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn skeleton() -> (Document, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    (d, body)
}

fn styles(d: &Document, css: &str) -> StyledDocument {
    let s = parse_stylesheet(css, Origin::Author);
    compute_styles(d, &[user_agent_stylesheet(), &s])
}

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const GREEN: Color = Color {
    r: 0,
    g: 128,
    b: 0,
    a: 255,
};

#[test]
fn a_block_with_a_rule_has_a_first_line_style() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let q = el(&mut d, body, "p", &[("class", "other")]);
    let st = styles(
        &d,
        "p:not(.other)::first-line { color: red; font-size: 30px }",
    );
    assert!(st.has_first_line(p));
    let fl = st.first_line(p).unwrap();
    assert_eq!((fl.color, fl.font_size), (RED, 30.0));
    // The element's own style is not changed.
    assert_eq!(st.get(p).unwrap().color, Color::BLACK);
    assert!(!st.has_first_line(q));
    assert!(st.first_line(q).is_none());
    assert!(st.any_first_line());
}

#[test]
fn no_rule_no_style() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    el(&mut d, p, "span", &[]);
    let st = styles(&d, "p { color: red }");
    assert!(!st.any_first_line());
    assert!(st.first_line(p).is_none());
}

#[test]
fn only_the_allowed_properties_apply() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let st = styles(
        &d,
        "p::first-line { margin-left: 9px; padding-top: 4px; width: 50px; display: block; \
         float: right; white-space: pre; text-align: right; border-top: 3px solid red; \
         text-indent: 9px; vertical-align: top; background-image: linear-gradient(red, blue); \
         color: red; background-color: green }",
    );
    let fl = st.first_line(p).unwrap();
    // The other properties are not set by the rules: they have their initial values.
    let plain = &ComputedStyle::default();
    assert_eq!(fl.color, RED);
    assert_eq!(fl.background_color, GREEN);
    assert_eq!(fl.margin, plain.margin);
    assert_eq!(fl.padding, plain.padding);
    assert_eq!(fl.width, plain.width);
    assert_eq!(fl.float, plain.float);
    assert_eq!(fl.white_space_collapse, plain.white_space_collapse);
    assert_eq!(fl.text_align, plain.text_align);
    assert_eq!(fl.border_width, plain.border_width);
    assert_eq!(fl.vertical_align, plain.vertical_align);
    assert_eq!(fl.background_image, plain.background_image);
}

#[test]
fn inline_elements_derive_from_the_first_line_and_their_own_declarations_win() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let plain = el(&mut d, p, "span", &[]);
    let own = el(&mut d, p, "span", &[("class", "own")]);
    let same = el(&mut d, p, "span", &[("class", "same")]);
    let rel = el(&mut d, p, "span", &[("class", "rel")]);
    let st = styles(
        &d,
        "p::first-line { color: red; font-size: 20px } .own { color: green } \
         .same { color: black } .rel { font-size: 2em }",
    );
    assert_eq!(st.first_line(plain).unwrap().color, RED);
    assert_eq!(st.first_line(own).unwrap().color, GREEN);
    // Declared, even though it equals the inherited value without the first line.
    assert_eq!(st.first_line(same).unwrap().color, Color::BLACK);
    assert_eq!(st.first_line(plain).unwrap().font_size, 20.0);
    assert_eq!(st.first_line(rel).unwrap().font_size, 40.0);
    // The elements' normal styles are unchanged.
    assert_eq!(st.get(plain).unwrap().color, Color::BLACK);
    assert_eq!(st.get(rel).unwrap().font_size, 32.0);
}

#[test]
fn nested_blocks_that_continue_the_first_line_get_a_style() {
    let (mut d, body) = skeleton();
    let outer = el(&mut d, body, "div", &[("id", "o")]);
    let inner = el(&mut d, outer, "div", &[]);
    let span = el(&mut d, inner, "span", &[]);
    let floated = el(&mut d, outer, "div", &[("style", "float:left")]);
    let ib = el(&mut d, outer, "div", &[("style", "display:inline-block")]);
    let inside_ib = el(&mut d, ib, "b", &[]);
    let st = styles(&d, "#o::first-line { color: red }");
    assert_eq!(st.first_line(inner).unwrap().color, RED);
    assert_eq!(st.first_line(span).unwrap().color, RED);
    assert!(!st.has_first_line(inner));
    assert!(st.first_line(floated).is_none());
    assert!(st.first_line(ib).is_none());
    assert!(st.first_line(inside_ib).is_none());
}

#[test]
fn only_block_containers_have_a_first_line() {
    let (mut d, body) = skeleton();
    let s = el(&mut d, body, "span", &[]);
    let li = el(&mut d, body, "li", &[]);
    let st = styles(&d, "span::first-line, li::first-line { color: red }");
    assert!(!st.has_first_line(s));
    assert!(st.has_first_line(li));
}

#[test]
fn generated_boxes_get_a_first_line_style() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let st = styles(
        &d,
        "p::first-line { color: red } p::before { content: 'a' } p::after { content: 'b'; color: green }",
    );
    let b = st.first_line_pseudo(p, PseudoElement::Before).unwrap();
    assert_eq!(b.color, RED);
    let a = st.first_line_pseudo(p, PseudoElement::After).unwrap();
    assert_eq!(a.color, GREEN);
}

#[test]
fn the_first_letter_inherits_from_the_first_line() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let st = styles(
        &d,
        "p::first-line { font-size: 20px } p::first-letter { font-size: 200% }",
    );
    let line = st.first_line(p).unwrap();
    let off_line = st
        .first_letter_style(p, st.get(p).unwrap())
        .unwrap()
        .font_size;
    let on_line = st
        .first_letter_style_in_first_line(p, line)
        .unwrap()
        .font_size;
    assert_eq!(off_line, 32.0);
    assert_eq!(on_line, 40.0);
}

#[test]
fn specificity_and_order_decide_between_first_line_rules() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[("id", "x")]);
    let st = styles(
        &d,
        "#x::first-line { color: red } p::first-line { color: green } p::first-line { font-size: 30px }",
    );
    let fl = st.first_line(p).unwrap();
    assert_eq!((fl.color, fl.font_size), (RED, 30.0));
}

#[test]
fn the_number_of_first_line_styles_is_capped_per_block_and_overall() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let spans: Vec<NodeId> = (0..3000).map(|_| el(&mut d, p, "span", &[])).collect();
    let st = styles(&d, "p::first-line { color: red }");
    let with = spans
        .iter()
        .filter(|s| st.first_line(**s).is_some())
        .count();
    // The block itself counts too; the first elements of the subtree get styles.
    assert!(with > 500 && with < 3000, "{with}");
    assert!(st.first_line(spans[0]).is_some());
    assert!(st.first_line(spans[2999]).is_none());

    // Many blocks with rules: the overall cap keeps the work bounded and nothing panics.
    let (mut d, body) = skeleton();
    let blocks: Vec<NodeId> = (0..20_000).map(|_| el(&mut d, body, "p", &[])).collect();
    let st = styles(&d, "p::first-line { color: red }");
    let n = blocks.iter().filter(|b| st.has_first_line(**b)).count();
    assert!(n > 10_000 && n < 20_000, "{n}");
    assert!(st.has_first_line(blocks[0]));
}
