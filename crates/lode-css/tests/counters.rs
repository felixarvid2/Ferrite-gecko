//! `counter-reset`, `counter-increment`, `counter-set`, `quotes` and the `content` functions:
//! parsing and computed values (counters are evaluated in `lode-layout`).

use std::sync::Arc;

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// Computes `css` (author) for `html > body > p.x` and returns the style of the `p`, its
/// `::before` and the sheet's diagnostics.
fn compute(css: &str) -> (ComputedStyle, Option<ComputedStyle>, usize) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let p = el(&mut d, body, "p", &[("class", "x")]);
    let sheet = parse_stylesheet(css, Origin::Author);
    let st = compute_styles(&d, &[&sheet]);
    (
        st.get(p).unwrap().clone(),
        st.pseudo(p, PseudoElement::Before).cloned(),
        sheet.diagnostics().len(),
    )
}

fn p_style(decl: &str) -> ComputedStyle {
    compute(&format!("p {{ {decl} }}")).0
}

fn ops(v: &[(&str, i32)]) -> Vec<CounterOp> {
    v.iter()
        .map(|(n, x)| CounterOp {
            name: Arc::from(*n),
            value: *x,
        })
        .collect()
}

fn content(decl: &str) -> Option<Vec<ContentItem>> {
    let (_, b, _) = compute(&format!("p::before {{ {decl} }}"));
    b.and_then(|s| s.content).map(|c| c.to_vec())
}

fn text(s: &str) -> ContentItem {
    ContentItem::Text(Arc::from(s))
}

fn name(s: &str) -> Arc<str> {
    Arc::from(s)
}

#[test]
fn counter_properties_parse_with_their_defaults() {
    let s = p_style("counter-reset: a b 5 c -2; counter-increment: a b 5 c; counter-set: a b 5");
    assert_eq!(s.counter_reset, ops(&[("a", 0), ("b", 5), ("c", -2)]));
    assert_eq!(s.counter_increment, ops(&[("a", 1), ("b", 5), ("c", 1)]));
    assert_eq!(s.counter_set, ops(&[("a", 0), ("b", 5)]));
    // Names are case-sensitive and `list-item` is an ordinary name.
    let s = p_style("counter-reset: A a list-item 3");
    assert_eq!(
        s.counter_reset,
        ops(&[("A", 0), ("a", 0), ("list-item", 3)])
    );
}

#[test]
fn counter_properties_none_and_css_wide_keywords() {
    assert_eq!(p_style("counter-reset: none").counter_reset, ops(&[]));
    assert_eq!(p_style("counter-reset: NONE").counter_reset, ops(&[]));
    assert_eq!(
        p_style("counter-reset: a 1; counter-reset: none").counter_reset,
        ops(&[])
    );
    // Not inherited, unless asked for.
    let (p, _, _) = compute("body { counter-increment: a 2 } p { counter-set: b 1 }");
    assert_eq!(p.counter_increment, ops(&[]));
    let (p, _, _) = compute("body { counter-increment: a 2 } p { counter-increment: inherit }");
    assert_eq!(p.counter_increment, ops(&[("a", 2)]));
    let p = p_style("counter-reset: a 1; counter-reset: initial");
    assert_eq!(p.counter_reset, ops(&[]));
}

#[test]
fn invalid_counter_properties_are_dropped() {
    for bad in [
        "",
        "5",
        "a b 1.5",
        "a 1e1x",
        "a 5px",
        "a, b",
        "none a",
        "a none",
        "a 1 none",
        "inherit a",
        "default",
        "a 'x'",
        "a reversed(b)",
        "-5 a",
    ] {
        for prop in ["counter-reset", "counter-increment", "counter-set"] {
            let css = format!("p {{ {prop}: z 9; {prop}: {bad} }}");
            let (p, _, _) = compute(&css);
            let got = match prop {
                "counter-reset" => p.counter_reset,
                "counter-increment" => p.counter_increment,
                _ => p.counter_set,
            };
            assert_eq!(got, ops(&[("z", 9)]), "{prop}: {bad}");
        }
    }
}

#[test]
fn counter_integers_saturate_and_entries_are_capped() {
    let s = p_style("counter-increment: a 99999999999999 b -99999999999999 c 2147483647");
    assert_eq!(
        s.counter_increment,
        ops(&[("a", i32::MAX), ("b", i32::MIN), ("c", i32::MAX)])
    );
    let many = |n: usize| {
        (0..n)
            .map(|i| format!("c{i}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(
        p_style(&format!("counter-reset: {}", many(MAX_COUNTER_ENTRIES)))
            .counter_reset
            .len(),
        MAX_COUNTER_ENTRIES
    );
    assert!(
        p_style(&format!("counter-reset: {}", many(MAX_COUNTER_ENTRIES + 1)))
            .counter_reset
            .is_empty()
    );
}

#[test]
fn content_functions_parse() {
    assert_eq!(
        content("content: counter(a)"),
        Some(vec![ContentItem::Counter {
            name: name("a"),
            style: ListStyleType::Decimal
        }])
    );
    assert_eq!(
        content("content: 'x' counter(Item, upper-roman) \"y\""),
        Some(vec![
            text("x"),
            ContentItem::Counter {
                name: name("Item"),
                style: ListStyleType::UpperRoman
            },
            text("y"),
        ])
    );
    assert_eq!(
        content("content: counters(a, '.')"),
        Some(vec![ContentItem::Counters {
            name: name("a"),
            separator: name("."),
            style: ListStyleType::Decimal
        }])
    );
    assert_eq!(
        content("content: COUNTERS(a, '-', lower-alpha)"),
        Some(vec![ContentItem::Counters {
            name: name("a"),
            separator: name("-"),
            style: ListStyleType::LowerAlpha
        }])
    );
    for (kw, style) in [
        ("none", ListStyleType::None),
        ("disc", ListStyleType::Disc),
        ("circle", ListStyleType::Circle),
        ("square", ListStyleType::Square),
        ("decimal-leading-zero", ListStyleType::DecimalLeadingZero),
        ("lower-latin", ListStyleType::LowerAlpha),
        ("upper-alpha", ListStyleType::UpperAlpha),
        ("lower-roman", ListStyleType::LowerRoman),
    ] {
        assert_eq!(
            content(&format!("content: counter(a, {kw})")),
            Some(vec![ContentItem::Counter {
                name: name("a"),
                style
            }]),
            "{kw}"
        );
    }
    assert_eq!(
        content("content: attr(data-Title) ' ' attr(href)"),
        Some(vec![
            ContentItem::Attr(name("data-title")),
            text(" "),
            ContentItem::Attr(name("href")),
        ])
    );
    assert_eq!(
        content("content: open-quote 'a' close-quote no-open-quote no-close-quote"),
        Some(vec![
            ContentItem::OpenQuote,
            text("a"),
            ContentItem::CloseQuote,
            ContentItem::NoOpenQuote,
            ContentItem::NoCloseQuote,
        ])
    );
    // Adjacent strings merge.
    assert_eq!(
        content("content: 'a' 'b' counter(x) 'c'"),
        Some(vec![
            text("ab"),
            ContentItem::Counter {
                name: name("x"),
                style: ListStyleType::Decimal
            },
            text("c")
        ])
    );
}

#[test]
fn counter_functions_take_any_counter_style_name() {
    // Predefined and author counter styles are kept by name (resolved when formatted);
    // an unknown name is valid and renders as decimal.
    assert_eq!(
        content("content: counter(a, LOWER-GREEK)"),
        Some(vec![ContentItem::Counter {
            name: name("a"),
            style: ListStyleType::Named(name("lower-greek"))
        }])
    );
    assert_eq!(
        content("content: counters(a, '.', MyStyle)"),
        Some(vec![ContentItem::Counters {
            name: name("a"),
            separator: name("."),
            style: ListStyleType::Named(name("MyStyle"))
        }])
    );
    // Strings are not counter styles.
    assert_eq!(content("content: counter(a, 'x')"), None);
}

#[test]
fn invalid_content_functions_drop_the_declaration() {
    for bad in [
        "counter()",
        "counter(1)",
        "counter('a')",
        "counter(a,)",
        "counter(a, decimal, x)",
        "counter(a, inherit)",
        "counter(a, 'decimal')",
        "counter(none)",
        "counter(inherit)",
        "counter(a b)",
        "counters(a)",
        "counters(a,)",
        "counters(a, b)",
        "counters(a, '.', default)",
        "counters(a, '.', decimal, x)",
        "attr()",
        "attr(a b)",
        "attr(a, 'x')",
        "attr(a string)",
        "attr(a type(<string>))",
        "attr('a')",
        "attr(*|a)",
        "attr(a",
        "counter(a",
        "open-quote close",
        "no-quote",
        "unknown(a)",
        "'a' , 'b'",
    ] {
        let (_, b, diags) = compute(&format!("p::before {{ content: 'ok'; content: {bad} }}"));
        assert_eq!(
            b.and_then(|s| s.content).map(|c| c.to_vec()),
            Some(vec![text("ok")]),
            "{bad}"
        );
        assert_eq!(diags, 1, "{bad}");
    }
    // A counter name that is a CSS-wide keyword.
    assert_eq!(content("content: counter(unset)"), None);
}

#[test]
fn content_item_count_is_capped() {
    let many = |n: usize| "open-quote ".repeat(n);
    assert_eq!(
        content(&format!("content: {}", many(MAX_CONTENT_ITEMS)))
            .unwrap()
            .len(),
        MAX_CONTENT_ITEMS
    );
    assert_eq!(
        content(&format!("content: {}", many(MAX_CONTENT_ITEMS + 1))),
        None
    );
}

#[test]
fn counter_content_survives_var_substitution() {
    let (_, b, _) = compute("p { --c: 'n'; } p::before { content: var(--c) counter(k) }");
    assert_eq!(
        b.unwrap().content.unwrap().to_vec(),
        vec![
            text("n"),
            ContentItem::Counter {
                name: name("k"),
                style: ListStyleType::Decimal
            }
        ]
    );
}

#[test]
fn quotes_parse_inherit_and_reject() {
    let q = |decl: &str| p_style(decl).quotes;
    assert_eq!(q(""), Quotes::Auto);
    assert_eq!(q("quotes: none"), Quotes::None);
    assert_eq!(q("quotes: AUTO"), Quotes::Auto);
    let Quotes::Pairs(p) = q("quotes: '<' '>' \"[\" ']'") else {
        panic!("pairs");
    };
    assert_eq!(p.len(), 2);
    assert_eq!((&*p[0].0, &*p[0].1), ("<", ">"));
    assert_eq!((&*p[1].0, &*p[1].1), ("[", "]"));
    // Inherited by descendants and by their pseudo-elements.
    let (p, b, _) = compute("body { quotes: 'a' 'b' } p::before { content: open-quote }");
    assert_eq!(p.quotes, b.unwrap().quotes);
    assert!(matches!(p.quotes, Quotes::Pairs(_)));
    let (p, _, _) = compute("body { quotes: none } p { quotes: initial }");
    assert_eq!(p.quotes, Quotes::Auto);
    let many = |n: usize| "'a' 'b' ".repeat(n);
    assert!(matches!(
        q(&format!("quotes: {}", many(MAX_QUOTE_PAIRS))),
        Quotes::Pairs(_)
    ));
    for bad in [
        String::new(),
        "'a'".into(),
        "'a' 'b' 'c'".into(),
        "none 'a'".into(),
        "auto auto".into(),
        "a b".into(),
        "'a', 'b'".into(),
        many(MAX_QUOTE_PAIRS + 1),
        format!("'{}' 'b'", "x".repeat(MAX_QUOTE_BYTES + 1)),
    ] {
        assert_eq!(
            q(&format!("quotes: none; quotes: {bad}")),
            Quotes::None,
            "{bad}"
        );
    }
}

#[test]
fn quotes_pair_selection() {
    assert_eq!(Quotes::Auto.pair(0), Some(("\u{201C}", "\u{201D}")));
    assert_eq!(Quotes::Auto.pair(1), Some(("\u{2018}", "\u{2019}")));
    assert_eq!(Quotes::Auto.pair(40), Some(("\u{2018}", "\u{2019}")));
    assert_eq!(Quotes::None.pair(0), None);
}

#[test]
fn counter_content_in_pseudo_without_a_box_is_ignored() {
    // `content: none` generates nothing, so the counter properties of that pseudo-element do
    // not exist in the styled document.
    let (_, b, _) = compute("p::before { content: none; counter-increment: a }");
    assert!(b.is_none());
    let (_, b, _) = compute("p::before { content: counter(a); display: none }");
    assert!(b.is_none());
}
