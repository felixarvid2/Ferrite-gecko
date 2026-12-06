//! `text-emphasis-style`, `text-emphasis-color`, `text-emphasis-position` and the
//! `text-emphasis` shorthand: parsing, inheritance, CSS-wide keywords.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn one(decl: &str) -> ComputedStyle {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let n = el(&mut d, body, "div", &[("style", decl)]);
    compute_styles(&d, &[]).get(n).unwrap().clone()
}

fn shape(filled: bool, shape: EmphasisShape) -> TextEmphasisStyle {
    TextEmphasisStyle::Shape { filled, shape }
}

fn style(v: &str) -> TextEmphasisStyle {
    // A declaration after a valid one: invalid values leave the first in place.
    one(&format!("text-emphasis-style: {v}")).text_emphasis_style
}

#[test]
fn initial_values() {
    let s = one("");
    assert_eq!(s.text_emphasis_style, TextEmphasisStyle::None);
    assert_eq!(s.text_emphasis_color, None);
    assert_eq!(s.text_emphasis_position, TextEmphasisPosition::default());
    assert!(!s.text_emphasis_position.under && !s.text_emphasis_position.left);
}

#[test]
fn style_forms() {
    use EmphasisShape::*;
    assert_eq!(style("none"), TextEmphasisStyle::None);
    assert_eq!(style("NONE"), TextEmphasisStyle::None);
    // A missing shape is circle, a missing fill is filled.
    assert_eq!(style("filled"), shape(true, Circle));
    assert_eq!(style("open"), shape(false, Circle));
    for (kw, sh) in [
        ("dot", Dot),
        ("circle", Circle),
        ("double-circle", DoubleCircle),
        ("triangle", Triangle),
        ("sesame", Sesame),
    ] {
        assert_eq!(style(kw), shape(true, sh), "{kw}");
        assert_eq!(style(&format!("filled {kw}")), shape(true, sh), "{kw}");
        assert_eq!(style(&format!("open {kw}")), shape(false, sh), "{kw}");
        assert_eq!(style(&format!("{kw} open")), shape(false, sh), "{kw}");
        assert_eq!(style(&format!("{kw} filled")), shape(true, sh), "{kw}");
    }
}

#[test]
fn mark_characters() {
    let m = |v: &str| style(v).mark();
    assert_eq!(m("none"), None);
    assert_eq!(m("dot").as_deref(), Some("\u{2022}"));
    assert_eq!(m("open dot").as_deref(), Some("\u{25E6}"));
    assert_eq!(m("circle").as_deref(), Some("\u{25CF}"));
    assert_eq!(m("open circle").as_deref(), Some("\u{25CB}"));
    assert_eq!(m("double-circle").as_deref(), Some("\u{25C9}"));
    assert_eq!(m("open double-circle").as_deref(), Some("\u{25CE}"));
    assert_eq!(m("triangle").as_deref(), Some("\u{25B2}"));
    assert_eq!(m("open triangle").as_deref(), Some("\u{25B3}"));
    assert_eq!(m("sesame").as_deref(), Some("\u{FE45}"));
    assert_eq!(m("open sesame").as_deref(), Some("\u{FE46}"));
}

#[test]
fn string_uses_the_first_grapheme_cluster() {
    assert_eq!(style("'*'"), TextEmphasisStyle::Text("*".into()));
    assert_eq!(style("\"abc\""), TextEmphasisStyle::Text("a".into()));
    // `e` + combining acute is one cluster.
    assert_eq!(
        style("'e\u{301}x'"),
        TextEmphasisStyle::Text("e\u{301}".into())
    );
    assert_eq!(
        style("'\u{1F600}!'"),
        TextEmphasisStyle::Text("\u{1F600}".into())
    );
    // An over-long cluster is invalid.
    let long = format!("'a{}'", "\u{301}".repeat(MAX_EMPHASIS_MARK_CHARS));
    assert_eq!(style(&long), TextEmphasisStyle::None);
}

#[test]
fn invalid_styles_drop_the_declaration() {
    for v in [
        "",
        "''",
        "dot dot",
        "filled open",
        "filled dot circle",
        "none dot",
        "dot none",
        "none none",
        "'a' dot",
        "dot 'a'",
        "'a' 'b'",
        "square",
        "5",
        "red",
        "dot, circle",
        "open filled dot",
        "dot / open",
    ] {
        let s = one(&format!(
            "text-emphasis-style: triangle; text-emphasis-style: {v}"
        ));
        assert_eq!(
            s.text_emphasis_style,
            shape(true, EmphasisShape::Triangle),
            "{v:?}"
        );
    }
}

#[test]
fn colour() {
    assert_eq!(
        one("text-emphasis-color: red").text_emphasis_color,
        Some(Color::rgb(255, 0, 0))
    );
    assert_eq!(
        one("text-emphasis-color: #00f").text_emphasis_color,
        Some(Color::rgb(0, 0, 255))
    );
    assert_eq!(
        one("text-emphasis-color: red; text-emphasis-color: currentcolor").text_emphasis_color,
        None
    );
    for v in ["", "dot", "red blue", "5", "'red'"] {
        assert_eq!(
            one(&format!(
                "text-emphasis-color: red; text-emphasis-color: {v}"
            ))
            .text_emphasis_color,
            Some(Color::rgb(255, 0, 0)),
            "{v:?}"
        );
    }
}

#[test]
fn position() {
    let p = |v: &str| one(&format!("text-emphasis-position: {v}")).text_emphasis_position;
    let at = |under, left| TextEmphasisPosition { under, left };
    assert_eq!(p("over"), at(false, false));
    assert_eq!(p("under"), at(true, false));
    assert_eq!(p("over right"), at(false, false));
    assert_eq!(p("under left"), at(true, true));
    assert_eq!(p("left under"), at(true, true));
    assert_eq!(p("right over"), at(false, false));
    assert_eq!(p("OVER LEFT"), at(false, true));
    for v in [
        "",
        "left",
        "right",
        "over under",
        "left right",
        "over over",
        "over left left",
        "above",
        "1px",
        "none",
    ] {
        assert_eq!(
            one(&format!(
                "text-emphasis-position: under left; text-emphasis-position: {v}"
            ))
            .text_emphasis_position,
            at(true, true),
            "{v:?}"
        );
    }
}

#[test]
fn shorthand() {
    use EmphasisShape::*;
    let s = one("text-emphasis: open triangle red");
    assert_eq!(s.text_emphasis_style, shape(false, Triangle));
    assert_eq!(s.text_emphasis_color, Some(Color::rgb(255, 0, 0)));
    // Either order, and a colour alone resets the style to none.
    let s = one("text-emphasis: blue sesame");
    assert_eq!(s.text_emphasis_style, shape(true, Sesame));
    assert_eq!(s.text_emphasis_color, Some(Color::rgb(0, 0, 255)));
    let s = one("text-emphasis-style: dot; text-emphasis: green");
    assert_eq!(s.text_emphasis_style, TextEmphasisStyle::None);
    assert_eq!(s.text_emphasis_color, Some(Color::rgb(0, 128, 0)));
    // A style alone resets the colour to currentcolor.
    let s = one("text-emphasis-color: red; text-emphasis: '*'");
    assert_eq!(s.text_emphasis_style, TextEmphasisStyle::Text("*".into()));
    assert_eq!(s.text_emphasis_color, None);
    let s = one("text-emphasis: 'x' rgb(1, 2, 3)");
    assert_eq!(s.text_emphasis_color, Some(Color::rgb(1, 2, 3)));
    let s = one("text-emphasis: none");
    assert_eq!(s.text_emphasis_style, TextEmphasisStyle::None);
    // The shorthand leaves the position alone.
    let s = one("text-emphasis-position: under; text-emphasis: dot");
    assert!(s.text_emphasis_position.under);
}

#[test]
fn invalid_shorthands_drop_the_declaration() {
    for v in [
        "",
        "red red",
        "dot circle",
        "dot red blue",
        "red dot red",
        "none dot",
        "under",
        "dot 5",
        "dot, red",
        "'a' 'b'",
    ] {
        let s = one(&format!("text-emphasis: open dot blue; text-emphasis: {v}"));
        assert_eq!(
            s.text_emphasis_style,
            shape(false, EmphasisShape::Dot),
            "{v:?}"
        );
        assert_eq!(s.text_emphasis_color, Some(Color::rgb(0, 0, 255)), "{v:?}");
    }
}

#[test]
fn all_three_are_inherited_and_keywords_work() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let outer = el(
        &mut d,
        body,
        "div",
        &[(
            "style",
            "text-emphasis: open circle red; text-emphasis-position: under left",
        )],
    );
    let inner = el(&mut d, outer, "span", &[]);
    let reset = el(
        &mut d,
        outer,
        "span",
        &[(
            "style",
            "text-emphasis: initial; text-emphasis-position: initial",
        )],
    );
    let inherit = el(
        &mut d,
        reset,
        "b",
        &[("style", "text-emphasis-style: inherit")],
    );
    let unset = el(&mut d, outer, "i", &[("style", "text-emphasis: unset")]);
    let styles = compute_styles(&d, &[]);
    let s = styles.get(inner).unwrap();
    assert_eq!(s.text_emphasis_style, shape(false, EmphasisShape::Circle));
    assert_eq!(s.text_emphasis_color, Some(Color::rgb(255, 0, 0)));
    assert!(s.text_emphasis_position.under && s.text_emphasis_position.left);
    let s = styles.get(reset).unwrap();
    assert_eq!(s.text_emphasis_style, TextEmphasisStyle::None);
    assert_eq!(s.text_emphasis_color, None);
    assert_eq!(s.text_emphasis_position, TextEmphasisPosition::default());
    assert_eq!(
        styles.get(inherit).unwrap().text_emphasis_style,
        TextEmphasisStyle::None
    );
    // `unset` on inherited properties is `inherit`.
    let s = styles.get(unset).unwrap();
    assert_eq!(s.text_emphasis_style, shape(false, EmphasisShape::Circle));
    assert_eq!(s.text_emphasis_color, Some(Color::rgb(255, 0, 0)));
}
