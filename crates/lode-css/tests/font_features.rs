//! `font-feature-settings`, `font-variant-ligatures` and `font-variant-numeric`: parsing,
//! inheritance, the `font` shorthand reset and the OpenType feature list of a computed style.

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn one(decl: &str) -> ComputedStyle {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let n = el(&mut d, body, "div", &[("style", decl)]);
    compute_styles(&d, &[]).get(n).unwrap().clone()
}

fn features(decl: &str) -> Vec<(String, u32)> {
    one(decl)
        .font_features()
        .into_iter()
        .map(|(t, v)| (String::from_utf8(t.to_vec()).unwrap(), v))
        .collect()
}

fn f(list: &[(&str, u32)]) -> Vec<(String, u32)> {
    list.iter().map(|&(t, v)| (t.to_string(), v)).collect()
}

#[test]
fn initial_values_make_no_features() {
    let s = one("");
    assert_eq!(s.font_variant_ligatures, FontVariantLigatures::default());
    assert_eq!(s.font_variant_numeric, FontVariantNumeric::default());
    assert!(s.font_feature_settings.is_empty());
    assert!(s.font_features().is_empty());
    for d in [
        "font-feature-settings: normal",
        "font-variant-ligatures: normal",
        "font-variant-numeric: NORMAL",
    ] {
        assert!(features(d).is_empty(), "{d}");
    }
}

#[test]
fn feature_settings_values() {
    assert_eq!(
        features("font-feature-settings: 'liga' 0"),
        f(&[("liga", 0)])
    );
    assert_eq!(
        features("font-feature-settings: \"liga\""),
        f(&[("liga", 1)])
    );
    assert_eq!(
        features("font-feature-settings: \"liga\" on, \"dlig\" OFF, \"ss01\" 3"),
        f(&[("liga", 1), ("dlig", 0), ("ss01", 3)])
    );
    // Tags are case-sensitive, may contain spaces and punctuation.
    assert_eq!(
        features("font-feature-settings: 'AbC ', '~~~~'"),
        f(&[("AbC ", 1), ("~~~~", 1)])
    );
    // Huge values saturate; later duplicates stay in order.
    assert_eq!(
        features("font-feature-settings: 'ss01' 99999999999, 'ss01' 0"),
        f(&[("ss01", u32::MAX), ("ss01", 0)])
    );
    // `normal` after another declaration resets.
    assert!(features("font-feature-settings: 'liga' 0; font-feature-settings: normal").is_empty());
}

#[test]
fn feature_settings_invalid_values_are_dropped() {
    for bad in [
        "none",
        "liga",
        "'lig'",
        "'ligas'",
        "''",
        "'li\u{e9}a'",
        "'li\u{7f}a'",
        "'liga' -1",
        "'liga' 1.5",
        "'liga' yes",
        "'liga' 1 2",
        "'liga' on off",
        "'liga',",
        ",'liga'",
        "'liga',,'dlig'",
        "'liga' 1 'dlig' 0",
        "normal, 'liga'",
        "10px",
        "",
    ] {
        assert_eq!(
            features(&format!(
                "font-feature-settings: 'kern' 0; font-feature-settings: {bad}"
            )),
            f(&[("kern", 0)]),
            "{bad}"
        );
    }
}

#[test]
fn feature_settings_cap_is_32() {
    let list = |n: usize| {
        (0..n)
            .map(|i| format!("'f{:03}'", i))
            .collect::<Vec<_>>()
            .join(",")
    };
    assert_eq!(MAX_FONT_FEATURES, 32);
    let s = one(&format!("font-feature-settings: {}", list(32)));
    assert_eq!(s.font_feature_settings.len(), 32);
    // 33 makes the whole declaration invalid, so the earlier value stays.
    let s = one(&format!(
        "font-feature-settings: 'kern' 0; font-feature-settings: {}",
        list(33)
    ));
    assert_eq!(s.font_feature_settings.len(), 1);
    assert_eq!(s.font_feature_settings[0].tag, *b"kern");
    let s = one(&format!("font-feature-settings: {}", list(5000)));
    assert!(s.font_feature_settings.is_empty());
}

#[test]
fn ligature_keywords_make_features() {
    assert_eq!(
        features("font-variant-ligatures: no-common-ligatures"),
        f(&[("liga", 0), ("clig", 0)])
    );
    assert_eq!(
        features("font-variant-ligatures: common-ligatures"),
        f(&[("liga", 1), ("clig", 1)])
    );
    assert_eq!(
        features("font-variant-ligatures: discretionary-ligatures"),
        f(&[("dlig", 1)])
    );
    assert_eq!(
        features("font-variant-ligatures: no-discretionary-ligatures"),
        f(&[("dlig", 0)])
    );
    assert_eq!(
        features("font-variant-ligatures: historical-ligatures"),
        f(&[("hlig", 1)])
    );
    assert_eq!(
        features("font-variant-ligatures: no-historical-ligatures"),
        f(&[("hlig", 0)])
    );
    assert_eq!(
        features("font-variant-ligatures: contextual"),
        f(&[("calt", 1)])
    );
    assert_eq!(
        features("font-variant-ligatures: no-contextual"),
        f(&[("calt", 0)])
    );
    // Any order, any combination of groups.
    assert_eq!(
        features("font-variant-ligatures: NO-CONTEXTUAL historical-ligatures no-common-ligatures"),
        f(&[("liga", 0), ("clig", 0), ("hlig", 1), ("calt", 0)])
    );
    // `none` turns every kind off.
    assert_eq!(
        features("font-variant-ligatures: none"),
        f(&[
            ("liga", 0),
            ("clig", 0),
            ("dlig", 0),
            ("hlig", 0),
            ("calt", 0)
        ])
    );
}

#[test]
fn ligature_invalid_values_are_dropped() {
    for bad in [
        "none common-ligatures",
        "normal contextual",
        "common-ligatures no-common-ligatures",
        "contextual contextual",
        "no-contextual contextual",
        "ligatures",
        "common",
        "10px",
        "'liga'",
        "common-ligatures, contextual",
        "",
    ] {
        assert_eq!(
            features(&format!(
                "font-variant-ligatures: no-contextual; font-variant-ligatures: {bad}"
            )),
            f(&[("calt", 0)]),
            "{bad}"
        );
    }
}

#[test]
fn numeric_keywords_make_features() {
    for (kw, tag) in [
        ("lining-nums", "lnum"),
        ("oldstyle-nums", "onum"),
        ("proportional-nums", "pnum"),
        ("tabular-nums", "tnum"),
        ("diagonal-fractions", "frac"),
        ("stacked-fractions", "afrc"),
        ("ordinal", "ordn"),
        ("slashed-zero", "zero"),
    ] {
        assert_eq!(
            features(&format!("font-variant-numeric: {kw}")),
            f(&[(tag, 1)]),
            "{kw}"
        );
    }
    // One of each group, in any order; features come in a fixed order.
    assert_eq!(
        features(
            "font-variant-numeric: slashed-zero Stacked-Fractions tabular-nums oldstyle-nums ordinal"
        ),
        f(&[
            ("onum", 1),
            ("tnum", 1),
            ("afrc", 1),
            ("ordn", 1),
            ("zero", 1)
        ])
    );
}

#[test]
fn numeric_invalid_values_are_dropped() {
    for bad in [
        "none",
        "lining-nums oldstyle-nums",
        "tabular-nums proportional-nums",
        "diagonal-fractions stacked-fractions",
        "ordinal ordinal",
        "slashed-zero slashed-zero",
        "normal ordinal",
        "tabular",
        "10px",
        "",
    ] {
        assert_eq!(
            features(&format!(
                "font-variant-numeric: ordinal; font-variant-numeric: {bad}"
            )),
            f(&[("ordn", 1)]),
            "{bad}"
        );
    }
}

#[test]
fn settings_come_last_so_they_win() {
    assert_eq!(
        features(
            "font-variant-ligatures: no-common-ligatures; font-variant-numeric: tabular-nums; \
             font-feature-settings: 'liga' 1, 'zero'"
        ),
        f(&[
            ("liga", 0),
            ("clig", 0),
            ("tnum", 1),
            ("liga", 1),
            ("zero", 1)
        ])
    );
}

#[test]
fn all_three_are_inherited_and_reset_by_initial() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let outer = el(
        &mut d,
        body,
        "div",
        &[(
            "style",
            "font-variant-ligatures: none; font-variant-numeric: tabular-nums; \
             font-feature-settings: 'ss01'",
        )],
    );
    let inner = el(&mut d, outer, "p", &[]);
    let reset = el(
        &mut d,
        outer,
        "p",
        &[(
            "style",
            "font-variant-ligatures: initial; font-variant-numeric: initial; \
             font-feature-settings: initial",
        )],
    );
    let own = el(
        &mut d,
        outer,
        "p",
        &[(
            "style",
            "font-variant-ligatures: inherit; font-feature-settings: normal",
        )],
    );
    let st = compute_styles(&d, &[]);
    let inner = st.get(inner).unwrap();
    assert_eq!(
        inner.font_features(),
        st.get(outer).unwrap().font_features()
    );
    assert_eq!(inner.font_feature_settings.len(), 1);
    assert!(st.get(reset).unwrap().font_features().is_empty());
    let own = st.get(own).unwrap();
    assert_eq!(own.font_variant_ligatures.common, Some(false));
    assert!(own.font_feature_settings.is_empty());
    assert_eq!(
        own.font_variant_numeric.spacing,
        Some(NumericSpacing::Tabular)
    );
}

#[test]
fn font_shorthand_resets_them() {
    let s = one(
        "font-variant-ligatures: none; font-variant-numeric: ordinal; \
         font-feature-settings: 'liga' 0; font: 16px serif",
    );
    assert!(s.font_features().is_empty());
}

#[test]
fn author_stylesheet_rules_apply() {
    let sheet = parse_stylesheet(
        "p { font-feature-settings: 'liga' 0, 'bad' 'x' }
         p { font-variant-ligatures: no-common-ligatures }",
        Origin::Author,
    );
    assert_eq!(sheet.rule_count(), 2);
    assert_eq!(sheet.diagnostics().len(), 1, "{:?}", sheet.diagnostics());
}
