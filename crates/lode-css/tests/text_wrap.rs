//! `text-wrap` (CSS Text 4 §5), its longhands and the `white-space` shorthand's `text-wrap-mode`,
//! `line-clamp` / `-webkit-line-clamp` with `display: -webkit-box` (CSS Overflow 4 §3).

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

/// Computed style of a `div` with the given `style` attribute.
fn one(css: &str) -> ComputedStyle {
    let (mut d, body) = page();
    let n = el(&mut d, body, "div", &[("style", css)]);
    let s = parse_stylesheet("", Origin::Author);
    compute_styles(&d, &[user_agent_stylesheet(), &s])
        .get(n)
        .unwrap()
        .clone()
}

/// Computed styles of a parent with `parent_css` and its child `span` (with `child_css`).
fn pair(parent_css: &str, child_css: &str) -> (ComputedStyle, ComputedStyle) {
    let (mut d, body) = page();
    let p = el(&mut d, body, "div", &[("style", parent_css)]);
    let c = el(&mut d, p, "span", &[("style", child_css)]);
    let s = parse_stylesheet("", Origin::Author);
    let st = compute_styles(&d, &[user_agent_stylesheet(), &s]);
    (st.get(p).unwrap().clone(), st.get(c).unwrap().clone())
}

#[test]
fn text_wrap_defaults_and_keywords() {
    let s = one("");
    assert_eq!(s.text_wrap_mode, TextWrapMode::Wrap);
    assert_eq!(s.text_wrap_style, TextWrapStyle::Auto);
    let s = one("text-wrap: nowrap");
    assert_eq!(s.text_wrap_mode, TextWrapMode::Nowrap);
    assert_eq!(s.text_wrap_style, TextWrapStyle::Auto);
    let s = one("text-wrap: balance");
    assert_eq!(s.text_wrap_mode, TextWrapMode::Wrap);
    assert_eq!(s.text_wrap_style, TextWrapStyle::Balance);
    let s = one("text-wrap: nowrap balance");
    assert_eq!(s.text_wrap_mode, TextWrapMode::Nowrap);
    assert_eq!(s.text_wrap_style, TextWrapStyle::Balance);
    let s = one("text-wrap: BALANCE WRAP");
    assert_eq!(s.text_wrap_style, TextWrapStyle::Balance);
    // The shorthand resets the omitted part.
    let s = one("text-wrap-style: balance; text-wrap: nowrap");
    assert_eq!(s.text_wrap_style, TextWrapStyle::Auto);
    let s = one("text-wrap-mode: nowrap; text-wrap: balance");
    assert_eq!(s.text_wrap_mode, TextWrapMode::Wrap);
}

#[test]
fn text_wrap_longhands() {
    assert_eq!(
        one("text-wrap-mode: nowrap").text_wrap_mode,
        TextWrapMode::Nowrap
    );
    assert_eq!(
        one("text-wrap-style: balance").text_wrap_style,
        TextWrapStyle::Balance
    );
    let s = one("text-wrap-style: balance; text-wrap-mode: nowrap");
    assert_eq!(s.text_wrap_style, TextWrapStyle::Balance);
    assert_eq!(s.text_wrap_mode, TextWrapMode::Nowrap);
}

#[test]
fn text_wrap_invalid_values_are_ignored() {
    for bad in [
        "text-wrap: pretty",
        "text-wrap: stable",
        "text-wrap: balance balance",
        "text-wrap: wrap nowrap",
        "text-wrap: balance, nowrap",
        "text-wrap: 1",
        "text-wrap: ",
        "text-wrap-mode: balance",
        "text-wrap-mode: wrap nowrap",
        "text-wrap-style: nowrap",
        "text-wrap-style: pretty",
        "text-wrap-style: stable",
    ] {
        // A later invalid declaration leaves the earlier valid one alone.
        let s = one(&format!("text-wrap: nowrap balance; {bad}"));
        assert_eq!(s.text_wrap_mode, TextWrapMode::Nowrap, "{bad}");
        assert_eq!(s.text_wrap_style, TextWrapStyle::Balance, "{bad}");
    }
}

#[test]
fn text_wrap_is_inherited_and_css_wide_keywords_work() {
    let (_, c) = pair("text-wrap: nowrap balance", "");
    assert_eq!(c.text_wrap_mode, TextWrapMode::Nowrap);
    assert_eq!(c.text_wrap_style, TextWrapStyle::Balance);
    let (_, c) = pair("text-wrap: nowrap balance", "text-wrap: initial");
    assert_eq!(c.text_wrap_mode, TextWrapMode::Wrap);
    assert_eq!(c.text_wrap_style, TextWrapStyle::Auto);
    let (_, c) = pair(
        "text-wrap: nowrap balance",
        "text-wrap: wrap; text-wrap: inherit",
    );
    assert_eq!(c.text_wrap_mode, TextWrapMode::Nowrap);
    assert_eq!(c.text_wrap_style, TextWrapStyle::Balance);
}

#[test]
fn white_space_shorthand_sets_text_wrap_mode() {
    use WhiteSpace::*;
    for (v, ws, mode) in [
        ("normal", Normal, TextWrapMode::Wrap),
        ("nowrap", Nowrap, TextWrapMode::Nowrap),
        ("pre", Pre, TextWrapMode::Nowrap),
        ("pre-wrap", PreWrap, TextWrapMode::Wrap),
        ("pre-line", PreLine, TextWrapMode::Wrap),
        ("break-spaces", BreakSpaces, TextWrapMode::Wrap),
    ] {
        let s = one(&format!("white-space: {v}"));
        assert_eq!(
            (s.white_space_collapse, s.text_wrap_mode),
            (ws.collapse(), mode),
            "{v}"
        );
    }
    // Declaration order decides between the shorthand and the longhand.
    let s = one("white-space: nowrap; text-wrap-mode: wrap");
    assert_eq!(s.white_space_collapse, Nowrap.collapse());
    assert_eq!(s.text_wrap_mode, TextWrapMode::Wrap);
    let s = one("text-wrap-mode: nowrap; white-space: pre-wrap");
    assert_eq!(s.white_space_collapse, PreWrap.collapse());
    assert_eq!(s.text_wrap_mode, TextWrapMode::Wrap);
    let s = one("text-wrap: nowrap; white-space: normal");
    assert_eq!(s.text_wrap_mode, TextWrapMode::Wrap);
    // The `text-wrap` shorthand leaves `white-space` alone.
    let s = one("white-space: pre-line; text-wrap: nowrap");
    assert_eq!(s.white_space_collapse, PreLine.collapse());
    assert_eq!(s.text_wrap_mode, TextWrapMode::Nowrap);
    // Inherited together; `inherit` takes both.
    let (_, c) = pair("white-space: pre", "");
    assert_eq!(
        (c.white_space_collapse, c.text_wrap_mode),
        (Pre.collapse(), TextWrapMode::Nowrap)
    );
    let (_, c) = pair(
        "white-space: pre",
        "white-space: normal; white-space: inherit",
    );
    assert_eq!(
        (c.white_space_collapse, c.text_wrap_mode),
        (Pre.collapse(), TextWrapMode::Nowrap)
    );
    // The UA stylesheet's `pre` does not wrap.
    let (mut d, body) = page();
    let n = el(&mut d, body, "pre", &[]);
    let st = compute_styles(&d, &[user_agent_stylesheet()]);
    assert_eq!(st.get(n).unwrap().text_wrap_mode, TextWrapMode::Nowrap);
}

#[test]
fn line_clamp_parses_integers_and_none() {
    assert_eq!(one("").line_clamp, None);
    assert_eq!(one("line-clamp: 3").line_clamp, Some(3));
    assert_eq!(one("line-clamp: 1").line_clamp, Some(1));
    assert_eq!(one("line-clamp: 3; line-clamp: none").line_clamp, None);
    assert_eq!(
        one("line-clamp: 99999999999").line_clamp,
        Some(MAX_LINE_CLAMP)
    );
    assert_eq!(one("-webkit-line-clamp: 2").line_clamp, Some(2));
    assert!(one("-webkit-line-clamp: 2").line_clamp_legacy);
    assert!(!one("line-clamp: 2").line_clamp_legacy);
    for bad in [
        "line-clamp: 0",
        "line-clamp: -1",
        "line-clamp: 1.5",
        "line-clamp: auto",
        "line-clamp: 50%",
        "line-clamp: 2 \"...\"",
        "line-clamp: 2px",
        "-webkit-line-clamp: 0",
        "-webkit-line-clamp: auto",
        "-webkit-line-clamp: abc",
    ] {
        assert_eq!(
            one(&format!("line-clamp: 4; {bad}")).line_clamp,
            Some(4),
            "{bad}"
        );
    }
    // Not inherited.
    let (_, c) = pair("line-clamp: 2", "");
    assert_eq!(c.line_clamp, None);
    let (_, c) = pair("line-clamp: 2", "line-clamp: inherit");
    assert_eq!(c.line_clamp, Some(2));
}

#[test]
fn webkit_box_and_orient() {
    let s = one("display: -webkit-box");
    assert_eq!(s.display, Display::Block);
    assert!(s.webkit_box);
    assert!(!s.webkit_box_vertical);
    let s = one("display: -webkit-box; -webkit-box-orient: vertical");
    assert!(s.webkit_box && s.webkit_box_vertical);
    assert!(one("-webkit-box-orient: block-axis").webkit_box_vertical);
    assert!(
        !one("-webkit-box-orient: vertical; -webkit-box-orient: horizontal").webkit_box_vertical
    );
    assert!(
        !one("-webkit-box-orient: vertical; -webkit-box-orient: inline-axis").webkit_box_vertical
    );
    // A later `display` clears it.
    let s = one("display: -webkit-box; display: block");
    assert!(!s.webkit_box);
    // Other `-webkit-` displays and orient values are invalid.
    assert_eq!(
        one("display: block; display: -webkit-inline-box").display,
        Display::Block
    );
    assert!(one("-webkit-box-orient: vertical; -webkit-box-orient: diagonal").webkit_box_vertical);
}

#[test]
fn effective_line_clamp_rules() {
    // The standard property works on any block container.
    assert_eq!(one("line-clamp: 2").effective_line_clamp(), Some(2));
    assert_eq!(
        one("display: inline-block; line-clamp: 2").effective_line_clamp(),
        Some(2)
    );
    assert_eq!(
        one("display: flex; line-clamp: 2").effective_line_clamp(),
        None
    );
    assert_eq!(
        one("display: inline; line-clamp: 2").effective_line_clamp(),
        None
    );
    // The prefixed one needs `-webkit-box` and a vertical orientation.
    assert_eq!(one("-webkit-line-clamp: 2").effective_line_clamp(), None);
    assert_eq!(
        one("display: -webkit-box; -webkit-line-clamp: 2").effective_line_clamp(),
        None
    );
    assert_eq!(
        one("display: -webkit-box; -webkit-box-orient: horizontal; -webkit-line-clamp: 2")
            .effective_line_clamp(),
        None
    );
    assert_eq!(
        one("display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2")
            .effective_line_clamp(),
        Some(2)
    );
    // The last of the two names wins; the standard name is not restricted.
    assert_eq!(
        one("-webkit-line-clamp: 2; line-clamp: 3").effective_line_clamp(),
        Some(3)
    );
}

#[test]
fn white_space_collapse_keywords_inherit_and_reject_invalid() {
    use WhiteSpaceCollapse::*;
    for (v, want) in [
        ("collapse", Collapse),
        ("preserve", Preserve),
        ("preserve-breaks", PreserveBreaks),
        ("preserve-spaces", PreserveSpaces),
        ("break-spaces", BreakSpaces),
        ("PRESERVE", Preserve),
    ] {
        let (p, c) = pair(&format!("white-space-collapse: {v}"), "");
        assert_eq!(p.white_space_collapse, want, "{v}");
        assert_eq!(c.white_space_collapse, want, "{v} inherits");
        // The longhand leaves text-wrap-mode alone.
        assert_eq!(p.text_wrap_mode, TextWrapMode::Wrap, "{v}");
    }
    assert_eq!(one("").white_space_collapse, Collapse);
    // Invalid values are dropped; the previous declaration stays.
    for bad in [
        "pre",
        "normal",
        "nowrap",
        "preserve preserve",
        "preserve collapse",
        "1",
        "\"preserve\"",
        "",
    ] {
        let s = one(&format!(
            "white-space-collapse: preserve; white-space-collapse: {bad}"
        ));
        assert_eq!(s.white_space_collapse, Preserve, "{bad:?}");
    }
    let (_, c) = pair(
        "white-space-collapse: preserve-spaces",
        "white-space-collapse: initial",
    );
    assert_eq!(c.white_space_collapse, Collapse);
    let (_, c) = pair(
        "white-space-collapse: preserve-spaces",
        "white-space-collapse: collapse; white-space-collapse: inherit",
    );
    assert_eq!(c.white_space_collapse, PreserveSpaces);
}

#[test]
fn white_space_shorthand_takes_the_longhand_combinations() {
    use TextWrapMode::*;
    use WhiteSpaceCollapse::*;
    for (v, want) in [
        ("normal", (Collapse, Wrap)),
        ("pre", (Preserve, Nowrap)),
        ("pre-wrap", (Preserve, Wrap)),
        ("pre-line", (PreserveBreaks, Wrap)),
        ("nowrap", (Collapse, Nowrap)),
        ("wrap", (Collapse, Wrap)),
        ("collapse", (Collapse, Wrap)),
        ("preserve", (Preserve, Wrap)),
        ("preserve-breaks", (PreserveBreaks, Wrap)),
        ("preserve-spaces", (PreserveSpaces, Wrap)),
        ("break-spaces", (BreakSpaces, Wrap)),
        ("nowrap preserve", (Preserve, Nowrap)),
        ("preserve nowrap", (Preserve, Nowrap)),
        ("preserve wrap", (Preserve, Wrap)),
        ("wrap preserve-spaces", (PreserveSpaces, Wrap)),
        ("preserve-spaces nowrap", (PreserveSpaces, Nowrap)),
        ("nowrap break-spaces", (BreakSpaces, Nowrap)),
        ("collapse nowrap", (Collapse, Nowrap)),
        ("PRESERVE-BREAKS NoWrap", (PreserveBreaks, Nowrap)),
    ] {
        let s = one(&format!("white-space: {v}"));
        assert_eq!((s.white_space_collapse, s.text_wrap_mode), want, "{v}");
    }
    // Invalid: legacy keywords cannot be combined, nothing is repeated, no extras.
    for bad in [
        "pre nowrap",
        "normal nowrap",
        "pre-wrap wrap",
        "pre-line preserve",
        "nowrap nowrap",
        "wrap nowrap",
        "preserve break-spaces",
        "preserve preserve-spaces",
        "preserve nowrap wrap",
        "preserve, nowrap",
        "auto",
        "1",
        "",
    ] {
        let s = one(&format!("white-space: pre; white-space: {bad}"));
        assert_eq!(
            (s.white_space_collapse, s.text_wrap_mode),
            (Preserve, Nowrap),
            "{bad:?} is invalid"
        );
    }
    // The shorthand resets both longhands; a later longhand overrides one of them and an
    // earlier longhand is overridden by the shorthand.
    let s = one("white-space: preserve nowrap; white-space-collapse: collapse");
    assert_eq!(
        (s.white_space_collapse, s.text_wrap_mode),
        (Collapse, Nowrap)
    );
    let s = one("white-space: preserve nowrap; text-wrap-mode: wrap");
    assert_eq!((s.white_space_collapse, s.text_wrap_mode), (Preserve, Wrap));
    let s =
        one("white-space-collapse: preserve-spaces; text-wrap-mode: nowrap; white-space: pre-line");
    assert_eq!(
        (s.white_space_collapse, s.text_wrap_mode),
        (PreserveBreaks, Wrap)
    );
    // `inherit` / `initial` apply to both longhands.
    let (_, c) = pair(
        "white-space: preserve-spaces nowrap",
        "white-space: inherit",
    );
    assert_eq!(
        (c.white_space_collapse, c.text_wrap_mode),
        (PreserveSpaces, Nowrap)
    );
    let (_, c) = pair("white-space: pre", "white-space: initial");
    assert_eq!((c.white_space_collapse, c.text_wrap_mode), (Collapse, Wrap));
}
