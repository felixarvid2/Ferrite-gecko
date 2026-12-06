//! Scroll containers (CSS Overflow 3 §2, §3): the scrollable overflow area of a box and the
//! content translation for a scroll offset.
//!
//! A box is a scroll container when `overflow-x` or `overflow-y` is `hidden`, `scroll` or `auto`
//! (`clip` and `visible` are not). Layout is done for scroll offset zero; [`scroll_containers`]
//! reports, per container, the padding box (the scrollport) and the scrollable overflow area,
//! and [`apply_scroll`] returns a copy of the tree with the content of each scrolled container
//! moved by its offset, so painting (inside the container's existing clip) and hit testing work
//! on ordinary geometry, like [`crate::apply_sticky`]. No scrollbars exist, so no gutter is
//! reserved and the scrollport is the whole padding box.
//!
//! The scrollable overflow area is the padding box united with the border boxes of the
//! descendants (text lines through their fragments and inline boxes), extended at the end edges
//! by the container's end padding when the content reaches past the padding box (as browsers
//! do). Content that overflows to the start (negative offsets) is not scrollable. A nested box
//! that clips on both axes contributes its border box only; boxes are not followed through
//! transforms (the untransformed box counts), and out-of-flow boxes count where layout put
//! them. Everything is iterative and linear in the size of the tree.

use std::collections::HashMap;

use lode_css::Overflow;
use lode_dom::NodeId;

use crate::text_system::finite;
use crate::{LayoutBox, LayoutTree, Rect, translate};

/// A box that scrolls (or could be scrolled by script): its geometry for scroll offset zero.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ScrollContainer {
    /// The generating element.
    pub node: NodeId,
    /// The padding box, in document px (the visible window onto the content).
    pub port: Rect,
    /// The scrollable overflow area, in document px; it contains `port`.
    pub area: Rect,
    /// `overflow-x` is `hidden`, `scroll` or `auto`: the box can be scrolled horizontally.
    pub scrolls_x: bool,
    /// `overflow-y` is `hidden`, `scroll` or `auto`.
    pub scrolls_y: bool,
    /// `overflow-x` is `scroll` or `auto`: user input (wheel, keys) may scroll horizontally.
    /// A `hidden` axis is scrollable by script only.
    pub user_x: bool,
    /// `overflow-y` is `scroll` or `auto`.
    pub user_y: bool,
}

impl ScrollContainer {
    /// The largest horizontal scroll offset (0 when the axis does not scroll or has no overflow).
    pub fn max_x(&self) -> f32 {
        if self.scrolls_x {
            finite((self.area.x + self.area.width - (self.port.x + self.port.width)).max(0.0))
        } else {
            0.0
        }
    }

    /// The largest vertical scroll offset.
    pub fn max_y(&self) -> f32 {
        if self.scrolls_y {
            finite((self.area.y + self.area.height - (self.port.y + self.port.height)).max(0.0))
        } else {
            0.0
        }
    }

    /// `(x, y)` clamped to `0..=max` on each axis; non-finite values count as 0.
    pub fn clamp(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (
            finite(x).clamp(0.0, self.max_x()),
            finite(y).clamp(0.0, self.max_y()),
        )
    }
}

fn scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Hidden | Overflow::Scroll | Overflow::Auto)
}

fn user_scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Scroll | Overflow::Auto)
}

fn is_container(b: &LayoutBox) -> bool {
    b.node.is_some() && (scrolls(b.style.overflow_x) || scrolls(b.style.overflow_y))
}

/// Grows `acc` (`(x0, y0, x1, y1)`) by `r`; empty and non-finite rects are ignored.
fn add(acc: &mut Option<(f32, f32, f32, f32)>, r: Rect) {
    if !(r.x.is_finite() && r.y.is_finite() && r.width.is_finite() && r.height.is_finite()) {
        return;
    }
    let (x1, y1) = (r.x + r.width, r.y + r.height);
    *acc = Some(match *acc {
        None => (r.x, r.y, x1, y1),
        Some((a, b, c, d)) => (a.min(r.x), b.min(r.y), c.max(x1), d.max(y1)),
    });
}

/// The union of the descendants' extents (see the module documentation).
fn content_extent(root: &LayoutBox) -> Option<(f32, f32, f32, f32)> {
    let mut acc = None;
    let mut stack: Vec<&LayoutBox> = vec![root];
    while let Some(b) = stack.pop() {
        for line in &b.lines {
            for f in &line.fragments {
                add(
                    &mut acc,
                    Rect {
                        x: f.origin.x,
                        y: line.rect.y,
                        width: f.width,
                        height: line.rect.height,
                    },
                );
            }
            for ib in &line.inline_boxes {
                add(&mut acc, ib.rect);
            }
            for a in &line.atomics {
                add(&mut acc, a.layout.dimensions.border_box());
                if !(a.layout.style.overflow_x.clips() && a.layout.style.overflow_y.clips()) {
                    stack.push(&a.layout);
                }
            }
        }
        for c in &b.children {
            add(&mut acc, c.dimensions.border_box());
            if !(c.style.overflow_x.clips() && c.style.overflow_y.clips()) {
                stack.push(c);
            }
        }
    }
    acc
}

fn container_of(b: &LayoutBox) -> Option<ScrollContainer> {
    let node = b.node?;
    if !is_container(b) {
        return None;
    }
    let d = &b.dimensions;
    let port = d.padding_box();
    let (mut x0, mut y0) = (port.x, port.y);
    let (mut x1, mut y1) = (port.x + port.width, port.y + port.height);
    if let Some((_, _, cx1, cy1)) = content_extent(b) {
        x1 = x1.max(cx1 + d.padding.right);
        y1 = y1.max(cy1 + d.padding.bottom);
    }
    x0 = finite(x0);
    y0 = finite(y0);
    Some(ScrollContainer {
        node,
        port,
        area: Rect {
            x: x0,
            y: y0,
            width: finite(x1 - x0),
            height: finite(y1 - y0),
        },
        scrolls_x: scrolls(b.style.overflow_x),
        scrolls_y: scrolls(b.style.overflow_y),
        user_x: user_scrolls(b.style.overflow_x),
        user_y: user_scrolls(b.style.overflow_y),
    })
}

/// Every scroll container of `tree` that has a generating element, in tree order (outer before
/// inner). Anonymous boxes cannot be scroll containers. The geometry is that of `tree`, which
/// must be the unscrolled layout.
pub fn scroll_containers(tree: &LayoutTree) -> Vec<ScrollContainer> {
    let mut out = Vec::new();
    let mut stack: Vec<&LayoutBox> = tree.root.iter().collect();
    while let Some(b) = stack.pop() {
        out.extend(container_of(b));
        stack.extend(
            b.lines
                .iter()
                .flat_map(|l| l.atomics.iter().map(|a| &a.layout)),
        );
        stack.extend(b.children.iter().rev());
    }
    out
}

/// A copy of `tree` with the content of every container in `offsets` moved up and left by its
/// offset (CSS px, used as given after clamping to `0..=max` of the container; unknown nodes
/// are ignored). The container's own box, border, background and clip stay where they are.
/// The document height is unchanged.
pub fn apply_scroll(tree: &LayoutTree, offsets: &HashMap<NodeId, (f32, f32)>) -> LayoutTree {
    let mut out = tree.clone();
    if offsets.is_empty() {
        return out;
    }
    let mut stack: Vec<&mut LayoutBox> = out.root.iter_mut().collect();
    while let Some(b) = stack.pop() {
        if let Some(node) = b.node
            && let Some(&off) = offsets.get(&node)
            && let Some(c) = container_of(b)
        {
            let (dx, dy) = c.clamp(off);
            if dx != 0.0 || dy != 0.0 {
                translate_contents(b, -dx, -dy);
            }
        }
        let LayoutBox {
            children, lines, ..
        } = b;
        stack.extend(children.iter_mut());
        for l in lines.iter_mut() {
            stack.extend(l.atomics.iter_mut().map(|a| &mut a.layout));
        }
    }
    out
}

/// Moves everything inside `b` but not `b` itself (its content rectangle and list marker stay).
fn translate_contents(b: &mut LayoutBox, dx: f32, dy: f32) {
    let (content, marker) = (b.dimensions.content, b.marker.take());
    translate(b, dx, dy);
    b.dimensions.content = content;
    b.marker = marker;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(port: Rect, area: Rect, x: bool, y: bool) -> ScrollContainer {
        ScrollContainer {
            node: lode_dom::Document::new().root(),
            port,
            area,
            scrolls_x: x,
            scrolls_y: y,
            user_x: x,
            user_y: y,
        }
    }

    fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn maximum_is_the_overflow_beyond_the_padding_box() {
        let c = container(
            r(10.0, 20.0, 100.0, 100.0),
            r(10.0, 20.0, 150.0, 300.0),
            true,
            true,
        );
        assert_eq!((c.max_x(), c.max_y()), (50.0, 200.0));
        assert_eq!(c.clamp((70.0, -3.0)), (50.0, 0.0));
        assert_eq!(c.clamp((f32::NAN, f32::INFINITY)), (0.0, 0.0));
        // An axis that does not scroll never moves.
        let c = container(
            r(0.0, 0.0, 10.0, 10.0),
            r(0.0, 0.0, 50.0, 50.0),
            false,
            true,
        );
        assert_eq!((c.max_x(), c.max_y()), (0.0, 40.0));
    }

    #[test]
    fn content_that_fits_or_starts_before_the_box_has_no_range() {
        let c = container(
            r(0.0, 0.0, 100.0, 100.0),
            r(0.0, 0.0, 100.0, 100.0),
            true,
            true,
        );
        assert_eq!((c.max_x(), c.max_y()), (0.0, 0.0));
        let c = container(
            r(0.0, 0.0, 100.0, 100.0),
            r(-50.0, -50.0, 100.0, 100.0),
            true,
            true,
        );
        assert_eq!((c.max_x(), c.max_y()), (0.0, 0.0));
    }
}
