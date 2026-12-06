//! End to end: `font-feature-settings`, `font-variant-ligatures` and `font-variant-numeric`
//! through the HTML parser, the cascade, layout and the real bundled faces. DejaVu Sans ligates
//! "fi" by default (one glyph), and "st" only with `dlig`; it has no `tnum`, `onum` or `zero`
//! (its numerals are tabular already), so those are accepted and change nothing.

use lode_layout::{LayoutBox, Size};
use lode_text::FontContext;

fn layout_tree(css: &str, body: &str) -> lode_layout::LayoutTree {
    let doc = lode_html::parse(&format!("<!DOCTYPE html><body>{body}"));
    let author = lode_css::parse_stylesheet(css, lode_css::Origin::Author);
    let styles = lode_css::compute_styles(&doc, &[lode_css::user_agent_stylesheet(), &author]);
    let fonts = FontContext::with_bundled_fonts();
    lode_layout::layout(
        &doc,
        &styles,
        &fonts,
        Size {
            width: 800.0,
            height: 600.0,
        },
    )
}

/// `(glyph count, width)` of every text fragment, in tree order.
fn runs(css: &str, body: &str) -> Vec<(usize, f32)> {
    fn walk(b: &LayoutBox, out: &mut Vec<(usize, f32)>) {
        for l in &b.lines {
            for f in &l.fragments {
                out.push((f.glyphs.len(), f.width));
            }
        }
        for c in &b.children {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    if let Some(r) = &layout_tree(css, body).root {
        walk(r, &mut out);
    }
    out
}

fn glyphs(css: &str, text: &str) -> usize {
    runs(
        &format!("p{{margin:0;font-size:30px}}{css}"),
        &format!("<p>{text}"),
    )
    .iter()
    .map(|r| r.0)
    .sum()
}

#[test]
fn common_ligatures_are_on_by_default_and_can_be_turned_off() {
    assert_eq!(glyphs("", "fi"), 1);
    assert_eq!(glyphs("p{font-variant-ligatures:normal}", "fi"), 1);
    assert_eq!(
        glyphs("p{font-variant-ligatures:common-ligatures}", "fi"),
        1
    );
    assert_eq!(
        glyphs("p{font-variant-ligatures:no-common-ligatures}", "fi"),
        2
    );
    assert_eq!(glyphs("p{font-variant-ligatures:none}", "fi"), 2);
    // Another group does not touch the common ones.
    assert_eq!(glyphs("p{font-variant-ligatures:no-contextual}", "fi"), 1);
}

#[test]
fn feature_settings_control_ligatures_and_win_over_the_variants() {
    assert_eq!(glyphs("p{font-feature-settings:'liga' 0}", "fi"), 2);
    assert_eq!(glyphs("p{font-feature-settings:'liga' 1}", "fi"), 1);
    assert_eq!(glyphs("p{font-feature-settings:'liga' off}", "fi"), 2);
    // `font-feature-settings` applies last.
    assert_eq!(
        glyphs(
            "p{font-variant-ligatures:no-common-ligatures;font-feature-settings:'liga' 1,'clig' 1}",
            "fi"
        ),
        1
    );
    assert_eq!(
        glyphs(
            "p{font-variant-ligatures:common-ligatures;font-feature-settings:'liga' 0}",
            "fi"
        ),
        2
    );
    // Invalid (5 characters): the declaration is dropped.
    assert_eq!(glyphs("p{font-feature-settings:'ligas' 0}", "fi"), 1);
}

#[test]
fn discretionary_ligatures_are_opt_in() {
    assert_eq!(glyphs("", "st"), 2);
    assert_eq!(
        glyphs("p{font-variant-ligatures:discretionary-ligatures}", "st"),
        1
    );
    assert_eq!(glyphs("p{font-feature-settings:'dlig'}", "st"), 1);
}

#[test]
fn features_are_inherited_and_apply_per_run() {
    let css = "p{margin:0;font-size:30px;font-variant-ligatures:no-common-ligatures}";
    // The inline element inherits; `normal` brings the ligature back inside it.
    let r = runs(
        &format!("{css}b{{font-variant-ligatures:normal}}"),
        "<p>fi<b>fi</b>fi",
    );
    assert_eq!(r.iter().map(|r| r.0).collect::<Vec<_>>(), [2, 1, 2]);
    let r = runs(
        css,
        "<div style='font-variant-ligatures:none'><p>fi<span>fi</span>",
    );
    assert_eq!(r.iter().map(|r| r.0).sum::<usize>(), 4);
}

#[test]
fn ligatures_change_measured_width_too() {
    // A shrink-to-fit box is as wide as the shaped text, features included.
    let width = |css: &str| {
        let tree = layout_tree(
            &format!("p{{margin:0;font-size:60px;display:inline-block}}{css}"),
            "<p>ffi",
        );
        fn find(b: &LayoutBox) -> Option<f32> {
            for l in &b.lines {
                if let Some(a) = l.atomics.first() {
                    return Some(a.layout.dimensions.content.width);
                }
            }
            b.children.iter().find_map(find)
        }
        find(tree.root.as_ref().unwrap()).unwrap()
    };
    let plain = width("");
    let split = width("p{font-variant-ligatures:no-common-ligatures}");
    assert!(split > plain + 0.5, "{plain} {split}");
}

#[test]
fn numeric_features_are_accepted_and_do_not_break_a_face_without_them() {
    // DejaVu Sans has no tnum/onum/lnum/pnum/frac/afrc/ordn/zero: the run is unchanged.
    let base = runs("p{margin:0;font-size:30px}", "<p>0123456789 1/2 1st");
    for v in [
        "tabular-nums",
        "proportional-nums",
        "oldstyle-nums",
        "lining-nums",
        "diagonal-fractions",
        "stacked-fractions",
        "ordinal",
        "slashed-zero",
        "lining-nums tabular-nums diagonal-fractions ordinal slashed-zero",
    ] {
        let r = runs(
            &format!("p{{margin:0;font-size:30px;font-variant-numeric:{v}}}"),
            "<p>0123456789 1/2 1st",
        );
        assert_eq!(r, base, "{v}");
    }
}
