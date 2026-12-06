//! Replaced elements: `<img>` (HTML §4.8.3), sized by CSS 2.2 §10.3.2 / §10.3.4 (width),
//! §10.6.2 (height) and §10.4 (the min/max constraint table), with CSS Box Sizing 4 §7
//! (`aspect-ratio`) for the ratio.
//!
//! An `<img>` generates a replaced box whatever its `display`: atomic inline for the default
//! `inline`/`inline-block` (laid out on the line by the atomic-inline path of [`crate::inline`],
//! baseline on the bottom margin edge, §10.8), a block-level box for `display: block` (auto
//! horizontal margins centre it, §10.3.4), a float, a flex or grid item or an out-of-flow box.
//! The box has no children; its content box shows the image (see [`ReplacedContent`]).
//!
//! The natural size is the decoded size in CSS px (one image px is one CSS px: no `srcset`,
//! no `image-resolution`). The `width` and `height` attributes are presentational hints that
//! `lode-css` turns into `width`/`height` declarations below every author rule.
//!
//! Used content size ([`used_size`]), with W and H the CSS `width`/`height` (`auto` when a
//! percentage has no basis) and ratio the `aspect-ratio` property or else the natural ratio:
//! - W and H given: both as given.
//! - W given: H = W / ratio, else the natural height, else 0. H given: symmetrical.
//! - Neither: the natural size (with an explicit `aspect-ratio`, the natural width and the height
//!   from the ratio), constrained by `min-*`/`max-*` with the table of §10.4 that keeps the
//!   proportions. Without a natural size (a broken image, or one that failed to load) the box is
//!   0 x 0, and so it keeps no space for alt text.
//! - Each given or derived size is clamped by its own `min-*`/`max-*` (the maximum first, then
//!   the minimum); only the neither-given case uses the proportion-preserving table.
//!
//! Not supported: `object-fit` and `object-position` (the image always fills the content box,
//! stretched), `image-rendering`, `srcset`/`sizes`/`<picture>`, `loading`, `alt` text rendering
//! (a broken image with `alt` keeps its specified size and shows nothing), `usemap`, and the
//! size keywords (`min-content`, ...) on a replaced element, which act as `auto`.

use std::collections::HashMap;
use std::sync::Arc;

use lode_css::ComputedStyle;
use lode_dom::NodeId;
use lode_image::DecodedImage;

use crate::block::{content_size, horizontal_edges, size_limits};
use crate::text_system::{MAX_COORD, finite, non_negative};

/// The decoded image of each `<img>` element that has one, for [`crate::layout_with_images`].
pub type ImageMap = HashMap<NodeId, Arc<DecodedImage>>;

/// What a replaced box shows (see [`crate::LayoutBox::replaced`]).
#[derive(Clone, Debug)]
pub struct ReplacedContent {
    /// The image; `None` for a broken image (nothing paints).
    pub image: Option<Arc<DecodedImage>>,
    /// The mark of a form control that paints itself (see [`ControlMark`]); `None` for an image.
    pub control: Option<ControlMark>,
}

/// What a form control paints that has no content to lay out: the box of a checkbox or radio
/// button (a replaced box sized by the UA stylesheet, 13 x 13 px) and the arrow of a `select`
/// (HTML §15.5). The state comes from the attributes; `disabled` greys the mark.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ControlMark {
    Checkbox {
        checked: bool,
        disabled: bool,
    },
    Radio {
        checked: bool,
        disabled: bool,
    },
    /// The drop-down arrow at the right edge of a `select` box.
    SelectArrow {
        disabled: bool,
    },
}

impl PartialEq for ReplacedContent {
    /// Images compare by identity: they are immutable and shared.
    fn eq(&self, other: &Self) -> bool {
        self.control == other.control
            && match (&self.image, &other.image) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

impl ReplacedContent {
    /// The natural size in CSS px, if the image loaded.
    pub(crate) fn natural(&self) -> Option<(f32, f32)> {
        self.image
            .as_ref()
            .map(|i| (i.width() as f32, i.height() as f32))
    }
}

/// The ratio (width / height) used for sizing: `aspect-ratio` if set, else the natural one.
fn ratio_of(style: &ComputedStyle, natural: Option<(f32, f32)>) -> Option<f32> {
    let ok = |r: f32| (r.is_finite() && r > 0.0).then_some(r);
    style.aspect_ratio.and_then(ok).or_else(|| {
        natural
            .and_then(|(w, h)| (h > 0.0).then(|| w / h))
            .and_then(ok)
    })
}

/// The used content-box size `(width, height)` of a replaced element (see the module docs).
/// `cbw`/`cbh` are the containing block's width and height for percentages (`None`: unknown, the
/// percentage is `auto`).
pub(crate) fn used_size(
    style: &ComputedStyle,
    natural: Option<(f32, f32)>,
    cbw: Option<f32>,
    cbh: Option<f32>,
) -> (f32, f32) {
    let pct_base = cbw.unwrap_or(0.0);
    let hedges = horizontal_edges(style, pct_base);
    let vedges = crate::aspect::vertical_edges(style, pct_base);
    let w_spec = content_size(style.width, cbw, hedges, style.box_sizing);
    let h_spec = content_size(style.height, cbh, vedges, style.box_sizing);
    let wl = size_limits(style, style.min_width, style.max_width, cbw, hedges);
    let hl = size_limits(style, style.min_height, style.max_height, cbh, vedges);
    let clamp = |v: f32, (lo, hi): (f32, f32)| non_negative(finite(v.min(hi).max(lo)));
    let ratio = ratio_of(style, natural);
    let (w, h) = match (w_spec, h_spec) {
        (Some(w), Some(h)) => (clamp(w, wl), clamp(h, hl)),
        (Some(w), None) => {
            let w = clamp(w, wl);
            let h = match ratio {
                Some(r) => w / r,
                None => natural.map_or(0.0, |n| n.1),
            };
            (w, clamp(h, hl))
        }
        (None, Some(h)) => {
            let h = clamp(h, hl);
            let w = match ratio {
                Some(r) => h * r,
                None => natural.map_or(0.0, |n| n.0),
            };
            (clamp(w, wl), h)
        }
        (None, None) => match natural {
            Some((nw, nh)) => {
                // An explicit `aspect-ratio` replaces the natural proportions: the natural width
                // stays and the height follows from the ratio.
                let nh = match style.aspect_ratio {
                    Some(r) if r.is_finite() && r > 0.0 => nw / r,
                    _ => nh,
                };
                constrain(nw, nh, wl, hl)
            }
            None => (clamp(0.0, wl), clamp(0.0, hl)),
        },
    };
    (non_negative(finite(w)), non_negative(finite(h)))
}

/// CSS 2.2 §10.4: the constraint violation table for a replaced element whose width and height
/// are both `auto` with the proportions `w : h`. `wl`/`hl` are (min, max).
fn constrain(w: f32, h: f32, wl: (f32, f32), hl: (f32, f32)) -> (f32, f32) {
    let (min_w, max_w) = wl;
    let (min_h, max_h) = hl;
    // The maximum applies first and the minimum wins, as everywhere else: a conflicting pair
    // (min above max) is read as max = min.
    let max_w = max_w.max(min_w).min(MAX_COORD);
    let max_h = max_h.max(min_h).min(MAX_COORD);
    if w <= 0.0 || h <= 0.0 {
        let c = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo);
        return (c(w, min_w, max_w), c(h, min_h, max_h));
    }
    let (w, h) = (f64::from(w), f64::from(h));
    let (min_w, max_w, min_h, max_h) = (
        f64::from(min_w),
        f64::from(max_w),
        f64::from(min_h),
        f64::from(max_h),
    );
    let out = if w > max_w && h > max_h {
        if max_w / w <= max_h / h {
            (max_w, min_h.max(max_w * h / w))
        } else {
            (min_w.max(max_h * w / h), max_h)
        }
    } else if w < min_w && h < min_h {
        if min_w / w <= min_h / h {
            (min_w, max_h.min(min_w * h / w))
        } else {
            (max_w.min(min_h * w / h), min_h)
        }
    } else if w < min_w && h > max_h {
        (min_w, max_h)
    } else if w > max_w && h < min_h {
        (max_w, min_h)
    } else if w > max_w {
        (max_w, min_h.max(max_w * h / w))
    } else if w < min_w {
        (min_w, max_h.min(min_w * h / w))
    } else if h > max_h {
        (min_w.max(max_h * w / h), max_h)
    } else if h < min_h {
        (max_w.min(min_h * w / h), min_h)
    } else {
        (w, h)
    };
    (out.0 as f32, out.1 as f32)
}

/// The content height of a replaced element laid out at the content width `width` that something
/// else decided (a flex item, an absolutely positioned box): the ratio applied to `width`, or
/// the used height of [`used_size`] when there is no ratio or the height is specified.
pub(crate) fn height_for_width(
    style: &ComputedStyle,
    natural: Option<(f32, f32)>,
    width: f32,
    cbw: Option<f32>,
    cbh: Option<f32>,
) -> f32 {
    let (_, used_h) = used_size(style, natural, cbw, cbh);
    let h_given = !matches!(style.height, lode_css::LengthPercentageAuto::Auto)
        && content_size(style.height, cbh, 0.0, style.box_sizing).is_some();
    match ratio_of(style, natural) {
        Some(r) if !h_given => {
            let hl = size_limits(
                style,
                style.min_height,
                style.max_height,
                cbh,
                crate::aspect::vertical_edges(style, cbw.unwrap_or(0.0)),
            );
            non_negative(finite((width / r).min(hl.1).max(hl.0)))
        }
        _ => used_h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_leaves_a_satisfied_size_alone() {
        assert_eq!(
            constrain(100.0, 50.0, (0.0, 1e9), (0.0, 1e9)),
            (100.0, 50.0)
        );
    }

    #[test]
    fn table_scales_down_to_max_width_keeping_proportions() {
        let (w, h) = constrain(400.0, 200.0, (0.0, 100.0), (0.0, 1e9));
        assert_eq!((w, h), (100.0, 50.0));
    }

    #[test]
    fn table_both_over_picks_the_tighter_axis() {
        // 400x200 with max 200x50: height is the tighter limit.
        let (w, h) = constrain(400.0, 200.0, (0.0, 200.0), (0.0, 50.0));
        assert_eq!((w, h), (100.0, 50.0));
    }

    #[test]
    fn table_min_width_scales_up() {
        let (w, h) = constrain(10.0, 20.0, (40.0, 1e9), (0.0, 1e9));
        assert_eq!((w, h), (40.0, 80.0));
    }

    #[test]
    fn table_mixed_violation_uses_the_limits() {
        assert_eq!(
            constrain(400.0, 10.0, (0.0, 100.0), (50.0, 1e9)),
            (100.0, 50.0)
        );
        assert_eq!(
            constrain(10.0, 400.0, (50.0, 1e9), (0.0, 100.0)),
            (50.0, 100.0)
        );
    }

    #[test]
    fn table_never_panics_on_conflicting_limits() {
        for w in [0.0, 1.0, 1e6] {
            for h in [0.0, 1.0, 1e6] {
                let (a, b) = constrain(w, h, (50.0, 10.0), (50.0, 10.0));
                assert!(a.is_finite() && b.is_finite() && a >= 0.0 && b >= 0.0);
            }
        }
    }
}
