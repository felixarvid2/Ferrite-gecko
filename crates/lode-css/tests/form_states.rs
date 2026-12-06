//! Form control pseudo-classes (`:checked`, `:disabled`, ...) and the `size` / `cols` / `rows`
//! presentational hints and UA styles of form controls.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn body() -> (Document, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    (d, body)
}

/// Whether `selector` matches `n`: a rule that sets `z-index` to 7 applies exactly then.
fn matches(d: &Document, n: NodeId, selector: &str) -> bool {
    let sheet = parse_stylesheet(
        &format!("{selector} {{ z-index: 7; position: relative }}"),
        Origin::Author,
    );
    let st = compute_styles(d, &[user_agent_stylesheet(), &sheet]);
    format!("{:?}", st.get(n).unwrap().z_index).contains('7')
}

#[test]
fn checked_matches_checked_inputs_and_selected_options() {
    let (mut d, b) = body();
    let c = el(&mut d, b, "input", &[("type", "checkbox"), ("checked", "")]);
    let c2 = el(&mut d, b, "input", &[("type", "checkbox")]);
    let r = el(&mut d, b, "input", &[("type", "RADIO"), ("checked", "")]);
    let t = el(&mut d, b, "input", &[("type", "text"), ("checked", "")]);
    let s = el(&mut d, b, "select", &[]);
    let o1 = el(&mut d, s, "option", &[]);
    let o2 = el(&mut d, s, "option", &[("selected", "")]);
    assert!(matches(&d, c, ":checked"));
    assert!(!matches(&d, c2, ":checked"));
    assert!(matches(&d, r, "input:checked"));
    assert!(!matches(&d, t, ":checked"));
    assert!(!matches(&d, o1, "option:checked"));
    assert!(matches(&d, o2, "option:checked"));
    assert!(matches(&d, c2, ":not(:checked)"));
}

#[test]
fn disabled_and_enabled_follow_fieldsets() {
    let (mut d, b) = body();
    let on = el(&mut d, b, "input", &[("disabled", "")]);
    let off = el(&mut d, b, "input", &[]);
    let fs = el(&mut d, b, "fieldset", &[("disabled", "")]);
    let legend = el(&mut d, fs, "legend", &[]);
    let in_legend = el(&mut d, legend, "button", &[]);
    let in_fs = el(&mut d, fs, "select", &[]);
    let div = el(&mut d, b, "div", &[]);
    assert!(matches(&d, on, ":disabled") && !matches(&d, on, ":enabled"));
    assert!(matches(&d, off, ":enabled") && !matches(&d, off, ":disabled"));
    assert!(matches(&d, in_fs, ":disabled"));
    assert!(matches(&d, in_legend, ":enabled"));
    assert!(!matches(&d, div, ":enabled") && !matches(&d, div, ":disabled"));
}

#[test]
fn placeholder_default_indeterminate() {
    let (mut d, b) = body();
    let form = el(&mut d, b, "form", &[]);
    let ph = el(&mut d, form, "input", &[("placeholder", "x")]);
    let filled = el(
        &mut d,
        form,
        "input",
        &[("placeholder", "x"), ("value", "v")],
    );
    let ta = el(&mut d, form, "textarea", &[("placeholder", "x")]);
    let ra = el(&mut d, form, "input", &[("type", "radio"), ("name", "g")]);
    let rb = el(&mut d, form, "input", &[("type", "radio"), ("name", "g")]);
    let prog = el(&mut d, form, "progress", &[]);
    let submit1 = el(&mut d, form, "input", &[("type", "submit")]);
    let submit2 = el(&mut d, form, "button", &[]);
    let cb = el(
        &mut d,
        form,
        "input",
        &[("type", "checkbox"), ("checked", "")],
    );
    assert!(matches(&d, ph, ":placeholder-shown"));
    assert!(!matches(&d, filled, ":placeholder-shown"));
    assert!(matches(&d, ta, "textarea:placeholder-shown"));
    assert!(matches(&d, ra, ":indeterminate") && matches(&d, rb, ":indeterminate"));
    assert!(matches(&d, prog, ":indeterminate"));
    assert!(matches(&d, submit1, ":default") && !matches(&d, submit2, ":default"));
    assert!(matches(&d, cb, ":default"));
    d.set_attribute(rb, "checked", "");
    assert!(!matches(&d, ra, ":indeterminate") && !matches(&d, rb, ":indeterminate"));
}

#[test]
fn read_only_read_write_required_optional() {
    let (mut d, b) = body();
    let rw = el(&mut d, b, "input", &[]);
    let ro = el(&mut d, b, "input", &[("readonly", "")]);
    let p = el(&mut d, b, "p", &[]);
    let ce = el(&mut d, b, "div", &[("contenteditable", "")]);
    let req = el(&mut d, b, "textarea", &[("required", "")]);
    let sel = el(&mut d, b, "select", &[]);
    let hidden = el(&mut d, b, "input", &[("type", "hidden")]);
    assert!(matches(&d, rw, ":read-write") && !matches(&d, rw, ":read-only"));
    assert!(matches(&d, ro, ":read-only") && !matches(&d, ro, ":read-write"));
    assert!(matches(&d, p, ":read-only"));
    assert!(matches(&d, ce, ":read-write"));
    assert!(matches(&d, req, ":required") && !matches(&d, req, ":optional"));
    assert!(matches(&d, rw, ":optional") && matches(&d, sel, ":optional"));
    assert!(!matches(&d, hidden, ":optional") && !matches(&d, p, ":optional"));
}

#[test]
fn pseudo_classes_have_class_specificity() {
    let (mut d, b) = body();
    let i = el(&mut d, b, "input", &[("type", "checkbox"), ("checked", "")]);
    let sheet = parse_stylesheet(
        "input:checked { z-index: 3; position: relative } input { z-index: 9 }",
        Origin::Author,
    );
    let st = compute_styles(&d, &[user_agent_stylesheet(), &sheet]);
    assert!(format!("{:?}", st.get(i).unwrap().z_index).contains('3'));
}

fn style_of(tag: &str, attrs: &[(&str, &str)]) -> ComputedStyle {
    let (mut d, b) = body();
    let n = el(&mut d, b, tag, attrs);
    compute_styles(&d, &[user_agent_stylesheet()])
        .get(n)
        .unwrap()
        .clone()
}

/// The computed width in px (`ch` is resolved at computed-value time).
fn width_px(s: &ComputedStyle) -> f32 {
    match s.width {
        LengthPercentageAuto::Px(v) => v,
        other => panic!("width is {other:?}, not a length"),
    }
}

#[test]
fn text_field_size_sets_the_width_in_characters() {
    let w20 = width_px(&style_of("input", &[]));
    assert!(w20 > 20.0, "20 characters are wider than 20px: {w20}");
    let ch = w20 / 20.0;
    let w = |attrs: &[(&str, &str)]| width_px(&style_of("input", attrs));
    assert!((w(&[("size", "8")]) - 8.0 * ch).abs() < 0.01);
    // Zero and garbage fall back to 20; huge values are capped at 1000.
    for bad in ["0", "-3", "abc", ""] {
        assert!((w(&[("size", bad)]) - w20).abs() < 0.01, "{bad}");
    }
    assert!((w(&[("size", "99999999")]) - 1000.0 * ch).abs() < 0.5);
    // Other types: unknown types act as text; buttons and checkboxes have no `size` width.
    assert!((w(&[("type", "frobnicate"), ("size", "8")]) - 8.0 * ch).abs() < 0.01);
    assert_eq!(
        style_of("input", &[("type", "button"), ("size", "5")]).width,
        LengthPercentageAuto::Auto
    );
    assert_eq!(
        style_of("input", &[("type", "checkbox")]).width,
        LengthPercentageAuto::Px(13.0)
    );
}

#[test]
fn textarea_cols_and_rows() {
    let s = style_of("textarea", &[("cols", "30"), ("rows", "4")]);
    let s2 = style_of("textarea", &[]);
    assert!((width_px(&s) / 30.0 - width_px(&s2) / 20.0).abs() < 0.01);
    let h = |s: &ComputedStyle| match s.height {
        LengthPercentageAuto::Px(v) => v,
        other => panic!("{other:?}"),
    };
    assert!((h(&s) / 4.0 - h(&s2) / 2.0).abs() < 0.01);
}

#[test]
fn ua_styles_of_controls() {
    assert_eq!(style_of("input", &[]).display, Display::InlineBlock);
    assert_eq!(style_of("select", &[]).display, Display::InlineBlock);
    assert_eq!(
        style_of("input", &[("type", "hidden")]).display,
        Display::None
    );
    assert_eq!(
        style_of("input", &[("type", "HIDDEN")]).display,
        Display::None
    );
    assert_eq!(style_of("option", &[]).display, Display::None);
    // An author width wins over the `size` hint.
    let (mut d, b) = body();
    let n = el(&mut d, b, "input", &[("size", "5")]);
    let sheet = parse_stylesheet("input { width: 50px }", Origin::Author);
    let st = compute_styles(&d, &[user_agent_stylesheet(), &sheet]);
    assert_eq!(st.get(n).unwrap().width, LengthPercentageAuto::Px(50.0));
}
