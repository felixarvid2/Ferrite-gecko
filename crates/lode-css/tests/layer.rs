//! `@layer` parsing and the cascade-layer order (CSS Cascade 5 §6).

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn doc_with(attrs: &[(&str, &str)]) -> (Document, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = d.create_element("html", Vec::new());
    d.append_child(root, html).unwrap();
    let body = d.create_element("body", Vec::new());
    d.append_child(html, body).unwrap();
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let p = d.create_element("p", a);
    d.append_child(body, p).unwrap();
    (d, p)
}

/// Width (px) of `<p>` after applying the author sheets in order.
fn width_of(sheets: &[&str], attrs: &[(&str, &str)]) -> f32 {
    let (d, p) = doc_with(attrs);
    let parsed: Vec<Stylesheet> = sheets
        .iter()
        .map(|s| parse_stylesheet(s, Origin::Author))
        .collect();
    let refs: Vec<&Stylesheet> = parsed.iter().collect();
    let st = compute_styles_with_viewport(
        &d,
        &refs,
        Viewport {
            width: 800.0,
            height: 600.0,
            device_pixel_ratio: 1.0,
        },
    );
    match st.get(p).unwrap().width {
        LengthPercentageAuto::Px(v) => v,
        other => panic!("unexpected width {other:?}"),
    }
}

fn w(css: &str) -> f32 {
    width_of(&[css], &[])
}

fn diags(css: &str) -> Vec<String> {
    parse_stylesheet(css, Origin::Author).diagnostics().to_vec()
}

#[test]
fn unlayered_beats_layers_regardless_of_order_and_specificity() {
    assert_eq!(
        w("p { width: 1px } @layer a { #x, p.y, p { width: 2px } }"),
        1.0
    );
    assert_eq!(w("@layer a { p { width: 2px } } p { width: 1px }"), 1.0);
}

#[test]
fn later_layer_wins_and_specificity_only_matters_within_a_layer() {
    assert_eq!(
        w("@layer a { p { width: 1px } } @layer b { * { width: 2px } }"),
        2.0
    );
    assert_eq!(
        w("@layer a { p { width: 1px } p { width: 3px } * { width: 9px } }"),
        3.0
    );
}

#[test]
fn layer_statement_establishes_order() {
    let css =
        "@layer base, theme; @layer theme { p { width: 2px } } @layer base { p { width: 1px } }";
    assert_eq!(w(css), 2.0);
    // Without the statement, blocks order the layers as written.
    assert_eq!(
        w("@layer theme { p { width: 2px } } @layer base { p { width: 1px } }"),
        1.0
    );
    // A later statement does not reorder layers that already exist.
    assert_eq!(
        w("@layer theme { p { width: 2px } } @layer base { p { width: 1px } } @layer base, theme;"),
        1.0
    );
}

#[test]
fn a_layer_reopened_keeps_its_first_position() {
    let css =
        "@layer a { p { width: 1px } } @layer b { p { width: 2px } } @layer a { p { width: 3px } }";
    assert_eq!(w(css), 2.0);
}

#[test]
fn anonymous_layers_are_unique_and_ordered() {
    assert_eq!(
        w("@layer { p { width: 1px } } @layer { p { width: 2px } }"),
        2.0
    );
    assert_eq!(
        w("@layer a { p { width: 5px } } @layer { p { width: 1px } }"),
        1.0
    );
    assert_eq!(
        w("@layer { p { width: 1px } } @layer a { p { width: 5px } }"),
        5.0
    );
}

#[test]
fn nested_layers_sort_within_their_parent() {
    // Rules directly in `a` beat its sublayers.
    assert_eq!(
        w("@layer a { @layer x { p { width: 1px } } p { width: 2px } }"),
        2.0
    );
    // `b` (later) beats everything in `a`.
    assert_eq!(
        w("@layer a { @layer x { p { width: 1px } } } @layer b { p { width: 3px } }"),
        3.0
    );
    // Dotted names address the sublayer; later sublayers win.
    assert_eq!(
        w(
            "@layer a.x { p { width: 1px } } @layer a.y { p { width: 4px } } @layer b { p { width: 3px } }"
        ),
        3.0
    );
    assert_eq!(
        w("@layer a.x { p { width: 1px } } @layer a.y { p { width: 4px } }"),
        4.0
    );
    // `b` declared first: a.x sorts after b even if b's block is written later.
    assert_eq!(
        w("@layer b, a; @layer a.x { p { width: 1px } } @layer b { p { width: 3px } }"),
        1.0
    );
    // Inner names are qualified by the outer layer: the two `x` are different layers.
    let css = "@layer a { @layer x { p { width: 1px } } } @layer b { @layer x { p { width: 7px } } } @layer a.x { p { width: 9px } }";
    assert_eq!(w(css), 7.0);
}

#[test]
fn important_reverses_layer_order() {
    assert_eq!(
        w("@layer a { p { width: 1px !important } } @layer b { p { width: 2px !important } }"),
        1.0
    );
    // A normal declaration in a later layer does not beat an important one in an earlier layer.
    assert_eq!(
        w("@layer a { p { width: 1px !important } } @layer b { p { width: 2px } }"),
        1.0
    );
    // Layered important beats unlayered important.
    assert_eq!(
        w("@layer a { p { width: 1px !important } } p { width: 2px !important }"),
        1.0
    );
    // Unlayered normal is still below any important.
    assert_eq!(
        w("@layer a { p { width: 1px !important } } p { width: 2px }"),
        1.0
    );
    // Sublayers beat the parent's own important rules, earlier sublayer first.
    assert_eq!(
        w("@layer a { @layer x { p { width: 1px !important } } p { width: 2px !important } }"),
        1.0
    );
    assert_eq!(
        w(
            "@layer a { @layer x { p { width: 1px !important } } @layer y { p { width: 3px !important } } }"
        ),
        1.0
    );
}

#[test]
fn style_attribute_beats_layers() {
    assert_eq!(
        width_of(
            &["@layer a { p { width: 1px } }"],
            &[("style", "width: 5px")]
        ),
        5.0
    );
    assert_eq!(
        width_of(
            &["@layer a { p { width: 1px !important } }"],
            &[("style", "width: 5px")]
        ),
        1.0,
        "important author declarations beat normal element-attached ones"
    );
    assert_eq!(
        width_of(
            &["@layer a { p { width: 1px !important } }"],
            &[("style", "width: 5px !important")]
        ),
        5.0
    );
}

#[test]
fn layers_across_style_elements_share_one_order() {
    assert_eq!(
        width_of(
            &[
                "@layer a { p { width: 1px } }",
                "@layer b { p { width: 2px } } @layer a { p { width: 9px } }"
            ],
            &[]
        ),
        2.0
    );
    // The first sheet's statement fixes the order for the second sheet's blocks.
    assert_eq!(
        width_of(
            &[
                "@layer b, a;",
                "@layer a { p { width: 1px } } @layer b { p { width: 2px } }"
            ],
            &[]
        ),
        1.0
    );
    // Anonymous layers of different sheets are different layers.
    assert_eq!(
        width_of(
            &["@layer { p { width: 1px } }", "@layer { p { width: 2px } }"],
            &[]
        ),
        2.0
    );
    // Unlayered rule in an earlier sheet still beats a layer in a later one.
    assert_eq!(
        width_of(&["p { width: 1px }", "@layer a { p { width: 2px } }"], &[]),
        1.0
    );
}

#[test]
fn layers_inside_media_and_supports() {
    assert_eq!(
        w(
            "@media (min-width: 100px) { @layer a { p { width: 1px } } } @layer b { p { width: 2px } }"
        ),
        2.0
    );
    assert_eq!(
        w(
            "@layer a { p { width: 1px } } @media (min-width: 100px) { @layer b { p { width: 2px } } }"
        ),
        2.0
    );
    // Rules in an inactive @media inside a layer do not apply.
    assert_eq!(
        w("@layer a { @media (min-width: 5000px) { p { width: 9px } } p { width: 1px } }"),
        1.0
    );
    // A layer statement in a non-matching @media establishes no order.
    assert_eq!(
        w(
            "@media (min-width: 5000px) { @layer b, a; } @layer a { p { width: 1px } } @layer b { p { width: 2px } }"
        ),
        2.0
    );
    assert_eq!(
        w(
            "@supports (display: block) { @layer a { p { width: 1px } } } @layer b { p { width: 2px } }"
        ),
        2.0
    );
    assert_eq!(
        w("@layer a { @supports (display: block) { p { width: 1px } } } p { width: 5px }"),
        5.0
    );
    assert_eq!(
        w(
            "@layer b, a; @supports (display: nope) { @layer a { p { width: 9px } } } @layer a { p { width: 1px } } @layer b { p { width: 2px } }"
        ),
        1.0
    );
}

#[test]
fn invalid_layer_rules_are_dropped() {
    for css in [
        "@layer 1a { p { width: 9px } }",
        "@layer a b { p { width: 9px } }",
        "@layer a, b { p { width: 9px } }",
        "@layer a. b { p { width: 9px } }",
        "@layer a .b { p { width: 9px } }",
        "@layer .a { p { width: 9px } }",
        "@layer a..b { p { width: 9px } }",
        "@layer a, { p { width: 9px } }",
        "@layer \"a\" { p { width: 9px } }",
    ] {
        assert!(!diags(css).is_empty(), "{css}");
        assert_eq!(
            parse_stylesheet(css, Origin::Author).rule_count(),
            0,
            "{css}"
        );
    }
    for css in [
        "@layer;",
        "@layer a, ;",
        "@layer a.;",
        "@layer a b;",
        "@layer a",
    ] {
        assert!(!diags(css).is_empty(), "{css}");
    }
    // Invalid statements do not break later rules or establish layers.
    assert_eq!(
        w("@layer b, 1;  @layer a { p { width: 1px } } @layer b { p { width: 2px } }"),
        2.0
    );
    assert_eq!(w("@layer a, b; p { width: 3px }"), 3.0);
    // Valid statements and blocks produce no diagnostics.
    assert!(diags("@layer a, b.c; @layer { } @layer x.y { p { width: 1px } }").is_empty());
}

#[test]
fn revert_layer_is_not_supported() {
    assert_eq!(
        w("p { width: 1px } @layer a { p { width: revert-layer } }"),
        1.0
    );
    assert!(!diags("@layer a { p { width: revert-layer } }").is_empty());
}

#[test]
fn layer_nesting_depth_and_counts_are_capped() {
    let mut css = String::new();
    for _ in 0..40 {
        css.push_str("@layer a {");
    }
    css.push_str("p { width: 9px }");
    for _ in 0..40 {
        css.push('}');
    }
    css.push_str("p { width: 1px }");
    let s = parse_stylesheet(&css, Origin::Author);
    assert!(s.diagnostics().iter().any(|d| d.contains("nested deeper")));
    assert_eq!(w(&css), 1.0);

    // Beyond 1024 layers, rules of further layers are dropped; earlier ones keep working.
    let mut css = String::new();
    for i in 0..1100 {
        css.push_str(&format!("@layer l{i} {{ p {{ width: {i}px }} }}"));
    }
    let s = parse_stylesheet(&css, Origin::Author);
    assert_eq!(s.rule_count(), 1024);
    assert!(s.diagnostics().iter().any(|d| d.contains("1024")));
    assert_eq!(w(&css), 1023.0);

    // Long names are rejected.
    let long = "n".repeat(300);
    assert!(!diags(&format!("@layer {long} {{ p {{ width: 1px }} }}")).is_empty());
    assert_eq!(
        w(&format!(
            "@layer {long} {{ p {{ width: 1px }} }} p {{ width: 2px }}"
        )),
        2.0
    );

    // Across sheets the merged tree is capped too (rules of layers past the cap are dropped).
    let sheets: Vec<String> = (0..3)
        .map(|s| {
            (0..600)
                .map(|i| format!("@layer s{s}n{i};"))
                .collect::<String>()
        })
        .collect();
    let mut all: Vec<&str> = sheets.iter().map(String::as_str).collect();
    all.push("@layer s2n599 { p { width: 4px } } p { width: 7px }");
    assert_eq!(width_of(&all, &[]), 7.0);
    all.pop();
    all.push("@layer s0n1 { p { width: 4px } }");
    assert_eq!(width_of(&all, &[]), 4.0);
    all.pop();
    all.push("@layer s2n599 { p { width: 4px } }");
    let (d, p) = doc_with(&[]);
    let parsed: Vec<Stylesheet> = all
        .iter()
        .map(|s| parse_stylesheet(s, Origin::Author))
        .collect();
    let refs: Vec<&Stylesheet> = parsed.iter().collect();
    let st = compute_styles(&d, &refs);
    assert_eq!(
        st.get(p).unwrap().width,
        LengthPercentageAuto::Auto,
        "layer past the cap: rules dropped"
    );
}
