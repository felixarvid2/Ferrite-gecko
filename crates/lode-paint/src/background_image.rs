//! Drawing a [`crate::DisplayItem::BackgroundImage`] (a `background-image: url()` layer) with
//! tiny-skia.
//!
//! The image is a bilinear-filtered pattern stretched to the tile (`background-size`), painted
//! only inside the painting area `rect`, through its rounded edge when `border-radius` applies
//! (an anti-aliased mask, like gradient layers).
//! - `repeat` and `round` (the tiles touch) are one `SpreadMode::Repeat` pattern over the whole
//!   area, so the number of tiles does not matter; an axis with `no-repeat` limits the painted
//!   region to that one tile on that axis (so, with a fractional tile edge, bilinear filtering
//!   blends a half pixel of the opposite edge there: a known, tiny deviation).
//! - `space` leaves gaps, so the tiles are painted one by one, each a clamped pattern, at most
//!   [`crate::MAX_BACKGROUND_IMAGE_TILES`]; a layer that needs more paints only its first tile.

use lode_image::DecodedImage;
use tiny_skia::{FilterQuality, Paint, Pattern, Pixmap, PixmapRef, SpreadMode, Transform};

use crate::{CornerRadii, MAX_BACKGROUND_IMAGE_TILES, Rect, Tiling, rounded_rect_path};

/// Paints the layer; `flat` is the opacity of the flat layer it is in. Skips anything that is
/// not finite or has no area (tiny-skia's rasterizer can panic on it).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(
    pm: &mut Pixmap,
    ts: Transform,
    rect: Rect,
    tile: Rect,
    tiling: Tiling,
    image: &DecodedImage,
    radii: &CornerRadii,
    flat: f32,
) {
    let finite = [
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        tile.x,
        tile.y,
        tile.width,
        tile.height,
        tiling.step_x,
        tiling.step_y,
        flat,
    ]
    .iter()
    .all(|v| v.is_finite());
    if !finite
        || !(rect.width > 0.0 && rect.height > 0.0 && tile.width > 0.0 && tile.height > 0.0)
        || !(tiling.step_x > 0.0 && tiling.step_y > 0.0)
        || flat <= 0.0
    {
        return;
    }
    let Some(src) = PixmapRef::from_bytes(image.rgba(), image.width(), image.height()) else {
        return;
    };
    let mask = if radii.is_zero() {
        None
    } else {
        let Some(path) = rounded_rect_path(rect, radii) else {
            return;
        };
        let Some(mut m) = tiny_skia::Mask::new(pm.width(), pm.height()) else {
            return;
        };
        m.fill_path(&path, tiny_skia::FillRule::Winding, true, ts);
        Some(m)
    };
    let local = |origin_x: f32, origin_y: f32| {
        Transform::from_row(
            tile.width / image.width() as f32,
            0.0,
            0.0,
            tile.height / image.height() as f32,
            origin_x,
            origin_y,
        )
    };
    let fill =
        |pm: &mut Pixmap, region: (f32, f32, f32, f32), spread: SpreadMode, at: Transform| {
            let Some(area) = tiny_skia::Rect::from_ltrb(region.0, region.1, region.2, region.3)
            else {
                return;
            };
            let paint = Paint {
                shader: Pattern::new(src, spread, FilterQuality::Bilinear, flat.min(1.0), at),
                anti_alias: true,
                ..Paint::default()
            };
            pm.fill_rect(area, &paint, ts, mask.as_ref());
        };
    let (right, bottom) = (rect.x + rect.width, rect.y + rect.height);
    // `space` is the only mode where the step exceeds the tile.
    let gap = |step: f32, size: f32, repeat: bool| repeat && step > size * (1.0 + 1e-6);
    if !gap(tiling.step_x, tile.width, tiling.repeat_x)
        && !gap(tiling.step_y, tile.height, tiling.repeat_y)
    {
        let (x0, x1) = if tiling.repeat_x {
            (rect.x, right)
        } else {
            (rect.x.max(tile.x), right.min(tile.x + tile.width))
        };
        let (y0, y1) = if tiling.repeat_y {
            (rect.y, bottom)
        } else {
            (rect.y.max(tile.y), bottom.min(tile.y + tile.height))
        };
        let spread = if tiling.repeat_x || tiling.repeat_y {
            SpreadMode::Repeat
        } else {
            SpreadMode::Pad
        };
        fill(pm, (x0, y0, x1, y1), spread, local(tile.x, tile.y));
        return;
    }
    // Tile by tile. Indices of the tiles that overlap the area on one axis.
    let span = |origin: f32, size: f32, step: f32, repeat: bool, lo: f32, hi: f32| {
        if !repeat {
            return (0.0, 1.0);
        }
        let a = ((lo - origin - size) / step).floor() + 1.0;
        let b = ((hi - origin) / step).ceil();
        (a, b.max(a + 1.0))
    };
    let (c0, c1) = span(
        tile.x,
        tile.width,
        tiling.step_x,
        tiling.repeat_x,
        rect.x,
        right,
    );
    let (r0, r1) = span(
        tile.y,
        tile.height,
        tiling.step_y,
        tiling.repeat_y,
        rect.y,
        bottom,
    );
    let (cols, rows) = if (c1 - c0) * (r1 - r0) <= MAX_BACKGROUND_IMAGE_TILES as f32 {
        ((c0, c1), (r0, r1))
    } else {
        ((0.0, 1.0), (0.0, 1.0))
    };
    let mut c = cols.0;
    while c < cols.1 {
        let mut r = rows.0;
        while r < rows.1 {
            let (tx, ty) = (tile.x + c * tiling.step_x, tile.y + r * tiling.step_y);
            r += 1.0;
            let region = (
                tx.max(rect.x),
                ty.max(rect.y),
                (tx + tile.width).min(right),
                (ty + tile.height).min(bottom),
            );
            fill(pm, region, SpreadMode::Pad, local(tx, ty));
        }
        c += 1.0;
    }
}
