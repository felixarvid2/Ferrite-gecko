//! Robustness tests for custom properties that check the substitution counters (time and
//! memory proxies) of a whole style computation.

use lode_dom::{Attribute, Document, NodeId};

use crate::cascade::run_with_stats;
use crate::custom::{
    Budget, DOCUMENT_BUDGET_BASE, DOCUMENT_BUDGET_PER_NODE, ELEMENT_BUDGET, MAX_SUBSTITUTED_TOKENS,
};
use crate::{LengthPercentageAuto, Origin, StyledDocument, parse_stylesheet};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn skeleton() -> (Document, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    (d, body)
}

fn run(d: &Document, css: &str) -> (StyledDocument, Budget) {
    let s = parse_stylesheet(css, Origin::Author);
    run_with_stats(d, &[&s], crate::Viewport::default())
}

fn doc_budget(d: &Document) -> u64 {
    DOCUMENT_BUDGET_BASE + DOCUMENT_BUDGET_PER_NODE * d.len() as u64
}

#[test]
fn inherited_maps_are_shared() {
    // 10 000 nested elements, 100 variables on the root: one map, built once.
    let (mut d, body) = skeleton();
    let mut cur = body;
    for _ in 0..10_000 {
        cur = el(&mut d, cur, "div", &[]);
    }
    let mut css = String::from(":root {");
    for i in 0..100 {
        css.push_str(&format!("--v{i}: {i}px;"));
    }
    css.push_str("} div { width: var(--v42) }");
    let (st, b) = run(&d, &css);
    assert_eq!(st.get(cur).unwrap().width, LengthPercentageAuto::Px(42.0));
    assert_eq!(b.map_inserts, 100);
    assert!(b.map_nodes < 300, "{}", b.map_nodes);
    // One token copied per element using the variable.
    assert_eq!(b.tokens_copied, 10_000);
}

#[test]
fn redeclaring_the_same_value_everywhere_shares_it() {
    // `* { --a: ...; --b: ... }`: every element has the same declared value (the same shared
    // token list), so only the root adds map entries.
    let (mut d, body) = skeleton();
    for _ in 0..2000 {
        let div = el(&mut d, body, "div", &[]);
        el(&mut d, div, "span", &[]);
    }
    let (_, b) = run(&d, "* { --a: 1px; --b: red; --c: initial }");
    assert_eq!(b.map_inserts, 2);
}

#[test]
fn nested_elements_each_adding_a_variable_use_linear_memory() {
    let (mut d, body) = skeleton();
    let mut cur = body;
    let n = 20_000u64;
    for i in 0..n {
        let style = format!("--v{i}: {i}px");
        cur = el(&mut d, cur, "div", &[("style", &style)]);
    }
    let (_, b) = run(&d, "");
    assert_eq!(b.map_inserts, n);
    // Path copying: at most ~17 nodes per insert. A copy-on-write map per element would need
    // n^2 / 2 = 2e8 entries.
    assert!(b.map_nodes <= 18 * n, "{}", b.map_nodes);
}

#[test]
fn billion_laughs_work_is_bounded_by_the_token_cap() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let mut css = String::from(":root { --l0: x x x x;");
    for i in 1..30 {
        let r = format!("var(--l{})", i - 1);
        css.push_str(&format!("--l{i}: {r} {r} {r} {r};"));
    }
    css.push_str("} p { width: var(--l29, 5px) }");
    let (st, b) = run(&d, &css);
    assert_eq!(st.get(p).unwrap().width, LengthPercentageAuto::Px(5.0));
    // Sizes grow 7, 31, 127, ... 32 767; level 7 hits the cap after at most 64k tokens, and
    // every later level fails on its first reference. Well under 4 caps of work in total.
    assert!(
        b.tokens_copied < 4 * MAX_SUBSTITUTED_TOKENS as u64,
        "{}",
        b.tokens_copied
    );
}

#[test]
fn per_element_and_document_budgets_cap_total_work() {
    // Each element would copy ~24 000 tokens x 300 variables; the element budget stops it, and
    // the document budget stops the total.
    let (mut d, body) = skeleton();
    for _ in 0..200 {
        el(&mut d, body, "div", &[]);
    }
    let mut css = String::from(":root { --x: ");
    css.push_str(&"a ".repeat(12_000));
    css.push_str("} * {");
    for i in 0..300 {
        css.push_str(&format!("--r{i}: var(--x) var(--x);"));
    }
    css.push('}');
    let (_, b) = run(&d, &css);
    assert!(b.used <= doc_budget(&d), "{} > {}", b.used, doc_budget(&d));
    assert!(
        b.used >= doc_budget(&d) - ELEMENT_BUDGET,
        "budget was not reached"
    );
    assert!(b.tokens_copied <= b.used);
}

#[test]
fn single_element_work_is_capped_by_the_element_budget() {
    let (mut d, body) = skeleton();
    let div = el(&mut d, body, "div", &[]);
    let mut css = String::from("div { --x: ");
    css.push_str(&"a ".repeat(30_000));
    css.push(';');
    for i in 0..100 {
        css.push_str(&format!("--r{i}: var(--x);"));
    }
    css.push_str("} div { width: var(--r99, 3px) }");
    let (st, b) = run(&d, &css);
    assert!(b.used <= ELEMENT_BUDGET, "{}", b.used);
    // `--r99` was resolved after the budget ran out: guaranteed-invalid, so the fallback is
    // used... unless the budget also refused the width substitution (then `auto`).
    let w = st.get(div).unwrap().width;
    assert!(
        matches!(
            w,
            LengthPercentageAuto::Px(3.0) | LengthPercentageAuto::Auto
        ),
        "{w:?}"
    );
}

#[test]
fn over_cap_values_are_rejected_before_copying() {
    let (mut d, body) = skeleton();
    let p = el(&mut d, body, "p", &[]);
    let css = format!(
        ":root {{ --h: {} }} p {{ width: var(--h, 2px); height: var(--h) }}",
        "a ".repeat(100_000)
    );
    let (st, b) = run(&d, &css);
    assert_eq!(st.get(p).unwrap().width, LengthPercentageAuto::Px(2.0));
    assert_eq!(st.get(p).unwrap().height, LengthPercentageAuto::Auto);
    // Only the fallback token was copied.
    assert_eq!(b.tokens_copied, 1);
}
