//! `overflow-clip-margin` (CSS Overflow 3 §3.2): grammar, computed values, not inherited.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// Computed styles of a parent with `parent_css` and its child `span` (with `child_css`).
fn pair(parent_css: &str, child_css: &str) -> (ComputedStyle, ComputedStyle) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let p = el(&mut d, body, "div", &[("style", parent_css)]);
    let c = el(&mut d, p, "span", &[("style", child_css)]);
    let s = parse_stylesheet("", Origin::Author);
    let st = compute_styles(&d, &[user_agent_stylesheet(), &s]);
    (st.get(p).unwrap().clone(), st.get(c).unwrap().clone())
}

fn get(v: &str) -> (OverflowClipBox, f32) {
    let s = pair(&format!("overflow-clip-margin:{v}"), "").0;
    (s.overflow_clip_box, s.overflow_clip_margin)
}

#[test]
fn initial_is_padding_box_zero() {
    let s = pair("", "").0;
    assert_eq!(
        (s.overflow_clip_box, s.overflow_clip_margin),
        (OverflowClipBox::PaddingBox, 0.0)
    );
}

#[test]
fn valid_orders() {
    use OverflowClipBox::*;
    assert_eq!(get("10px"), (PaddingBox, 10.0));
    assert_eq!(get("content-box"), (ContentBox, 0.0));
    assert_eq!(get("border-box"), (BorderBox, 0.0));
    assert_eq!(get("padding-box"), (PaddingBox, 0.0));
    assert_eq!(get("content-box 4px"), (ContentBox, 4.0));
    assert_eq!(get("4px content-box"), (ContentBox, 4.0));
    assert_eq!(get("BORDER-BOX 0"), (BorderBox, 0.0));
    assert_eq!(get("2em"), (PaddingBox, 32.0));
}

#[test]
fn invalid_values_are_dropped() {
    let keep = "overflow-clip-margin:content-box 3px;";
    for bad in [
        "-1px",
        "content-box -1px",
        "5%",
        "5",
        "none",
        "auto",
        "margin-box",
        "content-box border-box",
        "1px 2px",
        "content-box 1px 2px",
        "",
        "calc(1px + 2px)",
    ] {
        let s = pair(&format!("{keep}overflow-clip-margin:{bad}"), "").0;
        assert_eq!(
            (s.overflow_clip_box, s.overflow_clip_margin),
            (OverflowClipBox::ContentBox, 3.0),
            "{bad:?} should be invalid"
        );
    }
}

#[test]
fn not_inherited_unless_asked() {
    let (_, c) = pair("overflow-clip-margin:content-box 6px", "");
    assert_eq!(
        (c.overflow_clip_box, c.overflow_clip_margin),
        (OverflowClipBox::PaddingBox, 0.0)
    );
    let (_, c) = pair(
        "overflow-clip-margin:content-box 6px",
        "overflow-clip-margin:inherit",
    );
    assert_eq!(
        (c.overflow_clip_box, c.overflow_clip_margin),
        (OverflowClipBox::ContentBox, 6.0)
    );
}

#[test]
fn huge_lengths_are_capped() {
    let (_, m) = get("1e30px");
    assert!(m.is_finite() && m <= 1.0e7, "{m}");
}
