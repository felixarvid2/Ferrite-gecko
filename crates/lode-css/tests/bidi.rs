//! `direction`, `unicode-bidi`, the `dir` attribute and `text-align: start | end | match-parent`
//! through the cascade.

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

fn one(css: &str) -> ComputedStyle {
    let (mut d, body) = page();
    let n = el(&mut d, body, "div", &[("style", css)]);
    styles(&d, "").get(n).unwrap().clone()
}

#[test]
fn direction_parses_and_inherits() {
    assert_eq!(one("direction: rtl").direction, Direction::Rtl);
    assert_eq!(one("direction: LTR").direction, Direction::Ltr);
    assert_eq!(one("").direction, Direction::Ltr);
    // Invalid values drop the declaration.
    assert_eq!(
        one("direction: rtl; direction: sideways").direction,
        Direction::Rtl
    );
    assert_eq!(one("direction: rtl ltr").direction, Direction::Ltr);
    let (mut d, body) = page();
    let a = el(&mut d, body, "div", &[("style", "direction: rtl")]);
    let b = el(&mut d, a, "span", &[]);
    let c = el(&mut d, a, "span", &[("style", "direction: initial")]);
    let st = styles(&d, "");
    assert_eq!(st.get(b).unwrap().direction, Direction::Rtl);
    assert_eq!(st.get(c).unwrap().direction, Direction::Ltr);
}

#[test]
fn unicode_bidi_values_and_non_inheritance() {
    for (v, want) in [
        ("normal", UnicodeBidi::Normal),
        ("embed", UnicodeBidi::Embed),
        ("isolate", UnicodeBidi::Isolate),
        ("bidi-override", UnicodeBidi::BidiOverride),
        ("isolate-override", UnicodeBidi::IsolateOverride),
        ("plaintext", UnicodeBidi::Plaintext),
    ] {
        assert_eq!(one(&format!("unicode-bidi: {v}")).unicode_bidi, want, "{v}");
    }
    for bad in [
        "unicode-bidi: override",
        "unicode-bidi: embed isolate",
        "unicode-bidi: 1",
    ] {
        assert_eq!(one(bad).unicode_bidi, UnicodeBidi::Normal, "{bad}");
    }
    let (mut d, body) = page();
    let a = el(&mut d, body, "div", &[("style", "unicode-bidi: embed")]);
    let b = el(&mut d, a, "span", &[]);
    assert_eq!(
        styles(&d, "").get(b).unwrap().unicode_bidi,
        UnicodeBidi::Normal
    );
}

#[test]
fn dir_attribute_maps_to_direction_and_isolate() {
    let (mut d, body) = page();
    let rtl = el(&mut d, body, "div", &[("dir", "rtl")]);
    let upper = el(&mut d, body, "div", &[("dir", "RTL")]);
    let ltr = el(&mut d, rtl, "span", &[("dir", "ltr")]);
    let plain = el(&mut d, body, "div", &[]);
    let bogus = el(&mut d, rtl, "span", &[("dir", "sideways")]);
    let st = styles(&d, "");
    let g = |n| st.get(n).unwrap().clone();
    assert_eq!(g(rtl).direction, Direction::Rtl);
    assert_eq!(g(rtl).unicode_bidi, UnicodeBidi::Isolate);
    assert_eq!(g(upper).direction, Direction::Rtl);
    assert_eq!(g(ltr).direction, Direction::Ltr);
    assert_eq!(g(ltr).unicode_bidi, UnicodeBidi::Isolate);
    assert_eq!(g(plain).direction, Direction::Ltr);
    assert_eq!(g(plain).unicode_bidi, UnicodeBidi::Normal);
    // An invalid value is ignored: the direction is inherited, no isolate.
    assert_eq!(g(bogus).direction, Direction::Rtl);
    assert_eq!(g(bogus).unicode_bidi, UnicodeBidi::Normal);
}

#[test]
fn author_direction_beats_the_dir_attribute() {
    let (mut d, body) = page();
    let n = el(&mut d, body, "div", &[("dir", "rtl")]);
    let st = styles(&d, "div { direction: ltr }");
    assert_eq!(st.get(n).unwrap().direction, Direction::Ltr);
}

#[test]
fn bdi_and_bdo_ua_styles() {
    let (mut d, body) = page();
    let bdi = el(&mut d, body, "bdi", &[]);
    d.append_text(bdi, "\u{5d0}\u{5d1}");
    let bdo = el(&mut d, body, "bdo", &[("dir", "rtl")]);
    let bdo_plain = el(&mut d, body, "bdo", &[]);
    let st = styles(&d, "");
    let g = |n| st.get(n).unwrap().clone();
    assert_eq!(g(bdi).unicode_bidi, UnicodeBidi::Isolate);
    assert_eq!(g(bdi).direction, Direction::Rtl);
    assert_eq!(g(bdo).unicode_bidi, UnicodeBidi::IsolateOverride);
    assert_eq!(g(bdo).direction, Direction::Rtl);
    assert_eq!(g(bdo_plain).unicode_bidi, UnicodeBidi::IsolateOverride);
    assert_eq!(g(bdo_plain).direction, Direction::Ltr);
}

#[test]
fn dir_auto_uses_the_first_strong_character() {
    let (mut d, body) = page();
    let mk = |d: &mut Document, attrs: &[(&str, &str)], text: &str| {
        let n = el(d, body, "div", attrs);
        d.append_text(n, text);
        n
    };
    let heb = mk(&mut d, &[("dir", "auto")], "  123 \u{5d0}b");
    let lat = mk(&mut d, &[("dir", "AUTO")], "a \u{5d0}");
    let none = mk(&mut d, &[("dir", "auto")], "123 !");
    // The first strong character may be inside an inline child, but not inside a child with
    // its own `dir`, a `script` or a `bdi`.
    let nested = el(&mut d, body, "div", &[("dir", "auto")]);
    let skipped = el(&mut d, nested, "span", &[("dir", "ltr")]);
    d.append_text(skipped, "abc");
    let script = el(&mut d, nested, "script", &[]);
    d.append_text(script, "abc");
    let inner = el(&mut d, nested, "b", &[]);
    d.append_text(inner, "\u{627}");
    let st = styles(&d, "");
    let g = |n| st.get(n).unwrap().direction;
    assert_eq!(g(heb), Direction::Rtl);
    assert_eq!(g(lat), Direction::Ltr);
    assert_eq!(g(none), Direction::Ltr);
    assert_eq!(g(nested), Direction::Rtl);
    assert_eq!(st.get(heb).unwrap().unicode_bidi, UnicodeBidi::Isolate);
    // Children inherit the resolved direction.
    assert_eq!(g(inner), Direction::Rtl);
}

#[test]
fn text_align_start_end_keep_their_meaning_and_match_parent_flips_with_direction() {
    let (mut d, body) = page();
    let a = el(&mut d, body, "div", &[("style", "text-align: start")]);
    let b = el(
        &mut d,
        a,
        "div",
        &[("style", "direction: rtl; text-align: match-parent")],
    );
    let c = el(&mut d, a, "div", &[("style", "text-align: match-parent")]);
    let e = el(&mut d, body, "div", &[("style", "text-align: end")]);
    let f = el(
        &mut d,
        e,
        "div",
        &[("style", "direction: rtl; text-align: match-parent")],
    );
    let st = styles(&d, "");
    let g = |n| st.get(n).unwrap().text_align;
    assert_eq!(g(a), TextAlign::Start);
    assert_eq!(g(b), TextAlign::End);
    assert_eq!(g(c), TextAlign::Start);
    assert_eq!(g(f), TextAlign::Start);
    // The initial value is `start`.
    assert_eq!(one("").text_align, TextAlign::Start);
    assert_eq!(
        one("text-align-last: end").text_align_last,
        TextAlignLast::End
    );
}

#[test]
fn deeply_nested_dir_auto_stays_within_the_scan_budget() {
    let (mut d, body) = page();
    let mut parent = body;
    for _ in 0..3000 {
        parent = el(&mut d, parent, "div", &[("dir", "auto")]);
    }
    d.append_text(parent, "\u{5d0}");
    let st = styles(&d, "");
    assert_eq!(st.get(parent).unwrap().direction, Direction::Rtl);
}
