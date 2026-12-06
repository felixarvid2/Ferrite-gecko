//! Drawing a decoded image ([`crate::DisplayItem::Image`]) with tiny-skia.
//!
//! The image is a bilinear-filtered pattern (`FilterQuality::Bilinear`, edges padded so the border
//! pixels do not fade) stretched over the content box and filled through the box's rounded
//! content edge, so `border-radius` clips it with anti-aliased corners. The layer opacity of the
//! flat layer it is in (`flat`) is the pattern's opacity. There is no mip-mapping: a photo
//! shrunk by a large factor is sampled, not averaged, and looks aliased (a known limit).
//! Pixels are premultiplied RGBA8, what tiny-skia reads directly, so nothing is copied.

use lode_image::DecodedImage;
use tiny_skia::{
    FillRule, FilterQuality, Paint, PathBuilder, Pattern, Pixmap, PixmapRef, SpreadMode, Transform,
};

use crate::{CornerRadii, Rect, rounded_rect_path};

/// Draws `image` into `rect` (document px) on `pm` through `ts`; `flat` is the opacity.
/// Skips anything that is not finite or has no area (tiny-skia's rasterizer can panic on it).
pub(crate) fn draw(
    pm: &mut Pixmap,
    ts: Transform,
    rect: Rect,
    image: &DecodedImage,
    radii: &CornerRadii,
    flat: f32,
) {
    let finite = [rect.x, rect.y, rect.width, rect.height, flat]
        .iter()
        .all(|v| v.is_finite());
    if !finite || rect.width <= 0.0 || rect.height <= 0.0 || flat <= 0.0 {
        return;
    }
    let Some(src) = PixmapRef::from_bytes(image.rgba(), image.width(), image.height()) else {
        return;
    };
    let local = Transform::from_row(
        rect.width / image.width() as f32,
        0.0,
        0.0,
        rect.height / image.height() as f32,
        rect.x,
        rect.y,
    );
    let paint = Paint {
        shader: Pattern::new(
            src,
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            flat.min(1.0),
            local,
        ),
        anti_alias: true,
        ..Paint::default()
    };
    let path = if radii.is_zero() {
        tiny_skia::Rect::from_xywh(rect.x, rect.y, rect.width, rect.height)
            .map(PathBuilder::from_rect)
    } else {
        rounded_rect_path(rect, radii)
    };
    if let Some(path) = path {
        pm.fill_path(&path, &paint, FillRule::Winding, ts, None);
    }
}
