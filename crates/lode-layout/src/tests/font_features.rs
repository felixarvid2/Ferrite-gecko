//! OpenType features (`font-feature-settings`, `font-variant-ligatures`, `font-variant-numeric`)
//! reach the text system, change what is shaped, and are part of the shaping cache key.
//!
//! The recording text system makes every character `0.5 * size` wide like the fake one, except
//! that a run shaped with `tnum` is `0.75 * size` per character; it records the features of every
//! call.

use std::cell::RefCell;

use super::*;
use lode_css::{FontFeatureSetting, FontVariantLigatures, FontVariantNumeric, NumericSpacing};

type Features = Vec<([u8; 4], u32)>;

struct Recorder {
    calls: RefCell<Vec<Features>>,
}

impl Recorder {
    fn new() -> Self {
        Recorder {
            calls: RefCell::new(Vec::new()),
        }
    }
}

impl TextSystem for Recorder {
    fn select(&self, q: &FontQuery) -> FontId {
        FakeText.select(q)
    }
    fn metrics(&self, font: FontId, size: f32) -> FontMetrics {
        FakeText.metrics(font, size)
    }
    fn decoration_metrics(&self, font: FontId, size: f32) -> DecorationMetrics {
        FakeText.decoration_metrics(font, size)
    }
    fn shape(&self, font: FontId, size: f32, text: &str) -> ShapedRun {
        FakeText.shape(font, size, text)
    }
    fn shape_features(
        &self,
        font: FontId,
        size: f32,
        text: &str,
        rtl: bool,
        features: &[([u8; 4], u32)],
    ) -> ShapedRun {
        let _ = rtl;
        self.calls.borrow_mut().push(features.to_vec());
        // The last value for a tag wins, as in the shaper.
        let value = |tag: &[u8; 4]| features.iter().rev().find(|f| &f.0 == tag).map(|f| f.1);
        let advance = if value(b"tnum") == Some(1) { 0.75 } else { 0.5 } * size;
        let mut run = FakeText.shape(font, size, text);
        for g in &mut run.glyphs {
            g.x_advance = advance;
        }
        run.width = run.glyphs.len() as f32 * advance;
        run
    }
    fn break_opportunities(&self, text: &str) -> Vec<BreakOpportunity> {
        FakeText.break_opportunities(text)
    }
}

fn page(f: impl FnOnce(&mut ComputedStyle)) -> (Doc, NodeId) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", text_block(400.0, f));
    d.text(p, "12:30 pm");
    (d, p)
}

fn first_width(d: &Doc, p: NodeId, text: &Recorder) -> f32 {
    let t = layout_with(&d.doc, &d.styles, text, VIEWPORT, None);
    get(&t, p).lines[0].fragments[0].width
}

fn tabular() -> FontVariantNumeric {
    FontVariantNumeric {
        spacing: Some(NumericSpacing::Tabular),
        ..FontVariantNumeric::default()
    }
}

#[test]
fn no_features_means_the_plain_shaping_path() {
    let (d, p) = page(|_| {});
    let rec = Recorder::new();
    // Initial values: the feature entry point is never called, the width is the default one.
    assert_eq!(first_width(&d, p, &rec), 8.0 * 8.0);
    assert!(rec.calls.borrow().is_empty());
}

#[test]
fn tabular_nums_reach_the_shaper_and_change_the_advances() {
    let (d, p) = page(|s| s.font_variant_numeric = tabular());
    let rec = Recorder::new();
    // 8 characters at 0.75 * 16 instead of 0.5 * 16.
    assert_eq!(first_width(&d, p, &rec), 8.0 * 12.0);
    assert!(!rec.calls.borrow().is_empty());
    assert!(rec.calls.borrow().iter().all(|c| c == &[(*b"tnum", 1)]));
}

#[test]
fn feature_settings_apply_after_the_variants_and_win() {
    let (d, p) = page(|s| {
        s.font_variant_numeric = tabular();
        s.font_feature_settings = vec![FontFeatureSetting {
            tag: *b"tnum",
            value: 0,
        }];
    });
    let rec = Recorder::new();
    assert_eq!(first_width(&d, p, &rec), 8.0 * 8.0);
    assert!(
        rec.calls
            .borrow()
            .iter()
            .all(|c| c == &[(*b"tnum", 1), (*b"tnum", 0)])
    );
}

#[test]
fn features_are_part_of_the_shaping_cache_key() {
    let (mut d, p) = page(|s| {
        s.font_variant_ligatures = FontVariantLigatures {
            common: Some(false),
            ..FontVariantLigatures::default()
        };
    });
    let rec = Recorder::new();
    let cache = crate::LayoutCache::new();
    let width = |d: &Doc| {
        let t = layout_with(&d.doc, &d.styles, &rec, VIEWPORT, Some(&cache));
        get(&t, p).lines[0].fragments[0].width
    };
    assert_eq!(width(&d), 8.0 * 8.0);
    // The same node, text and font with another feature list must not reuse the entry.
    let mut style = d.styles.get(p).cloned().unwrap();
    style.font_variant_numeric = tabular();
    d.styles.set(p, style.clone());
    assert_eq!(width(&d), 8.0 * 12.0);
    style.font_variant_numeric = FontVariantNumeric::default();
    d.styles.set(p, style);
    assert_eq!(width(&d), 8.0 * 8.0);
}

#[test]
fn feature_keys_separate_lists() {
    use crate::cache::features_key;
    let a = [(*b"liga", 0)];
    let b = [(*b"liga", 1)];
    let c = [(*b"liga", 0), (*b"clig", 0)];
    let swapped = [(*b"clig", 0), (*b"liga", 0)];
    assert_eq!(features_key(&[]), 0);
    let keys = [
        features_key(&a),
        features_key(&b),
        features_key(&c),
        features_key(&swapped),
    ];
    for i in 0..keys.len() {
        assert_ne!(keys[i], 0);
        for j in i + 1..keys.len() {
            assert_ne!(keys[i], keys[j], "{i} {j}");
        }
    }
}

#[test]
fn features_reach_intrinsic_widths() {
    // A shrink-to-fit box measures with the same features it paints with.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    let b = d.el(
        p,
        "span",
        ComputedStyle {
            display: Display::InlineBlock,
            font_variant_numeric: tabular(),
            ..ComputedStyle::default()
        },
    );
    d.text(b, "1234");
    let rec = Recorder::new();
    let t = layout_with(&d.doc, &d.styles, &rec, VIEWPORT, None);
    let inner = &get(&t, p).lines[0].atomics[0].layout;
    assert_eq!(inner.dimensions.content.width, 4.0 * 12.0);
}
