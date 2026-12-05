//! `linear-gradient()` geometry and colour-stop resolution (CSS Images 3 §3.1.1, §3.4.3).
//!
//! The rasterizer's shader (tiny-skia) interpolates straight (non-premultiplied) colours between
//! stops. CSS interpolates legacy-syntax colours in premultiplied sRGB, so a segment whose end
//! colours differ in alpha is subdivided into [`ALPHA_STEPS`] pieces whose colours are the
//! premultiplied interpolation; the shader's linear interpolation between those is within about
//! one colour level of the exact result. A transition hint is subdivided into [`HINT_STEPS`]
//! pieces along its exponential curve. Resolved stops are clipped to the gradient line `0..=1`.

use lode_css::{Color, GradientDirection, GradientItem, GradientPosition, LinearGradient};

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
    if k == 0 && first_pos >= 1.0 {
        return vec![stop(0.0, first_color), stop(1.0, first_color)];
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
    }
    out
}

/// A gradient resolved for a `w` x `h` box: the line (relative to the box's top-left corner)
/// and the stops along it. `None` when the box has no area.
pub(crate) fn resolve(g: &LinearGradient, w: f32, h: f32) -> Option<(Line, Vec<ColorStop>)> {
    if !(w.is_finite() && w > 0.0 && h.is_finite() && h > 0.0) {
        return None;
    }
    let l = line(g.direction, w, h);
    if !(l.length.is_finite() && l.length > 0.0) {
        return None;
    }
    let stops = clip_to_unit(expand(&fix_stops(&g.items, l.length)));
    (!stops.is_empty()).then_some((l, stops))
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

    fn grad(items: Vec<GradientItem>) -> LinearGradient {
        LinearGradient {
            direction: GradientDirection::Angle(90.0),
            items,
        }
    }

    #[test]
    fn resolve_plain_two_stop_gradient() {
        let (l, stops) = resolve(&grad(vec![s(RED, None), s(BLUE, None)]), 100.0, 10.0).unwrap();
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
        let (_, stops) = resolve(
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
        let (_, stops) = resolve(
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
        let (_, stops) = resolve(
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
        let (_, stops) = resolve(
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
        let (_, stops) = resolve(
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
        let (_, stops) = resolve(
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
    fn resolve_transition_hint() {
        // The colour at the hint is the midpoint between the stops.
        let (_, stops) = resolve(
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
        let (_, stops) = resolve(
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
        let (_, stops) = resolve(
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
        assert!(resolve(&g, 0.0, 10.0).is_none());
        assert!(resolve(&g, 10.0, f32::NAN).is_none());
        assert!(resolve(&g, f32::INFINITY, 10.0).is_none());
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
        let (_, stops) = resolve(&g, 77.0, 33.0).unwrap();
        assert!(stops.windows(2).all(|w| w[0].offset <= w[1].offset));
        assert!(stops.iter().all(|s| (0.0..=1.0).contains(&s.offset)));
    }
}
