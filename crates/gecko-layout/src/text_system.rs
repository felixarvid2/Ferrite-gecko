//! The text services layout needs, behind a small trait so that unit tests can
//! use deterministic fake metrics. Production code uses [`FontContext`].

use gecko_css::{ComputedStyle, FontStyle, GenericFamily};
use gecko_text::{
    BreakOpportunity, Family, FontContext, FontId, FontMetrics, FontQuery, ShapedRun,
};

pub(crate) trait TextSystem {
    fn select(&self, query: &FontQuery) -> FontId;
    fn metrics(&self, font: FontId, size_px: f32) -> FontMetrics;
    fn shape(&self, font: FontId, size_px: f32, text: &str) -> ShapedRun;
    fn break_opportunities(&self, text: &str) -> Vec<BreakOpportunity>;
}

impl TextSystem for FontContext {
    fn select(&self, query: &FontQuery) -> FontId {
        FontContext::select(self, query)
    }
    fn metrics(&self, font: FontId, size_px: f32) -> FontMetrics {
        FontContext::metrics(self, font, size_px)
    }
    fn shape(&self, font: FontId, size_px: f32, text: &str) -> ShapedRun {
        FontContext::shape(self, font, size_px, text)
    }
    fn break_opportunities(&self, text: &str) -> Vec<BreakOpportunity> {
        gecko_text::break_opportunities(text)
    }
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
        italic: style.font_style == FontStyle::Italic,
    }
}

/// A font size safe to hand to the text system (finite, non-negative).
pub(crate) fn font_size(style: &ComputedStyle) -> f32 {
    non_negative(style.font_size)
}

/// `v` if it is finite and positive, else 0.
pub(crate) fn non_negative(v: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// `v` if it is finite, else 0 (negative values allowed, e.g. margins).
pub(crate) fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}
