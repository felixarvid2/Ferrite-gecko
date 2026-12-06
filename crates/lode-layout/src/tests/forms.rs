//! Form controls (HTML §15.5): the content a control paints comes from its attributes, a
//! checkbox or radio button is a replaced box with a mark, a select is a box with its selected
//! option's label and an arrow.
//!
//! The fake text system makes every character 8px wide and every line 19.2px tall at 16px.

use lode_dom::Attribute;

use super::*;
use crate::ControlMark;

/// Appends an element with attributes to `parent`.
fn control(
    d: &mut Doc,
    parent: NodeId,
    name: &str,
    attrs: &[(&str, &str)],
    style: ComputedStyle,
) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = d.doc.create_element(name, a);
    d.doc.append_child(parent, n).unwrap();
    d.styles.set(n, style);
    n
}

fn layout_control(
    name: &str,
    attrs: &[(&str, &str)],
    style: impl FnOnce(&mut ComputedStyle),
    children: impl FnOnce(&mut Doc, NodeId),
) -> LayoutBox {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, Some(400.0));
    let mut s = ib();
    style(&mut s);
    let n = control(&mut d, p, name, attrs, s);
    children(&mut d, n);
    let t = d.layout();
    get_any(&t, n).clone()
}

#[test]
fn text_input_paints_its_value_on_one_line() {
    let b = layout_control(
        "input",
        &[("value", "Hello\nworld")],
        |s| s.width = LPA::Px(200.0),
        |_, _| {},
    );
    assert_eq!(line_texts(&b), ["Helloworld"]);
    assert_eq!(b.dimensions.content.width, 200.0);
}

#[test]
fn placeholder_paints_grey_only_while_the_value_is_empty() {
    let b = layout_control(
        "input",
        &[("placeholder", "Name")],
        |s| s.width = LPA::Px(200.0),
        |_, _| {},
    );
    assert_eq!(line_texts(&b), ["Name"]);
    let c = b.lines[0].fragments[0].color;
    assert_eq!((c.r, c.g, c.b), (117, 117, 117));
    let b = layout_control(
        "input",
        &[("placeholder", "Name"), ("value", "Bob")],
        |s| s.width = LPA::Px(200.0),
        |_, _| {},
    );
    assert_eq!(line_texts(&b), ["Bob"]);
    assert_ne!(b.lines[0].fragments[0].color.r, 117);
}

#[test]
fn password_paints_bullets_and_buttons_their_label() {
    let b = layout_control(
        "input",
        &[("type", "password"), ("value", "abcd")],
        |_| {},
        |_, _| {},
    );
    assert_eq!(line_texts(&b), ["\u{2022}\u{2022}\u{2022}\u{2022}"]);
    // A button sizes to its label: 6 characters of 8px.
    let b = layout_control("input", &[("type", "submit")], |_| {}, |_, _| {});
    assert_eq!(line_texts(&b), ["Submit"]);
    assert_eq!(b.dimensions.content.width, 48.0);
    let b = layout_control(
        "input",
        &[("type", "reset"), ("value", "Go")],
        |_| {},
        |_, _| {},
    );
    assert_eq!(b.dimensions.content.width, 16.0);
}

#[test]
fn button_element_lays_out_its_children() {
    let b = layout_control(
        "button",
        &[],
        |_| {},
        |d, n| {
            d.text(n, "Click me");
        },
    );
    assert_eq!(line_texts(&b), ["Click me"]);
    assert_eq!(b.dimensions.content.width, 64.0);
}

#[test]
fn textarea_wraps_its_text() {
    let b = layout_control(
        "textarea",
        &[],
        |s| {
            s.width = LPA::Px(80.0);
            s.white_space_collapse = lode_css::WhiteSpaceCollapse::Preserve;
        },
        |d, n| {
            d.text(n, "aaaa bbbb cccc");
        },
    );
    // The control shows the text node's content through the control text (wrapped in 80px:
    // ten characters per line).
    assert_eq!(line_texts(&b), ["aaaa bbbb ", "cccc"]);
}

#[test]
fn checkbox_and_radio_are_replaced_boxes_with_a_mark() {
    for (ty, checked) in [("checkbox", true), ("checkbox", false), ("radio", true)] {
        let attrs: Vec<(&str, &str)> = if checked {
            vec![("type", ty), ("checked", "")]
        } else {
            vec![("type", ty)]
        };
        let b = layout_control(
            "input",
            &attrs,
            |s| {
                s.width = LPA::Px(13.0);
                s.height = LPA::Px(13.0);
            },
            |_, _| {},
        );
        assert_eq!(
            (b.dimensions.content.width, b.dimensions.content.height),
            (13.0, 13.0)
        );
        let mark = b.replaced.as_ref().and_then(|r| r.control);
        let want = if ty == "checkbox" {
            ControlMark::Checkbox {
                checked,
                disabled: false,
            }
        } else {
            ControlMark::Radio {
                checked,
                disabled: false,
            }
        };
        assert_eq!(mark, Some(want));
    }
    let b = layout_control(
        "input",
        &[("type", "checkbox"), ("disabled", "")],
        |s| {
            s.width = LPA::Px(13.0);
            s.height = LPA::Px(13.0);
        },
        |_, _| {},
    );
    assert_eq!(
        b.replaced.and_then(|r| r.control),
        Some(ControlMark::Checkbox {
            checked: false,
            disabled: true
        })
    );
}

#[test]
fn select_shows_the_selected_option_or_the_first() {
    let opts = |sel: Option<usize>| {
        move |d: &mut Doc, n: NodeId| {
            for (i, label) in ["One", "Two", "Three"].into_iter().enumerate() {
                let attrs: Vec<(&str, &str)> = if sel == Some(i) {
                    vec![("selected", "")]
                } else {
                    vec![]
                };
                let o = control(d, n, "option", &attrs, ComputedStyle::default());
                d.text(o, label);
            }
        }
    };
    let b = layout_control("select", &[], |_| {}, opts(None));
    assert_eq!(line_texts(&b), ["One"]);
    let b = layout_control("select", &[], |_| {}, opts(Some(2)));
    assert_eq!(line_texts(&b), ["Three"]);
    assert_eq!(b.dimensions.content.width, 40.0);
    assert_eq!(
        b.replaced.and_then(|r| r.control),
        Some(ControlMark::SelectArrow { disabled: false })
    );
    // A `multiple` list box has no implicit selection and no arrow.
    let b = layout_control("select", &[("multiple", "")], |_| {}, opts(None));
    // Empty, but still one line high (a no-break space).
    assert_eq!(line_texts(&b), ["\u{a0}"]);
    assert!(b.replaced.is_none());
}

#[test]
fn control_text_is_capped() {
    let long = "x".repeat(100_000);
    let b = layout_control(
        "input",
        &[("value", long.as_str())],
        |s| s.width = LPA::Px(100.0),
        |_, _| {},
    );
    let n: usize = line_texts(&b).iter().map(|t| t.chars().count()).sum();
    assert_eq!(n, lode_dom::forms::MAX_CONTROL_CHARS);
}
