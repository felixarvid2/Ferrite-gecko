//! Drawing a decoded image ([`crate::DisplayItem::Image`]) with tiny-skia.
//!
//! `rect` is the element's content box, which clips; `dest` is where the (scaled) image sits
//! inside it, from `object-fit` and `object-position` ([`placement`]). The image is a pattern
//! stretched over `dest` (edges padded so the border pixels do not fade) and filled through the
//! box's rounded content edge, so `border-radius` clips it with anti-aliased corners; a `dest`
//! that does not cover `rect` (`contain`, `none`, `scale-down`) or sticks out of it (`cover`,
//! `none`) is intersected with it. The layer opacity of the flat layer it is in (`flat`) is the
//! pattern's opacity.
//!
//! Smoothing: `image-rendering: auto` is bilinear, and when the image is shown at less than
//! half its size it is first reduced by a 2x2 box filter once per level (a mip chain computed
//! per draw, no cache; the work is linear in the image's pixels, which are capped by the
//! decoder's limits) so a photo shrunk a lot is averaged, not sampled. `pixelated` and
//! `crisp-edges` use nearest-neighbour sampling of the full image. Pixels are premultiplied
//! RGBA8, what tiny-skia reads directly, so nothing is copied unless the image is reduced.

use lode_css::{GradientPoint, ImageRendering, ObjectFit};
use lode_image::DecodedImage;
use tiny_skia::{
    FillRule, FilterQuality, Mask, Paint, PathBuilder, Pattern, Pixmap, PixmapRef, SpreadMode,
    Transform,
};

use crate::{CornerRadii, Rect, rounded_rect_path};

/// The most 2x2 reductions of one draw (each halves both sides; 2^12 is far beyond any image).
const MAX_MIP_LEVELS: u32 = 12;

/// Where an image of `natural` (w, h) px is drawn inside the content box `rect` for `fit` and
/// `position` (CSS Images 3 §5.5, §5.6): its size from the fit, then `percent * (box - image) +
/// px` on each axis. Not clipped; may be larger than `rect`. Non-finite or degenerate input gives
/// `rect` itself.
pub(crate) fn placement(
    rect: Rect,
    natural: (f32, f32),
    fit: ObjectFit,
    position: GradientPoint,
) -> Rect {
    let (nw, nh) = natural;
    if nw <= 0.0 || nh <= 0.0 || rect.width <= 0.0 || rect.height <= 0.0 {
        return rect;
    }
    let contain = (rect.width / nw).min(rect.height / nh);
    let (w, h) = match fit {
        ObjectFit::Fill => (rect.width, rect.height),
        ObjectFit::Contain => (nw * contain, nh * contain),
        ObjectFit::Cover => {
            let k = (rect.width / nw).max(rect.height / nh);
            (nw * k, nh * k)
        }
        ObjectFit::None => (nw, nh),
        ObjectFit::ScaleDown => {
            let k = contain.min(1.0);
            (nw * k, nh * k)
        }
    };
    let x = rect.x + position.x_percent / 100.0 * (rect.width - w) + position.x_px;
    let y = rect.y + position.y_percent / 100.0 * (rect.height - h) + position.y_px;
    if [x, y, w, h].iter().all(|v| v.is_finite()) {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    } else {
        rect
    }
}

/// One 2x2 box-filter reduction of premultiplied RGBA8 (an odd last row or column averages the
/// pixels that exist).
fn halve(w: usize, h: usize, px: &[u8]) -> (usize, usize, Vec<u8>) {
    let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let (sx, sy) = (x * 2 + dx, y * 2 + dy);
                    if sx < w && sy < h {
                        let i = (sy * w + sx) * 4;
                        for c in 0..4 {
                            sum[c] += u32::from(px[i + c]);
                        }
                        n += 1;
                    }
                }
            }
            let o = (y * nw + x) * 4;
            for c in 0..4 {
                out[o + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    (nw, nh, out)
}

/// The pixels to sample for an image shown at `scale` (device px per image px): the image
/// itself, or a box-filtered reduction of it. Returns `(width, height, owned pixels)`; `None`
/// pixels mean the original.
fn reduced(image: &DecodedImage, scale: f32) -> (usize, usize, Option<Vec<u8>>) {
    let (mut w, mut h) = (image.width() as usize, image.height() as usize);
    let mut data: Option<Vec<u8>> = None;
    let mut s = scale;
    let mut level = 0;
    while s < 0.5 && level < MAX_MIP_LEVELS && (w > 1 || h > 1) {
        let (nw, nh, out) = halve(w, h, data.as_deref().unwrap_or(image.rgba()));
        (w, h, data) = (nw, nh, Some(out));
        s *= 2.0;
        level += 1;
    }
    (w, h, data)
}

/// Draws `image` at `dest`, clipped to the content box `rect` (document px), on `pm` through
/// `ts`; `flat` is the opacity. Skips anything that is not finite or has no area (tiny-skia's
/// rasterizer can panic on it).
pub(crate) fn draw(
    pm: &mut Pixmap,
    ts: Transform,
    (rect, dest): (Rect, Rect),
    image: &DecodedImage,
    radii: &CornerRadii,
    rendering: ImageRendering,
    flat: f32,
) {
    let area = |r: &Rect| {
        [r.x, r.y, r.width, r.height].iter().all(|v| v.is_finite())
            && r.width > 0.0
            && r.height > 0.0
    };
    if !area(&rect) || !area(&dest) || !flat.is_finite() || flat <= 0.0 {
        return;
    }
    let (quality, w, h, data) = if rendering == ImageRendering::Auto {
        // Device px per image px, the larger of the two axes' scales under `ts`.
        let sx = dest.width / image.width() as f32 * ts.sx.hypot(ts.ky);
        let sy = dest.height / image.height() as f32 * ts.kx.hypot(ts.sy);
        let (w, h, data) = reduced(image, sx.max(sy));
        (FilterQuality::Bilinear, w, h, data)
    } else {
        (
            FilterQuality::Nearest,
            image.width() as usize,
            image.height() as usize,
            None,
        )
    };
    let bytes = data.as_deref().unwrap_or(image.rgba());
    let (Ok(w), Ok(h)) = (u32::try_from(w), u32::try_from(h)) else {
        return;
    };
    let Some(src) = PixmapRef::from_bytes(bytes, w, h) else {
        return;
    };
    let local = Transform::from_row(
        dest.width / w as f32,
        0.0,
        0.0,
        dest.height / h as f32,
        dest.x,
        dest.y,
    );
    let paint = Paint {
        shader: Pattern::new(src, SpreadMode::Pad, quality, flat.min(1.0), local),
        anti_alias: true,
        ..Paint::default()
    };
    let path = if radii.is_zero() {
        tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height)
            .map(PathBuilder::from_rect)
    } else {
        rounded_rect_path(rect, radii)
    };
    let Some(path) = path else { return };
    // The image does not cover the whole box (or sticks out of it): the padded pattern must not
    // show outside `dest`, so a mask of `dest` limits the fill. A box inside `dest` needs none.
    let covers = dest.x <= rect.x
        && dest.y <= rect.y
        && dest.x + dest.width >= rect.x + rect.width
        && dest.y + dest.height >= rect.y + rect.height;
    if covers {
        pm.fill_path(&path, &paint, FillRule::Winding, ts, None);
        return;
    }
    let Some(mut mask) = Mask::new(pm.width(), pm.height()) else {
        return;
    };
    if let Some(r) = tiny_skia::Rect::from_xywh(dest.x, dest.y, dest.width, dest.height) {
        mask.fill_path(&PathBuilder::from_rect(r), FillRule::Winding, true, ts);
        pm.fill_path(&path, &paint, FillRule::Winding, ts, Some(&mask));
    }
}
