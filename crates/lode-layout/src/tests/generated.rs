//! Generated content: `::before` / `::after` boxes in box generation and layout.

use std::sync::Arc;

use lode_css::{Color, ComputedStyle, ContentItem, Display, LengthPercentage as LP, PseudoElement};

use super::*;

fn gen_style(display: Display, text: &str) -> ComputedStyle {
    ComputedStyle {
        display,
        content: Some(Arc::from([ContentItem::Text(Arc::from(text))])),
        ..ComputedStyle::default()
    }
}

fn with(d: &mut Doc, el: NodeId, which: PseudoElement, style: ComputedStyle) {
    d.styles.set_pseudo(el, which, style);
}

#[test]
fn inline_generated_text_surrounds_the_content() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "mid");
    with(
        &mut d,
        p,
        PseudoElement::Before,
        gen_style(Display::Inline, "A"),
    );
    with(
        &mut d,
        p,
        PseudoElement::After,
        gen_style(Display::Inline, "Z"),
    );
    let t = d.layout();
    let pb = get(&t, p);
    assert_eq!(line_texts(pb), ["AmidZ"]);
    let frags = &pb.lines[0].fragments;
    assert_eq!(frags.len(), 3);
    // Generated fragments name the originating element as their node.
    assert_eq!(frags[0].node, p);
    assert_eq!(frags[2].node, p);
    assert!(approx(frags[1].origin.x, 8.0));
    assert!(approx(frags[2].origin.x, 32.0));
}

#[test]
fn generated_boxes_are_the_first_and_last_children() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "t1");
    let span = d.el(p, "span", inline());
    d.text(span, "s");
    d.text(p, "t2");
    with(
        &mut d,
        p,
        PseudoElement::Before,
        gen_style(Display::Inline, "<"),
    );
    with(
        &mut d,
        p,
        PseudoElement::After,
        gen_style(Display::Inline, ">"),
    );
    // A pseudo-element of the inline child is inside it.
    with(
        &mut d,
        span,
        PseudoElement::Before,
        gen_style(Display::Inline, "["),
    );
    with(
        &mut d,
        span,
        PseudoElement::After,
        gen_style(Display::Inline, "]"),
    );
    let t = d.layout();
    assert_eq!(line_texts(get(&t, p)), ["<t1[s]t2>"]);
}

#[test]
fn block_generated_boxes_stack_with_the_content() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "mid");
    let mut before = gen_style(Display::Block, "H");
    before.background_color = Color::rgb(1, 2, 3);
    with(&mut d, p, PseudoElement::Before, before);
    with(
        &mut d,
        p,
        PseudoElement::After,
        gen_style(Display::Block, "F"),
    );
    let t = d.layout();
    let pb = get(&t, p);
    let kinds: Vec<_> = pb.children.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        [BoxKind::Block, BoxKind::AnonymousBlock, BoxKind::Block]
    );
    assert_eq!(pb.children[0].node, None);
    assert_eq!(pb.children[0].style.background_color, Color::rgb(1, 2, 3));
    assert_eq!(line_texts(&pb.children[0]), ["H"]);
    assert_eq!(line_texts(&pb.children[1]), ["mid"]);
    assert_eq!(line_texts(&pb.children[2]), ["F"]);
    let ys: Vec<f32> = pb.children.iter().map(|c| c.dimensions.content.y).collect();
    assert!(ys[0] < ys[1] && ys[1] < ys[2], "{ys:?}");
    assert!(approx(pb.dimensions.content.height, 3.0 * 19.2));
}

#[test]
fn block_generated_box_takes_its_own_box_properties() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    let mut before = gen_style(Display::Block, "");
    before.height = LPA::Px(10.0);
    before.padding.top = LP::Px(5.0);
    before.margin.bottom = LPA::Px(7.0);
    with(&mut d, p, PseudoElement::Before, before);
    d.text(p, "x");
    let t = d.layout();
    let pb = get(&t, p);
    // An empty string still generates a box.
    assert_eq!(pb.children.len(), 2);
    let g = &pb.children[0];
    assert!(approx(g.dimensions.content.height, 10.0));
    assert!(approx(g.dimensions.padding.top, 5.0));
    assert!(approx(g.dimensions.margin.bottom, 7.0));
    assert!(g.lines.is_empty());
    assert!(approx(pb.children[1].dimensions.content.y, {
        let m = g.dimensions.margin_box();
        m.y + m.height
    }));
}

#[test]
fn empty_inline_string_generates_no_text_but_may_paint_a_box() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "ab");
    with(
        &mut d,
        p,
        PseudoElement::Before,
        gen_style(Display::Inline, ""),
    );
    let t = d.layout();
    let pb = get(&t, p);
    assert_eq!(line_texts(pb), ["ab"]);
    assert!(pb.lines[0].inline_boxes.is_empty());

    // With padding and a background it takes space and paints.
    let mut s = gen_style(Display::Inline, "");
    s.padding.left = LP::Px(6.0);
    s.padding.right = LP::Px(4.0);
    s.background_color = Color::rgb(9, 9, 9);
    with(&mut d, p, PseudoElement::Before, s);
    let t = d.layout();
    let pb = get(&t, p);
    assert_eq!(pb.lines[0].inline_boxes.len(), 1);
    assert_eq!(pb.lines[0].inline_boxes[0].node, p);
    assert!(approx(pb.lines[0].fragments[0].origin.x, 10.0));
}

#[test]
fn inline_generated_box_with_background_gets_an_inline_box() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "x");
    let mut s = gen_style(Display::Inline, "ab");
    s.background_color = Color::rgb(0, 200, 0);
    s.padding.left = LP::Px(3.0);
    s.padding.right = LP::Px(3.0);
    with(&mut d, p, PseudoElement::After, s);
    let t = d.layout();
    let line = &get(&t, p).lines[0];
    assert_eq!(line.inline_boxes.len(), 1);
    let r = line.inline_boxes[0].rect;
    // "x" is 8px; the box starts after it and spans padding + 2 characters + padding.
    assert!(approx(r.x, 8.0), "{r:?}");
    assert!(approx(r.width, 3.0 + 16.0 + 3.0), "{r:?}");
}

#[test]
fn inline_block_generated_box_is_atomic() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "x");
    let mut s = gen_style(Display::InlineBlock, "ab");
    s.width = LPA::Px(50.0);
    with(&mut d, p, PseudoElement::After, s);
    let t = d.layout();
    let line = &get(&t, p).lines[0];
    assert_eq!(line.atomics.len(), 1);
    let a = &line.atomics[0].layout;
    assert!(approx(a.dimensions.content.width, 50.0));
    assert!(approx(a.dimensions.content.x, 8.0));
    assert_eq!(line_texts(a), ["ab"]);
}

#[test]
fn display_none_generates_nothing() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "x");
    with(
        &mut d,
        p,
        PseudoElement::Before,
        gen_style(Display::None, "no"),
    );
    let t = d.layout();
    assert_eq!(line_texts(get(&t, p)), ["x"]);
    // Without content (`normal` / `none`) there is no box either.
    let mut s = gen_style(Display::Block, "");
    s.content = None;
    with(&mut d, p, PseudoElement::After, s);
    let t = d.layout();
    assert_eq!(get(&t, p).children.len(), 0);
}

#[test]
fn generated_text_collapses_white_space_with_its_neighbours() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "  b  ");
    with(
        &mut d,
        p,
        PseudoElement::Before,
        gen_style(Display::Inline, "a  "),
    );
    with(
        &mut d,
        p,
        PseudoElement::After,
        gen_style(Display::Inline, "  c"),
    );
    let t = d.layout();
    assert_eq!(line_texts(get(&t, p)), ["a b c"]);
}

#[test]
fn generated_text_of_a_white_space_only_string_does_not_make_an_anonymous_block() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.el(p, "div", sized(5.0));
    with(
        &mut d,
        p,
        PseudoElement::Before,
        gen_style(Display::Inline, " "),
    );
    let t = d.layout();
    let kinds: Vec<_> = get(&t, p).children.iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [BoxKind::Block]);
}

#[test]
fn generated_text_inherits_the_elements_text_style() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "x");
    let mut s = gen_style(Display::Inline, "g");
    s.font_size = 32.0;
    s.color = Color::rgb(7, 8, 9);
    with(&mut d, p, PseudoElement::Before, s);
    let t = d.layout();
    let f = &get(&t, p).lines[0].fragments[0];
    assert_eq!(f.font_size, 32.0);
    assert_eq!(f.color, Color::rgb(7, 8, 9));
}

#[test]
fn br_has_no_generated_boxes() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "a");
    let br = d.el(p, "br", inline());
    d.text(p, "b");
    with(
        &mut d,
        br,
        PseudoElement::Before,
        gen_style(Display::Inline, "X"),
    );
    with(
        &mut d,
        br,
        PseudoElement::After,
        gen_style(Display::Inline, "Y"),
    );
    let t = d.layout();
    assert_eq!(line_texts(get(&t, p)), ["a", "b"]);
}

#[test]
fn inline_run_pseudo_elements_of_a_hoisted_block() {
    // A block inside an inline element splits the run; the generated text stays in order.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let span = d.el(body, "span", inline());
    d.text(span, "one");
    d.el(span, "div", sized(10.0));
    d.text(span, "two");
    with(
        &mut d,
        span,
        PseudoElement::Before,
        gen_style(Display::Inline, "<"),
    );
    with(
        &mut d,
        span,
        PseudoElement::After,
        gen_style(Display::Inline, ">"),
    );
    let t = d.layout();
    let b = get(&t, body);
    assert_eq!(b.children.len(), 3);
    assert_eq!(line_texts(&b.children[0]), ["<one"]);
    assert_eq!(line_texts(&b.children[2]), ["two>"]);
}
