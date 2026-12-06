//! The marks of form controls that paint themselves (HTML §15.5): a checkbox's box and check, a
//! radio button's ring and dot, the arrow of a `select`. They are built from the ordinary display
//! items (rounded rects, discs, rects), so they need no rasterizer support and are clipped,
//! faded and hit-tested like the rest of the box. Colours follow the common browser form
//! controls: a grey border, a white face, a blue accent when checked, grey when disabled.

use lode_css::Color;
use lode_layout::{BulletShape, ControlMark, Rect};

use crate::{CornerRadii, DisplayItem, Radius};

const BORDER: Color = rgb(118, 118, 118);
const FACE: Color = rgb(255, 255, 255);
const ACCENT: Color = rgb(0, 117, 255);
const BORDER_OFF: Color = rgb(190, 190, 190);
const FACE_OFF: Color = rgb(239, 239, 239);
const ACCENT_OFF: Color = rgb(160, 160, 160);
const ARROW: Color = rgb(0, 0, 0);
const ARROW_OFF: Color = rgb(138, 138, 138);

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

fn inset(r: Rect, d: f32) -> Rect {
    Rect {
        x: r.x + d,
        y: r.y + d,
        width: (r.width - 2.0 * d).max(0.0),
        height: (r.height - 2.0 * d).max(0.0),
    }
}

fn round(r: f32) -> CornerRadii {
    let q = Radius { x: r, y: r };
    CornerRadii {
        top_left: q,
        top_right: q,
        bottom_right: q,
        bottom_left: q,
    }
}

/// The items that draw `mark`, bottom to top, each with the rectangle it covers. A checkbox or
/// radio button is drawn in its content box `content` (so a border, padding or background that
/// an author gives it stay around the mark); the arrow of a select sits in the border box
/// `border`.
pub(crate) fn items(mark: ControlMark, border: Rect, content: Rect) -> Vec<(DisplayItem, Rect)> {
    let mut out = Vec::new();
    let rect = match mark {
        ControlMark::SelectArrow { .. } => border,
        _ => content,
    };
    if !(rect.width > 0.0 && rect.height > 0.0 && rect.width.is_finite() && rect.height.is_finite())
    {
        return out;
    }
    let mut rounded = |r: Rect, color: Color, radius: f32| {
        out.push((
            DisplayItem::RoundedRect {
                rect: r,
                color,
                radii: round(radius),
            },
            r,
        ));
    };
    match mark {
        ControlMark::Checkbox { checked, disabled } => {
            let (border, face, accent) = if disabled {
                (BORDER_OFF, FACE_OFF, ACCENT_OFF)
            } else {
                (BORDER, FACE, ACCENT)
            };
            if checked {
                rounded(rect, accent, 2.0);
            } else {
                rounded(rect, border, 2.0);
                rounded(inset(rect, 1.0), face, 1.0);
            }
            if checked {
                // A check mark made of small squares along two strokes, in a 13 x 13 grid scaled
                // to the box: (3, 6.5) to (5.5, 9.5) to (10, 3.5).
                let s = rect.width.min(rect.height) / 13.0;
                let t = 1.8 * s;
                let (ox, oy) = (
                    rect.x + (rect.width - 13.0 * s) / 2.0,
                    rect.y + (rect.height - 13.0 * s) / 2.0,
                );
                let mut dots = Vec::new();
                let stroke = |dots: &mut Vec<Rect>, a: (f32, f32), b: (f32, f32)| {
                    let n = 6;
                    for i in 0..=n {
                        let f = i as f32 / n as f32;
                        dots.push(Rect {
                            x: ox + (a.0 + (b.0 - a.0) * f) * s - t / 2.0,
                            y: oy + (a.1 + (b.1 - a.1) * f) * s - t / 2.0,
                            width: t,
                            height: t,
                        });
                    }
                };
                stroke(&mut dots, (3.2, 6.6), (5.5, 9.0));
                stroke(&mut dots, (5.5, 9.0), (9.8, 3.8));
                for d in dots {
                    out.push((
                        DisplayItem::SolidRect {
                            rect: d,
                            color: FACE,
                        },
                        d,
                    ));
                }
            }
        }
        ControlMark::Radio { checked, disabled } => {
            let (border, face, accent) = if disabled {
                (BORDER_OFF, FACE_OFF, ACCENT_OFF)
            } else {
                (BORDER, FACE, ACCENT)
            };
            let ring = if checked { accent } else { border };
            let mut disc = |r: Rect, color: Color| {
                out.push((
                    DisplayItem::Bullet {
                        shape: BulletShape::Disc,
                        rect: r,
                        color,
                    },
                    r,
                ));
            };
            disc(rect, ring);
            disc(inset(rect, 1.0), face);
            if checked {
                disc(inset(rect, rect.width.min(rect.height) * 0.27), accent);
            }
        }
        ControlMark::SelectArrow { disabled } => {
            let color = if disabled { ARROW_OFF } else { ARROW };
            // A down-pointing triangle of four rows, 8 px from the right edge.
            let cx = rect.x + rect.width - 11.0;
            let top = rect.y + rect.height / 2.0 - 2.0;
            for (i, w) in [8.0f32, 6.0, 4.0, 2.0].into_iter().enumerate() {
                let r = Rect {
                    x: cx - w / 2.0,
                    y: top + i as f32,
                    width: w,
                    height: 1.0,
                };
                out.push((DisplayItem::SolidRect { rect: r, color }, r));
            }
        }
    }
    out
}
