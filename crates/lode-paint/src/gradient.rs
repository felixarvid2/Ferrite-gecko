//! Gradient geometry and colour-stop resolution (CSS Images 3 §3, §3.4.3; Images 4 §3.3):
//! linear, radial and conic gradients and their repeating forms.
//!
//! A repeating gradient's stop pattern is normalised to one period: the stops are rotated so
//! the pattern starts at its phase within `0..1`, and the shader (or the conic sampler) repeats
//! that unit interval over the period `p1 - p0` (in gradient-line or ray lengths).
//!
//! The rasterizer's shader (tiny-skia) interpolates straight (non-premultiplied) colours between
//! stops. CSS interpolates legacy-syntax colours in premultiplied sRGB, so a segment whose end
//! colours differ in alpha is subdivided into [`ALPHA_STEPS`] pieces whose colours are the
//! premultiplied interpolation; the shader's linear interpolation between those is within about
//! one colour level of the exact result. A transition hint is subdivided into [`HINT_STEPS`]
//! pieces along its exponential curve. Resolved stops are clipped to the gradient line `0..=1`.

use crate::Point;
use lode_css::{
    Color, Gradient, GradientDirection, GradientItem, GradientKind, GradientPoint,
    GradientPosition, RadialExtent, RadialSize,
};

/// A resolved colour stop: `offset` is the fraction (`0.0..=1.0`, non-decreasing along a list)
/// of the way from the gradient line's start to its end.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ColorStop {
    pub offset: f32,
    pub color: Color,
}

/// Pieces a segment with differing end alphas is split into (premultiplied interpolation).
const ALPHA_STEPS: usize = 16;
/// Pieces a segment with a transition hint is split into.
const HINT_STEPS: usize = 32;
/// Stop positions are clamped to this many gradient-line lengths either way.
const MAX_OFFSET: f32 = 1e6;

/// The gradient line of a `w` x `h` gradient box (both positive): unit direction, length, and
/// the start and end points relative to the box's top-left corner.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub start: (f32, f32),
    pub end: (f32, f32),
    pub length: f32,
}

/// CSS Images 3 §3.1.1. The length is `abs(W sin A) + abs(H cos A)` for an angle `A`; for
/// `to <corner>` the direction is perpendicular to the diagonal through the other two corners
/// ("magic corners": the 50% line passes through them).
pub(crate) fn line(dir: GradientDirection, w: f32, h: f32) -> Line {
    let (dx, dy) = match dir {
        GradientDirection::Angle(deg) => {
            let a = deg.to_radians();
            (a.sin(), -a.cos())
        }
        GradientDirection::Corner { right, bottom } => {
            let sx = if right { 1.0 } else { -1.0 };
            let sy = if bottom { 1.0 } else { -1.0 };
            let (x, y) = (sx * h, sy * w);
            let n = x.hypot(y);
            (x / n, y / n)
        }
    };
    let length = (w * dx).abs() + (h * dy).abs();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let (hx, hy) = (dx * length / 2.0, dy * length / 2.0);
    Line {
        start: (cx - hx, cy - hy),
        end: (cx + hx, cy + hy),
        length,
    }
}

/// One colour stop after the §3.4.3 fixup, with the transition hint (if any) between the
/// previous stop and this one.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Fixed {
    pub pos: f32,
    pub color: Color,
    pub hint: Option<f32>,
}

fn offset(p: GradientPosition, length: f32) -> f32 {
    let v = match p {
        GradientPosition::Px(px) => px / length,
        GradientPosition::Percent(pc) => pc / 100.0,
    };
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-MAX_OFFSET, MAX_OFFSET)
    }
}

/// CSS Images 3 §3.4.3: positions as fractions of the gradient line, then
/// 1. an unpositioned first stop is at 0 and an unpositioned last stop at 1;
/// 2. a position smaller than any earlier one is raised to the largest earlier one;
/// 3. runs of unpositioned stops are spread evenly between their positioned neighbours;
///    and a hint is clamped between its neighbouring stops. `length` is the gradient line's length
///    (px positions are divided by it).
pub(crate) fn fix_stops(items: &[GradientItem], length: f32) -> Vec<Fixed> {
    let mut pos: Vec<Option<f32>> = Vec::new();
    let mut colors: Vec<Color> = Vec::new();
    let mut hints: Vec<Option<f32>> = Vec::new();
    let mut pending_hint = None;
    for item in items {
        match *item {
            GradientItem::Stop { color, position } => {
                pos.push(position.map(|p| offset(p, length)));
                colors.push(color);
                hints.push(pending_hint.take());
            }
            GradientItem::Hint(p) => pending_hint = Some(offset(p, length)),
        }
    }
    let n = pos.len();
    if n == 0 {
        return Vec::new();
    }
    pos[0].get_or_insert(0.0);
    pos[n - 1].get_or_insert(1.0);
    let mut max = f32::NEG_INFINITY;
    for p in pos.iter_mut().flatten() {
        max = max.max(*p);
        *p = max;
    }
    let mut out: Vec<f32> = vec![0.0; n];
    let mut i = 0;
    while i < n {
        if let Some(p) = pos[i] {
            out[i] = p;
            i += 1;
            continue;
        }
        // `i` starts a run of unpositioned stops: the first and last stops are positioned, so
        // both neighbours exist.
        let a = out[i - 1];
        let end = (i..n).find(|&j| pos[j].is_some()).unwrap_or(n - 1);
        let b = pos[end].unwrap_or(a);
        let count = (end - i + 1) as f32;
        for (k, slot) in out[i..end].iter_mut().enumerate() {
            *slot = a + (b - a) * (k + 1) as f32 / count;
        }
        i = end;
    }
    (0..n)
        .map(|i| Fixed {
            pos: out[i],
            color: colors[i],
            hint: hints[i]
                .filter(|_| i > 0)
                .map(|h| h.clamp(out[i - 1], out[i])),
        })
        .collect()
}

/// Interpolates `a` to `b` in premultiplied sRGB (`t` in `0..=1`).
pub(crate) fn mix(a: Color, b: Color, t: f32) -> Color {
    let pa = f32::from(a.a) / 255.0;
    let pb = f32::from(b.a) / 255.0;
    let alpha = pa + (pb - pa) * t;
    if alpha <= 0.0 {
        return Color::TRANSPARENT;
    }
    let ch = |ca: u8, cb: u8| {
        let p = f32::from(ca) * pa + (f32::from(cb) * pb - f32::from(ca) * pa) * t;
        (p / alpha).round().clamp(0.0, 255.0) as u8
    };
    Color {
        r: ch(a.r, b.r),
        g: ch(a.g, b.g),
        b: ch(a.b, b.b),
        a: (alpha * 255.0).round().clamp(0.0, 255.0) as u8,
    }
}

/// Pushes the `n - 1` interior stops between `a` and `b`, mixing by `weight(t)`.
fn subdivide(
    out: &mut Vec<(f32, Color)>,
    a: Fixed,
    b: Fixed,
    n: usize,
    weight: impl Fn(f32) -> f32,
) {
    for k in 1..n {
        let t = k as f32 / n as f32;
        out.push((
            a.pos + (b.pos - a.pos) * t,
            mix(a.color, b.color, weight(t)),
        ));
    }
}

/// The fixed stops as a list of `(position, colour)` the shader can interpolate linearly:
/// segments with differing alpha and transition hints are subdivided.
fn expand(fixed: &[Fixed]) -> Vec<(f32, Color)> {
    let Some(first) = fixed.first() else {
        return Vec::new();
    };
    let mut out = vec![(first.pos, first.color)];
    for pair in fixed.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let span = b.pos - a.pos;
        if span > 0.0 {
            match b.hint {
                Some(h) => {
                    let hn = (h - a.pos) / span;
                    if hn <= 0.0 {
                        // The hint sits on the earlier stop: the later colour from there on.
                        out.push((a.pos, b.color));
                    } else if hn >= 1.0 {
                        out.push((b.pos, a.color));
                    } else {
                        // §3.4.3: the colour at the hint is the midpoint, via t^(ln 1/2 / ln h).
                        let exp = 0.5f32.ln() / hn.ln();
                        subdivide(&mut out, a, b, HINT_STEPS, |t| t.powf(exp));
                    }
                }
                None if a.color.a != b.color.a => subdivide(&mut out, a, b, ALPHA_STEPS, |t| t),
                None => {}
            }
        }
        out.push((b.pos, b.color));
    }
    out
}

/// Restricts `stops` (non-decreasing positions) to the gradient line `0..=1`, adding stops at
/// the ends where the list crosses them. The shader pads with the end colours beyond.
fn clip_to_unit(stops: Vec<(f32, Color)>) -> Vec<ColorStop> {
    let stop = |offset: f32, color: Color| ColorStop { offset, color };
    let (Some(&(first_pos, first_color)), Some(&(_, last_color))) = (stops.first(), stops.last())
    else {
        return Vec::new();
    };
    // All stops at or beyond one end: a constant colour.
    let Some(k) = stops.iter().position(|s| s.0 > 0.0) else {
        return vec![stop(0.0, last_color), stop(1.0, last_color)];
    };
    // Hard stops exactly at the end: the colour after the last one pads beyond the end.
    let at_end = |from: usize| {
        stops[from..]
            .iter()
            .take_while(|s| s.0 == 1.0)
            .map(|s| stop(1.0, s.1))
            .collect::<Vec<_>>()
    };
    if k == 0 && first_pos >= 1.0 {
        let mut out = vec![stop(0.0, first_color), stop(1.0, first_color)];
        out.extend(at_end(0));
        out.dedup();
        return out;
    }
    let at =
        |lo: (f32, Color), hi: (f32, Color), x: f32| mix(lo.1, hi.1, (x - lo.0) / (hi.0 - lo.0));
    let mut out = Vec::with_capacity(stops.len() + 2);
    if k > 0 {
        out.push(stop(0.0, at(stops[k - 1], stops[k], 0.0)));
    }
    let j = stops.iter().position(|s| s.0 >= 1.0).unwrap_or(stops.len());
    out.extend(
        stops[k..j]
            .iter()
            .filter(|s| s.0 > 0.0 && s.0 < 1.0)
            .map(|s| stop(s.0, s.1)),
    );
    if j < stops.len() && j > 0 {
        out.push(stop(1.0, at(stops[j - 1], stops[j], 1.0)));
        out.extend(at_end(j));
    }
    out.dedup();
    out
}

/// The geometry of a [`crate::DisplayItem::Gradient`] tile, in the units of the tile's
/// coordinate space (CSS px).
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum GradientShape {
    /// The shader's gradient line: stop offset `0.0` at `start`, `1.0` at `end`.
    Linear { start: Point, end: Point },
    /// An ellipse around `center` with radii `rx` and `ry` (positive, finite): offset `1.0` is
    /// the ellipse.
    Radial { center: Point, rx: f32, ry: f32 },
    /// Angles around `center`, clockwise from "up" rotated by `from` degrees: a full turn is
    /// `period` stop-offset units (`1.0` unless repeating).
    Conic {
        center: Point,
        from: f32,
        period: f32,
    },
}

impl GradientShape {
    /// The same shape moved by `(dx, dy)`.
    pub(crate) fn translated(self, dx: f32, dy: f32) -> GradientShape {
        let p = |q: Point| Point {
            x: q.x + dx,
            y: q.y + dy,
        };
        match self {
            GradientShape::Linear { start, end } => GradientShape::Linear {
                start: p(start),
                end: p(end),
            },
            GradientShape::Radial { center, rx, ry } => GradientShape::Radial {
                center: p(center),
                rx,
                ry,
            },
            GradientShape::Conic {
                center,
                from,
                period,
            } => GradientShape::Conic {
                center: p(center),
                from,
                period,
            },
        }
    }

    /// Whether every coordinate is finite (tiny-skia's rasterizer can panic on others).
    pub(crate) fn is_finite(&self) -> bool {
        match *self {
            GradientShape::Linear { start, end } => [start.x, start.y, end.x, end.y]
                .iter()
                .all(|v| v.is_finite()),
            GradientShape::Radial { center, rx, ry } => {
                [center.x, center.y, rx, ry].iter().all(|v| v.is_finite())
            }
            GradientShape::Conic {
                center,
                from,
                period,
            } => [center.x, center.y, from, period]
                .iter()
                .all(|v| v.is_finite()),
        }
    }
}

/// A gradient resolved for a box: geometry relative to the box's top-left corner and the
/// stops. For linear and radial gradients `repeat` says the shader repeats the unit interval
/// (the stops are one period); conic gradients carry their period in the shape.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Resolved {
    pub shape: GradientShape,
    pub repeat: bool,
    pub stops: Vec<ColorStop>,
}

/// A repeating gradient whose period is shorter than this many px is painted as its average
/// colour (CSS Images 3 §3.5.1 does the same for a zero period; finer patterns only alias).
const MIN_PERIOD_PX: f32 = 0.01;
/// The same for a conic gradient, in turns.
const MIN_PERIOD_TURNS: f32 = 1e-4;
/// Radii and the centre are clamped to this many px.
const MAX_COORD: f32 = 1e7;
/// The radius that stands in for zero (CSS Images 3 §3.2.3 asks for "an arbitrary very small
/// number").
const TINY_RADIUS: f32 = 1e-3;

/// The colour at position `x` of `stops` (non-decreasing positions), at a hard stop the colour
/// after it (`after`) or before it.
fn colour_at(stops: &[(f32, Color)], x: f32, after: bool) -> Color {
    let k = if after {
        stops.partition_point(|s| s.0 <= x)
    } else {
        stops.partition_point(|s| s.0 < x)
    };
    match (k.checked_sub(1).map(|i| stops[i]), stops.get(k)) {
        (None, Some(&(_, c))) | (Some((_, c)), None) => c,
        (Some(lo), Some(&hi)) => mix(lo.1, hi.1, (x - lo.0) / (hi.0 - lo.0)),
        (None, None) => Color::TRANSPARENT,
    }
}

/// The stops within `lo..=hi` with the ends interpolated, positions shifted by `shift`.
fn slice(stops: &[(f32, Color)], lo: f32, hi: f32, shift: f32) -> Vec<ColorStop> {
    let stop = |offset: f32, color: Color| ColorStop {
        offset: (offset + shift).clamp(0.0, 1.0),
        color,
    };
    let mut out = vec![stop(lo, colour_at(stops, lo, true))];
    out.extend(
        stops
            .iter()
            .filter(|s| s.0 > lo && s.0 < hi)
            .map(|s| stop(s.0, s.1)),
    );
    out.push(stop(hi, colour_at(stops, hi, false)));
    out
}

/// The mean of the stop colours in premultiplied sRGB.
fn average(fixed: &[Fixed]) -> Color {
    let n = fixed.len().max(1) as f32;
    let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for f in fixed {
        let al = f32::from(f.color.a) / 255.0;
        r += f32::from(f.color.r) * al;
        g += f32::from(f.color.g) * al;
        b += f32::from(f.color.b) * al;
        a += al;
    }
    if a <= 0.0 {
        return Color::TRANSPARENT;
    }
    let ch = |v: f32| (v / a).round().clamp(0.0, 255.0) as u8;
    Color {
        r: ch(r),
        g: ch(g),
        b: ch(b),
        a: (a / n * 255.0).round().clamp(0.0, 255.0) as u8,
    }
}

/// Stops for a gradient whose positions are fractions of a line of `length` units (`min_period`
/// is the shortest repeating period, in the same fractions). Returns the stops (positions in
/// `0..=1`), the period in line fractions (`1.0` unless repeating) and whether they repeat.
fn build_stops(
    items: &[GradientItem],
    length: f32,
    repeating: bool,
    min_period: f32,
) -> Option<(Vec<ColorStop>, f32, bool)> {
    let fixed = fix_stops(items, length);
    let (first, last) = (fixed.first()?, fixed.last()?);
    if !repeating {
        let stops = clip_to_unit(expand(&fixed));
        return (!stops.is_empty()).then_some((stops, 1.0, false));
    }
    let (p0, p1) = (first.pos, last.pos);
    let period = p1 - p0;
    if !(period.is_finite() && period >= min_period) {
        let c = average(&fixed);
        let stop = |offset| ColorStop { offset, color: c };
        return Some((vec![stop(0.0), stop(1.0)], 1.0, false));
    }
    // The pattern on a period-1 axis: q in [af, af + 1], rotated into 0..1 (the part past 1
    // wraps to the start).
    let (p0d, pd) = (f64::from(p0), f64::from(period));
    let base = (p0d / pd).floor();
    let af = (p0d / pd - base) as f32;
    let q: Vec<(f32, Color)> = expand(&fixed)
        .into_iter()
        .map(|(pos, c)| {
            let v = (f64::from(pos) / pd - base) as f32;
            (v.clamp(af, af + 1.0), c)
        })
        .collect();
    let mut stops = Vec::new();
    if af > 0.0 {
        stops.extend(slice(&q, 1.0, 1.0 + af, -1.0));
    }
    if af < 1.0 {
        stops.extend(slice(&q, af, 1.0, 0.0));
    }
    (!stops.is_empty()).then_some((stops, period, true))
}

fn sane(v: f32) -> f32 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(-MAX_COORD, MAX_COORD)
    }
}

fn center_of(c: GradientPoint, w: f32, h: f32) -> (f32, f32) {
    (
        sane(c.x_percent / 100.0 * w + c.x_px),
        sane(c.y_percent / 100.0 * h + c.y_px),
    )
}

/// The ending shape's radii for centre `(cx, cy)` in a `w` x `h` box (CSS Images 3 §3.2.2):
/// the keyword sizes, or the explicit ones (percentages of the box). A zero radius becomes a
/// tiny one.
fn radial_radii(size: RadialSize, cx: f32, cy: f32, w: f32, h: f32) -> (f32, f32) {
    let (dl, dr, dt, db) = (cx.abs(), (w - cx).abs(), cy.abs(), (h - cy).abs());
    let (near_x, near_y) = (dl.min(dr), dt.min(db));
    let (far_x, far_y) = (dl.max(dr), dt.max(db));
    let (rx, ry) = match size {
        RadialSize::Extent { circle, extent } => {
            let (sx, sy) = match extent {
                RadialExtent::ClosestSide | RadialExtent::ClosestCorner => (near_x, near_y),
                RadialExtent::FarthestSide | RadialExtent::FarthestCorner => (far_x, far_y),
            };
            let corner = matches!(
                extent,
                RadialExtent::ClosestCorner | RadialExtent::FarthestCorner
            );
            match (circle, corner) {
                (true, false) => {
                    let r = if extent == RadialExtent::ClosestSide {
                        sx.min(sy)
                    } else {
                        sx.max(sy)
                    };
                    (r, r)
                }
                (true, true) => {
                    let r = sx.hypot(sy);
                    (r, r)
                }
                // The corner ellipse keeps the side ellipse's aspect ratio and passes through
                // the corner (sx, sy), which scales both radii by sqrt 2.
                (false, true) => (sx * std::f32::consts::SQRT_2, sy * std::f32::consts::SQRT_2),
                (false, false) => (sx, sy),
            }
        }
        RadialSize::Circle(r) => (r, r),
        RadialSize::Ellipse(a, b) => {
            let len = |p: GradientPosition, of: f32| match p {
                GradientPosition::Px(px) => px,
                GradientPosition::Percent(pc) => pc / 100.0 * of,
            };
            (len(a, w), len(b, h))
        }
    };
    let fix = |r: f32| {
        if r.is_nan() {
            0.0
        } else {
            r.clamp(0.0, MAX_COORD)
        }
    };
    let (rx, ry) = (fix(rx), fix(ry));
    (rx.max(TINY_RADIUS), ry.max(TINY_RADIUS))
}

/// A gradient resolved for a `w` x `h` box (the gradient image; geometry relative to its
/// top-left corner). `None` when the box has no area.
pub(crate) fn resolve(g: &Gradient, w: f32, h: f32) -> Option<Resolved> {
    if !(w.is_finite() && w > 0.0 && h.is_finite() && h > 0.0) {
        return None;
    }
    let pt = |(x, y): (f32, f32)| Point { x, y };
    match g.kind {
        GradientKind::Linear(dir) => {
            let l = line(dir, w, h);
            if !(l.length.is_finite() && l.length > 0.0) {
                return None;
            }
            let (stops, period, repeat) =
                build_stops(&g.items, l.length, g.repeating, MIN_PERIOD_PX / l.length)?;
            let end = (
                l.start.0 + (l.end.0 - l.start.0) * period,
                l.start.1 + (l.end.1 - l.start.1) * period,
            );
            Some(Resolved {
                shape: GradientShape::Linear {
                    start: pt(l.start),
                    end: pt(end),
                },
                repeat,
                stops,
            })
        }
        GradientKind::Radial { size, center } => {
            let (cx, cy) = center_of(center, w, h);
            let (rx, ry) = radial_radii(size, cx, cy, w, h);
            let (stops, period, repeat) =
                build_stops(&g.items, rx, g.repeating, MIN_PERIOD_PX / rx)?;
            Some(Resolved {
                shape: GradientShape::Radial {
                    center: pt((cx, cy)),
                    rx: (rx * period).clamp(TINY_RADIUS, MAX_COORD),
                    ry: (ry * period).clamp(TINY_RADIUS, MAX_COORD),
                },
                repeat,
                stops,
            })
        }
        GradientKind::Conic { from, center } => {
            let (stops, period, _) = build_stops(&g.items, 1.0, g.repeating, MIN_PERIOD_TURNS)?;
            Some(Resolved {
                shape: GradientShape::Conic {
                    center: pt(center_of(center, w, h)),
                    from: if from.is_finite() { from % 360.0 } else { 0.0 },
                    period,
                },
                repeat: false,
                stops,
            })
        }
    }
}

/// The premultiplied pixel of a conic gradient at stop offset `u` in `0..1`: `stops` are
/// straight RGBA floats in non-decreasing offset order, interpolated linearly.
pub(crate) fn conic_pixel(stops: &[(f32, [f32; 4])], u: f32) -> tiny_skia::PremultipliedColorU8 {
    let k = stops.partition_point(|s| s.0 <= u);
    let rgba = match (k.checked_sub(1).map(|i| &stops[i]), stops.get(k)) {
        (None, Some(s)) | (Some(s), None) => s.1,
        (Some(a), Some(b)) => {
            let t = (u - a.0) / (b.0 - a.0);
            std::array::from_fn(|i| a.1[i] + (b.1[i] - a.1[i]) * t)
        }
        (None, None) => [0.0; 4],
    };
    let q = |v: f32| v.round().clamp(0.0, 255.0) as u8;
    tiny_skia::ColorU8::from_rgba(q(rgba[0]), q(rgba[1]), q(rgba[2]), q(rgba[3])).premultiply()
}

#[cfg(test)]
mod tests {
    use super::*;
    use GradientPosition::{Percent, Px};

    const RED: Color = Color::rgb(255, 0, 0);
    const BLUE: Color = Color::rgb(0, 0, 255);
    const BLACK: Color = Color::BLACK;
    const WHITE: Color = Color::WHITE;

    fn s(color: Color, position: Option<GradientPosition>) -> GradientItem {
        GradientItem::Stop { color, position }
    }

    fn positions(items: &[GradientItem], length: f32) -> Vec<f32> {
        fix_stops(items, length).iter().map(|f| f.pos).collect()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    #[test]
    fn fixup_defaults_and_even_spacing() {
        // First 0, last 1, the rest evenly spread.
        let p = positions(
            &[s(RED, None), s(RED, None), s(RED, None), s(BLUE, None)],
            100.0,
        );
        assert!(
            p.iter()
                .zip([0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0])
                .all(|(a, b)| close(*a, b))
        );
        // An evenly spread run between positioned stops.
        let p = positions(
            &[
                s(RED, Some(Percent(10.0))),
                s(RED, None),
                s(RED, None),
                s(BLUE, Some(Px(50.0))),
            ],
            100.0,
        );
        assert!(
            p.iter()
                .zip([0.1, 0.2333333, 0.3666667, 0.5])
                .all(|(a, b)| close(*a, b))
        );
        // Lengths are fractions of the line.
        let p = positions(&[s(RED, Some(Px(25.0))), s(BLUE, Some(Px(75.0)))], 200.0);
        assert_eq!(p, [0.125, 0.375]);
    }

    #[test]
    fn fixup_clamps_to_non_decreasing() {
        let p = positions(
            &[
                s(RED, Some(Percent(60.0))),
                s(RED, Some(Percent(20.0))),
                s(RED, None),
                s(BLUE, Some(Percent(10.0))),
            ],
            100.0,
        );
        assert_eq!(p, [0.6, 0.6, 0.6, 0.6]);
        // A hard stop: two stops at one position are kept.
        let p = positions(
            &[
                s(RED, None),
                s(RED, Some(Percent(50.0))),
                s(BLUE, Some(Percent(50.0))),
                s(BLUE, None),
            ],
            100.0,
        );
        assert_eq!(p, [0.0, 0.5, 0.5, 1.0]);
    }

    #[test]
    fn fixup_stops_outside_the_line_and_negative_positions() {
        let p = positions(
            &[s(RED, Some(Percent(-50.0))), s(BLUE, Some(Percent(150.0)))],
            100.0,
        );
        assert_eq!(p, [-0.5, 1.5]);
        // Unpositioned stops between positions that go backwards sit at the clamped value.
        let p = positions(
            &[s(RED, None), s(RED, Some(Percent(-10.0))), s(BLUE, None)],
            100.0,
        );
        assert_eq!(p, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn hints_are_clamped_between_their_stops() {
        let items = [
            s(BLACK, Some(Percent(20.0))),
            GradientItem::Hint(Percent(5.0)),
            s(WHITE, Some(Percent(60.0))),
        ];
        assert_eq!(fix_stops(&items, 10.0)[1].hint, Some(0.2));
        let items = [
            s(BLACK, Some(Percent(20.0))),
            GradientItem::Hint(Percent(90.0)),
            s(WHITE, Some(Percent(60.0))),
        ];
        assert_eq!(fix_stops(&items, 10.0)[1].hint, Some(0.6));
    }

    #[test]
    fn line_for_angles() {
        let l = line(GradientDirection::Angle(180.0), 100.0, 50.0);
        assert!(close(l.length, 50.0));
        assert!(close(l.start.0, 50.0) && close(l.start.1, 0.0));
        assert!(close(l.end.0, 50.0) && close(l.end.1, 50.0));
        let l = line(GradientDirection::Angle(90.0), 100.0, 50.0);
        assert!(close(l.length, 100.0));
        assert!(close(l.start.0, 0.0) && close(l.start.1, 25.0));
        assert!(close(l.end.0, 100.0) && close(l.end.1, 25.0));
        // 45deg on a square: |W sin A| + |H cos A| = W * sqrt(2); corners are 0% and 100%.
        let l = line(GradientDirection::Angle(45.0), 100.0, 100.0);
        assert!((l.length - 141.42136).abs() < 1e-3);
        assert!(close(l.start.0, 0.0) && close(l.start.1, 100.0));
        assert!(close(l.end.0, 100.0) && close(l.end.1, 0.0));
        let l = line(GradientDirection::Angle(0.0), 100.0, 50.0);
        assert!(close(l.length, 50.0) && close(l.start.1, 50.0) && close(l.end.1, 0.0));
    }

    #[test]
    fn magic_corners_put_the_midline_through_the_other_corners() {
        // `to top right` of a 200x100 box: the 50% line runs from the top-left to the
        // bottom-right corner, and the corners themselves are at 0% and 100%.
        let l = line(
            GradientDirection::Corner {
                right: true,
                bottom: false,
            },
            200.0,
            100.0,
        );
        let (dx, dy) = (l.end.0 - l.start.0, l.end.1 - l.start.1);
        let along = |p: (f32, f32)| {
            ((p.0 - l.start.0) * dx + (p.1 - l.start.1) * dy) / (l.length * l.length)
        };
        assert!(close(along((0.0, 0.0)), 0.5));
        assert!(close(along((200.0, 100.0)), 0.5));
        assert!(close(along((0.0, 100.0)), 0.0));
        assert!(close(along((200.0, 0.0)), 1.0));
        // Every corner combination.
        for (right, bottom) in [(true, true), (false, true), (false, false)] {
            let l = line(GradientDirection::Corner { right, bottom }, 120.0, 80.0);
            let (dx, dy) = (l.end.0 - l.start.0, l.end.1 - l.start.1);
            let along = |p: (f32, f32)| {
                ((p.0 - l.start.0) * dx + (p.1 - l.start.1) * dy) / (l.length * l.length)
            };
            let target = (
                if right { 120.0 } else { 0.0 },
                if bottom { 80.0 } else { 0.0 },
            );
            let origin = (120.0 - target.0, 80.0 - target.1);
            assert!(close(along(target), 1.0), "{right} {bottom}");
            assert!(close(along(origin), 0.0), "{right} {bottom}");
        }
    }

    #[test]
    fn premultiplied_interpolation_from_transparent() {
        // transparent -> blue stays blue and only the alpha ramps (straight interpolation would
        // pass through grey).
        let m = mix(Color::TRANSPARENT, BLUE, 0.5);
        assert_eq!((m.r, m.g, m.b), (0, 0, 255));
        assert!((i32::from(m.a) - 128).abs() <= 1);
        // Equal alpha mixes straight.
        let m = mix(RED, BLUE, 0.5);
        assert_eq!((m.r, m.g, m.b, m.a), (128, 0, 128, 255));
        assert_eq!(
            mix(Color::TRANSPARENT, Color::TRANSPARENT, 0.5),
            Color::TRANSPARENT
        );
    }

    fn sample(stops: &[ColorStop], x: f32) -> Color {
        let mut prev = stops[0];
        if x <= prev.offset {
            return prev.color;
        }
        for &s in &stops[1..] {
            if x <= s.offset {
                return if s.offset == prev.offset {
                    s.color
                } else {
                    mix(
                        prev.color,
                        s.color,
                        (x - prev.offset) / (s.offset - prev.offset),
                    )
                };
            }
            prev = s;
        }
        prev.color
    }

    fn grad(items: Vec<GradientItem>) -> Gradient {
        Gradient {
            kind: GradientKind::Linear(GradientDirection::Angle(90.0)),
            repeating: false,
            items,
        }
    }

    /// The old shape of `resolve` for the linear tests: the gradient line and the stops.
    fn resolve_lin(g: &Gradient, w: f32, h: f32) -> Option<(Line, Vec<ColorStop>)> {
        let r = resolve(g, w, h)?;
        let GradientShape::Linear { start, end } = r.shape else {
            return None;
        };
        let length = (end.x - start.x).hypot(end.y - start.y);
        Some((
            Line {
                start: (start.x, start.y),
                end: (end.x, end.y),
                length,
            },
            r.stops,
        ))
    }

    #[test]
    fn resolve_plain_two_stop_gradient() {
        let (l, stops) =
            resolve_lin(&grad(vec![s(RED, None), s(BLUE, None)]), 100.0, 10.0).unwrap();
        assert!(close(l.length, 100.0));
        assert_eq!(
            stops,
            vec![
                ColorStop {
                    offset: 0.0,
                    color: RED
                },
                ColorStop {
                    offset: 1.0,
                    color: BLUE
                }
            ]
        );
    }

    #[test]
    fn resolve_clips_stops_to_the_line() {
        // Stops at -50% and 150%: at 0% and 100% the colour is a quarter and three quarters.
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(BLACK, Some(Percent(-50.0))),
                s(WHITE, Some(Percent(150.0))),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        assert_eq!(stops.len(), 2);
        assert_eq!((stops[0].offset, stops[1].offset), (0.0, 1.0));
        assert_eq!(stops[0].color.r, 64);
        assert_eq!(stops[1].color.r, 191);
        // Everything beyond the end is the first colour.
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(RED, Some(Percent(120.0))),
                s(BLUE, Some(Percent(150.0))),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        assert!(stops.iter().all(|s| s.color == RED));
        // Everything before the start is the last colour.
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(RED, Some(Percent(-50.0))),
                s(BLUE, Some(Percent(-10.0))),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        assert!(stops.iter().all(|s| s.color == BLUE));
        // A hard stop exactly on the ends survives.
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(RED, Some(Percent(0.0))),
                s(BLUE, Some(Percent(0.0))),
                s(RED, Some(Percent(100.0))),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        // The hard stop at 0% means blue from the start.
        assert_eq!(sample(&stops, 0.0), BLUE);
        assert_eq!(stops[0].color, BLUE);
    }

    #[test]
    fn resolve_hard_stop_and_alpha_ramp() {
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(RED, None),
                s(RED, Some(Percent(50.0))),
                s(BLUE, Some(Percent(50.0))),
                s(BLUE, None),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        assert_eq!(sample(&stops, 0.49), RED);
        assert_eq!(sample(&stops, 0.51), BLUE);
        let (_, stops) = resolve_lin(
            &grad(vec![s(Color::TRANSPARENT, None), s(BLUE, None)]),
            100.0,
            10.0,
        )
        .unwrap();
        let mid = sample(&stops, 0.5);
        assert_eq!((mid.r, mid.g, mid.b), (0, 0, 255));
        assert!((i32::from(mid.a) - 128).abs() <= 2);
    }

    #[test]
    fn hard_stops_at_the_end_pad_with_the_colour_after_them() {
        const GREEN: Color = Color::rgb(0, 255, 0);
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(RED, None),
                s(BLUE, Some(Percent(100.0))),
                s(GREEN, Some(Percent(100.0))),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        // Blue up to the end, then green beyond it.
        assert!(sample(&stops, 0.99).b > 240);
        assert_eq!(stops.last().unwrap().color, GREEN);
        assert_eq!(stops.last().unwrap().offset, 1.0);
        // The first stop already at the end: the first colour inside, the last one beyond.
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(RED, Some(Percent(100.0))),
                s(GREEN, Some(Percent(100.0))),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        assert_eq!(stops.first().unwrap().color, RED);
        assert_eq!(stops.last().unwrap().color, GREEN);
        // Further stops beyond the end change nothing.
        let (_, stops) = resolve_lin(
            &grad(vec![s(RED, None), s(BLUE, Some(Percent(150.0)))]),
            100.0,
            10.0,
        )
        .unwrap();
        assert_eq!(stops.last().unwrap().offset, 1.0);
    }

    #[test]
    fn resolve_transition_hint() {
        // The colour at the hint is the midpoint between the stops.
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(BLACK, None),
                GradientItem::Hint(Percent(25.0)),
                s(WHITE, None),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        let at_hint = sample(&stops, 0.25);
        assert!((i32::from(at_hint.r) - 128).abs() <= 3, "{at_hint:?}");
        assert!(sample(&stops, 0.1).r < sample(&stops, 0.4).r);
        // Hint on the first stop: an immediate jump; hint on the last: held until the end.
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(BLACK, None),
                GradientItem::Hint(Percent(0.0)),
                s(WHITE, None),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        assert_eq!(sample(&stops, 0.01), WHITE);
        let (_, stops) = resolve_lin(
            &grad(vec![
                s(BLACK, None),
                GradientItem::Hint(Percent(100.0)),
                s(WHITE, None),
            ]),
            100.0,
            10.0,
        )
        .unwrap();
        assert_eq!(sample(&stops, 0.99), BLACK);
    }

    #[test]
    fn degenerate_boxes_have_no_gradient() {
        let g = grad(vec![s(RED, None), s(BLUE, None)]);
        assert!(resolve_lin(&g, 0.0, 10.0).is_none());
        assert!(resolve_lin(&g, 10.0, f32::NAN).is_none());
        assert!(resolve_lin(&g, f32::INFINITY, 10.0).is_none());
    }

    #[test]
    fn offsets_stay_sorted_and_in_range() {
        let g = grad(vec![
            s(RED, Some(Percent(-30.0))),
            s(Color::TRANSPARENT, Some(Percent(40.0))),
            GradientItem::Hint(Percent(60.0)),
            s(BLUE, Some(Percent(90.0))),
            s(RED, Some(Percent(500.0))),
        ]);
        let (_, stops) = resolve_lin(&g, 77.0, 33.0).unwrap();
        assert!(stops.windows(2).all(|w| w[0].offset <= w[1].offset));
        assert!(stops.iter().all(|s| (0.0..=1.0).contains(&s.offset)));
    }
}
