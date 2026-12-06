//! Placing a background image in its positioning area (CSS Backgrounds 3 §3.4 to §3.9):
//! the image size from `background-size`, then the position and repetition per axis from
//! `background-position` and `background-repeat`.
//!
//! Gradients have no intrinsic size or ratio, so `auto`, `cover` and `contain` all resolve to
//! the positioning area (§3.9). A raster image has an intrinsic size (one image px is one CSS
//! px) and ratio: `auto` is the intrinsic size (or follows the ratio when the other side is
//! given), `cover` and `contain` scale it to the larger or smaller fit. A zero-sized image
//! paints nothing. Sizes are capped at
//! [`MAX_TILE_SIZE`] so no coordinate leaves the range where f32 stays exact enough.

use crate::{Rect, Tiling};
use lode_css::{
    BackgroundRepeat, BackgroundRepeatStyle, BackgroundSize, BackgroundSizeDim, GradientPoint,
};

/// Largest image width or height in px; a bigger `background-size` is treated as this.
pub const MAX_TILE_SIZE: f32 = 1.0e7;

/// Where the first image tile goes, and how it repeats.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Placement {
    pub tile: Rect,
    pub tiling: Tiling,
}

/// One axis: the tile's start and size, the distance between tiles, and whether it repeats.
/// `None` when the image has no size on this axis.
fn axis(
    origin: f32,
    area: f32,
    size: f32,
    (percent, px): (f32, f32),
    style: BackgroundRepeatStyle,
) -> Option<(f32, f32, f32, bool)> {
    if !size.is_finite() {
        return None;
    }
    let mut size = size.min(MAX_TILE_SIZE);
    if style == BackgroundRepeatStyle::Round {
        // The image is rescaled to fit a whole number (at least one) of times.
        size = area / (area / size).round().max(1.0);
    }
    if !(size.is_finite() && size > 0.0) {
        return None;
    }
    let placed = origin + (area - size) * percent / 100.0 + px;
    Some(match style {
        BackgroundRepeatStyle::Repeat | BackgroundRepeatStyle::Round => (placed, size, size, true),
        BackgroundRepeatStyle::NoRepeat => (placed, size, size, false),
        BackgroundRepeatStyle::Space => {
            let n = (area / size).floor();
            if n >= 2.0 {
                // As many whole images as fit, the first and last touching the area's edges.
                let gap = (area - n * size) / (n - 1.0);
                (origin, size, size + gap, true)
            } else {
                (placed, size, size, false)
            }
        }
    })
}

/// The first tile and the tiling of an image in the positioning area `area`; `None` when the
/// area or the image has no size or anything is not finite.
pub(crate) fn place(
    size: BackgroundSize,
    position: GradientPoint,
    repeat: BackgroundRepeat,
    area: Rect,
) -> Option<Placement> {
    place_image(size, position, repeat, area, None)
}

/// [`place`] for an image with the intrinsic size `intrinsic` in px (`None`: no intrinsic size
/// or ratio, like a gradient).
pub(crate) fn place_image(
    size: BackgroundSize,
    position: GradientPoint,
    repeat: BackgroundRepeat,
    area: Rect,
    intrinsic: Option<(f32, f32)>,
) -> Option<Placement> {
    if !(area.x.is_finite()
        && area.y.is_finite()
        && area.width.is_finite()
        && area.width > 0.0
        && area.height.is_finite()
        && area.height > 0.0)
    {
        return None;
    }
    let dim = |d: BackgroundSizeDim, of: f32| match d {
        BackgroundSizeDim::Auto => of,
        BackgroundSizeDim::Px(v) => v,
        BackgroundSizeDim::Percent(p) => of * p / 100.0,
    };
    let (w, h) = match (size, intrinsic) {
        (BackgroundSize::Cover | BackgroundSize::Contain, None) => (area.width, area.height),
        (BackgroundSize::Dims(w, h), None) => (dim(w, area.width), dim(h, area.height)),
        (_, Some((iw, ih))) => {
            if !(iw.is_finite() && iw > 0.0 && ih.is_finite() && ih > 0.0) {
                return None;
            }
            match size {
                BackgroundSize::Cover | BackgroundSize::Contain => {
                    let (fx, fy) = (area.width / iw, area.height / ih);
                    let k = if size == BackgroundSize::Cover {
                        fx.max(fy)
                    } else {
                        fx.min(fy)
                    };
                    (iw * k, ih * k)
                }
                BackgroundSize::Dims(BackgroundSizeDim::Auto, BackgroundSizeDim::Auto) => (iw, ih),
                BackgroundSize::Dims(w, BackgroundSizeDim::Auto) => {
                    let w = dim(w, area.width);
                    (w, w * ih / iw)
                }
                BackgroundSize::Dims(BackgroundSizeDim::Auto, h) => {
                    let h = dim(h, area.height);
                    (h * iw / ih, h)
                }
                BackgroundSize::Dims(w, h) => (dim(w, area.width), dim(h, area.height)),
            }
        }
    };
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let (x, tw, step_x, repeat_x) = axis(
        area.x,
        area.width,
        w,
        (position.x_percent, finite(position.x_px)),
        repeat.x,
    )?;
    let (y, th, step_y, repeat_y) = axis(
        area.y,
        area.height,
        h,
        (position.y_percent, finite(position.y_px)),
        repeat.y,
    )?;
    if ![x, y, step_x, step_y].iter().all(|v| v.is_finite()) {
        return None;
    }
    Some(Placement {
        tile: Rect {
            x,
            y,
            width: tw,
            height: th,
        },
        tiling: Tiling {
            step_x,
            step_y,
            repeat_x,
            repeat_y,
        },
    })
}
