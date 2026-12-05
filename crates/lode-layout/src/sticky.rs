//! `position: sticky` (CSS Positioned Layout 3 §3.4).
//!
//! Layout places a sticky box in flow like a `relative` box without an offset. The offset
//! depends on the scroll position, so it is applied afterwards, to a copy of the tree, by
//! [`apply_sticky`]: the painter and the hit test then work on ordinary geometry and cannot
//! disagree. Boxes are visited outermost first, so a sticky box inside another sticky box (or
//! inside a box one moved) starts from its final containing block.
//!
//! The scrollport of a box is the padding box of its nearest ancestor with `overflow` of
//! `hidden`, `scroll` or `auto` (such a box never scrolls here, so its scroll offset is zero),
//! else the viewport at the given scroll offset. Only block-level boxes move (like `relative`,
//! an `inline-block` or an inline element does not). The containing block is the content box
//! of the parent box.

use lode_css::{LengthPercentageAuto, Overflow, Position};

use crate::block::resolve_inset;
use crate::text_system::finite;
use crate::{BoxKind, LayoutBox, LayoutTree, Point, Rect, translate};

/// The resolved `top`/`right`/`bottom`/`left` of a sticky box; `None` is `auto` (no constraint).
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub(crate) struct Insets {
    pub top: Option<f32>,
    pub right: Option<f32>,
    pub bottom: Option<f32>,
    pub left: Option<f32>,
}

/// One axis of the sticky offset. The `(start, end)` pairs are the box's border box, the
/// scrollport, the margin box and the containing block's content box. The box is pushed inside
/// the scrollport inset by `inset_start`/`inset_end`, the start inset winning when both cannot
/// hold (top, and left in `ltr`), and then limited so that its margin box stays inside the
/// containing block. The limit never moves the box against the direction a constraint pushes: a
/// box that overflows its containing block stays where it is. Non-finite inputs count as 0.
fn axis_offset(
    (start, end): (f32, f32),
    (port_start, port_end): (f32, f32),
    (inset_start, inset_end): (Option<f32>, Option<f32>),
    (m_start, m_end): (f32, f32),
    (cb_start, cb_end): (f32, f32),
) -> f32 {
    let mut off = 0.0f32;
    if let Some(e) = inset_end {
        let limit = finite(port_end) - finite(e);
        if end > limit {
            off = limit - end;
        }
    }
    if let Some(s) = inset_start {
        let limit = finite(port_start) + finite(s);
        if start + off < limit {
            off = limit - start;
        }
    }
    let lo = (cb_start - m_start).min(0.0);
    let hi = (cb_end - m_end).max(0.0);
    finite(off.clamp(lo, hi))
}

/// The `(dx, dy)` a sticky box with border box `border`, margin box `margin` and containing
/// block content box `cb` moves by for the scrollport `port` (all in document px).
pub(crate) fn sticky_offset(
    port: Rect,
    insets: Insets,
    border: Rect,
    margin: Rect,
    cb: Rect,
) -> (f32, f32) {
    let dx = axis_offset(
        (border.x, border.x + border.width),
        (port.x, port.x + port.width),
        (insets.left, insets.right),
        (margin.x, margin.x + margin.width),
        (cb.x, cb.x + cb.width),
    );
    let dy = axis_offset(
        (border.y, border.y + border.height),
        (port.y, port.y + port.height),
        (insets.top, insets.bottom),
        (margin.y, margin.y + margin.height),
        (cb.y, cb.y + cb.height),
    );
    (dx, dy)
}

fn insets_of(b: &LayoutBox, port: Rect) -> Insets {
    let i = &b.style.inset;
    let r = |v: LengthPercentageAuto, base: f32| resolve_inset(v, Some(base));
    Insets {
        top: r(i.top, port.height),
        right: r(i.right, port.width),
        bottom: r(i.bottom, port.height),
        left: r(i.left, port.width),
    }
}

fn is_sticky(b: &LayoutBox) -> bool {
    b.style.position == Position::Sticky && b.kind != BoxKind::InlineBlock
}

/// Whether the tree has a `position: sticky` box that [`apply_sticky`] can move.
pub fn has_sticky(tree: &LayoutTree) -> bool {
    let mut stack: Vec<&LayoutBox> = tree.root.iter().collect();
    while let Some(b) = stack.pop() {
        if is_sticky(b) {
            return true;
        }
        stack.extend(b.children.iter());
        stack.extend(
            b.lines
                .iter()
                .flat_map(|l| l.atomics.iter().map(|a| &a.layout)),
        );
    }
    false
}

fn is_scroll_container(b: &LayoutBox) -> bool {
    let c = |o: Overflow| matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto);
    c(b.style.overflow_x) || c(b.style.overflow_y)
}

/// A copy of `tree` with every sticky box moved for the viewport scrolled to `scroll` (CSS px;
/// non-finite components count as 0). The document height is unchanged.
pub fn apply_sticky(tree: &LayoutTree, scroll: Point) -> LayoutTree {
    let mut out = tree.clone();
    let viewport = Rect {
        x: finite(scroll.x),
        y: finite(scroll.y),
        width: tree.viewport.width,
        height: tree.viewport.height,
    };
    // (box, containing block content box, scrollport)
    let mut stack: Vec<(&mut LayoutBox, Rect, Rect)> = Vec::new();
    if let Some(root) = out.root.as_mut() {
        stack.push((root, viewport, viewport));
    }
    while let Some((b, cb, port)) = stack.pop() {
        if is_sticky(b) {
            let d = &b.dimensions;
            let (dx, dy) =
                sticky_offset(port, insets_of(b, port), d.border_box(), d.margin_box(), cb);
            if dx != 0.0 || dy != 0.0 {
                translate(b, dx, dy);
            }
        }
        let content = b.dimensions.content;
        let port = if is_scroll_container(b) {
            b.dimensions.padding_box()
        } else {
            port
        };
        let LayoutBox {
            children, lines, ..
        } = b;
        for c in children.iter_mut() {
            stack.push((c, content, port));
        }
        for l in lines.iter_mut() {
            for a in &mut l.atomics {
                stack.push((&mut a.layout, content, port));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    /// A 100x20 box at `y` in a 0..500 containing block, scrollport at `scroll` (100 high).
    fn dy(insets: Insets, y: f32, scroll: f32) -> f32 {
        let b = r(0.0, y, 100.0, 20.0);
        let cb = r(0.0, 0.0, 100.0, 500.0);
        sticky_offset(r(0.0, scroll, 100.0, 100.0), insets, b, b, cb).1
    }

    #[test]
    fn top_sticks_after_scrolling_past() {
        let top = Insets {
            top: Some(10.0),
            ..Insets::default()
        };
        assert_eq!(dy(top, 50.0, 0.0), 0.0);
        assert_eq!(dy(top, 50.0, 40.0), 0.0);
        assert_eq!(dy(top, 50.0, 100.0), 60.0);
        // A positive inset at the very top pushes the box down even unscrolled.
        assert_eq!(dy(top, 0.0, 0.0), 10.0);
    }

    #[test]
    fn bottom_sticks_while_below_the_scrollport() {
        let bottom = Insets {
            bottom: Some(5.0),
            ..Insets::default()
        };
        // Box bottom edge 270 vs view bottom 95 at scroll 0.
        assert_eq!(dy(bottom, 250.0, 0.0), 95.0 - 270.0);
        assert_eq!(dy(bottom, 250.0, 200.0), 0.0);
        assert_eq!(dy(bottom, 50.0, 0.0), 0.0);
    }

    #[test]
    fn both_edges_let_the_start_inset_win_when_overconstrained() {
        let both = Insets {
            top: Some(0.0),
            bottom: Some(0.0),
            ..Insets::default()
        };
        assert_eq!(dy(both, 30.0, 0.0), 0.0);
        let tall = r(0.0, 10.0, 100.0, 300.0);
        let cb = r(0.0, 0.0, 100.0, 1000.0);
        let off = sticky_offset(r(0.0, 50.0, 100.0, 100.0), both, tall, tall, cb);
        assert_eq!(off.1, 40.0);
    }

    #[test]
    fn auto_means_no_constraint() {
        assert_eq!(dy(Insets::default(), 50.0, 400.0), 0.0);
    }

    #[test]
    fn the_containing_block_limits_the_offset() {
        let top = Insets {
            top: Some(0.0),
            ..Insets::default()
        };
        let b = r(0.0, 50.0, 100.0, 20.0);
        let cb = r(0.0, 40.0, 100.0, 100.0); // ends at 140
        let off = |scroll| sticky_offset(r(0.0, scroll, 100.0, 100.0), top, b, b, cb).1;
        assert_eq!(off(60.0), 10.0);
        assert_eq!(off(1000.0), 140.0 - 70.0);
        // The margin box counts: a 5 px bottom margin stops it 5 px earlier.
        let m = r(0.0, 50.0, 100.0, 25.0);
        let port = r(0.0, 1000.0, 100.0, 100.0);
        assert_eq!(sticky_offset(port, top, b, m, cb).1, 140.0 - 75.0);
        // A box that overflows its containing block never moves backwards.
        let small = r(0.0, 40.0, 100.0, 10.0);
        assert_eq!(sticky_offset(port, top, b, b, small).1, 0.0);
    }

    #[test]
    fn horizontal_axis_works_like_the_vertical_one() {
        let left = Insets {
            left: Some(8.0),
            ..Insets::default()
        };
        let b = r(20.0, 0.0, 50.0, 10.0);
        let cb = r(0.0, 0.0, 400.0, 10.0);
        let dx = |sx| sticky_offset(r(sx, 0.0, 100.0, 100.0), left, b, b, cb).0;
        assert_eq!(dx(0.0), 0.0);
        assert_eq!(dx(100.0), 88.0);
        let right = Insets {
            right: Some(0.0),
            ..Insets::default()
        };
        let off = sticky_offset(r(0.0, 0.0, 60.0, 100.0), right, b, b, cb).0;
        assert_eq!(off, -10.0);
        // The containing block (starting at 0, box at 20) limits it to -20.
        assert_eq!(
            sticky_offset(r(0.0, 0.0, 10.0, 100.0), right, b, b, cb).0,
            -20.0
        );
    }

    #[test]
    fn nan_and_huge_values_stay_finite() {
        let b = r(0.0, 50.0, 100.0, 20.0);
        let cb = r(0.0, 0.0, 100.0, 500.0);
        for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30] {
            let i = Insets {
                top: Some(v),
                bottom: Some(v),
                left: Some(v),
                right: Some(v),
            };
            for port in [r(0.0, 0.0, 100.0, 100.0), r(v, v, v, v)] {
                let (dx, dy) = sticky_offset(port, i, b, b, cb);
                assert!(dx.is_finite() && dy.is_finite(), "{v}");
            }
        }
    }
}
