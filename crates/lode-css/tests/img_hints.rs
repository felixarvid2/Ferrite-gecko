//! `<img width height>` presentational hints: author level with specificity 0, so they beat the
//! user agent sheet and lose to every author rule.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn img_style(attrs: &[(&str, &str)], css: &str, tag: &str) -> ComputedStyle {
    let mut d = Document::new();
    let root = d.root();
    let html = d.create_element("html", vec![]);
    d.append_child(root, html).unwrap();
    let body = d.create_element("body", vec![]);
    d.append_child(html, body).unwrap();
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let img: NodeId = d.create_element(tag, a);
    d.append_child(body, img).unwrap();
    let s = parse_stylesheet(css, Origin::Author);
    compute_styles(&d, &[user_agent_stylesheet(), &s])
        .get(img)
        .unwrap()
        .clone()
}

#[test]
fn width_and_height_attributes_set_the_size() {
    let s = img_style(&[("width", "40"), ("height", "30.5")], "", "img");
    assert_eq!(s.width, LengthPercentageAuto::Px(40.0));
    assert_eq!(s.height, LengthPercentageAuto::Px(30.5));
    let s = img_style(&[("width", " 50% "), ("height", "12px")], "", "img");
    assert_eq!(s.width, LengthPercentageAuto::Percent(50.0));
    assert_eq!(s.height, LengthPercentageAuto::Px(12.0));
}

#[test]
fn author_rules_beat_the_hints_even_with_low_specificity() {
    let s = img_style(&[("width", "40")], "img { width: 10px }", "img");
    assert_eq!(s.width, LengthPercentageAuto::Px(10.0));
    let s = img_style(&[("width", "40")], "* { width: 7px }", "img");
    assert_eq!(s.width, LengthPercentageAuto::Px(7.0));
}

#[test]
fn invalid_values_and_other_elements_are_ignored() {
    for bad in ["", "abc", "0", "-5", "px", ".", "99999999999"] {
        let s = img_style(&[("width", bad)], "", "img");
        assert_eq!(s.width, LengthPercentageAuto::Auto, "{bad:?}");
    }
    let s = img_style(&[("width", "40")], "", "div");
    assert_eq!(s.width, LengthPercentageAuto::Auto);
}
