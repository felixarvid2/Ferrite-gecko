//! `clear` (CSS 2.1 §9.5.2): parsing, the computed value (not inherited) and `@supports`.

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
fn clear_parses_all_four_values() {
    assert_eq!(p_style("clear: none").clear, Clear::None);
    assert_eq!(p_style("clear: left").clear, Clear::Left);
    assert_eq!(p_style("clear: right").clear, Clear::Right);
    assert_eq!(p_style("clear: both").clear, Clear::Both);
    // The initial value.
    assert_eq!(p_style("color: red").clear, Clear::None);
    // Case-insensitive keyword.
    assert_eq!(p_style("clear: BOTH").clear, Clear::Both);
}

#[test]
fn clear_rejects_the_logical_keywords_and_other_values() {
    for decl in [
        "clear: inline-start",
        "clear: inline-end",
        "clear: auto",
        "clear: left right",
        "clear: 1px",
    ] {
        let (p, _, diagnostics) = compute(&format!("p {{ clear: left; {decl} }}"));
        assert_eq!(p.clear, Clear::Left, "{decl} is invalid");
        assert_eq!(diagnostics, 1, "{decl} reports one diagnostic");
    }
}

#[test]
fn clear_is_not_inherited() {
    let (p, span, _) = compute("p { clear: both }");
    assert_eq!(p.clear, Clear::Both);
    assert_eq!(span.clear, Clear::None);
    // `clear: inherit` takes the parent's value.
    let (_, span, _) = compute("p { clear: right } span { clear: inherit }");
    assert_eq!(span.clear, Clear::Right);
    // `clear: initial` does not.
    let (_, span, _) = compute("p { clear: right } span { clear: initial }");
    assert_eq!(span.clear, Clear::None);
}

#[test]
fn supports_reports_clear() {
    let width = |q: &str| {
        compute(&format!(
            "p {{ width: 1px }} @supports {q} {{ p {{ width: 2px }} }}"
        ))
        .0
        .width
    };
    assert_eq!(width("(clear: both)"), LengthPercentageAuto::Px(2.0));
    assert_eq!(width("(clear: none)"), LengthPercentageAuto::Px(2.0));
    // An unsupported value makes the condition false.
    assert_eq!(
        width("(clear: inline-start)"),
        LengthPercentageAuto::Px(1.0)
    );
    assert_eq!(width("(clear: nope)"), LengthPercentageAuto::Px(1.0));
}
