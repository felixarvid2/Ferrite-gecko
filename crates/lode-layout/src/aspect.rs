//! `aspect-ratio` sizing (CSS Box Sizing 4 §7) for block-level boxes in normal flow and
//! `inline-block` boxes: the pure maths; [`crate::block`] and [`crate::inline`] call it.
//!
//! The ratio (width / height, see `ComputedStyle::aspect_ratio`) applies to the box that
//! `box-sizing` selects, so with `border-box` the padding and border count on both axes.
//!
//! What is implemented:
//! - `height: auto` with a used width (definite, or stretched / shrink-to-fit): the height is
//!   `width / ratio`, then clamped by `min-height` / `max-height`.
//! - An `inline-block` with `width: auto` and a definite `height`: the width is
//!   `height * ratio` (the height is clamped by its own min / max first), then clamped by
//!   `min-width` / `max-width`. A block-level box in normal flow keeps its stretched width in
//!   that case (§7: the ratio only supplies the *missing* size, and `auto` width of a block
//!   resolves from the containing block).
//! - When the height came from the ratio, `min-height: auto` is the automatic minimum size
//!   (§7.2): the box grows to fit its content unless `overflow-y` is not `visible`, but never
//!   beyond `max-height` (see `block::ratio_grown_height`).
//!
//! Simplifications: the transferred min / max constraints of §7.2 are implied, not computed:
//! the width is already clamped by `min-width` / `max-width`, so the ratio-derived height
//! respects them in the width-definite case, and in the height-definite case the width is
//! clamped directly (the height is then not re-derived). There is no content-based automatic
//! minimum width (`min-width: auto` is 0 for a ratio-derived width). `auto && <ratio>` behaves
//! as `<ratio>` (no replaced element has a natural ratio). Flex items, out-of-flow boxes,
//! tables and cells ignore `aspect-ratio`, and so do grid items.

use lode_css::{BoxSizing, ComputedStyle};

use crate::block::{clamp_size, content_size, horizontal_edges, resolve_lp, size_limits};
use crate::text_system::{finite, non_negative};

/// Content height for a content width `content_w` and `ratio` (width / height).
pub(crate) fn height_from_width(
    ratio: f32,
    content_w: f32,
    hedges: f32,
    vedges: f32,
    sizing: BoxSizing,
) -> f32 {
    let ratio = f64::from(ratio).max(f64::MIN_POSITIVE);
    match sizing {
        BoxSizing::ContentBox => non_negative(finite((f64::from(content_w) / ratio) as f32)),
        BoxSizing::BorderBox => {
            let border = ((f64::from(content_w) + f64::from(hedges)) / ratio) as f32;
            non_negative(finite(border) - vedges)
        }
    }
}

/// Content width for a content height `content_h` and `ratio` (width / height).
pub(crate) fn width_from_height(
    ratio: f32,
    content_h: f32,
    hedges: f32,
    vedges: f32,
    sizing: BoxSizing,
) -> f32 {
    let ratio = f64::from(ratio);
    match sizing {
        BoxSizing::ContentBox => non_negative(finite((f64::from(content_h) * ratio) as f32)),
        BoxSizing::BorderBox => {
            let border = ((f64::from(content_h) + f64::from(vedges)) * ratio) as f32;
            non_negative(finite(border) - hedges)
        }
    }
}

/// Padding plus border above and below (percentages against `cbw`).
pub(crate) fn vertical_edges(style: &ComputedStyle, cbw: f32) -> f32 {
    resolve_lp(style.padding.top, cbw)
        + resolve_lp(style.padding.bottom, cbw)
        + non_negative(style.border_width.top)
        + non_negative(style.border_width.bottom)
}

/// The content width of an `inline-block` whose `width` is `auto` but whose `height` is
/// definite, from its `aspect-ratio`; `None` when the ratio does not apply (no ratio, a
/// definite width is the caller's business, an indefinite height, tables). `cbh` is the
/// containing block's height for percentages. Not yet clamped by `min-width` / `max-width`.
#[inline(never)]
pub(crate) fn atomic_width_from_height(
    style: &ComputedStyle,
    cbw: f32,
    cbh: Option<f32>,
) -> Option<f32> {
    let ratio = style.aspect_ratio?;
    if style.display.is_table() {
        return None;
    }
    let vedges = vertical_edges(style, cbw);
    let h = content_size(style.height, cbh, vedges, style.box_sizing)?;
    let limits = size_limits(style, style.min_height, style.max_height, cbh, vedges);
    let h = clamp_size(h, limits);
    Some(width_from_height(
        ratio,
        h,
        horizontal_edges(style, cbw),
        vedges,
        style.box_sizing,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_box_and_border_box_ratios() {
        assert_eq!(
            height_from_width(2.0, 100.0, 20.0, 10.0, BoxSizing::ContentBox),
            50.0
        );
        // border box: (100 + 20) / 2 = 60, minus 10 of vertical edges.
        assert_eq!(
            height_from_width(2.0, 100.0, 20.0, 10.0, BoxSizing::BorderBox),
            50.0
        );
        assert_eq!(
            width_from_height(2.0, 50.0, 20.0, 10.0, BoxSizing::ContentBox),
            100.0
        );
        assert_eq!(
            width_from_height(2.0, 50.0, 20.0, 10.0, BoxSizing::BorderBox),
            100.0
        );
    }

    #[test]
    fn hostile_values_stay_finite() {
        for r in [1e-6f32, 1e6, f32::MIN_POSITIVE, 1.0] {
            for v in [0.0f32, 1e9, f32::MAX, f32::NAN, f32::INFINITY] {
                for s in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
                    let a = height_from_width(r, v, 1e9, 1e9, s);
                    let b = width_from_height(r, v, 1e9, 1e9, s);
                    assert!(a.is_finite() && a >= 0.0 && b.is_finite() && b >= 0.0);
                }
            }
        }
    }
}
