//! `font-family` keeps the named families before its first generic keyword (for system fonts);
//! the generic family bundled fonts use is unchanged.

use lode_css::*;
use lode_dom::{Attribute, Document};

/// Computed style of the inner `<span>` of `<div style="{outer}"><span style="{inner}">`.
fn style(outer: &str, inner: &str) -> ComputedStyle {
    let mut d = Document::new();
    let root = d.root();
    let add = |d: &mut Document, parent, name: &str, attrs: Vec<Attribute>| {
        let n = d.create_element(name, attrs);
        d.append_child(parent, n).unwrap();
        n
    };
    let html = add(&mut d, root, "html", vec![]);
    let body = add(&mut d, html, "body", vec![]);
    let div = add(&mut d, body, "div", vec![Attribute::new("style", outer)]);
    let span = add(&mut d, div, "span", vec![Attribute::new("style", inner)]);
    let st = compute_styles(&d, &[]);
    st.get(span).unwrap().clone()
}

fn names(decl: &str) -> Vec<String> {
    style("", decl).font_family_names.to_vec()
}

#[test]
fn named_families_before_the_first_generic_are_kept_in_order() {
    assert!(names("font-family: serif").is_empty());
    assert!(names("").is_empty());
    assert_eq!(
        names("font-family: 'Liberation Serif', Arial, serif, Foo"),
        ["Liberation Serif", "Arial"]
    );
    assert_eq!(names("font-family: Foo   Bar, monospace"), ["Foo Bar"]);
    assert_eq!(names("font: 12px Arial, Helvetica"), ["Arial", "Helvetica"]);
}

#[test]
fn the_generic_family_is_unchanged() {
    assert_eq!(
        style("", "font-family: Georgia, Foo").font_family,
        GenericFamily::Serif
    );
    assert_eq!(
        style("", "font-family: Foo, Bar").font_family,
        GenericFamily::SansSerif
    );
}

#[test]
fn inherited_and_reset() {
    let s = style("font-family: Arial, sans-serif", "");
    assert_eq!(s.font_family_names.to_vec(), ["Arial"]);
    let s = style("font-family: Arial", "font-family: initial");
    assert!(s.font_family_names.is_empty());
    let s = style("font-family: Arial", "font-family: inherit");
    assert_eq!(s.font_family_names.to_vec(), ["Arial"]);
    // An invalid declaration leaves the inherited value.
    let s = style("font-family: Arial", "font-family: Foo, inherit");
    assert_eq!(s.font_family_names.to_vec(), ["Arial"]);
}

#[test]
fn hostile_lists_are_bounded() {
    let long = format!("font-family: {}", vec!["A"; 100].join(","));
    assert_eq!(names(&long).len(), 16);
    let long_name = format!("font-family: '{}'", "x".repeat(500));
    assert!(names(&long_name).is_empty());
}
