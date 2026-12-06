//! `:has()` through the cascade: relative selectors, specificity, invalid forms and the
//! per-document work budget on a hostile tree.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn only(d: &Document, css: &str) -> StyledDocument {
    let s = parse_stylesheet(css, Origin::Author);
    compute_styles(d, &[&s])
}

fn px(v: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::Px(v)
}

/// html > body > (div.a > (p, section > ul > li.active), span, em).
struct Page {
    doc: Document,
    div: NodeId,
    p: NodeId,
    section: NodeId,
    ul: NodeId,
    li: NodeId,
    span: NodeId,
    em: NodeId,
}

fn page() -> Page {
    let mut doc = Document::new();
    let root = doc.root();
    let html = el(&mut doc, root, "html", &[]);
    let body = el(&mut doc, html, "body", &[]);
    let div = el(&mut doc, body, "div", &[("class", "a")]);
    let p = el(&mut doc, div, "p", &[]);
    let section = el(&mut doc, div, "section", &[]);
    let ul = el(&mut doc, section, "ul", &[]);
    let li = el(&mut doc, ul, "li", &[("class", "active")]);
    let span = el(&mut doc, body, "span", &[]);
    let em = el(&mut doc, body, "em", &[]);
    Page {
        doc,
        div,
        p,
        section,
        ul,
        li,
        span,
        em,
    }
}

fn width(st: &StyledDocument, n: NodeId) -> LengthPercentageAuto {
    st.get(n).unwrap().width
}

#[test]
fn relative_selectors_style_the_anchor() {
    let pg = page();
    let st = only(
        &pg.doc,
        "div:has(> p){width:1px} section:has(> li){width:2px} ul:has(> li.active){width:3px}\
         p:has(+ section){width:4px} span:has(~ em){width:5px} em:has(~ span){width:6px}\
         div:has(ul li){width:9px}",
    );
    // `section` has no `li` child, only `ul`; `ul` has.
    assert_eq!(width(&st, pg.section), LengthPercentageAuto::Auto);
    assert_eq!(width(&st, pg.ul), px(3.0));
    assert_eq!(width(&st, pg.p), px(4.0));
    // `~` looks forward only: `span` sees the `em` after it, `em` does not see the `span`.
    assert_eq!(width(&st, pg.span), px(5.0));
    assert_eq!(width(&st, pg.em), LengthPercentageAuto::Auto);
    assert_eq!(width(&st, pg.div), px(9.0));
    assert_eq!(width(&st, pg.li), LengthPercentageAuto::Auto);
}

#[test]
fn specificity_orders_has_rules_like_is() {
    let pg = page();
    // `div:has(.active)` (0,1,1) beats `div` (0,0,1) although it comes first; a `:where()`
    // argument adds nothing, so `section:has(:where(ul))` (0,0,1) loses to the later `section`.
    let st = only(
        &pg.doc,
        "div:has(.active){width:1px} div{width:2px}\
         section:has(:where(ul)){width:3px} section{width:4px}\
         ul:has(li){width:5px} ul:has(.active){width:6px} ul:has(li, #nope){width:7px} ul.x{width:8px}",
    );
    assert_eq!(width(&st, pg.div), px(1.0));
    assert_eq!(width(&st, pg.section), px(4.0));
    // The most specific argument counts even though it does not match (`#nope`).
    assert_eq!(width(&st, pg.ul), px(7.0));
}

#[test]
fn invalid_has_drops_the_rule() {
    let pg = page();
    let st = only(
        &pg.doc,
        "div:has(){width:1px} div:has(>){width:2px} div:has(:has(p)){width:3px}\
         div:has(p::before){width:4px} div:has(p,){width:5px}",
    );
    assert_eq!(width(&st, pg.div), LengthPercentageAuto::Auto);
    // A valid `:has()` still works next to the invalid ones.
    let st = only(&pg.doc, "div:has(){width:1px} div:has(> p){width:6px}");
    assert_eq!(width(&st, pg.div), px(6.0));
}

#[test]
fn has_inside_not_and_is() {
    let pg = page();
    let st = only(
        &pg.doc,
        "div:not(:has(> section)){width:1px} section:not(:has(> li)){width:2px}\
         :is(div, em):has(> p){width:3px}",
    );
    // `section:not(:has(> li))`: the section has `ul`, no `li` child.
    assert_eq!(width(&st, pg.section), px(2.0));
    assert_eq!(width(&st, pg.div), px(3.0));
}

/// `n` nested divs with a span at the bottom, below `html > body`.
fn deep(n: usize, with_span: bool) -> (Document, Vec<NodeId>) {
    let mut doc = Document::new();
    let root = doc.root();
    let html = el(&mut doc, root, "html", &[]);
    let mut parent = el(&mut doc, html, "body", &[]);
    let mut divs = Vec::with_capacity(n);
    for _ in 0..n {
        parent = el(&mut doc, parent, "div", &[]);
        divs.push(parent);
    }
    if with_span {
        el(&mut doc, parent, "span", &[]);
    }
    (doc, divs)
}

#[test]
fn hostile_deep_tree_stays_within_the_has_budget() {
    // Unbudgeted this is about 50 million node visits (each div walks its whole subtree). The
    // per-document budget (2^22 + 32 per node) stops :has() matching after a few hundred
    // outer divs: the early ones still match, later ones (including the innermost div, which
    // is next to the span) no longer do.
    let n = 10_000;
    let (doc, divs) = deep(n, true);
    let st = only(&doc, "div:has(span){width:7px} div:has(> span){width:8px}");
    assert_eq!(width(&st, divs[0]), px(7.0), "the outermost div matches");
    let matched = divs
        .iter()
        .filter(|&&d| width(&st, d) != LengthPercentageAuto::Auto)
        .count();
    assert!(
        matched > 100 && matched < n / 2,
        "budget should cut :has() off partway, matched {matched}"
    );
    assert_eq!(
        width(&st, divs[n - 1]),
        LengthPercentageAuto::Auto,
        "after the budget ran out :has() does not match any more"
    );
}

#[test]
fn hostile_deep_tree_without_a_match_completes() {
    let (doc, divs) = deep(10_000, false);
    let st = only(
        &doc,
        "div:has(span){width:7px} div:has(~ p, + p){width:8px} div:not(:has(span)){height:1px}",
    );
    assert_eq!(width(&st, divs[0]), LengthPercentageAuto::Auto);
    assert_eq!(width(&st, divs[9_999]), LengthPercentageAuto::Auto);
}

#[test]
fn wide_sibling_lists_are_budgeted_too() {
    // 20 000 siblings, each `:has(~ nope)` walks all following siblings: bounded by the
    // per-call and the document budget, and it completes.
    let mut doc = Document::new();
    let root = doc.root();
    let html = el(&mut doc, root, "html", &[]);
    let body = el(&mut doc, html, "body", &[]);
    let kids: Vec<NodeId> = (0..20_000).map(|_| el(&mut doc, body, "i", &[])).collect();
    let last = el(&mut doc, body, "b", &[]);
    let st = only(&doc, "i:has(~ b){width:3px}");
    assert_eq!(width(&st, kids[0]), px(3.0));
    assert_eq!(width(&st, last), LengthPercentageAuto::Auto);
    assert_eq!(
        width(&st, kids[19_999]),
        LengthPercentageAuto::Auto,
        "the walk budget ran out before the last sibling"
    );
}
