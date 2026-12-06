//! Container query length units (CSS Containment 3 §6): parsing, computed values against the
//! recorded container sizes, the fallback to the viewport and `calc()` mixing.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// html > body > div#c > div#t. Returns (doc, c, t).
fn tree() -> (Document, NodeId, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let c = el(&mut d, body, "div", &[("id", "c")]);
    let t = el(&mut d, c, "div", &[("id", "t")]);
    (d, c, t)
}

fn author(css: &str) -> Stylesheet {
    parse_stylesheet(css, Origin::Author)
}

/// The style of `#t` for `css`, with the container `#c` recorded as `w` x `h` when given.
fn style_of(css: &str, size: Option<(f32, f32)>) -> ComputedStyle {
    let (d, c, t) = tree();
    let s = author(css);
    let mut sizes = ContainerSizes::new();
    if let Some((w, h)) = size {
        sizes.insert(c, w, h);
    }
    let vp = Viewport {
        width: 1000.0,
        height: 500.0,
        device_pixel_ratio: 1.0,
    };
    compute_styles_with_containers(&d, &[&s], vp, &sizes)
        .get(t)
        .unwrap()
        .clone()
}

fn width_px(s: &ComputedStyle) -> f32 {
    match s.width {
        LengthPercentageAuto::Px(p) => p,
        ref other => panic!("not a px width: {other:?}"),
    }
}

const INLINE: &str = "#c{container-type:inline-size}";
const SIZE: &str = "#c{container-type:size}";

#[test]
fn every_unit_parses() {
    for unit in ["cqw", "cqh", "cqi", "cqb", "cqmin", "cqmax", "CQW", "CqMin"] {
        let s = style_of(&format!("{SIZE}#t{{width:10{unit}}}"), Some((200.0, 100.0)));
        assert!(
            matches!(s.width, LengthPercentageAuto::Px(_)),
            "10{unit}: {:?}",
            s.width
        );
    }
}

#[test]
fn invalid_units_and_values_are_rejected() {
    // The invalid declarations are dropped, so the earlier 7px stays.
    for bad in [
        "10cq",
        "10cqx",
        "10cqwh",
        "cqw",
        "10 cqw",
        "calc(10cqx)",
        "calc(10cqw + 5)",
        "-cqw",
    ] {
        let s = style_of(
            &format!("{INLINE}#t{{width:7px;width:{bad}}}"),
            Some((200.0, 100.0)),
        );
        assert_eq!(width_px(&s), 7.0, "{bad}");
    }
}

#[test]
fn units_resolve_against_the_container_content_box() {
    let s = style_of(
        &format!("{SIZE}#t{{width:10cqw;height:20cqh;margin-left:5cqi;padding-top:50cqb}}"),
        Some((200.0, 100.0)),
    );
    assert_eq!(width_px(&s), 20.0);
    assert_eq!(s.height, LengthPercentageAuto::Px(20.0));
    assert_eq!(s.margin.left, LengthPercentageAuto::Px(10.0));
    assert_eq!(s.padding.top, LengthPercentage::Px(50.0));
}

#[test]
fn cqmin_and_cqmax_pick_the_smaller_and_larger_side() {
    let s = style_of(
        &format!("{SIZE}#t{{width:10cqmin;height:10cqmax}}"),
        Some((200.0, 100.0)),
    );
    assert_eq!(width_px(&s), 10.0);
    assert_eq!(s.height, LengthPercentageAuto::Px(20.0));
}

#[test]
fn the_nearest_container_wins_and_a_container_does_not_use_itself() {
    let (d, c, t) = tree();
    let s = author("#c,#t{container-type:inline-size} #c{width:10cqw} #t{width:10cqw}");
    let mut sizes = ContainerSizes::new();
    sizes.insert(c, 400.0, 10.0);
    sizes.insert(t, 100.0, 10.0);
    let st = compute_styles_with_containers(&d, &[&s], Viewport::default(), &sizes);
    // #c has no container ancestor: 10% of the 800px viewport. #t's nearest is #c.
    assert_eq!(st.get(c).unwrap().width, LengthPercentageAuto::Px(80.0));
    assert_eq!(st.get(t).unwrap().width, LengthPercentageAuto::Px(40.0));
}

#[test]
fn without_a_container_the_viewport_is_the_fallback() {
    // 1000 x 500 viewport; #c is not a container.
    let s = style_of("#t{width:10cqw;height:10cqh}", Some((200.0, 100.0)));
    assert_eq!(width_px(&s), 100.0);
    assert_eq!(s.height, LengthPercentageAuto::Px(50.0));
    // The same without any recorded size at all.
    let s = style_of("#t{width:10cqi;height:10cqb}", None);
    assert_eq!(width_px(&s), 100.0);
    assert_eq!(s.height, LengthPercentageAuto::Px(50.0));
}

#[test]
fn a_container_without_a_recorded_size_falls_back() {
    // First pass: the container exists but nothing is recorded yet.
    let s = style_of(&format!("{SIZE}#t{{width:10cqw;height:10cqh}}"), None);
    assert_eq!(width_px(&s), 100.0);
    assert_eq!(s.height, LengthPercentageAuto::Px(50.0));
}

#[test]
fn cqh_needs_a_size_container() {
    // `inline-size` is eligible for the width only; the height falls back to the viewport.
    let s = style_of(
        &format!("{INLINE}#t{{width:10cqw;height:10cqh}}"),
        Some((200.0, 100.0)),
    );
    assert_eq!(width_px(&s), 20.0);
    assert_eq!(s.height, LengthPercentageAuto::Px(50.0));
}

#[test]
fn each_axis_uses_its_own_nearest_eligible_container() {
    // #c is a size container, #m an inline-size container inside it: cqw sees #m, cqh sees #c.
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let c = el(&mut d, body, "div", &[("id", "c")]);
    let m = el(&mut d, c, "div", &[("id", "m")]);
    let t = el(&mut d, m, "div", &[("id", "t")]);
    let s = author(
        "#c{container-type:size} #m{container-type:inline-size} \
         #t{width:10cqw;height:10cqh;margin-left:10cqmin}",
    );
    let mut sizes = ContainerSizes::new();
    sizes.insert(c, 800.0, 300.0);
    sizes.insert(m, 200.0, 50.0);
    let st = compute_styles_with_containers(&d, &[&s], Viewport::default(), &sizes);
    let t = st.get(t).unwrap();
    assert_eq!(t.width, LengthPercentageAuto::Px(20.0));
    assert_eq!(t.height, LengthPercentageAuto::Px(30.0));
    // cqmin = min(cqw of #m, cqh of #c) = min(2, 3) = 2px per 1.
    assert_eq!(t.margin.left, LengthPercentageAuto::Px(20.0));
}

#[test]
fn calc_mixes_the_units_with_others() {
    let s = style_of(
        &format!("{SIZE}#t{{width:calc(50cqw - 10px + 1em);height:calc(10cqh + 10cqw)}}"),
        Some((200.0, 100.0)),
    );
    // 100px - 10px + 16px (font-size 16px).
    assert_eq!(width_px(&s), 106.0);
    assert_eq!(s.height, LengthPercentageAuto::Px(30.0));
    // Percentages stay symbolic next to a cq unit.
    let s = style_of(
        &format!("{SIZE}#t{{width:calc(50% + 10cqw)}}"),
        Some((200.0, 100.0)),
    );
    let LengthPercentageAuto::Calc(c) = s.width else {
        panic!("calc expected: {:?}", s.width);
    };
    assert_eq!(c.resolve(100.0), 70.0);
    // min / max / clamp.
    let s = style_of(
        &format!("{SIZE}#t{{width:clamp(10px, 50cqw, 60px);height:min(10cqh, 5cqw)}}"),
        Some((200.0, 100.0)),
    );
    assert_eq!(width_px(&s), 60.0);
    assert_eq!(s.height, LengthPercentageAuto::Px(10.0));
}

#[test]
fn font_size_in_cq_units_and_em_lengths_follow() {
    let s = style_of(
        &format!("{SIZE}#t{{font-size:10cqw;width:2em}}"),
        Some((200.0, 100.0)),
    );
    assert_eq!(s.font_size, 20.0);
    assert_eq!(width_px(&s), 40.0);
}

#[test]
fn units_in_custom_properties_resolve_where_used() {
    let s = style_of(
        &format!("{SIZE}#c{{--w:10cqw}} #t{{width:var(--w)}}"),
        Some((200.0, 100.0)),
    );
    assert_eq!(width_px(&s), 20.0);
}

#[test]
fn the_first_pass_matters_only_when_the_document_uses_the_units() {
    let (d, _, t) = tree();
    let plain = author("#t{width:10px}");
    assert!(!plain.uses_cq_units());
    assert!(!needs_container_pass(&d, &[&plain]));
    // `container-type` alone needs no second pass.
    let ct = author("#c{container-type:size}");
    assert!(!needs_container_pass(&d, &[&ct]));
    let units = author("#t{width:10cqw}");
    assert!(units.uses_cq_units());
    assert!(needs_container_pass(&d, &[&units]));
    let rules = author("@container (min-width:1px){#t{width:1px}}");
    assert!(needs_container_pass(&d, &[&rules]));
    // A `style` attribute counts, too.
    let mut d = d;
    d.set_attribute(t, "style", "width:5CQI");
    assert!(needs_container_pass(&d, &[&plain]));
}
