//! `@scope` (CSS Cascade 6 §2.5): parsing, scoped matching (`:scope`, donut scopes, implicit
//! relative selectors), scope proximity in the cascade, nesting, and the resource caps.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(d: &mut Document, parent: NodeId, tag: &str, class: &str) -> NodeId {
    let attrs = if class.is_empty() {
        Vec::new()
    } else {
        vec![Attribute::new("class", class)]
    };
    let n = d.create_element(tag, attrs);
    d.append_child(parent, n).unwrap();
    n
}

/// `html > body`; returns the document and the body.
fn skeleton() -> (Document, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", "");
    let body = el(&mut d, html, "body", "");
    (d, body)
}

/// The `width` in px that the author sheet gives `n` (`auto` is reported as -1).
fn widths(d: &Document, css: &str, nodes: &[NodeId]) -> Vec<f32> {
    let sheet = parse_stylesheet(css, Origin::Author);
    let st = compute_styles(d, &[&sheet]);
    nodes
        .iter()
        .map(|&n| match st.get(n).unwrap().width {
            LengthPercentageAuto::Px(v) => v,
            _ => -1.0,
        })
        .collect()
}

fn w(d: &Document, css: &str, n: NodeId) -> f32 {
    widths(d, css, &[n])[0]
}

fn diags(css: &str) -> Vec<String> {
    parse_stylesheet(css, Origin::Author).diagnostics().to_vec()
}

fn rules(css: &str) -> usize {
    parse_stylesheet(css, Origin::Author).rule_count()
}

#[test]
fn prelude_forms_parse() {
    for css in [
        "@scope (.a) { p { width: 1px } }",
        "@scope (.a, #b > c) { p { width: 1px } }",
        "@scope (.a) to (.b) { p { width: 1px } }",
        "@scope (.a) to(.b) { p { width: 1px } }",
        "@scope(.a) to (.b, .c p) { p { width: 1px } }",
        "@scope (.a) TO (:scope > .b) { p { width: 1px } }",
        "@scope { p { width: 1px } }",
    ] {
        assert_eq!(rules(css), 1, "{css}");
        assert!(diags(css).is_empty(), "{css}: {:?}", diags(css));
    }
}

#[test]
fn invalid_preludes_drop_the_whole_block() {
    for css in [
        "@scope () { p { width: 1px } }",
        "@scope (.a) to { p { width: 1px } }",
        "@scope (.a) to () { p { width: 1px } }",
        "@scope (.a) (.b) { p { width: 1px } }",
        "@scope (.a) to (.b) x { p { width: 1px } }",
        "@scope (.a::before) { p { width: 1px } }",
        "@scope (.a) to (.b::after) { p { width: 1px } }",
        "@scope (.a:visited) { p { width: 1px } }",
        "@scope .a { p { width: 1px } }",
        "@scope (.a;",
        "@scope (.a);",
    ] {
        assert_eq!(rules(css), 0, "{css}");
        assert!(!diags(css).is_empty(), "{css}");
    }
    // The sheet recovers after a bad block.
    assert_eq!(rules("@scope () { p { width: 1px } } p { width: 2px }"), 1);
}

#[test]
fn invalid_inner_selector_drops_only_that_rule() {
    let css = "@scope (.a) { p:bogus { width: 1px } q { width: 2px } }";
    assert_eq!(rules(css), 1);
    assert_eq!(diags(css).len(), 1);
}

#[test]
fn rules_match_descendants_of_the_root_only() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let p_in = el(&mut d, a, "p", "");
    let deep = el(&mut d, a, "section", "");
    let p_deep = el(&mut d, deep, "p", "");
    let p_out = el(&mut d, body, "p", "");
    let css = "@scope (.a) { p { width: 5px } }";
    assert_eq!(widths(&d, css, &[p_in, p_deep, p_out]), [5.0, 5.0, -1.0]);
}

#[test]
fn the_root_itself_needs_scope_to_match() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "p", "a");
    let child = el(&mut d, a, "p", "");
    // `p` is `:scope p`: it does not match the root, only its descendants.
    let css = "@scope (.a) { p { width: 5px } }";
    assert_eq!(widths(&d, css, &[a, child]), [-1.0, 5.0]);
    // `:scope` alone matches the root; `& `-less `:scope > p` the children.
    let css = "@scope (.a) { :scope { width: 7px } :scope > p { width: 5px } }";
    assert_eq!(widths(&d, css, &[a, child]), [7.0, 5.0]);
    // A leading combinator is relative to the root.
    let css = "@scope (.a) { > p { width: 3px } }";
    assert_eq!(widths(&d, css, &[a, child]), [-1.0, 3.0]);
}

#[test]
fn scope_in_the_middle_of_a_selector() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let p = el(&mut d, a, "p", "");
    let q = el(&mut d, p, "q", "");
    // `:scope` present: no implicit prefix (`p :scope` is the root inside a p: never).
    let css = "@scope (.a) { p :scope { width: 1px } :scope q { width: 2px } \
               p q { width: 3px } }";
    // `:scope q` has specificity (0,1,1) and beats `p q` (0,0,2).
    assert_eq!(widths(&d, css, &[a, q]), [-1.0, 2.0]);
}

#[test]
fn scope_outside_scope_is_the_document_element() {
    let (d, body) = skeleton();
    let css = ":scope { width: 9px }";
    let sheet = parse_stylesheet(css, Origin::Author);
    let st = compute_styles(&d, &[&sheet]);
    let root = d.document_element().unwrap();
    assert!(matches!(
        st.get(root).unwrap().width,
        LengthPercentageAuto::Px(v) if v == 9.0
    ));
    assert!(!matches!(
        st.get(body).unwrap().width,
        LengthPercentageAuto::Px(_)
    ));
}

#[test]
fn donut_scope_excludes_the_limit_and_its_subtree() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let before = el(&mut d, a, "p", "");
    let lim = el(&mut d, a, "div", "lim");
    let p_lim = el(&mut d, lim, "p", "");
    let deep = el(&mut d, p_lim, "span", "");
    let after = el(&mut d, a, "p", "");
    let css = "@scope (.a) to (.lim) { * { width: 4px } }";
    // The limit element itself is excluded, and so is everything below it.
    assert_eq!(
        widths(&d, css, &[a, before, lim, p_lim, deep, after]),
        [-1.0, 4.0, -1.0, -1.0, -1.0, 4.0]
    );
    // The limit selector is relative to the root: `.x` means `:scope .x`.
    let css = "@scope (.a) to (.a) { p { width: 4px } }";
    assert_eq!(widths(&d, css, &[before, p_lim, after]), [4.0, 4.0, 4.0]);
    let css = "@scope (.a) to (:scope > .lim) { p { width: 4px } }";
    assert_eq!(widths(&d, css, &[before, p_lim, after]), [4.0, -1.0, 4.0]);
    let css = "@scope (.a) to (.lim > p) { p { width: 4px } }";
    assert_eq!(widths(&d, css, &[before, p_lim, after]), [4.0, -1.0, 4.0]);
}

#[test]
fn a_root_inside_a_limit_starts_a_new_scope() {
    // .a > .lim > .a > p: the inner .a is a root again although it sits below a limit.
    let (mut d, body) = skeleton();
    let a1 = el(&mut d, body, "div", "a");
    let lim = el(&mut d, a1, "div", "lim");
    let a2 = el(&mut d, lim, "div", "a");
    let p = el(&mut d, a2, "p", "");
    let css = "@scope (.a) to (.lim) { p { width: 4px } }";
    assert_eq!(w(&d, css, p), 4.0);
    // Without the inner root the paragraph would be cut off.
    let css = "@scope (.a#none, #x) to (.lim) { p { width: 4px } }";
    assert_eq!(w(&d, css, p), -1.0);
}

#[test]
fn scope_start_lists_make_several_roots() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let b = el(&mut d, body, "div", "b");
    let c = el(&mut d, body, "div", "c");
    let pa = el(&mut d, a, "p", "");
    let pb = el(&mut d, b, "p", "");
    let pc = el(&mut d, c, "p", "");
    let css = "@scope (.a, .b) { p { width: 2px } }";
    assert_eq!(widths(&d, css, &[pa, pb, pc]), [2.0, 2.0, -1.0]);
}

#[test]
fn nearer_root_wins_regardless_of_order() {
    // .outer > .inner > p, both scopes match the paragraph with equal specificity. The inner
    // scope is nearer, so it wins although the outer one comes later in the source.
    let (mut d, body) = skeleton();
    let outer = el(&mut d, body, "div", "outer");
    let inner = el(&mut d, outer, "div", "inner");
    let p = el(&mut d, inner, "p", "");
    let css = "@scope (.inner) { p { width: 1px } } @scope (.outer) { p { width: 2px } }";
    assert_eq!(w(&d, css, p), 1.0);
    let css = "@scope (.outer) { p { width: 2px } } @scope (.inner) { p { width: 1px } }";
    assert_eq!(w(&d, css, p), 1.0);
    // The distance counts generations: a paragraph one level deeper still prefers .inner.
    let deeper = el(&mut d, p, "span", "");
    let css = "@scope (.outer) { span { width: 2px } } @scope (.inner) { span { width: 1px } }";
    assert_eq!(w(&d, css, deeper), 1.0);
}

#[test]
fn one_rule_matches_through_its_nearest_root() {
    // .a > .a > p: both divs are roots of `@scope (.a)`; the paragraph is at distance 1 from
    // the nearer one, and that is what competes with the other scope (distance 2 from .outer).
    let (mut d, body) = skeleton();
    let outer = el(&mut d, body, "div", "outer");
    let a1 = el(&mut d, outer, "div", "a");
    let a2 = el(&mut d, a1, "div", "a");
    let p = el(&mut d, a2, "p", "");
    let css = "@scope (.a) { p { width: 1px } } @scope (.outer) { p { width: 2px } }";
    assert_eq!(w(&d, css, p), 1.0);
    let css = "@scope (.outer) { p { width: 2px } } @scope (.a) { p { width: 1px } }";
    assert_eq!(w(&d, css, p), 1.0);
}

#[test]
fn specificity_beats_proximity() {
    let (mut d, body) = skeleton();
    let outer = el(&mut d, body, "div", "outer");
    let inner = el(&mut d, outer, "div", "inner");
    let p = el(&mut d, inner, "p", "k");
    // The farther scope's rule is more specific (class), so it wins.
    let css = "@scope (.inner) { p { width: 1px } } @scope (.outer) { p.k { width: 2px } }";
    assert_eq!(w(&d, css, p), 2.0);
    // The specificity of the scope-start selector is not added: `#nope`-like selectors in the
    // prelude do not help the rule.
    let css = "@scope (div#none, div.inner) { p { width: 1px } } p { width: 3px } \
               @scope (.outer) { p { width: 2px } }";
    // Equal specificity (0,0,1) for all three: scoped beats unscoped, nearer beats farther.
    assert_eq!(w(&d, css, p), 1.0);
}

#[test]
fn scoped_beats_unscoped_at_equal_specificity_but_not_when_less_specific() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let p = el(&mut d, a, "p", "");
    // Unscoped rule first or last: the scoped one wins at equal specificity.
    let css = "@scope (.a) { p { width: 1px } } p { width: 2px }";
    assert_eq!(w(&d, css, p), 1.0);
    let css = "p { width: 2px } @scope (.a) { p { width: 1px } }";
    assert_eq!(w(&d, css, p), 1.0);
    // A more specific unscoped rule wins: the scope-start `#a`-like specificity is not added.
    let css = "@scope (div.a) { p { width: 1px } } div p { width: 2px }";
    assert_eq!(w(&d, css, p), 2.0);
    // `:scope` counts as a pseudo-class (0,1,0): `:scope p` (0,1,1) beats `div p` (0,0,2).
    let css = "@scope (.a) { :scope p { width: 1px } } div p { width: 2px }";
    assert_eq!(w(&d, css, p), 1.0);
    // The implicit `:scope` counts nothing: `p` (0,0,1) loses to `div p`.
    let css = "@scope (.a) { p { width: 1px } } div p { width: 2px }";
    assert_eq!(w(&d, css, p), 2.0);
}

#[test]
fn important_and_order_still_apply() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let p = el(&mut d, a, "p", "");
    let css = "@scope (.a) { p { width: 1px } } p { width: 2px !important }";
    assert_eq!(w(&d, css, p), 2.0);
    // Same rule position: later declaration wins within one rule.
    let css = "@scope (.a) { p { width: 1px; width: 6px } }";
    assert_eq!(w(&d, css, p), 6.0);
    // Two scoped rules of one scope at the same proximity: the later one wins.
    let css = "@scope (.a) { p { width: 1px } p { width: 8px } }";
    assert_eq!(w(&d, css, p), 8.0);
}

#[test]
fn layers_come_before_specificity_and_proximity() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let p = el(&mut d, a, "p", "");
    // An unlayered rule beats a layered scoped one.
    let css = "@layer l { @scope (.a) { p { width: 1px } } } p { width: 2px }";
    assert_eq!(w(&d, css, p), 2.0);
    // Between layers, the later layer wins whatever the proximity.
    let outer = el(&mut d, body, "div", "outer");
    let inner = el(&mut d, outer, "div", "inner");
    let q = el(&mut d, inner, "p", "");
    let css = "@layer a, b; @layer a { @scope (.inner) { p { width: 1px } } } \
               @layer b { @scope (.outer) { p { width: 2px } } }";
    assert_eq!(w(&d, css, q), 2.0);
    // Inside one layer proximity decides.
    let css =
        "@layer a { @scope (.outer) { p { width: 2px } } @scope (.inner) { p { width: 1px } } }";
    assert_eq!(w(&d, css, q), 1.0);
    // @layer inside @scope keeps the scope.
    let css = "@scope (.inner) { @layer x { p { width: 5px } } }";
    assert_eq!(widths(&d, css, &[q, p]), [5.0, -1.0]);
}

#[test]
fn scope_inside_media_and_supports() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let p = el(&mut d, a, "p", "");
    let css = "@media (min-width: 1px) { @scope (.a) { p { width: 1px } } }";
    assert_eq!(w(&d, css, p), 1.0);
    let css = "@media (min-width: 99999px) { @scope (.a) { p { width: 1px } } }";
    assert_eq!(w(&d, css, p), -1.0);
    let css = "@supports (display: grid) { @scope (.a) { p { width: 1px } } }";
    assert_eq!(w(&d, css, p), 1.0);
    let css = "@supports (not-a-property: x) { @scope (.a) { p { width: 1px } } }";
    assert_eq!(w(&d, css, p), -1.0);
    // @media inside @scope.
    let css = "@scope (.a) { @media (min-width: 1px) { p { width: 3px } } }";
    assert_eq!(w(&d, css, p), 3.0);
    let css = "@scope (.a) { @media (min-width: 99999px) { p { width: 3px } } }";
    assert_eq!(w(&d, css, p), -1.0);
}

#[test]
fn nested_scopes_are_relative_to_the_outer_root() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let b_in = el(&mut d, a, "div", "b");
    let p_in = el(&mut d, b_in, "p", "");
    let b_out = el(&mut d, body, "div", "b");
    let p_out = el(&mut d, b_out, "p", "");
    // `.b` inside `@scope (.a)` means `:scope .b`: the .b outside .a is not a root.
    let css = "@scope (.a) { @scope (.b) { p { width: 2px } } }";
    assert_eq!(widths(&d, css, &[p_in, p_out]), [2.0, -1.0]);
    // The outer scope's own rules still apply, with their own proximity.
    let css = "@scope (.a) { p { width: 1px } @scope (.b) { p { width: 2px } } }";
    assert_eq!(widths(&d, css, &[p_in, p_out]), [2.0, -1.0]);
    // `:scope` in the nested start is the outer root: `:scope > .b`.
    let css = "@scope (.a) { @scope (:scope > .b) { p { width: 2px } } }";
    assert_eq!(widths(&d, css, &[p_in, p_out]), [2.0, -1.0]);
    // The outer limit does not cut the inner scope's own descendants out of the inner scope,
    // but roots must be in the outer scope.
    let css = "@scope (.a) to (.b) { @scope (.b) { p { width: 2px } } }";
    assert_eq!(widths(&d, css, &[p_in, p_out]), [-1.0, -1.0]);
}

#[test]
fn scope_nesting_is_capped() {
    let mut css = String::new();
    for _ in 0..12 {
        css.push_str("@scope (div) {");
    }
    css.push_str("p { width: 1px }");
    for _ in 0..12 {
        css.push('}');
    }
    let sheet = parse_stylesheet(&css, Origin::Author);
    assert_eq!(sheet.rule_count(), 0);
    assert!(
        sheet
            .diagnostics()
            .iter()
            .any(|m| m.contains("@scope nested deeper"))
    );
    // Within the cap it works.
    let mut css = String::new();
    for _ in 0..4 {
        css.push_str("@scope (div) {");
    }
    css.push_str("p { width: 1px }");
    for _ in 0..4 {
        css.push('}');
    }
    assert_eq!(rules(&css), 1);
}

#[test]
fn scope_block_count_is_capped() {
    let mut css = String::new();
    for i in 0..100 {
        css.push_str(&format!("@scope (.a{i}) {{ p {{ width: 1px }} }}"));
    }
    let sheet = parse_stylesheet(&css, Origin::Author);
    assert_eq!(sheet.rule_count(), 64);
    assert!(sheet.diagnostics().iter().any(|m| m.contains("36 @scope")));
}

fn doc_with_style(style_in_div: bool, css: &str) -> (Document, NodeId, NodeId, NodeId) {
    let (mut d, body) = skeleton();
    let holder = el(&mut d, body, "div", "holder");
    let p_in = el(&mut d, holder, "p", "");
    let p_out = el(&mut d, body, "p", "");
    let style = d.create_element("style", Vec::new());
    let t = d.create_text(css);
    d.append_child(style, t).unwrap();
    let parent = if style_in_div { holder } else { body };
    d.append_child(parent, style).unwrap();
    (d, holder, p_in, p_out)
}

fn styled_width(d: &Document, n: NodeId) -> f32 {
    let sheets = author_stylesheets(d);
    let refs: Vec<&Stylesheet> = sheets.iter().collect();
    match compute_styles(d, &refs).get(n).unwrap().width {
        LengthPercentageAuto::Px(v) => v,
        _ => -1.0,
    }
}

#[test]
fn prelude_less_scope_is_rooted_at_the_style_elements_parent() {
    let css = "@scope { p { width: 3px } :scope { width: 9px } }";
    let (d, holder, p_in, p_out) = doc_with_style(true, css);
    assert_eq!(styled_width(&d, p_in), 3.0);
    assert_eq!(styled_width(&d, p_out), -1.0);
    assert_eq!(styled_width(&d, holder), 9.0);
    // A style in the body scopes the whole body.
    let (d, holder, p_in, p_out) = doc_with_style(false, css);
    assert_eq!(styled_width(&d, p_in), 3.0);
    assert_eq!(styled_width(&d, p_out), 3.0);
    assert_eq!(styled_width(&d, holder), -1.0);
    // With a limit.
    let css = "@scope to (.holder) { p { width: 3px } }";
    let (d, _, p_in, p_out) = doc_with_style(false, css);
    assert_eq!(styled_width(&d, p_in), -1.0);
    assert_eq!(styled_width(&d, p_out), 3.0);
}

#[test]
fn prelude_less_scope_without_an_owner_is_rooted_at_the_document_element() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", "");
    let css = "@scope { p { width: 3px } :scope { width: 9px } }";
    assert_eq!(w(&d, css, p), 3.0);
    let root = d.document_element().unwrap();
    assert_eq!(w(&d, css, root), 9.0);
}

#[test]
fn pseudo_elements_work_in_scoped_rules() {
    let (mut d, body) = skeleton();
    let a = el(&mut d, body, "div", "a");
    let p = el(&mut d, a, "p", "");
    let sheet = parse_stylesheet(
        "@scope (.a) { p::before { content: 'x'; width: 4px } }",
        Origin::Author,
    );
    assert_eq!(sheet.rule_count(), 1);
    let st = compute_styles(&d, &[&sheet]);
    assert!(st.pseudo(p, PseudoElement::Before).is_some());
}

#[test]
fn hostile_scopes_stay_fast() {
    use std::time::{Duration, Instant};
    // 4000 nested divs, 60 scopes with limits and nested scopes, all matching everywhere.
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", "");
    let mut cur = el(&mut d, html, "body", "");
    for i in 0..4000 {
        cur = el(&mut d, cur, "div", if i % 2 == 0 { "a" } else { "b" });
    }
    let mut css = String::new();
    for i in 0..60 {
        css.push_str(&format!(
            "@scope (div, .a{i}) to (div div, .b > .a) {{ div div div {{ width: {}px }} \
             :scope :scope {{ color: red }} @scope (div) to (div div) {{ div {{ width: 1px }} }} }}",
            i + 1
        ));
    }
    let sheet = parse_stylesheet(&css, Origin::Author);
    let start = Instant::now();
    let st = compute_styles(&d, &[&sheet]);
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(60),
        "hostile @scope took {elapsed:?}"
    );
    assert!(st.get(cur).is_some());
}
