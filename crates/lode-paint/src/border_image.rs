//! `border-image` painting (CSS Backgrounds 3 §6) for gradient sources.
//!
//! A gradient has no intrinsic size, so it is sized to the border image area (the border box
//! grown by `border-image-outset`) and then cut into nine slices (§6.2). [`pieces`] lays the
//! slices out in the area (§6.5, including the repeat modes) and [`BorderImageDraw`] paints
//! every piece by mapping the gradient's source rectangle onto the piece's destination
//! rectangle: linear and radial gradients are shaders whose transform does the mapping, a conic
//! gradient is evaluated per pixel. Nothing is rasterised at the image's size, so the work is
//! bounded by the surface and by [`MAX_BORDER_IMAGE_TILES`].

use lode_css::{BorderImage, BorderImageOutset, BorderImageRepeat, BorderImageSlice};
use lode_css::{BorderImageWidth, LengthPercentage};
use lode_layout::{EdgeSizes, Point, Rect};
use tiny_skia::{Paint, Pixmap, Transform};

use crate::gradient::{self, GradientShape};
use crate::{ColorStop, fade};

/// At most this many tiles paint per region of a border image (an edge or the middle) in the
/// `repeat`, `round` and `space` modes; a region that would need more is stretched instead.
pub const MAX_BORDER_IMAGE_TILES: usize = 64;

/// The layout of one border image: the border image area, the used slice offsets (image px)
/// and the used border-image widths (px), both in top, right, bottom, left order.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Geometry {
    pub area: Rect,
    pub slice: [f32; 4],
    pub widths: [f32; 4],
    pub fill: bool,
    pub repeat: [BorderImageRepeat; 2],
}

/// One drawn piece: the part `src` of the image (relative to the image's top-left corner) is
/// scaled onto `dst` (document px) and shown inside `clip`, a part of `dst` (a clipped end tile).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Piece {
    pub src: Rect,
    pub dst: Rect,
    pub clip: Rect,
}

const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

fn finite_pos(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Resolves the computed `border-image-*` of a box with border box `border_box` and used border
/// widths `border` (§6.3, §6.4). `None` when the area has no size or a value is not finite.
pub(crate) fn geometry(
    style: &BorderImage,
    border_box: Rect,
    border: EdgeSizes,
) -> Option<Geometry> {
    let bw = [border.top, border.right, border.bottom, border.left];
    let outset: [f32; 4] = std::array::from_fn(|i| match style.outset[i] {
        BorderImageOutset::Number(n) => finite_pos(n * bw[i]),
        BorderImageOutset::Px(p) => finite_pos(p),
    });
    let area = Rect {
        x: border_box.x - outset[LEFT],
        y: border_box.y - outset[TOP],
        width: border_box.width + outset[LEFT] + outset[RIGHT],
        height: border_box.height + outset[TOP] + outset[BOTTOM],
    };
    let finite = [area.x, area.y, area.width, area.height]
        .iter()
        .all(|v| v.is_finite());
    if !finite || !(area.width > 0.0 && area.height > 0.0) {
        return None;
    }
    // The image is the gradient sized to the area; vertical offsets are of its height.
    let dim = |side: usize| {
        if side == TOP || side == BOTTOM {
            area.height
        } else {
            area.width
        }
    };
    let slice: [f32; 4] = std::array::from_fn(|i| {
        let v = match style.slice[i] {
            BorderImageSlice::Number(n) => n,
            BorderImageSlice::Percent(p) => p / 100.0 * dim(i),
        };
        finite_pos(v).min(dim(i))
    });
    let mut widths: [f32; 4] = std::array::from_fn(|i| {
        finite_pos(match style.width[i] {
            BorderImageWidth::Number(n) => n * bw[i],
            BorderImageWidth::Length(LengthPercentage::Px(p)) => p,
            BorderImageWidth::Length(LengthPercentage::Percent(p)) => p / 100.0 * dim(i),
            BorderImageWidth::Length(LengthPercentage::Calc(c)) => c.resolve(dim(i)),
            // A gradient has no intrinsic size: `border-width`.
            BorderImageWidth::Auto => bw[i],
        })
    });
    // §6.4: widths that do not fit are scaled down together.
    let mut f = 1.0f32;
    let horizontal = widths[LEFT] + widths[RIGHT];
    let vertical = widths[TOP] + widths[BOTTOM];
    if horizontal > area.width {
        f = f.min(area.width / horizontal);
    }
    if vertical > area.height {
        f = f.min(area.height / vertical);
    }
    if f < 1.0 {
        for w in &mut widths {
            *w *= f;
        }
    }
    Some(Geometry {
        area,
        slice,
        widths,
        fill: style.fill,
        repeat: style.repeat,
    })
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// The tiles `(start, length)` along one axis of a region `start..start + len` for a tile that
/// would be `tile` long (`axis` is the mode). `None` when more than [`MAX_BORDER_IMAGE_TILES`]
/// would be needed. The tiles of `Repeat` and `Space` are not clipped to the region.
fn axis_tiles(mode: BorderImageRepeat, start: f32, len: f32, tile: f32) -> Option<Vec<(f32, f32)>> {
    let cap = MAX_BORDER_IMAGE_TILES as f32;
    if !(tile.is_finite() && tile > 0.0) {
        return Some(vec![(start, len)]);
    }
    match mode {
        BorderImageRepeat::Stretch => Some(vec![(start, len)]),
        // A tile is centred in the region and the pattern continues on both sides.
        BorderImageRepeat::Repeat => {
            let m = ((len - tile) / (2.0 * tile)).ceil().max(0.0);
            if 2.0 * m + 1.0 > cap {
                return None;
            }
            let first = start + len / 2.0 - tile / 2.0 - m * tile;
            Some(
                (0..(2.0 * m + 1.0) as usize)
                    .map(|k| (first + k as f32 * tile, tile))
                    .collect(),
            )
        }
        // The tile is rescaled so that a whole number of them fills the region.
        BorderImageRepeat::Round => {
            let n = (len / tile).round().max(1.0);
            if n > cap {
                return None;
            }
            let t = len / n;
            Some((0..n as usize).map(|k| (start + k as f32 * t, t)).collect())
        }
        // Whole tiles only, the space left over shared between and around them.
        BorderImageRepeat::Space => {
            let n = (len / tile).floor();
            if n < 1.0 {
                return Some(Vec::new());
            }
            if n > cap {
                return None;
            }
            let gap = (len - n * tile) / (n + 1.0);
            Some(
                (0..n as usize)
                    .map(|k| (start + gap + k as f32 * (tile + gap), tile))
                    .collect(),
            )
        }
    }
}

/// The overlap of two rectangles, `None` when it has no area.
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let x1 = (a.x + a.width).min(b.x + b.width);
    let y1 = (a.y + a.height).min(b.y + b.height);
    (x1 > x0 && y1 > y0).then(|| rect(x0, y0, x1 - x0, y1 - y0))
}

/// The pieces of a border image in painting order: the four corners, the four edges, then the
/// middle (only with `fill`), per CSS Backgrounds 3 §6.5.
pub(crate) fn pieces(g: &Geometry) -> Vec<Piece> {
    let a = g.area;
    let (iw, ih) = (a.width, a.height);
    let [st, sr, sb, sl] = g.slice;
    let [wt, wr, wb, wl] = g.widths;
    let mut out = Vec::new();
    let mut push = |src: Rect, dst: Rect, clip: Rect| {
        if src.width > 0.0
            && src.height > 0.0
            && let Some(clip) = intersect(dst, clip)
        {
            out.push(Piece { src, dst, clip });
        }
    };
    // Corners: always stretched.
    let right = a.x + a.width - wr;
    let below = a.y + a.height - wb;
    for (src, dst) in [
        (rect(0.0, 0.0, sl, st), rect(a.x, a.y, wl, wt)),
        (rect(iw - sr, 0.0, sr, st), rect(right, a.y, wr, wt)),
        (rect(0.0, ih - sb, sl, sb), rect(a.x, below, wl, wb)),
        (rect(iw - sr, ih - sb, sr, sb), rect(right, below, wr, wb)),
    ] {
        push(src, dst, dst);
    }
    let (mid_x, mid_w) = (a.x + wl, a.width - wl - wr);
    let (mid_y, mid_h) = (a.y + wt, a.height - wt - wb);
    let (src_w, src_h) = (iw - sl - sr, ih - st - sb);
    let [mode_x, mode_y] = g.repeat;
    // Top and bottom edges: a tile is as high as the edge is wide, scaled evenly.
    let mut horizontal_edge = |src: Rect, region: Rect, scale: f32| {
        if !(src.width > 0.0 && src.height > 0.0 && region.width > 0.0 && region.height > 0.0) {
            return;
        }
        let tiles = axis_tiles(mode_x, region.x, region.width, src.width * scale)
            .unwrap_or_else(|| vec![(region.x, region.width)]);
        for (x, w) in tiles {
            push(src, rect(x, region.y, w, region.height), region);
        }
    };
    if src_w > 0.0 {
        if st > 0.0 {
            horizontal_edge(
                rect(sl, 0.0, src_w, st),
                rect(mid_x, a.y, mid_w, wt),
                wt / st,
            );
        }
        if sb > 0.0 {
            horizontal_edge(
                rect(sl, ih - sb, src_w, sb),
                rect(mid_x, a.y + a.height - wb, mid_w, wb),
                wb / sb,
            );
        }
    }
    // Left and right edges: the same turned around.
    let mut vertical_edge = |src: Rect, region: Rect, scale: f32| {
        if !(src.width > 0.0 && src.height > 0.0 && region.width > 0.0 && region.height > 0.0) {
            return;
        }
        let tiles = axis_tiles(mode_y, region.y, region.height, src.height * scale)
            .unwrap_or_else(|| vec![(region.y, region.height)]);
        for (y, h) in tiles {
            push(src, rect(region.x, y, region.width, h), region);
        }
    };
    if src_h > 0.0 {
        if sl > 0.0 {
            vertical_edge(
                rect(0.0, st, sl, src_h),
                rect(a.x, mid_y, wl, mid_h),
                wl / sl,
            );
        }
        if sr > 0.0 {
            vertical_edge(
                rect(iw - sr, st, sr, src_h),
                rect(a.x + a.width - wr, mid_y, wr, mid_h),
                wr / sr,
            );
        }
    }
    if g.fill && src_w > 0.0 && src_h > 0.0 && mid_w > 0.0 && mid_h > 0.0 {
        let src = rect(sl, st, src_w, src_h);
        let region = rect(mid_x, mid_y, mid_w, mid_h);
        // Tile scale: that of the top edge (else the bottom) horizontally and of the left edge
        // (else the right) vertically; 1 when the image has no such edge.
        let hs = if st > 0.0 && wt > 0.0 {
            wt / st
        } else if sb > 0.0 && wb > 0.0 {
            wb / sb
        } else {
            1.0
        };
        let vs = if sl > 0.0 && wl > 0.0 {
            wl / sl
        } else if sr > 0.0 && wr > 0.0 {
            wr / sr
        } else {
            1.0
        };
        let xs = axis_tiles(mode_x, region.x, region.width, src_w * hs);
        let ys = axis_tiles(mode_y, region.y, region.height, src_h * vs);
        // Too many tiles in total: stretch the middle.
        let fits = |t: &Option<Vec<(f32, f32)>>| t.as_ref().map(Vec::len);
        let (xs, ys) = match (fits(&xs), fits(&ys)) {
            (Some(nx), Some(ny)) if nx * ny <= MAX_BORDER_IMAGE_TILES => (xs, ys),
            _ => (None, None),
        };
        let xs = xs.unwrap_or_else(|| vec![(region.x, region.width)]);
        let ys = ys.unwrap_or_else(|| vec![(region.y, region.height)]);
        for &(y, h) in &ys {
            for &(x, w) in &xs {
                push(src, rect(x, y, w, h), region);
            }
        }
    }
    out
}

/// A border image to paint: the display item's fields.
pub(crate) struct BorderImageDraw<'a> {
    pub geometry: Geometry,
    /// The gradient's shape in document px (the image's top-left corner at the area's).
    pub shape: GradientShape,
    pub repeat: bool,
    pub stops: &'a [ColorStop],
    pub flat: f32,
}

impl BorderImageDraw<'_> {
    /// Paints the border image; skips anything that is not finite.
    pub(crate) fn draw(&self, pm: &mut Pixmap, ts: Transform) {
        let g = &self.geometry;
        let ok = [g.area.x, g.area.y, g.area.width, g.area.height]
            .iter()
            .chain(&g.slice)
            .chain(&g.widths)
            .all(|v| v.is_finite())
            && self.shape.is_finite();
        if !ok || self.stops.is_empty() {
            return;
        }
        let stops: Vec<tiny_skia::GradientStop> = self
            .stops
            .iter()
            .map(|s| {
                let c = fade(s.color, self.flat);
                tiny_skia::GradientStop::new(
                    s.offset,
                    tiny_skia::Color::from_rgba8(c.r, c.g, c.b, c.a),
                )
            })
            .collect();
        for piece in pieces(g) {
            let (fx, fy) = (
                piece.dst.width / piece.src.width,
                piece.dst.height / piece.src.height,
            );
            if !(fx.is_finite() && fy.is_finite() && fx > 0.0 && fy > 0.0) {
                continue;
            }
            // Gradient space (the image at the area's position) to document px.
            let (ox, oy) = (g.area.x + piece.src.x, g.area.y + piece.src.y);
            let map = Transform::from_row(
                fx,
                0.0,
                0.0,
                fy,
                piece.dst.x - fx * ox,
                piece.dst.y - fy * oy,
            );
            let Some(area) = tiny_skia::Rect::from_xywh(
                piece.clip.x,
                piece.clip.y,
                piece.clip.width,
                piece.clip.height,
            ) else {
                continue;
            };
            if let GradientShape::Conic {
                center,
                from,
                period,
            } = self.shape
            {
                self.draw_conic(pm, ts, map, piece.clip, (center, from, period));
                continue;
            }
            let pt = |p: Point| tiny_skia::Point::from_xy(p.x, p.y);
            let mode = if self.repeat {
                tiny_skia::SpreadMode::Repeat
            } else {
                tiny_skia::SpreadMode::Pad
            };
            let shader = match self.shape {
                GradientShape::Linear { start, end } => {
                    tiny_skia::LinearGradient::new(pt(start), pt(end), stops.clone(), mode, map)
                }
                GradientShape::Radial { center, rx, ry } => {
                    // A circle of radius `rx`, squashed vertically about the centre.
                    let k = ry / rx;
                    tiny_skia::RadialGradient::new(
                        pt(center),
                        0.0,
                        pt(center),
                        rx,
                        stops.clone(),
                        mode,
                        map.pre_concat(Transform::from_row(
                            1.0,
                            0.0,
                            0.0,
                            k,
                            0.0,
                            center.y * (1.0 - k),
                        )),
                    )
                }
                GradientShape::Conic { .. } => None,
            };
            let Some(shader) = shader else { continue };
            let paint = Paint {
                shader,
                // Neighbouring pieces meet on pixel boundaries without seams.
                anti_alias: false,
                ..Paint::default()
            };
            pm.fill_rect(area, &paint, ts, None);
        }
    }

    /// Paints a conic gradient into `clip` (document px): the colour of every device pixel
    /// whose centre is inside `clip` is computed from its angle around the centre, after `map`
    /// (gradient space to document px) is undone. Only the part of the surface that `clip`
    /// covers is visited.
    fn draw_conic(
        &self,
        pm: &mut Pixmap,
        ts: Transform,
        map: Transform,
        clip: Rect,
        (center, from, period): (Point, f32, f32),
    ) {
        let (Some(inv), Some(unmap)) = (ts.invert(), map.invert()) else {
            return;
        };
        let mut corners = [
            tiny_skia::Point::from_xy(clip.x, clip.y),
            tiny_skia::Point::from_xy(clip.x + clip.width, clip.y),
            tiny_skia::Point::from_xy(clip.x, clip.y + clip.height),
            tiny_skia::Point::from_xy(clip.x + clip.width, clip.y + clip.height),
        ];
        ts.map_points(&mut corners);
        let lo = |f: fn(&tiny_skia::Point) -> f32| corners.iter().map(f).fold(f32::MAX, f32::min);
        let hi = |f: fn(&tiny_skia::Point) -> f32| corners.iter().map(f).fold(f32::MIN, f32::max);
        let x0 = lo(|p| p.x).floor().max(0.0);
        let y0 = lo(|p| p.y).floor().max(0.0);
        let x1 = hi(|p| p.x).ceil().min(pm.width() as f32);
        let y1 = hi(|p| p.y).ceil().min(pm.height() as f32);
        if !(x1 > x0 && y1 > y0) {
            return;
        }
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let Some(mut img) = Pixmap::new(w, h) else {
            return;
        };
        let stops: Vec<(f32, [f32; 4])> = self
            .stops
            .iter()
            .map(|s| {
                let c = fade(s.color, self.flat);
                (
                    s.offset,
                    [
                        f32::from(c.r),
                        f32::from(c.g),
                        f32::from(c.b),
                        f32::from(c.a),
                    ],
                )
            })
            .collect();
        let from_turns = from / 360.0;
        let period = if period > 0.0 { period } else { 1.0 };
        let (right, bottom) = (clip.x + clip.width, clip.y + clip.height);
        for (row, line) in img.pixels_mut().chunks_mut(w as usize).enumerate() {
            let dy = y0 + row as f32 + 0.5;
            for (col, px) in line.iter_mut().enumerate() {
                let dx = x0 + col as f32 + 0.5;
                let ux = inv.sx * dx + inv.kx * dy + inv.tx;
                let uy = inv.ky * dx + inv.sy * dy + inv.ty;
                if !(ux >= clip.x && ux < right && uy >= clip.y && uy < bottom) {
                    continue;
                }
                let gx = unmap.sx * ux + unmap.kx * uy + unmap.tx;
                let gy = unmap.ky * ux + unmap.sy * uy + unmap.ty;
                let turns =
                    (gx - center.x).atan2(center.y - gy) / std::f32::consts::TAU - from_turns;
                let u = (turns.rem_euclid(1.0) / period).rem_euclid(1.0);
                *px = gradient::conic_pixel(&stops, u);
            }
        }
        pm.draw_pixmap(
            x0 as i32,
            y0 as i32,
            img.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
}

/// The resolved gradient of a border image: its shape in document px, whether it repeats and the
/// stops, for the image sized to `geometry.area`. `None` when the gradient cannot be resolved.
pub(crate) fn resolve_source(
    g: &lode_css::Gradient,
    geometry: &Geometry,
) -> Option<(GradientShape, bool, Vec<ColorStop>)> {
    let r = gradient::resolve(g, geometry.area.width, geometry.area.height)?;
    Some((
        r.shape.translated(geometry.area.x, geometry.area.y),
        r.repeat,
        r.stops,
    ))
}
