//! `float`: parsing, the computed value (not inherited, `none` on an out-of-flow box) and the
//! blockification of `display` (CSS 2.1 §9.7).

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// Computes `css` (author) for `html > body > p.x` (with a `span` inside) and returns the
/// styles of the `p` and the `span` and the sheet's diagnostics.
fn compute(css: &str) -> (ComputedStyle, ComputedStyle, usize) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let p = el(&mut d, body, "p", &[("class", "x")]);
    let span = el(&mut d, p, "span", &[]);
    let sheet = parse_stylesheet(css, Origin::Author);
    let st = compute_styles(&d, &[&sheet]);
    (
        st.get(p).unwrap().clone(),
        st.get(span).unwrap().clone(),
        sheet.diagnostics().len(),
    )
}

fn p_style(decl: &str) -> ComputedStyle {
    compute(&format!("p {{ {decl} }}")).0
}

#[test]
fn float_parses_left_right_and_none() {
    assert_eq!(p_style("float: left").float, Float::Left);
    assert_eq!(p_style("float: right").float, Float::Right);
    assert_eq!(p_style("float: none").float, Float::None);
    // The initial value.
    assert_eq!(p_style("color: red").float, Float::None);
    // `none` is the initial value too.
    assert_eq!(p_style("float: none").float, Float::None);
}

#[test]
fn float_rejects_the_logical_keywords_and_other_values() {
    for decl in [
        "float: inline-start",
        "float: inline-end",
        "float: both",
        "float: left right",
        "float: 1px",
    ] {
        let (p, _, diagnostics) = compute(&format!("p {{ float: left; {decl} }}"));
        assert_eq!(p.float, Float::Left, "{decl} is invalid");
        assert_eq!(diagnostics, 1, "{decl} reports one diagnostic");
    }
}

#[test]
fn float_is_not_inherited() {
    let (p, span, _) = compute("p { float: left }");
    assert_eq!(p.float, Float::Left);
    assert_eq!(span.float, Float::None);
    // `float: inherit` takes the parent's value.
    let (_, span, _) = compute("p { float: right } span { float: inherit }");
    assert_eq!(span.float, Float::Right);
}

#[test]
fn float_blockifies_the_display() {
    let d = |display, float| p_style(&format!("display: {display}; float: {float}")).display;
    assert_eq!(d("inline", "left"), Display::Block);
    assert_eq!(d("inline-block", "right"), Display::Block);
    assert_eq!(d("inline-flex", "left"), Display::Flex);
    assert_eq!(d("inline-grid", "right"), Display::Grid);
    assert_eq!(d("inline-table", "left"), Display::Table);
    assert_eq!(d("table-cell", "left"), Display::Block);
    assert_eq!(d("table-row", "right"), Display::Block);
    // The other displays stay as they are.
    assert_eq!(d("block", "left"), Display::Block);
    assert_eq!(d("flex", "left"), Display::Flex);
    assert_eq!(d("grid", "left"), Display::Grid);
    assert_eq!(d("table", "left"), Display::Table);
    assert_eq!(d("list-item", "left"), Display::ListItem);
}

#[test]
fn float_computes_to_none_on_an_out_of_flow_box() {
    let s = p_style("position: absolute; float: left; display: inline");
    assert_eq!(s.float, Float::None);
    // The absolute box is still blockified.
    assert_eq!(s.display, Display::Block);
    let s = p_style("position: fixed; float: right");
    assert_eq!(s.float, Float::None);
    // A relative box keeps its float.
    assert_eq!(
        p_style("position: relative; float: right").float,
        Float::Right
    );
}

#[test]
fn supports_reports_float() {
    let width = |q: &str| {
        compute(&format!(
            "p {{ width: 1px }} @supports {q} {{ p {{ width: 2px }} }}"
        ))
        .0
        .width
    };
    assert_eq!(width("(float: left)"), LengthPercentageAuto::Px(2.0));
    assert_eq!(width("(float: none)"), LengthPercentageAuto::Px(2.0));
    // An unsupported value makes the condition false.
    assert_eq!(
        width("(float: inline-start)"),
        LengthPercentageAuto::Px(1.0)
    );
    assert_eq!(width("(float: nope)"), LengthPercentageAuto::Px(1.0));
}
