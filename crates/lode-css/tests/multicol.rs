//! Multi-column properties (CSS Multicol 1): `column-count`, `column-width`, `columns`,
//! `column-rule*` and `column-fill`: parsing, invalid values, the shorthands and the cascade.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn one(css_decl: &str) -> ComputedStyle {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let n = el(&mut d, body, "div", &[("style", css_decl)]);
    compute_styles(&d, &[]).get(n).unwrap().clone()
}

#[test]
fn initial_values() {
    let s = one("color: #0a0");
    assert_eq!(s.column_count, None);
    assert_eq!(s.column_width, None);
    assert!(!s.is_multicol());
    assert_eq!(s.column_fill, ColumnFill::Balance);
    assert_eq!(s.column_rule_style, BorderStyle::None);
    assert_eq!(s.column_rule_width, 0.0, "no style, no width");
}

#[test]
fn column_count_accepts_positive_integers_and_clamps() {
    assert_eq!(one("column-count: 3").column_count, Some(3));
    assert_eq!(one("column-count: auto").column_count, None);
    assert_eq!(
        one("column-count: 99999999").column_count,
        Some(MAX_COLUMN_COUNT)
    );
    assert!(one("column-count: 2").is_multicol());
    for bad in ["0", "-2", "2.5", "1px", "none", "3 4", "10%", ""] {
        assert_eq!(
            one(&format!("column-count: 4; column-count: {bad}")).column_count,
            Some(4),
            "column-count: {bad} must be invalid"
        );
    }
}

#[test]
fn column_width_accepts_positive_lengths() {
    assert_eq!(one("column-width: 120px").column_width, Some(120.0));
    assert_eq!(
        one("column-width: 10em; font-size: 10px").column_width,
        Some(100.0)
    );
    assert_eq!(one("column-width: auto").column_width, None);
    assert!(one("column-width: 5px").is_multicol());
    for bad in ["0", "0px", "-5px", "10%", "3", "wide", "10px 20px"] {
        assert_eq!(
            one(&format!("column-width: 40px; column-width: {bad}")).column_width,
            Some(40.0),
            "column-width: {bad} must be invalid"
        );
    }
}

#[test]
fn columns_shorthand() {
    let s = one("columns: 3");
    assert_eq!((s.column_count, s.column_width), (Some(3), None));
    let s = one("columns: 10em; font-size: 10px");
    assert_eq!((s.column_count, s.column_width), (None, Some(100.0)));
    let s = one("columns: 100px 4");
    assert_eq!((s.column_count, s.column_width), (Some(4), Some(100.0)));
    let s = one("columns: 4 100px");
    assert_eq!((s.column_count, s.column_width), (Some(4), Some(100.0)));
    let s = one("columns: auto");
    assert_eq!((s.column_count, s.column_width), (None, None));
    let s = one("columns: auto 3");
    assert_eq!((s.column_count, s.column_width), (Some(3), None));
    let s = one("columns: 50px auto");
    assert_eq!((s.column_count, s.column_width), (None, Some(50.0)));
    // The shorthand resets what it omits.
    let s = one("column-count: 5; column-width: 9px; columns: 7");
    assert_eq!((s.column_count, s.column_width), (Some(7), None));
}

#[test]
fn columns_shorthand_rejects_invalid_values() {
    for bad in [
        "",
        "3 4",
        "10px 20px",
        "0",
        "3 0",
        "-1",
        "1.5",
        "10%",
        "auto auto auto",
        "3 4 5",
        "red",
        "3, 4",
    ] {
        let s = one(&format!("columns: 6; columns: {bad}"));
        assert_eq!(s.column_count, Some(6), "columns: {bad} must be invalid");
    }
}

#[test]
fn column_rule_longhands_and_shorthand() {
    let s = one("column-rule: 2px dashed red");
    assert_eq!(s.column_rule_width, 2.0);
    assert_eq!(s.column_rule_style, BorderStyle::Dashed);
    assert_eq!(s.column_rule_color, Color::rgb(255, 0, 0));
    // Any order; width defaults to medium; colour to currentcolor.
    let s = one("color: #00f; column-rule: solid");
    assert_eq!(s.column_rule_width, 3.0);
    assert_eq!(s.column_rule_color, s.color);
    let s = one("column-rule: green 5px double");
    assert_eq!(s.column_rule_style, BorderStyle::Double);
    assert_eq!(s.column_rule_width, 5.0);
    // `none` and `hidden` compute the width to 0.
    assert_eq!(one("column-rule: 4px none").column_rule_width, 0.0);
    assert_eq!(one("column-rule: 4px hidden").column_rule_width, 0.0);
    assert_eq!(
        one("column-rule-width: thick; column-rule-style: solid").column_rule_width,
        5.0
    );
    // The shorthand resets all three.
    let s = one("column-rule-style: solid; column-rule-width: 9px; column-rule: 1px");
    assert_eq!(s.column_rule_style, BorderStyle::None);
    // Invalid values are dropped.
    assert_eq!(
        one("column-rule-style: solid; column-rule-style: wavy").column_rule_style,
        BorderStyle::Solid
    );
    assert_eq!(
        one("column-rule-style: solid; column-rule-width: 2px; column-rule-width: -1px")
            .column_rule_width,
        2.0
    );
    assert_eq!(
        one("column-rule-style: solid; column-rule: 1px solid red blue").column_rule_style,
        BorderStyle::Solid
    );
    assert_eq!(
        one("column-rule-style: solid; column-rule: auto").column_rule_style,
        BorderStyle::Solid,
        "column-rule-style has no `auto`"
    );
}

#[test]
fn column_fill_values() {
    assert_eq!(one("column-fill: auto").column_fill, ColumnFill::Auto);
    assert_eq!(one("column-fill: balance").column_fill, ColumnFill::Balance);
    for bad in ["balance-all", "none", "1"] {
        assert_eq!(
            one(&format!("column-fill: auto; column-fill: {bad}")).column_fill,
            ColumnFill::Auto,
            "column-fill: {bad} must be invalid"
        );
    }
}

#[test]
fn column_properties_are_not_inherited_unless_asked() {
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
            "columns: 3 50px; column-rule: 2px solid red; column-fill: auto",
        )],
    );
    let plain = el(&mut d, outer, "p", &[]);
    let inheriting = el(
        &mut d,
        outer,
        "p",
        &[(
            "style",
            "column-count: inherit; column-fill: inherit; column-rule-width: inherit; column-rule-style: inherit",
        )],
    );
    let styles = compute_styles(&d, &[]);
    let p = styles.get(plain).unwrap();
    assert_eq!(p.column_count, None);
    assert_eq!(p.column_fill, ColumnFill::Balance);
    let i = styles.get(inheriting).unwrap();
    assert_eq!(i.column_count, Some(3));
    assert_eq!(i.column_fill, ColumnFill::Auto);
    assert_eq!(i.column_rule_width, 2.0);
}

#[test]
fn var_in_columns_shorthand() {
    let s = one("--n: 4; columns: var(--n) 80px");
    assert_eq!((s.column_count, s.column_width), (Some(4), Some(80.0)));
}

#[test]
fn unsupported_multicol_properties_are_ignored() {
    // `column-span`, `break-*`, `orphans` and `widows` are not implemented: unknown, so dropped.
    let s = one("column-span: all; break-inside: avoid; orphans: 3; widows: 3; columns: 2");
    assert_eq!(s.column_count, Some(2));
}

#[test]
fn column_span_parses_none_and_all() {
    assert_eq!(one("color: red").column_span, ColumnSpan::None);
    assert_eq!(one("column-span: all").column_span, ColumnSpan::All);
    assert_eq!(one("column-span: ALL").column_span, ColumnSpan::All);
    assert_eq!(
        one("column-span: all; column-span: none").column_span,
        ColumnSpan::None
    );
    for bad in [
        "column-span: 2",
        "column-span: auto",
        "column-span: all none",
        "column-span:",
    ] {
        assert_eq!(
            one(&format!("column-span: all; {bad}")).column_span,
            ColumnSpan::All,
            "{bad}"
        );
    }
}

#[test]
fn column_span_is_not_inherited_but_inherit_works() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let p = el(&mut d, body, "div", &[("style", "column-span: all")]);
    let c = el(&mut d, p, "div", &[]);
    let i = el(&mut d, p, "div", &[("style", "column-span: inherit")]);
    let styles = compute_styles(&d, &[]);
    assert_eq!(styles.get(c).unwrap().column_span, ColumnSpan::None);
    assert_eq!(styles.get(i).unwrap().column_span, ColumnSpan::All);
}
