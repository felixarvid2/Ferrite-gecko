//! CSS custom properties and `var()`: specification behaviour and robustness through the
//! public API. Budget and memory counters are checked by the crate's unit tests.

use std::time::{Duration, Instant};

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// html > body. Returns (doc, html, body).
fn skeleton() -> (Document, NodeId, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    (d, html, body)
}

fn only(d: &Document, css: &str) -> StyledDocument {
    let s = parse_stylesheet(css, Origin::Author);
    compute_styles(d, &[&s])
}

/// Style of a `<p>` in `<body>` with the given sheet.
fn p_style(css: &str) -> ComputedStyle {
    let (mut d, _, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    only(&d, css).get(p).unwrap().clone()
}

fn px(v: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::Px(v)
}

const RED: Color = Color::rgb(255, 0, 0);
const GREEN: Color = Color::rgb(0, 128, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

fn assert_fast(start: Instant, limit: Duration) {
    let e = start.elapsed();
    assert!(e < limit, "took {e:?}");
}

// ---------- basics ----------

#[test]
fn var_substitutes_into_longhands_and_shorthands() {
    let s = p_style(
        ":root { --c: red; --m: 5px; --w: 2px; --bc: #00f } \
         p { color: var(--c); margin: var(--m) 1px; border: var(--w) solid var(--bc); \
             padding-left: var(--m) }",
    );
    assert_eq!(s.color, RED);
    assert_eq!(s.margin.top, px(5.0));
    assert_eq!(s.margin.right, px(1.0));
    assert_eq!(s.margin.bottom, px(5.0));
    assert_eq!(s.border_width, Edges::all(2.0));
    assert_eq!(s.border_style, Edges::all(BorderStyle::Solid));
    assert_eq!(s.border_color, Edges::all(BLUE));
    assert_eq!(s.padding.left, LengthPercentage::Px(5.0));
}

#[test]
fn whole_shorthand_value_from_one_variable() {
    let s = p_style(
        ":root { --box: 1px 2px 3px 4px; --b: 3px solid green; --font: monospace } \
         p { padding: var(--box); border-top: var(--b); font-family: var(--font), serif; \
             background: var(--c, rgb(0 0 255)) }",
    );
    assert_eq!(s.padding.top, LengthPercentage::Px(1.0));
    assert_eq!(s.padding.right, LengthPercentage::Px(2.0));
    assert_eq!(s.padding.bottom, LengthPercentage::Px(3.0));
    assert_eq!(s.padding.left, LengthPercentage::Px(4.0));
    assert_eq!(s.border_width.top, 3.0);
    assert_eq!(s.border_color.top, GREEN);
    assert_eq!(s.border_width.left, 0.0);
    assert_eq!(s.font_family, GenericFamily::Monospace);
    assert_eq!(s.background_color, BLUE);
}

#[test]
fn lengths_resolve_after_substitution() {
    let s = p_style(":root { --s: 2em } p { font-size: 10px; width: var(--s); height: var(--s) }");
    assert_eq!(s.width, px(20.0));
    assert_eq!(s.height, px(20.0));
}

#[test]
fn names_are_case_sensitive() {
    let s =
        p_style(":root { --X: red; --x: blue } p { color: var(--x); background-color: var(--X) }");
    assert_eq!(s.color, BLUE);
    assert_eq!(s.background_color, RED);
}

#[test]
fn substitution_is_token_based() {
    // `10` followed by `px` is two tokens, not a dimension.
    let s = p_style(":root { --n: 10 } p { width: 3px; width: var(--n)px }");
    assert_eq!(s.width, LengthPercentageAuto::Auto);
    // Whitespace and comments inside values do not matter.
    let s = p_style(":root { --n: /* c */ 10px /* d */ } p { width: var( --n ) }");
    assert_eq!(s.width, px(10.0));
}

#[test]
fn important_and_cascade_order_apply_to_custom_properties() {
    let s = p_style("p { --c: red !important } p { --c: blue } p { color: var(--c) }");
    assert_eq!(s.color, RED);
    let s = p_style("p { --c: red ! IMPORTANT } #x, p { --c: blue } p { color: var(--c) }");
    assert_eq!(s.color, RED);
    let s = p_style("p { --c: red } p { --c: blue } p { color: var(--c) }");
    assert_eq!(s.color, BLUE);
}

#[test]
fn style_attribute_custom_properties() {
    let (mut d, _, body) = skeleton();
    let div = el(&mut d, body, "div", &[("style", "--c: green; --w: 7px")]);
    let p = el(&mut d, div, "p", &[("style", "width: var(--w)")]);
    let st = only(&d, "p { color: var(--c) } div { --c: red }");
    assert_eq!(st.get(p).unwrap().color, GREEN);
    assert_eq!(st.get(p).unwrap().width, px(7.0));
}

#[test]
fn declaration_list_keeps_custom_and_pending_declarations() {
    let b = parse_declaration_list("--a: 1px; margin: var(--a); color: var(--c, red); --: x");
    // --a, 4 pending margin longhands, 1 pending colour; `--` alone is reserved.
    assert_eq!(b.declarations.len(), 6);
    assert_eq!(b.diagnostics.len(), 1, "{:?}", b.diagnostics);
}

// ---------- inheritance ----------

#[test]
fn custom_properties_inherit() {
    let (mut d, _, body) = skeleton();
    let outer = el(&mut d, body, "div", &[("class", "theme")]);
    let mid = el(&mut d, outer, "section", &[]);
    let inner = el(&mut d, mid, "p", &[]);
    let other = el(&mut d, body, "p", &[]);
    let st = only(
        &d,
        ".theme { --fg: red; --pad: 3px } section { --pad: 9px } \
         p { color: var(--fg, blue); padding-top: var(--pad, 1px) }",
    );
    assert_eq!(st.get(inner).unwrap().color, RED);
    assert_eq!(
        st.get(inner).unwrap().padding.top,
        LengthPercentage::Px(9.0)
    );
    assert_eq!(st.get(other).unwrap().color, BLUE);
    assert_eq!(
        st.get(other).unwrap().padding.top,
        LengthPercentage::Px(1.0)
    );
}

#[test]
fn inherited_values_are_already_substituted() {
    // The child sees the parent's computed `--a` (with the parent's `--b`), not a re-evaluation
    // with its own `--b`.
    let (mut d, _, body) = skeleton();
    let div = el(&mut d, body, "div", &[]);
    let p = el(&mut d, div, "p", &[]);
    let st = only(
        &d,
        "div { --b: 4px; --a: var(--b) } p { --b: 8px; width: var(--a); height: var(--b) }",
    );
    assert_eq!(st.get(p).unwrap().width, px(4.0));
    assert_eq!(st.get(p).unwrap().height, px(8.0));
}

#[test]
fn css_wide_keywords_on_custom_properties() {
    let (mut d, _, body) = skeleton();
    let div = el(&mut d, body, "div", &[]);
    let a = el(&mut d, div, "p", &[("class", "initial")]);
    let b = el(&mut d, div, "p", &[("class", "inherit")]);
    let c = el(&mut d, div, "p", &[("class", "unset")]);
    let e = el(&mut d, div, "p", &[("class", "revert")]);
    let st = only(
        &d,
        "div { --c: red } p { --c: blue } \
         .initial { --c: initial } .inherit { --c: INHERIT } .unset { --c: unset } \
         .revert { --c: revert } p { color: var(--c, green) }",
    );
    assert_eq!(
        st.get(a).unwrap().color,
        GREEN,
        "initial = guaranteed-invalid"
    );
    assert_eq!(st.get(b).unwrap().color, RED);
    assert_eq!(st.get(c).unwrap().color, RED);
    assert_eq!(st.get(e).unwrap().color, RED);
    // `inherit` where the parent has nothing is the guaranteed-invalid value.
    let s = p_style("p { --c: inherit; color: var(--c, green) }");
    assert_eq!(s.color, GREEN);
}

#[test]
fn initial_value_is_guaranteed_invalid() {
    let s = p_style("p { color: var(--nope, green); width: var(--nope, 4px) }");
    assert_eq!(s.color, GREEN);
    assert_eq!(s.width, px(4.0));
}

// ---------- fallback ----------

#[test]
fn fallbacks() {
    let s = p_style(
        ":root { --b: blue } p { color: var(--u, var(--v, var(--b))); \
         margin: var(--u,) 3px; width: var(--u, var(--b2, 6px)) }",
    );
    assert_eq!(s.color, BLUE);
    assert_eq!(s.margin.top, px(3.0));
    assert_eq!(s.margin.left, px(3.0));
    assert_eq!(s.width, px(6.0));
    // The fallback may contain commas.
    let s = p_style("p { font-family: var(--u, Courier, monospace) }");
    assert_eq!(s.font_family, GenericFamily::Monospace);
}

#[test]
fn empty_value_is_valid_and_not_guaranteed_invalid() {
    let s =
        p_style(":root { --e:; --f: } p { margin: var(--e) 4px var(--f); color: var(--e, red) }");
    assert_eq!(s.margin.top, px(4.0));
    assert_eq!(s.margin.right, px(4.0));
    // `--e` is empty but valid, so the fallback is not used: `color:` with an empty value is
    // invalid at computed-value time and inherits.
    assert_eq!(s.color, Color::BLACK);
}

#[test]
fn substituted_css_wide_keyword_acts_as_that_keyword() {
    let (mut d, _, body) = skeleton();
    let div = el(&mut d, body, "div", &[]);
    let p = el(&mut d, div, "p", &[]);
    let st = only(
        &d,
        "div { color: blue; width: 5px } p { color: red; color: var(--u, inherit); \
         width: var(--u, inherit) }",
    );
    assert_eq!(st.get(p).unwrap().color, BLUE);
    assert_eq!(st.get(p).unwrap().width, px(5.0));
}

// ---------- invalid at computed-value time ----------

#[test]
fn invalid_at_computed_value_time_inherits_or_uses_initial() {
    let (mut d, _, body) = skeleton();
    let div = el(&mut d, body, "div", &[]);
    let p = el(&mut d, div, "p", &[]);
    let st = only(
        &d,
        "div { color: blue; width: 9px; --len: 10px; --col: red } \
         p { color: green; color: var(--len); width: 3px; width: var(--col); \
             margin-left: 2px; margin-left: var(--missing); font-size: 20px; font-size: var(--col) }",
    );
    let s = st.get(p).unwrap();
    // Not the earlier `green`/`3px`/`2px`: the declaration is valid at parse time and wins the
    // cascade, then behaves as `unset`.
    assert_eq!(s.color, BLUE, "inherited property inherits");
    assert_eq!(
        s.width,
        LengthPercentageAuto::Auto,
        "non-inherited gets initial"
    );
    assert_eq!(s.margin.left, px(0.0));
    assert_eq!(s.font_size, 16.0);
}

#[test]
fn invalid_shorthand_after_substitution_invalidates_all_longhands() {
    let s = p_style(":root { --x: 1px 2px 3px 4px 5px } p { margin: 7px; margin: var(--x) }");
    assert_eq!(s.margin, Edges::all(px(0.0)));
    // A later longhand still overrides one side of a pending shorthand.
    let s = p_style(":root { --x: 6px } p { margin: var(--x); margin-left: 1px }");
    assert_eq!(s.margin.top, px(6.0));
    assert_eq!(s.margin.left, px(1.0));
}

#[test]
fn custom_property_referencing_invalid_without_fallback_is_invalid() {
    let s = p_style(
        ":root { --a: var(--missing) x; --b: var(--a, 4px) } \
         p { color: var(--a, green); width: var(--b) }",
    );
    assert_eq!(s.color, GREEN);
    assert_eq!(s.width, px(4.0));
}

#[test]
fn parse_time_errors_drop_the_declaration() {
    let sheet = parse_stylesheet(
        "p { color: green; color: var(red); color: var(--a b); color: var(--a) ); \
         bogus: var(--a); color: var(--a, x ! y); --: 1; -- x: 1 }",
        Origin::Author,
    );
    assert_eq!(sheet.diagnostics().len(), 7, "{:?}", sheet.diagnostics());
    let s = p_style(
        "p { color: green; color: var(red); color: var(--a b); color: var(--a) ); \
         bogus: var(--a); color: var(--a, x ! y) }",
    );
    assert_eq!(s.color, GREEN);
}

#[test]
fn var_in_custom_property_with_bad_value_is_dropped() {
    let s = p_style(":root { --c: green } p { --c: a ) b; color: var(--c) }");
    assert_eq!(s.color, GREEN);
    let s = p_style(":root { --c: green } p { color: var(--c) } p { --c: \"x\n\" }");
    assert_eq!(s.color, GREEN);
}

// ---------- references and cycles ----------

#[test]
fn references_between_variables() {
    let s = p_style(
        ":root { --w: 2px; --col: blue; --border: var(--w) solid var(--col); \
                 --space: var(--unit); --unit: 3px } \
         p { border-left: var(--border); margin-top: var(--space) }",
    );
    assert_eq!(s.border_width.left, 2.0);
    assert_eq!(s.border_color.left, BLUE);
    assert_eq!(s.margin.top, px(3.0));
}

#[test]
fn cycles_make_every_member_guaranteed_invalid() {
    let s = p_style(
        "p { --a: var(--b); --b: var(--a); --self: var(--self); \
             color: var(--a, green); background-color: var(--self, blue); \
             width: var(--b, 4px) }",
    );
    assert_eq!(s.color, GREEN);
    assert_eq!(s.background_color, BLUE);
    assert_eq!(s.width, px(4.0));
}

#[test]
fn cycles_through_fallbacks_count() {
    // Level 1: references inside fallbacks are dependency edges even when unused.
    let s = p_style(
        "p { --a: var(--b, red); --b: var(--a, red); color: var(--a, green); \
             background-color: var(--b, blue) }",
    );
    assert_eq!(s.color, GREEN);
    assert_eq!(s.background_color, BLUE);
}

#[test]
fn whole_strongly_connected_component_is_invalid() {
    // a -> b -> c -> a and a -> d: `--b` would be `red` if only the first cycle found were
    // invalidated, but it is in the cycle too. `--d` is not in a cycle.
    let s = p_style(
        "p { --a: var(--b) var(--d); --b: var(--c, red); --c: var(--a); --d: 5px; \
             --e: var(--a, blue); \
             color: var(--b, green); width: var(--d); background-color: var(--e) }",
    );
    assert_eq!(s.color, GREEN);
    assert_eq!(s.width, px(5.0));
    // `--e` depends on the cycle but is not part of it: it takes its fallback.
    assert_eq!(s.background_color, BLUE);
}

#[test]
fn self_reference_is_a_cycle_even_with_an_inherited_value() {
    let (mut d, _, body) = skeleton();
    let div = el(&mut d, body, "div", &[]);
    let p = el(&mut d, div, "p", &[]);
    let st = only(
        &d,
        "div { --a: 3px } p { --a: var(--a) 1px; width: var(--a, 8px) }",
    );
    assert_eq!(st.get(p).unwrap().width, px(8.0));
    assert_eq!(st.get(div).unwrap().width, LengthPercentageAuto::Auto);
}

#[test]
fn cycle_on_one_element_does_not_poison_children_that_redeclare() {
    let (mut d, _, body) = skeleton();
    let div = el(&mut d, body, "div", &[]);
    let p = el(&mut d, div, "p", &[]);
    let st = only(
        &d,
        "div { --a: var(--b); --b: var(--a) } p { --b: 2px; --a: var(--b); width: var(--a) }",
    );
    assert_eq!(st.get(p).unwrap().width, px(2.0));
}

// ---------- robustness ----------

/// `--l0: x x x x; --lN: var(--lN-1) ×4`, 30 levels: 4^30 tokens unbounded.
fn billion_laughs(levels: usize, with_fallback: bool) -> String {
    let mut css = String::from("--l0: x x x x;");
    for i in 1..levels {
        let r = if with_fallback {
            format!("var(--l{}, y)", i - 1)
        } else {
            format!("var(--l{})", i - 1)
        };
        css.push_str(&format!("--l{i}: {r} {r} {r} {r};"));
    }
    css
}

#[test]
fn billion_laughs_is_bounded() {
    let start = Instant::now();
    let css = format!(
        ":root {{ {} }} p {{ width: var(--l29, 5px); height: var(--l3); color: var(--l29, green) }}",
        billion_laughs(30, false)
    );
    let s = p_style(&css);
    // Every level past the token cap is guaranteed-invalid, so the fallbacks apply.
    assert_eq!(s.width, px(5.0));
    assert_eq!(s.color, GREEN);
    assert_eq!(s.height, LengthPercentageAuto::Auto);
    assert_fast(start, Duration::from_secs(10));
}

#[test]
fn billion_laughs_on_every_element_is_bounded() {
    // Declared on `*` (every element recomputes it) and with fallbacks, so invalid levels
    // shrink back and the next levels grow again.
    let start = Instant::now();
    let (mut d, _, body) = skeleton();
    let mut cur = body;
    let first = el(&mut d, body, "div", &[]);
    for i in 0..2000 {
        cur = if i % 4 == 0 {
            el(&mut d, body, "div", &[])
        } else {
            el(&mut d, cur, "div", &[])
        };
    }
    let css = format!(
        "* {{ {} {} }} div {{ width: var(--l29, 5px); color: var(--m29, green) }}",
        billion_laughs(30, true),
        billion_laughs(30, false).replace("--l", "--m")
    );
    let st = only(&d, &css);
    assert_eq!(st.get(first).unwrap().color, GREEN);
    // Later elements may be past the document budget (then `var()` makes properties `unset`).
    let s = st.get(cur).unwrap();
    assert!(matches!(
        s.width,
        LengthPercentageAuto::Px(_) | LengthPercentageAuto::Auto
    ));
    assert_fast(start, Duration::from_secs(20));
}

#[test]
fn deep_reference_chain_on_one_element() {
    let start = Instant::now();
    let mut css = String::from(":root { --v0: 1px;");
    for i in 1..20_000 {
        css.push_str(&format!("--v{i}: var(--v{});", i - 1));
    }
    css.push_str("} p { width: var(--v40); height: var(--v19999, 7px); margin-top: var(--v64) }");
    let s = p_style(&css);
    assert_eq!(s.width, px(1.0));
    // Beyond the reference-chain cap (64) values are guaranteed-invalid.
    assert_eq!(s.height, px(7.0));
    assert_eq!(s.margin.top, px(1.0));
    let s = p_style(&css.replace("var(--v64)", "var(--v65)"));
    assert_eq!(s.margin.top, px(0.0));
    assert_fast(start, Duration::from_secs(10));
}

#[test]
fn deep_tree_with_many_inherited_variables() {
    let start = Instant::now();
    let (mut d, _, body) = skeleton();
    let mut cur = body;
    for _ in 0..10_000 {
        cur = el(&mut d, cur, "div", &[]);
    }
    let leaf = el(&mut d, cur, "p", &[]);
    let mut css = String::from(":root {");
    for i in 0..100 {
        css.push_str(&format!("--v{i}: {i}px;"));
    }
    css.push_str("} p { width: var(--v99); height: var(--v7) } div { padding-top: var(--v1) }");
    let st = only(&d, &css);
    assert_eq!(st.get(leaf).unwrap().width, px(99.0));
    assert_eq!(st.get(leaf).unwrap().height, px(7.0));
    assert_eq!(st.get(cur).unwrap().padding.top, LengthPercentage::Px(1.0));
    assert_fast(start, Duration::from_secs(10));
}

#[test]
fn every_nested_element_adding_a_variable_is_not_quadratic() {
    let start = Instant::now();
    let (mut d, _, body) = skeleton();
    let mut cur = body;
    let n = 20_000;
    for i in 0..n {
        let style = format!("--v{i}: {}px; width: var(--v{})", i % 100, i / 2);
        cur = el(&mut d, cur, "div", &[("style", &style)]);
    }
    let st = only(&d, "");
    assert_eq!(st.get(cur).unwrap().width, px(((n - 1) / 2 % 100) as f32));
    assert_fast(start, Duration::from_secs(10));
}

#[test]
fn huge_values_are_invalid() {
    let start = Instant::now();
    let huge = "a ".repeat(200_000);
    let css = format!(
        ":root {{ --h: {huge}; --h2: var(--h); --ok: 3px }} \
         p {{ width: var(--h); color: var(--h2, green); height: var(--h, var(--ok)) }}"
    );
    let s = p_style(&css);
    assert_eq!(s.width, LengthPercentageAuto::Auto);
    assert_eq!(s.color, GREEN);
    // Over the cap the value is guaranteed-invalid, so a fallback applies.
    assert_eq!(s.height, px(3.0));
    // Just under the cap is fine for a custom property that is never used in a property.
    let big = "b ".repeat(30_000);
    let css =
        format!(":root {{ --big: {big}; --copy: var(--big) }} p {{ color: var(--copy, red) }}");
    // 59 999 tokens: valid, so no fallback; the colour itself is invalid and inherits.
    assert_eq!(p_style(&css).color, Color::BLACK);
    assert_fast(start, Duration::from_secs(10));
}

#[test]
fn many_redeclared_variables_on_many_elements_are_bounded() {
    // Every element re-resolves 3000 variables with var(): the budgets stop the work.
    let start = Instant::now();
    let (mut d, _, body) = skeleton();
    let mut leaves = Vec::new();
    for _ in 0..300 {
        let div = el(&mut d, body, "div", &[]);
        leaves.push(el(&mut d, div, "span", &[]));
    }
    let mut css = String::from(":root { --base: 1px 1px 1px 1px } * {");
    for i in 0..3000 {
        css.push_str(&format!("--r{i}: var(--base) var(--base) var(--base);"));
    }
    css.push_str("} span { width: var(--r1, 2px) }");
    let st = only(&d, &css);
    for l in leaves {
        // Either resolved (a 12-token value: invalid width, so auto) or over budget (auto too,
        // or the fallback): never a panic or a hang.
        let w = st.get(l).unwrap().width;
        assert!(
            matches!(w, LengthPercentageAuto::Auto | LengthPercentageAuto::Px(_)),
            "{w:?}"
        );
    }
    assert_fast(start, Duration::from_secs(20));
}

#[test]
fn malformed_var_input_does_not_panic() {
    let inputs = [
        "p { color: var(",
        "p { color: var(--",
        "p { color: var(--a,",
        "p { --a: var(--a, var(--b, var(--c, ",
        "p { --a: (((((((((((((",
        "p { width: var(--a) var(--b) }}}}",
        "p { --a: ]]]; --b: var(--a) }",
        "p { --a:{a:b;c:d}; color: var(--a) }",
        "p { --a: var(--b,); --b: var(--a,); color: var(--a,) }",
        "p { --\\2d x: 1; color: VAR(--\\2d x) }",
        "p { margin: var(--a) !important; --a: 1px !important }",
        "p{--a:var(--a)var(--a)var(--a)}",
    ];
    for css in inputs {
        let _ = p_style(css);
        let _ = parse_declaration_list(&css[3..]);
    }
    let deep = format!(
        "p {{ --a: {}; color: var(--a) }}",
        "var(--x, ".repeat(10_000)
    );
    let _ = p_style(&deep);
    let parens = format!("p {{ --a: {}; color: var(--a) }}", "(".repeat(100_000));
    let _ = p_style(&parens);
}

// ---------- var() and math functions ----------

#[test]
fn var_inside_calc_min_max_clamp() {
    let s = p_style(
        ":root { --a: 10px; --two: calc(1px + 2px); --n: 3; --op: + } \
         p { font-size: 10px; width: calc(var(--a) + 5px); height: calc(var(--two) * 2); \
             margin-top: calc(var(--n) * 1em); margin-left: min(var(--a), 4px); \
             margin-right: clamp(1px, var(--a), var(--undefined, 8px)); \
             padding-top: calc(1px var(--op) 2px) }",
    );
    assert_eq!(s.width, px(15.0));
    assert_eq!(s.height, px(6.0));
    assert_eq!(s.margin.top, px(30.0));
    assert_eq!(s.margin.left, px(4.0));
    assert_eq!(s.margin.right, px(8.0));
    // Substitution is token-level, so even an operator can come from a variable.
    assert_eq!(s.padding.top, LengthPercentage::Px(3.0));
}

#[test]
fn var_with_viewport_units() {
    let (mut d, _, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let s = parse_stylesheet(
        ":root { --v: 10vw; --h: calc(var(--v) + 10vh) } p { width: var(--v); height: var(--h) }",
        Origin::Author,
    );
    let st = compute_styles_with_viewport(
        &d,
        &[&s],
        Viewport {
            width: 1000.0,
            height: 500.0,
            device_pixel_ratio: 1.0,
        },
    );
    assert_eq!(st.get(p).unwrap().width, px(100.0));
    assert_eq!(st.get(p).unwrap().height, px(150.0));
}

#[test]
fn invalid_calc_after_substitution_is_invalid_at_computed_value_time() {
    let s = p_style(":root { --c: red } p { width: 3px; width: calc(var(--c) + 1px) }");
    assert_eq!(s.width, LengthPercentageAuto::Auto);
}

#[test]
fn doubling_calc_expressions_through_variables_are_bounded() {
    // Each level doubles the expression: the calc operand/depth caps reject it long before
    // the token cap, and the token cap stops the custom properties themselves.
    let start = Instant::now();
    let mut css = String::from(":root { --c0: calc(1px + 1px);");
    for i in 1..30 {
        css.push_str(&format!("--c{i}: calc(var(--c{0}) + var(--c{0}));", i - 1));
    }
    css.push_str(
        "} p { width: var(--c2); height: var(--c12); margin-top: var(--c29, 9px); \
         margin-left: calc(var(--c29, 1px) * 2) }",
    );
    let s = p_style(&css);
    assert_eq!(s.width, px(8.0));
    assert_eq!(s.height, LengthPercentageAuto::Auto, "over the calc limits");
    assert_eq!(
        s.margin.top,
        px(9.0),
        "over the token cap: guaranteed-invalid"
    );
    assert_eq!(s.margin.left, px(2.0));
    assert_fast(start, Duration::from_secs(10));
}

// ---------- @media and the font shorthand ----------

#[test]
fn custom_properties_inside_media_rules() {
    let css = ":root { --c: green } @media (min-width: 500px) { :root { --c: red } } \
               p { color: var(--c) }";
    let (mut d, _, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let s = parse_stylesheet(css, Origin::Author);
    let at = |width: f32| {
        let st = compute_styles_with_viewport(
            &d,
            &[&s],
            Viewport {
                width,
                height: 300.0,
                device_pixel_ratio: 1.0,
            },
        );
        st.get(p).unwrap().color
    };
    assert_eq!(at(400.0), GREEN);
    assert_eq!(at(800.0), RED);
}

#[test]
fn font_shorthand_from_variables() {
    let s = p_style(
        ":root { --size: 20px; --f: italic bold var(--size)/2 monospace } \
         p { font: var(--f) }",
    );
    assert_eq!(s.font_size, 20.0);
    assert_eq!(s.font_weight, 700);
    assert_eq!(s.font_style, FontStyle::Italic);
    assert_eq!(s.font_family, GenericFamily::Monospace);
    assert_eq!(s.line_height, LineHeight::Px(40.0));
    // An invalid substituted `font` resets every longhand as `unset`.
    let s = p_style(":root { --f: bold } p { font-weight: 300; font: var(--f) }");
    assert_eq!(s.font_weight, 400);
}
