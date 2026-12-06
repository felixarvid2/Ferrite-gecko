//! The text services layout needs, behind a small trait so that unit tests can
//! use deterministic fake metrics. Production code uses [`FontContext`].

use lode_css::{ComputedStyle, FontStyle, GenericFamily};
use lode_text::{
    BreakOpportunity, DecorationMetrics, Family, FontContext, FontId, FontMetrics, FontQuery,
    ShapedRun,
};

pub(crate) trait TextSystem {
    fn select(&self, query: &FontQuery) -> FontId;
    /// As `select`, synthesizing a bold for families without one when `synthesize_bold`. The
    /// default (test text systems) never synthesizes.
    fn select_with(&self, query: &FontQuery, synthesize_bold: bool) -> FontId {
        let _ = synthesize_bold;
        self.select(query)
    }
    /// As `select_with`, trying the named `font-family` entries of the style first (system
    /// fonts). The default ignores the names (text systems without system fonts).
    fn select_named_with(
        &self,
        query: &FontQuery,
        names: &[String],
        synthesize_bold: bool,
    ) -> FontId {
        let _ = names;
        self.select_with(query, synthesize_bold)
    }
    fn metrics(&self, font: FontId, size_px: f32) -> FontMetrics;
    fn decoration_metrics(&self, font: FontId, size_px: f32) -> DecorationMetrics;
    fn shape(&self, font: FontId, size_px: f32, text: &str) -> ShapedRun;
    /// Shapes one bidi run, right to left when `rtl` (glyphs in visual order). The default
    /// ignores the direction (for text systems without bidi support).
    fn shape_dir(&self, font: FontId, size_px: f32, text: &str, rtl: bool) -> ShapedRun {
        let _ = rtl;
        self.shape(font, size_px, text)
    }
    /// Shapes one bidi run with OpenType `features` (tag, value) applied to all of it, later
    /// entries overriding earlier ones. The default ignores the features (for text systems
    /// without OpenType support).
    fn shape_features(
        &self,
        font: FontId,
        size_px: f32,
        text: &str,
        rtl: bool,
        features: &[([u8; 4], u32)],
    ) -> ShapedRun {
        let _ = features;
        self.shape_dir(font, size_px, text, rtl)
    }
    fn break_opportunities(&self, text: &str) -> Vec<BreakOpportunity>;
    /// Opportunities under `word-break: break-all` (letters and digits break like ideographs).
    fn break_opportunities_break_all(&self, text: &str) -> Vec<BreakOpportunity> {
        lode_text::break_opportunities_break_all(text)
    }
    /// Grapheme cluster boundaries inside `text` (`line-break: anywhere`).
    fn grapheme_boundaries(&self, text: &str) -> Vec<usize> {
        lode_text::grapheme_boundaries(text)
    }
}

impl TextSystem for FontContext {
    fn select(&self, query: &FontQuery) -> FontId {
        FontContext::select(self, query)
    }
    fn select_with(&self, query: &FontQuery, synthesize_bold: bool) -> FontId {
        FontContext::select_with(self, query, synthesize_bold)
    }
    fn select_named_with(
        &self,
        query: &FontQuery,
        names: &[String],
        synthesize_bold: bool,
    ) -> FontId {
        FontContext::select_named_with(self, query, names, synthesize_bold)
    }
    fn metrics(&self, font: FontId, size_px: f32) -> FontMetrics {
        FontContext::metrics(self, font, size_px)
    }
    fn decoration_metrics(&self, font: FontId, size_px: f32) -> DecorationMetrics {
        FontContext::decoration_metrics(self, font, size_px)
    }
    fn shape(&self, font: FontId, size_px: f32, text: &str) -> ShapedRun {
        FontContext::shape(self, font, size_px, text)
    }
    fn shape_dir(&self, font: FontId, size_px: f32, text: &str, rtl: bool) -> ShapedRun {
        FontContext::shape_dir(self, font, size_px, text, rtl)
    }
    fn shape_features(
        &self,
        font: FontId,
        size_px: f32,
        text: &str,
        rtl: bool,
        features: &[([u8; 4], u32)],
    ) -> ShapedRun {
        FontContext::shape_features(self, font, size_px, text, rtl, features)
    }
    fn break_opportunities(&self, text: &str) -> Vec<BreakOpportunity> {
        lode_text::break_opportunities(text)
    }
}

/// The face for a computed style: its named families first (system fonts), then `font_query`,
/// with a synthetic bold unless `font-synthesis-weight` is `none`.
pub(crate) fn select_font<T: TextSystem + ?Sized>(text: &T, style: &ComputedStyle) -> FontId {
    text.select_named_with(
        &font_query(style),
        &style.font_family_names,
        style.font_synthesis_weight,
    )
}

/// The font query for a computed style.
pub(crate) fn font_query(style: &ComputedStyle) -> FontQuery {
    FontQuery {
        family: match style.font_family {
            GenericFamily::SansSerif => Family::SansSerif,
            GenericFamily::Serif => Family::Serif,
            GenericFamily::Monospace => Family::Monospace,
        },
        weight: style.font_weight.clamp(100, 900),
        italic: style.font_style != FontStyle::Normal,
    }
}

/// A font size safe to hand to the text system (finite, non-negative).
pub(crate) fn font_size(style: &ComputedStyle) -> f32 {
    non_negative(style.font_size)
}

/// Largest magnitude any layout coordinate or length may take (px). Keeps sums
/// of many such values far from `f32::MAX`, so they never overflow to infinity.
pub(crate) const MAX_COORD: f32 = 1e9;

/// `v` if it is finite and positive, clamped to `MAX_COORD`, else 0.
pub(crate) fn non_negative(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 {
        v.min(MAX_COORD)
    } else {
        0.0
    }
}

/// `v` clamped to ±`MAX_COORD`, or 0 if not finite (negative values allowed, e.g. margins).
pub(crate) fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_COORD, MAX_COORD)
    } else {
        0.0
    }
}

/// Whether `c` is a word-separator character for `word-spacing` (CSS Text 3 §8.1): U+0020, U+00A0,
/// Ethiopic word space U+1361, Aegean word separators U+10100 and U+10101, Ugaritic word divider
/// U+1039F and Phoenician word separator U+1091F.
pub(crate) fn is_spacing_separator(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{a0}' | '\u{1361}' | '\u{10100}' | '\u{10101}' | '\u{1039f}' | '\u{1091f}'
    )
}

/// Shapes `s` and adds `spacing` px (`letter-spacing`) after every cluster, i.e. to the advance of
/// the last glyph of each run of glyphs sharing a cluster, and to the run's width. Painted glyph
/// positions accumulate those advances, so measured and painted text agree. Spacing is added
/// after the last character of a run too, as browsers do. `spacing` is `(letter, word)`: the
/// `word-spacing` px are added on top to the cluster of every word separator. `features` are
/// the OpenType features of the style (`ComputedStyle::font_features`).
pub(crate) fn shape_spaced<T: TextSystem>(
    text: &T,
    font: FontId,
    size_px: f32,
    s: &str,
    spacing: (f32, f32),
    rtl: bool,
    features: &[([u8; 4], u32)],
) -> ShapedRun {
    let mut run = {
        let _t = crate::timing::scope(crate::timing::Stage::Shaping);
        if features.is_empty() {
            text.shape_dir(font, size_px, s, rtl)
        } else {
            text.shape_features(font, size_px, s, rtl, features)
        }
    };
    let (spacing, word) = (finite(spacing.0), finite(spacing.1));
    if spacing == 0.0 && word == 0.0 {
        return run;
    }
    let mut total = 0.0f32;
    for i in 0..run.glyphs.len() {
        let ends_cluster = run
            .glyphs
            .get(i + 1)
            .is_none_or(|next| next.cluster != run.glyphs[i].cluster);
        if ends_cluster {
            let start = usize::try_from(run.glyphs[i].cluster).unwrap_or(usize::MAX);
            let separator = s
                .get(start..)
                .and_then(|r| r.chars().next())
                .is_some_and(is_spacing_separator);
            let extra = if separator { spacing + word } else { spacing };
            run.glyphs[i].x_advance = finite(run.glyphs[i].x_advance + extra);
            total += extra;
        }
    }
    run.width = finite(run.width + total);
    run
}
