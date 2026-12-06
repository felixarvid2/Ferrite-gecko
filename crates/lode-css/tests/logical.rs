//! CSS Logical Properties 1 (flow-relative names mapped through the cascade by `direction`) and
//! the `place-*` shorthands (CSS Box Alignment 3).

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn page() -> (Document, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    (d, body)
}

fn styles(d: &Document, css: &str) -> StyledDocument {
    let s = parse_stylesheet(css, Origin::Author);
    compute_styles(d, &[user_agent_stylesheet(), &s])
}

/// Computed style of a `div` with the given `style` attribute.
fn one(css: &str) -> ComputedStyle {
    let (mut d, body) = page();
    let n = el(&mut d, body, "div", &[("style", css)]);
    styles(&d, "").get(n).unwrap().clone()
}

fn px(v: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::Px(v)
}

fn lp(v: f32) -> LengthPercentage {
    LengthPercentage::Px(v)
}

const AUTO: LengthPercentageAuto = LengthPercentageAuto::Auto;

fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

// ---- place-* ----

#[test]
fn place_items_one_and_two_values() {
    let s = one("place-items: center");
    assert_eq!(s.align_items, AlignItems::Center);
    assert_eq!(s.justify_items, AlignItems::Center);
    let s = one("place-items: start end");
    assert_eq!(s.align_items, AlignItems::Start);
    assert_eq!(s.justify_items, AlignItems::End);
    let s = one("place-items: flex-end center");
    assert_eq!(s.align_items, AlignItems::FlexEnd);
    assert_eq!(s.justify_items, AlignItems::Center);
    let s = one("place-items: baseline center");
    assert_eq!(s.align_items, AlignItems::Baseline);
    assert_eq!(s.justify_items, AlignItems::Center);
}

#[test]
fn place_items_invalid() {
    // `auto` is not an `align-items` value; an invalid declaration leaves the earlier one alone.
    for bad in [
        "place-items: auto",
        "place-items: center auto",
        "place-items: sideways",
        "place-items: center center center",
        "place-items: 10px",
        "place-items:",
        // `baseline` is not valid for `justify-items` here.
        "place-items: baseline",
        "place-items: center baseline",
    ] {
        let s = one(&format!("place-items: end; {bad}"));
        assert_eq!(s.align_items, AlignItems::End, "{bad}");
        assert_eq!(s.justify_items, AlignItems::End, "{bad}");
    }
}

#[test]
fn place_content_forms() {
    let s = one("place-content: center");
    assert_eq!(s.align_content, AlignContent::Center);
    assert_eq!(s.justify_content, JustifyContent::Center);
    let s = one("place-content: space-between end");
    assert_eq!(s.align_content, AlignContent::SpaceBetween);
    assert_eq!(s.justify_content, JustifyContent::End);
    let s = one("place-content: end; place-content: auto");
    assert_eq!(s.align_content, AlignContent::End);
    assert_eq!(s.justify_content, JustifyContent::End);
    let s = one("place-content: start; place-content: start nope");
    assert_eq!(s.justify_content, JustifyContent::Start);
}

#[test]
fn place_self_accepts_auto() {
    let s = one("place-self: center");
    assert_eq!(s.align_self, Some(AlignItems::Center));
    assert_eq!(s.justify_self, Some(AlignItems::Center));
    let s = one("place-self: center; place-self: auto");
    assert_eq!(s.align_self, None);
    assert_eq!(s.justify_self, None);
    let s = one("place-self: auto end");
    assert_eq!(s.align_self, None);
    assert_eq!(s.justify_self, Some(AlignItems::End));
}

#[test]
fn place_shorthand_css_wide_keywords_and_var() {
    let s = one("place-items: center; place-items: initial");
    assert_eq!(s.align_items, AlignItems::Stretch);
    let s = one("--a: end; --b: center; place-items: var(--a) var(--b)");
    assert_eq!(s.align_items, AlignItems::End);
    assert_eq!(s.justify_items, AlignItems::Center);
}

#[test]
fn place_later_longhand_wins() {
    let s = one("place-items: center; justify-items: end");
    assert_eq!(s.align_items, AlignItems::Center);
    assert_eq!(s.justify_items, AlignItems::End);
    let s = one("align-items: start; place-items: center");
    assert_eq!(s.align_items, AlignItems::Center);
}

// ---- logical properties ----

#[test]
fn inset_shorthand_and_logical_inset() {
    let s = one("inset: 1px 2px 3px 4px");
    assert_eq!(s.inset.top, px(1.0));
    assert_eq!(s.inset.right, px(2.0));
    assert_eq!(s.inset.bottom, px(3.0));
    assert_eq!(s.inset.left, px(4.0));
    let s = one("inset: 5px 6px");
    assert_eq!((s.inset.top, s.inset.right), (px(5.0), px(6.0)));
    let s = one("inset: auto");
    assert_eq!(s.inset.left, AUTO);
    let s = one("inset: 7px; inset: 1px 2px 3px 4px 5px");
    assert_eq!(s.inset.top, px(7.0));
    let s = one("inset-inline: 1px 2px; inset-block: 3px 4px");
    assert_eq!(s.inset.left, px(1.0));
    assert_eq!(s.inset.right, px(2.0));
    assert_eq!(s.inset.top, px(3.0));
    assert_eq!(s.inset.bottom, px(4.0));
    let s = one("direction: rtl; inset-inline-start: 9px; inset-block-end: 8px");
    assert_eq!(s.inset.right, px(9.0));
    assert_eq!(s.inset.left, AUTO);
    assert_eq!(s.inset.bottom, px(8.0));
}

#[test]
fn margin_and_padding_one_and_two_values() {
    let s = one("margin-inline: 3px; margin-block: 4px 5px");
    assert_eq!((s.margin.left, s.margin.right), (px(3.0), px(3.0)));
    assert_eq!((s.margin.top, s.margin.bottom), (px(4.0), px(5.0)));
    let s = one("margin-inline: 3px auto");
    assert_eq!((s.margin.left, s.margin.right), (px(3.0), AUTO));
    let s = one("padding-inline: 1px 2px; padding-block: 6px");
    assert_eq!((s.padding.left, s.padding.right), (lp(1.0), lp(2.0)));
    assert_eq!((s.padding.top, s.padding.bottom), (lp(6.0), lp(6.0)));
    let s = one("margin-inline-start: 1px; margin-inline-end: 2px; \
         margin-block-start: 3px; margin-block-end: 4px");
    assert_eq!(
        s.margin,
        Edges {
            top: px(3.0),
            right: px(2.0),
            bottom: px(4.0),
            left: px(1.0)
        }
    );
    let s = one("padding-inline-start: 1px; padding-inline-end: 2px; \
         padding-block-start: 3px; padding-block-end: 4px");
    assert_eq!(
        s.padding,
        Edges {
            top: lp(3.0),
            right: lp(2.0),
            bottom: lp(4.0),
            left: lp(1.0)
        }
    );
    // calc() is one component.
    let s = one("margin-inline: calc(1px + 2px) 5px");
    assert_eq!(s.margin.left, px(3.0));
    assert_eq!(s.margin.right, px(5.0));
}

#[test]
fn logical_inherit_keyword() {
    let (mut d, body) = page();
    let a = el(
        &mut d,
        body,
        "div",
        &[("style", "margin-left: 7px; margin-right: 9px")],
    );
    let b = el(&mut d, a, "div", &[("style", "margin-inline: inherit")]);
    let st = styles(&d, "");
    let s = st.get(b).unwrap();
    assert_eq!((s.margin.left, s.margin.right), (px(7.0), px(9.0)));
}

#[test]
fn logical_sizes() {
    let s = one(
        "inline-size: 10px; block-size: 20px; min-inline-size: 1px; max-inline-size: 30px; \
         min-block-size: 2px; max-block-size: 40px",
    );
    assert_eq!(s.width, px(10.0));
    assert_eq!(s.height, px(20.0));
    assert_eq!(s.min_width, px(1.0));
    assert_eq!(s.min_height, px(2.0));
    assert_eq!(s.max_width, px(30.0));
    assert_eq!(s.max_height, px(40.0));
    // Sizes ignore direction.
    let s = one("direction: rtl; inline-size: 10px");
    assert_eq!(s.width, px(10.0));
    // Same value rules as the physical property.
    let s = one("width: 5px; inline-size: -3px");
    assert_eq!(s.width, px(5.0));
    let s = one("inline-size: 50%");
    assert_eq!(s.width, LengthPercentageAuto::Percent(50.0));
}

#[test]
fn logical_borders() {
    let s = one(
        "border-inline-start-width: 3px; border-inline-start-style: solid; \
         border-inline-end: 5px dashed #f00",
    );
    assert_eq!((s.border_width.left, s.border_width.right), (3.0, 5.0));
    assert_eq!(s.border_style.left, BorderStyle::Solid);
    assert_eq!(s.border_style.right, BorderStyle::Dashed);
    assert_eq!(s.border_color.right, rgb(255, 0, 0));
    let s = one("border-block: 2px solid; border-inline-width: 1px 4px; \
         border-inline-style: solid dotted");
    assert_eq!((s.border_width.top, s.border_width.bottom), (2.0, 2.0));
    assert_eq!((s.border_width.left, s.border_width.right), (1.0, 4.0));
    assert_eq!(s.border_style.left, BorderStyle::Solid);
    assert_eq!(s.border_style.right, BorderStyle::Dotted);
    let s = one(
        "direction: rtl; border-inline-start: 6px solid; border-inline-end-color: #0f0; \
         border-inline-end-style: solid; border-inline-end-width: 1px",
    );
    assert_eq!(s.border_width.right, 6.0);
    assert_eq!(s.border_width.left, 1.0);
    assert_eq!(s.border_color.left, rgb(0, 255, 0));
    let s = one(
        "border-block-start-color: #00f; border-block-end-width: 7px; \
         border-block-end-style: solid",
    );
    assert_eq!(s.border_color.top, rgb(0, 0, 255));
    assert_eq!(s.border_width.bottom, 7.0);
}

#[test]
fn rtl_maps_inline_start_to_right() {
    let s = one("margin-inline-start: 10px");
    assert_eq!((s.margin.left, s.margin.right), (px(10.0), px(0.0)));
    let s = one("direction: rtl; margin-inline-start: 10px");
    assert_eq!((s.margin.left, s.margin.right), (px(0.0), px(10.0)));
    let s = one("direction: rtl; margin-inline: 1px 2px");
    assert_eq!((s.margin.left, s.margin.right), (px(2.0), px(1.0)));
    // Declaration order inside the block does not matter for `direction`.
    let s = one("margin-inline-end: 4px; direction: rtl");
    assert_eq!((s.margin.left, s.margin.right), (px(4.0), px(0.0)));
    // The block axis is not affected.
    let s = one("direction: rtl; padding-block-start: 5px");
    assert_eq!(s.padding.top, lp(5.0));
}

#[test]
fn rtl_through_dir_attribute_and_inheritance() {
    let (mut d, body) = page();
    let a = el(&mut d, body, "div", &[("dir", "rtl")]);
    let b = el(&mut d, a, "div", &[]);
    let c = el(&mut d, b, "div", &[("dir", "ltr")]);
    let css = "div { padding-inline-start: 10px; margin-inline-end: 3px }";
    let st = styles(&d, css);
    // `b` inherits `rtl` from `a`; `c` is `ltr` again.
    for n in [a, b] {
        let s = st.get(n).unwrap();
        assert_eq!((s.padding.left, s.padding.right), (lp(0.0), lp(10.0)));
        assert_eq!((s.margin.left, s.margin.right), (px(3.0), px(0.0)));
    }
    let s = st.get(c).unwrap();
    assert_eq!((s.padding.left, s.padding.right), (lp(10.0), lp(0.0)));
    assert_eq!((s.margin.left, s.margin.right), (px(0.0), px(3.0)));
}

#[test]
fn direction_from_another_rule_applies_to_logical() {
    let (mut d, body) = page();
    let n = el(&mut d, body, "p", &[("class", "x")]);
    let st = styles(&d, "p { margin-inline-start: 8px } .x { direction: rtl }");
    let s = st.get(n).unwrap();
    assert_eq!((s.margin.left, s.margin.right), (px(0.0), px(8.0)));
    // `direction: initial` is ltr even inside an rtl parent; `inherit` keeps rtl.
    let (mut d, body) = page();
    let a = el(&mut d, body, "div", &[("dir", "rtl")]);
    let init = el(
        &mut d,
        a,
        "div",
        &[("style", "direction: initial; margin-inline-start: 1px")],
    );
    let inh = el(
        &mut d,
        a,
        "div",
        &[("style", "direction: inherit; margin-inline-start: 1px")],
    );
    let st = styles(&d, "");
    assert_eq!(st.get(init).unwrap().margin.left, px(1.0));
    assert_eq!(st.get(inh).unwrap().margin.right, px(1.0));
}

#[test]
fn later_physical_beats_earlier_logical_and_vice_versa() {
    let s = one("margin-inline-start: 5px; margin-left: 9px");
    assert_eq!(s.margin.left, px(9.0));
    let s = one("margin-left: 9px; margin-inline-start: 5px");
    assert_eq!(s.margin.left, px(5.0));
    // In rtl the logical declaration lands on the right side, so it competes with
    // `margin-right` and leaves `margin-left` alone.
    let s = one("direction: rtl; margin-right: 9px; margin-left: 2px; margin-inline-start: 5px");
    assert_eq!((s.margin.left, s.margin.right), (px(2.0), px(5.0)));
    let s = one("direction: rtl; margin-inline-start: 5px; margin-right: 9px");
    assert_eq!(s.margin.right, px(9.0));
    // A physical shorthand overrides an earlier logical longhand and vice versa.
    let s = one("padding-inline-end: 4px; padding: 1px");
    assert_eq!((s.padding.left, s.padding.right), (lp(1.0), lp(1.0)));
    let s = one("padding: 1px; padding-inline-end: 4px");
    assert_eq!((s.padding.left, s.padding.right), (lp(1.0), lp(4.0)));
    // Across rules: source order, then specificity.
    let (mut d, body) = page();
    let n = el(&mut d, body, "p", &[]);
    let st = styles(&d, "p { margin-left: 1px } p { margin-inline-start: 2px }");
    assert_eq!(st.get(n).unwrap().margin.left, px(2.0));
    let st = styles(&d, "p { margin-inline-start: 2px } p { margin-left: 1px }");
    assert_eq!(st.get(n).unwrap().margin.left, px(1.0));
    let st = styles(
        &d,
        "body p { margin-inline-start: 3px } p { margin-left: 1px }",
    );
    assert_eq!(st.get(n).unwrap().margin.left, px(3.0));
}

#[test]
fn important_interplay() {
    let s = one("margin-inline-start: 5px !important; margin-left: 9px");
    assert_eq!(s.margin.left, px(5.0));
    let s = one("margin-left: 9px !important; margin-inline-start: 5px");
    assert_eq!(s.margin.left, px(9.0));
    let s = one("margin-inline: 1px 2px !important; margin: 7px");
    assert_eq!((s.margin.left, s.margin.right), (px(1.0), px(2.0)));
    assert_eq!(s.margin.top, px(7.0));
    // An author `!important` rule beats a normal inline logical declaration.
    let (mut d, body) = page();
    let n = el(&mut d, body, "p", &[("style", "padding-inline-start: 1px")]);
    let st = styles(&d, "p { padding-left: 20px !important }");
    assert_eq!(st.get(n).unwrap().padding.left, lp(20.0));
    // An `!important` direction applies to normal logical declarations.
    let s = one("direction: rtl !important; direction: ltr; margin-inline-start: 6px");
    assert_eq!(s.margin.right, px(6.0));
}

#[test]
fn logical_and_physical_follow_layer_order() {
    let (mut d, body) = page();
    let n = el(&mut d, body, "p", &[]);
    let css = "@layer a, b; @layer b { p { margin-left: 1px } } \
               @layer a { p { margin-inline-start: 2px } }";
    assert_eq!(styles(&d, css).get(n).unwrap().margin.left, px(1.0));
    let css = "@layer a, b; @layer b { p { margin-inline-start: 1px } } \
               @layer a { p { margin-left: 2px } }";
    assert_eq!(styles(&d, css).get(n).unwrap().margin.left, px(1.0));
    // Unlayered beats layered.
    let css = "@layer b { p { margin-inline-start: 1px } } p { margin-left: 3px }";
    assert_eq!(styles(&d, css).get(n).unwrap().margin.left, px(3.0));
}

#[test]
fn invalid_logical_values_are_dropped() {
    for bad in [
        "margin-inline: 1px 2px 3px",
        "margin-inline: foo",
        "margin-inline-start: red",
        "margin-block:",
        "padding-inline: -1px",
        "padding-inline-start: auto",
        "inline-size: sideways",
        "min-inline-size: -1px",
        "border-inline-start-width: -1px",
        "border-inline-start-style: 3px",
        "border-inline-color: 1px",
        "border-inline-width: 1px 2px 3px",
        "inset-inline: 1px 2px 3px",
    ] {
        let s = one(&format!("margin: 1px; padding: 2px; {bad}"));
        assert_eq!(s.margin, Edges::all(px(1.0)), "{bad}");
        assert_eq!(s.padding, Edges::all(lp(2.0)), "{bad}");
        assert_eq!(s.width, AUTO, "{bad}");
        assert_eq!(s.border_width, Edges::all(0.0), "{bad}");
        assert_eq!(s.inset, Edges::all(AUTO), "{bad}");
    }
    // A valid declaration after an invalid one still applies.
    let s = one("margin-inline: 1px 2px 3px; margin-inline: 4px");
    assert_eq!((s.margin.left, s.margin.right), (px(4.0), px(4.0)));
    // Unknown logical-looking names are unsupported.
    let s = one("margin-inline-middle: 4px; margin-trim: block");
    assert_eq!(s.margin, Edges::all(px(0.0)));
}

#[test]
fn logical_with_var() {
    let s = one("--a: 5px; --b: 7px; margin-inline-start: var(--a); margin-inline-end: var(--b)");
    assert_eq!((s.margin.left, s.margin.right), (px(5.0), px(7.0)));
    let s = one("direction: rtl; --a: 5px; margin-inline: var(--a) 1px");
    assert_eq!((s.margin.left, s.margin.right), (px(1.0), px(5.0)));
    let s = one("--bw: 3px solid; direction: rtl; border-inline-start: var(--bw)");
    assert_eq!(s.border_width.right, 3.0);
    assert_eq!(s.border_style.right, BorderStyle::Solid);
    // Invalid at computed-value time: the initial value.
    let s = one("--a: red; margin-inline-start: var(--a)");
    assert_eq!(s.margin.left, px(0.0));
}

#[test]
fn ua_lists_pad_the_inline_start_in_rtl() {
    let (mut d, body) = page();
    let ul = el(&mut d, body, "ul", &[]);
    let rtl_ul = el(&mut d, body, "ul", &[("dir", "rtl")]);
    let nested = el(&mut d, rtl_ul, "ol", &[]);
    let styled_rtl = el(&mut d, body, "ol", &[("style", "direction: rtl")]);
    let st = styles(&d, "");
    let p = |n| st.get(n).unwrap().padding;
    assert_eq!((p(ul).left, p(ul).right), (lp(40.0), lp(0.0)));
    assert_eq!((p(rtl_ul).left, p(rtl_ul).right), (lp(0.0), lp(40.0)));
    assert_eq!((p(nested).left, p(nested).right), (lp(0.0), lp(40.0)));
    assert_eq!(
        (p(styled_rtl).left, p(styled_rtl).right),
        (lp(0.0), lp(40.0))
    );
}
