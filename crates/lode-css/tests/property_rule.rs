//! `@property` (CSS Properties and Values API 1, §2 and §3): registration, initial values,
//! inheritance, typed computed values and robustness, through the public API.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// html > body > div > p; returns the styles of (div, p) for `css` (author sheet).
fn dp(css: &str) -> (ComputedStyle, ComputedStyle) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let div = el(&mut d, body, "div", &[]);
    let p = el(&mut d, div, "p", &[]);
    let s = parse_stylesheet(css, Origin::Author);
    let styled = compute_styles(&d, &[&s]);
    (
        styled.get(div).unwrap().clone(),
        styled.get(p).unwrap().clone(),
    )
}

fn w(v: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::Px(v)
}

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn reg(name: &str, syntax: &str, inherits: bool, initial: &str) -> String {
    format!(
        "@property {name} {{ syntax: '{syntax}'; inherits: {inherits}; initial-value: {initial} }}"
    )
}

#[test]
fn unset_registered_property_takes_its_initial_value() {
    let css = format!(
        "{} div, p {{ width: var(--w) }}",
        reg("--w", "<length>", true, "30px")
    );
    let (d, p) = dp(&css);
    assert_eq!(d.width, w(30.0));
    assert_eq!(p.width, w(30.0));
    // The initial value is computed: 1in is 96px.
    let css = format!(
        "{} p {{ width: var(--w) }}",
        reg("--w", "<length>", true, "1in")
    );
    assert_eq!(dp(&css).1.width, w(96.0));
}

#[test]
fn unregistered_property_is_guaranteed_invalid_when_unset() {
    let (_, p) = dp("p { width: var(--w, 5px) }");
    assert_eq!(p.width, w(5.0));
}

#[test]
fn inherits_false_stops_inheritance() {
    let rule = |inherits| reg("--w", "<length>", inherits, "30px");
    let css = format!(
        "{} div {{ --w: 10px; width: var(--w) }} p {{ width: var(--w) }}",
        rule(false)
    );
    let (d, p) = dp(&css);
    assert_eq!(d.width, w(10.0));
    assert_eq!(p.width, w(30.0), "the child gets the initial value");
    let css = format!(
        "{} div {{ --w: 10px; width: var(--w) }} p {{ width: var(--w) }}",
        rule(true)
    );
    assert_eq!(dp(&css).1.width, w(10.0));
    // Unregistered: inherited.
    let (_, p) = dp("div { --w: 10px } p { width: var(--w) }");
    assert_eq!(p.width, w(10.0));
}

#[test]
fn non_inheriting_property_can_be_inherited_explicitly() {
    let css = format!(
        "{} div {{ --w: 10px }} p {{ --w: inherit; width: var(--w) }}",
        reg("--w", "<length>", false, "30px")
    );
    assert_eq!(dp(&css).1.width, w(10.0));
    let css = format!(
        "{} div {{ --w: 10px }} p {{ --w: initial; width: var(--w) }}",
        reg("--w", "<length>", true, "30px")
    );
    assert_eq!(dp(&css).1.width, w(30.0));
    let css = format!(
        "{} div {{ --w: 10px }} p {{ --w: unset; width: var(--w) }}",
        reg("--w", "<length>", false, "30px")
    );
    assert_eq!(dp(&css).1.width, w(30.0));
}

#[test]
fn invalid_value_becomes_initial_or_inherits() {
    // Non-inheriting: the initial value.
    let css = format!(
        "{} div {{ --w: 10px }} p {{ --w: red; width: var(--w) }}",
        reg("--w", "<length>", false, "30px")
    );
    assert_eq!(dp(&css).1.width, w(30.0));
    // Inheriting: the parent's value.
    let css = format!(
        "{} div {{ --w: 10px }} p {{ --w: red; width: var(--w) }}",
        reg("--w", "<length>", true, "30px")
    );
    assert_eq!(dp(&css).1.width, w(10.0));
    // Inheriting, nothing to inherit: the initial value.
    let css = format!(
        "{} p {{ --w: 50%; width: var(--w) }}",
        reg("--w", "<length>", true, "30px")
    );
    assert_eq!(dp(&css).1.width, w(30.0));
    // The invalid declaration wins the cascade: an earlier valid one does not come back.
    let css = format!(
        "{} p {{ --w: 5px; --w: 5; width: var(--w) }}",
        reg("--w", "<length>", false, "30px")
    );
    assert_eq!(dp(&css).1.width, w(30.0));
}

#[test]
fn lengths_are_absolutized_before_inheritance() {
    let css = "div { font-size: 20px; --w: 2em } p { font-size: 10px; width: var(--w) }";
    // Unregistered: the child substitutes 2em against its own font size.
    assert_eq!(dp(css).1.width, w(20.0));
    let css = format!("{} {css}", reg("--w", "<length>", true, "0px"));
    let (d, p) = dp(&css);
    assert_eq!(p.width, w(40.0), "inherits the parent's computed 40px");
    assert_eq!(d.font_size, 20.0);
}

#[test]
fn em_uses_the_font_size_declared_on_the_same_element() {
    let css = format!(
        "{} div {{ font-size: 20px; --w: 2em; width: var(--w) }}",
        reg("--w", "<length>", true, "0px")
    );
    assert_eq!(dp(&css).0.width, w(40.0));
    let css = format!(
        "{} :root {{ font-size: 10px }} div {{ --w: 3rem; width: var(--w) }}",
        reg("--w", "<length>", true, "0px")
    );
    assert_eq!(dp(&css).0.width, w(30.0));
    let css = format!(
        "{} div {{ font-size: 10px; --w: calc(1em + 4px); width: var(--w) }}",
        reg("--w", "<length>", true, "0px")
    );
    assert_eq!(dp(&css).0.width, w(14.0));
}

#[test]
fn values_substituted_from_other_variables_are_typed() {
    let css = format!(
        "{} {} div {{ font-size: 10px; --a: 2em; --b: var(--a); width: var(--b) }}",
        reg("--a", "<length>", true, "0px"),
        reg("--b", "<length>", true, "0px"),
    );
    assert_eq!(dp(&css).0.width, w(20.0));
    // A substituted value that does not match is invalid at computed-value time.
    let css = format!(
        "{} div {{ --a: 3; --b: var(--a); width: var(--b) }}",
        reg("--b", "<length>", true, "7px"),
    );
    assert_eq!(dp(&css).0.width, w(7.0));
    // A missing reference without a fallback is invalid too; a fallback is typed.
    let css = format!(
        "{} div {{ --b: var(--none, 1in); width: var(--b) }}",
        reg("--b", "<length>", true, "7px"),
    );
    assert_eq!(dp(&css).0.width, w(96.0));
    let css = format!(
        "{} div {{ --b: var(--none); width: var(--b) }}",
        reg("--b", "<length>", true, "7px"),
    );
    assert_eq!(dp(&css).0.width, w(7.0));
}

#[test]
fn cycles_make_a_registered_property_invalid() {
    let css = format!(
        "{} {} div {{ --a: var(--b); --b: var(--a); width: var(--a) }}",
        reg("--a", "<length>", false, "11px"),
        reg("--b", "<length>", false, "12px"),
    );
    assert_eq!(dp(&css).0.width, w(11.0));
}

#[test]
fn the_last_rule_wins_and_media_and_supports_count() {
    let css = format!(
        "{} {} p {{ width: var(--w) }}",
        reg("--w", "<length>", true, "1px"),
        reg("--w", "<length>", true, "2px")
    );
    assert_eq!(dp(&css).1.width, w(2.0));
    // Across sheets, in document order.
    let a = parse_stylesheet(&reg("--w", "<length>", true, "1px"), Origin::Author);
    let b = parse_stylesheet(
        &format!(
            "{} p {{ width: var(--w) }}",
            reg("--w", "<length>", true, "3px")
        ),
        Origin::Author,
    );
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let p = el(&mut d, body, "p", &[]);
    assert_eq!(compute_styles(&d, &[&a, &b]).get(p).unwrap().width, w(3.0));
    assert_eq!(compute_styles(&d, &[&b, &a]).get(p).unwrap().width, w(1.0));
    // `@media` (default viewport is 800 x 600) and `@supports`.
    let css = format!(
        "{} @media (min-width: 500px) {{ {} }} p {{ width: var(--w) }}",
        reg("--w", "<length>", true, "1px"),
        reg("--w", "<length>", true, "4px")
    );
    assert_eq!(dp(&css).1.width, w(4.0));
    let css = format!(
        "{} @media (min-width: 5000px) {{ {} }} p {{ width: var(--w) }}",
        reg("--w", "<length>", true, "1px"),
        reg("--w", "<length>", true, "4px")
    );
    assert_eq!(dp(&css).1.width, w(1.0));
    let css = format!(
        "@supports (display: block) {{ {} }} p {{ width: var(--w) }}",
        reg("--w", "<length>", true, "5px")
    );
    assert_eq!(dp(&css).1.width, w(5.0));
    let css = format!(
        "@supports (foo: bar) {{ {} }} p {{ width: var(--w, 9px) }}",
        reg("--w", "<length>", true, "5px")
    );
    assert_eq!(dp(&css).1.width, w(9.0));
}

#[test]
fn invalid_rules_register_nothing() {
    let bad = [
        // No syntax, no inherits, no initial-value for a typed syntax.
        "@property --w { inherits: true; initial-value: 5px }",
        "@property --w { syntax: '<length>'; initial-value: 5px }",
        "@property --w { syntax: '<length>'; inherits: true }",
        // Not a custom property name.
        "@property w { syntax: '<length>'; inherits: true; initial-value: 5px }",
        "@property --w, --v { syntax: '<length>'; inherits: true; initial-value: 5px }",
        // Not computationally independent.
        "@property --w { syntax: '<length>'; inherits: true; initial-value: 2em }",
        "@property --w { syntax: '<length>'; inherits: true; initial-value: var(--x) }",
        "@property --w { syntax: '<length>'; inherits: true; initial-value: 50% }",
        // Does not match the syntax.
        "@property --w { syntax: '<length>'; inherits: true; initial-value: red }",
        // Unsupported syntax strings are rejected, not ignored.
        "@property --w { syntax: '<string>'; inherits: true; initial-value: 'a' }",
        "@property --w { syntax: 'auto | <length>'; inherits: true; initial-value: auto }",
        "@property --w { syntax: '<transform-list>'; inherits: true; initial-value: none }",
        "@property --w { syntax: <length>; inherits: true; initial-value: 5px }",
        "@property --w { syntax: '<length>'; inherits: yes; initial-value: 5px }",
    ];
    for rule in bad {
        let s = parse_stylesheet(rule, Origin::Author);
        assert_eq!(s.property_rule_count(), 0, "{rule}");
        assert!(!s.diagnostics().is_empty(), "{rule}");
        let (_, p) = dp(&format!("{rule} p {{ --w: 8px; width: var(--w, 6px) }}"));
        // Unregistered behaviour: the untyped value is substituted.
        assert_eq!(p.width, w(8.0), "{rule}");
        let (_, p) = dp(&format!("{rule} p {{ width: var(--w, 6px) }}"));
        assert_eq!(p.width, w(6.0), "{rule}");
    }
}

#[test]
fn universal_syntax() {
    let css = "@property --u { syntax: '*'; inherits: false } \
               p { width: var(--u, 6px) }";
    let s = parse_stylesheet(css, Origin::Author);
    assert_eq!(s.property_rule_count(), 1);
    assert_eq!(
        dp(css).1.width,
        w(6.0),
        "no initial-value: guaranteed-invalid"
    );
    let css = "@property --u { syntax: '*'; inherits: false; initial-value: 9px } \
               div { --u: 3px } p { width: var(--u) }";
    assert_eq!(dp(css).1.width, w(9.0));
    // Universal values are not typed: em stays em.
    let css = "@property --u { syntax: '*'; inherits: true } \
               div { font-size: 20px; --u: 2em } p { font-size: 10px; width: var(--u) }";
    assert_eq!(dp(css).1.width, w(20.0));
}

#[test]
fn colour_number_and_other_types() {
    let css = format!(
        "{} p {{ color: var(--c) }}",
        reg("--c", "<color>", true, "red")
    );
    assert_eq!(dp(&css).1.color, RED);
    let css = format!(
        "{} div {{ --c: rgb(0 0 255) }} p {{ color: var(--c) }}",
        reg("--c", "<color>", true, "red")
    );
    assert_eq!(dp(&css).1.color, BLUE);
    // A length is not a colour.
    let css = format!(
        "{} p {{ --c: 5px; color: var(--c) }}",
        reg("--c", "<color>", true, "red")
    );
    assert_eq!(dp(&css).1.color, RED);
    // Alternatives and lists.
    let css = format!(
        "{} p {{ --x: 3px 4px; padding: var(--x) }}",
        reg("--x", "<length>+ | <color>", true, "0px")
    );
    let p = dp(&css).1;
    assert_eq!(p.padding.top, LengthPercentage::Px(3.0));
    assert_eq!(p.padding.right, LengthPercentage::Px(4.0));
    let css = format!(
        "{} p {{ --x: 3px 4px; padding: var(--x) }}",
        reg("--x", "<length>#", true, "1px")
    );
    assert_eq!(
        dp(&css).1.padding.top,
        LengthPercentage::Px(1.0),
        "space list is not a # list"
    );
    let css = format!(
        "{} p {{ --x: 25%; width: var(--x) }}",
        reg("--x", "<length-percentage>", true, "1px")
    );
    assert_eq!(dp(&css).1.width, LengthPercentageAuto::Percent(25.0));
    let css = format!(
        "{} p {{ --x: 0.5turn; --y: 2; --z: foo; width: calc(var(--y) * 1px) }}",
        reg("--y", "<integer>", true, "1")
    );
    assert_eq!(dp(&css).1.width, w(2.0));
    let css = format!(
        "{} p {{ --y: 2.5; width: calc(var(--y) * 1px) }}",
        reg("--y", "<integer>", true, "1")
    );
    assert_eq!(dp(&css).1.width, w(1.0));
}

#[test]
fn robustness() {
    // More rules than the cap: the surplus is dropped with a diagnostic.
    let mut css = String::new();
    for i in 0..MAX_PROPERTY_RULES + 50 {
        css.push_str(&reg(&format!("--p{i}"), "<length>", true, "1px"));
    }
    let s = parse_stylesheet(&css, Origin::Author);
    assert_eq!(s.property_rule_count(), MAX_PROPERTY_RULES);
    assert!(s.diagnostics().iter().any(|d| d.contains("@property")));
    // A syntax string over the cap.
    let long = "<length> | ".repeat(MAX_SYNTAX_BYTES);
    let s = parse_stylesheet(
        &format!(
            "@property --w {{ syntax: '{long}<length>'; inherits: true; initial-value: 1px }}"
        ),
        Origin::Author,
    );
    assert_eq!(s.property_rule_count(), 0);
    // Junk after the name, unterminated blocks and missing blocks do not panic.
    for src in [
        "@property",
        "@property --w",
        "@property --w;",
        "@property --w {",
        "@property --w { syntax: '<length>",
        "@property --w { syntax: ; inherits: ; initial-value: }",
        "@property --w { syntax: '<length>'; inherits: true; initial-value: calc( }",
        "@property --w { syntax: '*'; inherits: true; initial-value: { } }",
    ] {
        let s = parse_stylesheet(src, Origin::Author);
        let _ = dp(&format!("{src} p {{ width: var(--w, 1px) }}"));
        let _ = s.property_rule_count();
    }
}
