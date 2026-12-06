//! The pixel maths of the CSS `filter` property (Filter Effects 1): the colour-matrix functions
//! (§12 matrices, applied in sRGB to unpremultiplied colour), the Gaussian blur (three box
//! passes, as for `box-shadow`) and `drop-shadow()`.
//!
//! A filter group is painted untouched into an offscreen surface; [`apply`] then runs the chain
//! over that surface before it is composited. Filters never move content, except
//! `drop-shadow()`, whose offset and blur (and `blur()`) make the result larger than the
//! source: [`filter_bounds`] gives the grown area so the display list and the surface cover it.

use lode_css::{Color, FilterFunction};
use tiny_skia::Pixmap;

use super::{Rect, box_blur_h, box_blur_radii, box_blur_v};

/// Largest `blur()` / `drop-shadow()` standard deviation applied, in CSS px; larger values are
/// treated as this.
pub const MAX_FILTER_BLUR: f32 = 100.0;

/// Largest `drop-shadow()` offset applied on each axis, in CSS px.
pub const MAX_FILTER_OFFSET: f32 = 10_000.0;

/// Most `blur()` and `drop-shadow()` functions of one chain that are applied; later ones are
/// ignored. Each costs several passes over the whole surface, so this bounds the work a
/// hostile 32-function chain can cause.
pub const MAX_FILTER_BLURS: usize = 8;

/// Upper bound on the pixels of the offscreen surface of one filter group (64 MiB of RGBA); a
/// group that needs more paints nothing. The surface only covers the part of the group that can
/// reach the visible region (plus the blur reach), so ordinary content stays far below it.
pub const MAX_FILTER_PIXELS: u64 = 1 << 24;

/// Upper bound on the filter work of one frame, in pixel passes: every filter group costs its
/// surface's pixels times the passes its chain makes over them ([`passes`]). A group that would
/// exceed what is left paints nothing, like one too large for [`MAX_FILTER_PIXELS`]. Without it,
/// nested groups (up to the layer depth limit, each up to [`MAX_FILTER_PIXELS`]) and many
/// sibling groups multiply the blur work without bound.
pub const MAX_FILTER_WORK: u64 = 1 << 27;

/// Passes `apply` makes over a surface for `filters`: six per applied `blur()` or
/// `drop-shadow()` (three box blurs, each horizontal and vertical), one per other function, and
/// one for compositing the result.
pub(crate) fn passes(filters: &[FilterFunction]) -> u64 {
    let mut blurs = 0;
    let mut n = 1u64;
    for f in filters {
        match f {
            FilterFunction::Blur(_) | FilterFunction::DropShadow { .. } => {
                if blurs < MAX_FILTER_BLURS {
                    blurs += 1;
                    n += 6;
                }
            }
            _ => n += 1,
        }
    }
    n
}

fn clean(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

fn blur_sd(v: f32) -> f32 {
    clean(v).clamp(0.0, MAX_FILTER_BLUR)
}

fn offset(v: f32) -> f32 {
    clean(v).clamp(-MAX_FILTER_OFFSET, MAX_FILTER_OFFSET)
}

/// Distance, in CSS px, that a blur of standard deviation `sd` can reach (three box passes
/// spread by about three standard deviations).
fn blur_reach(sd: f32) -> f32 {
    let sd = blur_sd(sd);
    if sd > 0.0 { 3.0 * sd + 4.0 } else { 0.0 }
}

/// How far the chain can paint beyond its source on each side (left, top, right, bottom), in
/// CSS px. Never negative.
pub fn filter_growth(filters: &[FilterFunction]) -> [f32; 4] {
    let mut g = [0.0f32; 4];
    let mut blurs = 0;
    for f in filters {
        match *f {
            FilterFunction::Blur(sd) if blurs < MAX_FILTER_BLURS => {
                blurs += 1;
                let r = blur_reach(sd);
                g.iter_mut().for_each(|v| *v += r);
            }
            FilterFunction::DropShadow {
                offset_x,
                offset_y,
                blur,
                ..
            } if blurs < MAX_FILTER_BLURS => {
                blurs += 1;
                let r = blur_reach(blur);
                let (dx, dy) = (offset(offset_x), offset(offset_y));
                g[0] += (r - dx).max(0.0);
                g[1] += (r - dy).max(0.0);
                g[2] += (r + dx).max(0.0);
                g[3] += (r + dy).max(0.0);
            }
            _ => {}
        }
    }
    g
}

/// The area a filter group whose content covers `rect` can paint, in document px: `rect`
/// grown by the blur and drop-shadow reach of `filters`. Used for the group's bounds, so
/// culling and clipping see the blur.
pub fn filter_bounds(rect: Rect, filters: &[FilterFunction]) -> Rect {
    let [l, t, r, b] = filter_growth(filters);
    Rect {
        x: rect.x - l,
        y: rect.y - t,
        width: rect.width + l + r,
        height: rect.height + t + b,
    }
}

/// Runs the chain over `pm` (premultiplied RGBA). `scale` is device px per CSS px.
pub(crate) fn apply(pm: &mut Pixmap, filters: &[FilterFunction], scale: f32) {
    let mut blurs = 0;
    for f in filters {
        match *f {
            FilterFunction::Blur(sd) => {
                if blurs < MAX_FILTER_BLURS {
                    blurs += 1;
                    blur(pm, blur_sd(sd) * scale);
                }
            }
            FilterFunction::DropShadow {
                offset_x,
                offset_y,
                blur,
                color,
            } => {
                if blurs < MAX_FILTER_BLURS {
                    blurs += 1;
                    drop_shadow(
                        pm,
                        (offset(offset_x) * scale).round() as i32,
                        (offset(offset_y) * scale).round() as i32,
                        blur_sd(blur) * scale,
                        color.unwrap_or(Color::rgb(0, 0, 0)),
                    );
                }
            }
            other => color_function(pm, other),
        }
    }
}

/// A per-pixel colour operation on unpremultiplied components in `0..=1`.
#[derive(Copy, Clone)]
enum ColorOp {
    /// `c' = slope * c + intercept` on each colour channel.
    Linear { slope: f32, intercept: f32 },
    /// A 3x3 matrix on (r, g, b), row-major.
    Matrix([f32; 9]),
    /// Multiplies alpha.
    Alpha(f32),
}

fn color_op(f: FilterFunction) -> Option<ColorOp> {
    let amount = |v: f32| clean(v).max(0.0);
    let unit = |v: f32| amount(v).min(1.0);
    Some(match f {
        FilterFunction::Brightness(b) => ColorOp::Linear {
            slope: amount(b),
            intercept: 0.0,
        },
        FilterFunction::Contrast(c) => {
            let c = amount(c);
            ColorOp::Linear {
                slope: c,
                intercept: 0.5 - 0.5 * c,
            }
        }
        // The table function of §12 with values `[a, 1 - a]`.
        FilterFunction::Invert(a) => {
            let a = unit(a);
            ColorOp::Linear {
                slope: 1.0 - 2.0 * a,
                intercept: a,
            }
        }
        FilterFunction::Opacity(a) => ColorOp::Alpha(unit(a)),
        FilterFunction::Grayscale(a) => {
            let k = 1.0 - unit(a);
            ColorOp::Matrix([
                0.2126 + 0.7874 * k,
                0.7152 - 0.7152 * k,
                0.0722 - 0.0722 * k,
                0.2126 - 0.2126 * k,
                0.7152 + 0.2848 * k,
                0.0722 - 0.0722 * k,
                0.2126 - 0.2126 * k,
                0.7152 - 0.7152 * k,
                0.0722 + 0.9278 * k,
            ])
        }
        FilterFunction::Sepia(a) => {
            let k = 1.0 - unit(a);
            ColorOp::Matrix([
                0.393 + 0.607 * k,
                0.769 - 0.769 * k,
                0.189 - 0.189 * k,
                0.349 - 0.349 * k,
                0.686 + 0.314 * k,
                0.168 - 0.168 * k,
                0.272 - 0.272 * k,
                0.534 - 0.534 * k,
                0.131 + 0.869 * k,
            ])
        }
        FilterFunction::Saturate(s) => {
            let s = amount(s);
            ColorOp::Matrix([
                0.213 + 0.787 * s,
                0.715 - 0.715 * s,
                0.072 - 0.072 * s,
                0.213 - 0.213 * s,
                0.715 + 0.285 * s,
                0.072 - 0.072 * s,
                0.213 - 0.213 * s,
                0.715 - 0.715 * s,
                0.072 + 0.928 * s,
            ])
        }
        FilterFunction::HueRotate(deg) => {
            // Reduce first so huge angles keep their precision.
            let rad = (f64::from(clean(deg)) % 360.0).to_radians() as f32;
            let (sin, cos) = rad.sin_cos();
            ColorOp::Matrix([
                0.213 + cos * 0.787 - sin * 0.213,
                0.715 - cos * 0.715 - sin * 0.715,
                0.072 - cos * 0.072 + sin * 0.928,
                0.213 - cos * 0.213 + sin * 0.143,
                0.715 + cos * 0.285 + sin * 0.140,
                0.072 - cos * 0.072 - sin * 0.283,
                0.213 - cos * 0.213 - sin * 0.787,
                0.715 - cos * 0.715 + sin * 0.715,
                0.072 + cos * 0.928 + sin * 0.072,
            ])
        }
        FilterFunction::Blur(_) | FilterFunction::DropShadow { .. } => return None,
    })
}

/// Applies one colour-matrix function (clamping the result, as each filter primitive does).
fn color_function(pm: &mut Pixmap, f: FilterFunction) {
    let Some(op) = color_op(f) else {
        return;
    };
    for px in pm.data_mut().chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            continue;
        }
        if let ColorOp::Alpha(k) = op {
            // Premultiplied components scale with alpha.
            for v in px.iter_mut() {
                *v = (f32::from(*v) * k).round() as u8;
            }
            continue;
        }
        let af = f32::from(a);
        let c = [
            (f32::from(px[0]) / af).min(1.0),
            (f32::from(px[1]) / af).min(1.0),
            (f32::from(px[2]) / af).min(1.0),
        ];
        let out = match op {
            ColorOp::Linear { slope, intercept } => c.map(|v| slope * v + intercept),
            ColorOp::Matrix(m) => [
                m[0] * c[0] + m[1] * c[1] + m[2] * c[2],
                m[3] * c[0] + m[4] * c[1] + m[5] * c[2],
                m[6] * c[0] + m[7] * c[1] + m[8] * c[2],
            ],
            ColorOp::Alpha(_) => c,
        };
        for (v, o) in px.iter_mut().zip(out) {
            *v = (o.clamp(0.0, 1.0) * af).round() as u8;
        }
    }
}

/// Blurs one 8-bit plane of `w` x `h` bytes by a Gaussian of standard deviation `sigma` (device
/// px), with transparent beyond the edges.
fn blur_plane(plane: &mut [u8], tmp: &mut [u8], w: usize, h: usize, sigma: f32) {
    for r in box_blur_radii(sigma).into_iter().filter(|&r| r > 0) {
        box_blur_h(plane, tmp, w, h, r);
        box_blur_v(tmp, plane, w, h, r);
    }
}

/// `blur()`: blurs the four premultiplied channels alike (which keeps them premultiplied).
fn blur(pm: &mut Pixmap, sigma: f32) {
    if box_blur_radii(sigma).iter().all(|&r| r == 0) {
        return;
    }
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let mut plane = vec![0u8; w * h];
    let mut tmp = vec![0u8; w * h];
    for ch in 0..4 {
        for (p, px) in plane.iter_mut().zip(pm.data().chunks_exact(4)) {
            *p = px[ch];
        }
        blur_plane(&mut plane, &mut tmp, w, h, sigma);
        for (p, px) in plane.iter().zip(pm.data_mut().chunks_exact_mut(4)) {
            px[ch] = *p;
        }
    }
}

/// `drop-shadow()`: the alpha of `pm` moved by (`dx`, `dy`) device px, blurred, tinted with
/// `color` and painted below the content.
fn drop_shadow(pm: &mut Pixmap, dx: i32, dy: i32, sigma: f32, color: Color) {
    let (w, h) = (pm.width() as usize, pm.height() as usize);
    let mut shadow = vec![0u8; w * h];
    // The destination columns and rows that have a source pixel.
    let span = |d: i32, n: usize| {
        let lo = i64::from(d).clamp(0, n as i64) as usize;
        let hi = (n as i64 + i64::from(d).min(0)).clamp(0, n as i64) as usize;
        lo..hi
    };
    let (xs, ys) = (span(dx, w), span(dy, h));
    for y in ys {
        let sy = (y as i64 - i64::from(dy)) as usize;
        for x in xs.clone() {
            let sx = (x as i64 - i64::from(dx)) as usize;
            shadow[y * w + x] = pm.data()[(sy * w + sx) * 4 + 3];
        }
    }
    let mut tmp = vec![0u8; w * h];
    blur_plane(&mut shadow, &mut tmp, w, h, sigma);
    let ca = u32::from(color.a);
    let tint = [color.r, color.g, color.b];
    for (px, &s) in pm.data_mut().chunks_exact_mut(4).zip(&shadow) {
        let sa = u32::from(s) * ca / 255;
        if sa == 0 {
            continue;
        }
        // The shadow shows through where the content is not opaque.
        let behind = (255 - u32::from(px[3])) * sa / 255;
        for (v, t) in px.iter_mut().zip(tint) {
            *v = (u32::from(*v) + u32::from(t) * behind / 255).min(255) as u8;
        }
        px[3] = (u32::from(px[3]) + behind).min(255) as u8;
    }
}
