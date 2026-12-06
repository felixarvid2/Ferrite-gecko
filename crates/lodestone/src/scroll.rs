//! Scroll containers (CSS Overflow 3): per-box scroll offsets, wheel and key scrolling with
//! scroll chaining, and scrolling a rectangle into view.
//!
//! A box with `overflow-x` or `overflow-y` of `hidden`, `scroll` or `auto` is a scroll
//! container ([`lode_layout::scroll_containers`]). Its offset lives in the page, keyed by the
//! generating element's [`lode_dom::NodeId`], is clamped to `0..=max` of the scrollable overflow
//! area (content extent minus the padding box) after every layout, survives restyles and
//! relayouts (a resize, a DOM edit) and is dropped with the page on navigation. The display list
//! and hit map are built from [`lode_layout::apply_scroll`], so what is painted is what is hit.
//!
//! - **Wheel** ([`crate::InputEvent::WheelAt`]): per axis, the innermost user-scrollable
//!   container (`overflow` of `auto` or `scroll`) among the ancestors-or-self of the element
//!   under the pointer that can still move in the direction of the delta takes the whole delta
//!   (clamped); if none can, the page scrolls (vertically). `overflow: hidden` boxes are never
//!   scrolled by the user. The DOM ancestor chain stands in for the containing-block chain, so
//!   an absolutely positioned box that escapes its DOM parent's clip still chains through that
//!   parent.
//! - **Keys**: ArrowUp/Down, PageUp/Down and Space scroll the innermost user-scrollable
//!   container that contains the focused element (page size = 90% of its height) and chain like
//!   the wheel; Home and End jump that container (no chaining). Without focus, or without such a
//!   container, the page scrolls.
//! - **Into view**: Tab focus scrolls the element into view with the least movement through all
//!   its scroll-container ancestors (hidden ones too, as `scrollIntoView` does) and then the
//!   page; a fragment navigation aligns the target to the top edge of each.
//! - No scrollbars are drawn and no gutter is reserved. Scrolled content is translated inside
//!   the container's existing clip; boxes are not followed through transforms.
//! - [`View::scroll_offset_of`] reads an offset and [`View::set_scroll_offset_of`] sets one
//!   programmatically (also for `overflow: hidden`), clamped.

use lode_dom::NodeId;
use lode_layout::Rect;

use crate::{NodeHandle, Page, View};

impl Page {
    /// Recomputes what depends on the layout: sticky flag, scroll containers, and the offsets
    /// (re-clamped; unknown boxes and zero offsets are dropped).
    pub(crate) fn refresh_scroll(&mut self) {
        self.has_sticky = lode_layout::has_sticky(&self.layout);
        self.scrollers = lode_layout::scroll_containers(&self.layout)
            .into_iter()
            .map(|c| (c.node, c))
            .collect();
        let scrollers = &self.scrollers;
        self.offsets.retain(|n, off| match scrollers.get(n) {
            Some(c) => {
                *off = c.clamp(*off);
                *off != (0.0, 0.0)
            }
            None => false,
        });
    }

    pub(crate) fn offset(&self, node: NodeId) -> (f32, f32) {
        self.offsets.get(&node).copied().unwrap_or((0.0, 0.0))
    }

    /// Sets the offset of `node` (clamped); returns the offset now in effect, `None` when `node`
    /// is not a scroll container. The caller rebuilds painting when it changed.
    pub(crate) fn set_offset(&mut self, node: NodeId, to: (f32, f32)) -> Option<(f32, f32)> {
        let c = self.scrollers.get(&node)?;
        let to = c.clamp(to);
        if to == (0.0, 0.0) {
            self.offsets.remove(&node);
        } else {
            self.offsets.insert(node, to);
        }
        Some(to)
    }

    /// The scroll containers among the ancestors-or-self of `node` (`strict`: ancestors only),
    /// innermost first.
    pub(crate) fn container_chain(&self, node: NodeId, strict: bool) -> Vec<NodeId> {
        let doc = &self.document;
        let mut out = Vec::new();
        let mut cur = if strict {
            doc.node(node).parent()
        } else {
            Some(node)
        };
        while let Some(n) = cur {
            if self.scrollers.contains_key(&n) {
                out.push(n);
            }
            cur = doc.node(n).parent();
        }
        out
    }
}

fn moves(off: f32, max: f32, delta: f32) -> bool {
    (delta > 0.0 && off < max) || (delta < 0.0 && off > 0.0)
}

impl View {
    /// Rebuilds painting after offsets changed and asks for a frame.
    fn offsets_changed(&mut self) {
        let scroll_y = self.scroll_y;
        if let Some(page) = self.page.as_mut() {
            page.rebuild_paint(scroll_y);
            self.counters.display_list_builds += 1;
        }
        self.invalidate_frame();
    }

    /// Scrolls, per axis, the first container of `chain` (innermost first) that is user
    /// scrollable on that axis and can move in the direction of the delta. Returns the part of
    /// `(dx, dy)` nobody took (a taken axis is 0).
    pub(crate) fn scroll_chain(&mut self, chain: &[NodeId], dx: f32, dy: f32) -> (f32, f32) {
        let Some(page) = self.page.as_mut() else {
            return (dx, dy);
        };
        let (mut rest_x, mut rest_y) = (dx, dy);
        let mut changed = false;
        for &n in chain {
            let Some(c) = page.scrollers.get(&n).copied() else {
                continue;
            };
            let (ox, oy) = page.offset(n);
            let mut to = (ox, oy);
            if rest_x != 0.0 && c.user_x && moves(ox, c.max_x(), rest_x) {
                to.0 = ox + rest_x;
                rest_x = 0.0;
            }
            if rest_y != 0.0 && c.user_y && moves(oy, c.max_y(), rest_y) {
                to.1 = oy + rest_y;
                rest_y = 0.0;
            }
            if to != (ox, oy) {
                page.set_offset(n, to);
                changed = true;
            }
            if rest_x == 0.0 && rest_y == 0.0 {
                break;
            }
        }
        if changed {
            self.offsets_changed();
        }
        (rest_x, rest_y)
    }

    /// `InputEvent::WheelAt`.
    pub(crate) fn wheel_at(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        if !(dx.is_finite() && dy.is_finite()) {
            return;
        }
        let chain = self
            .locate(x, y)
            .and_then(|(node, _, _)| self.page.as_ref().map(|p| p.container_chain(node, false)))
            .unwrap_or_default();
        let (_, rest_y) = self.scroll_chain(&chain, dx, dy);
        if rest_y != 0.0 {
            self.scroll_page_by(rest_y);
        }
    }

    /// The user-scrollable (vertically) containers around the focused element, innermost first;
    /// empty without focus.
    pub(crate) fn key_scroll_chain(&self) -> Vec<NodeId> {
        let Some(page) = self.page.as_ref() else {
            return Vec::new();
        };
        let Some(focus) = page.document.focus() else {
            return Vec::new();
        };
        let mut chain = page.container_chain(focus, false);
        chain.retain(|n| page.scrollers.get(n).is_some_and(|c| c.user_y));
        chain
    }

    /// The distance of a page-size key scroll for `chain`.
    pub(crate) fn key_page_px(&self, chain: &[NodeId]) -> f32 {
        let h = chain
            .first()
            .and_then(|n| self.page.as_ref()?.scrollers.get(n))
            .map_or(self.viewport.css_size().height, |c| c.port.height);
        h * 0.9
    }

    /// A key scroll by `dy`: through `chain` (see [`View::scroll_chain`]), then the page.
    pub(crate) fn key_scroll_by(&mut self, chain: &[NodeId], dy: f32) {
        let (_, rest) = self.scroll_chain(chain, 0.0, dy);
        if rest != 0.0 {
            self.scroll_page_by(rest);
        }
    }

    /// Home / End: the innermost container of `chain` jumps to its start or end (no chaining);
    /// without one the page does.
    pub(crate) fn key_scroll_edge(&mut self, chain: &[NodeId], end: bool) {
        let Some(&n) = chain.first() else {
            if end {
                self.scroll_page_by(self.document_height());
            } else {
                self.scroll_page_by(-self.scroll_y);
            }
            return;
        };
        let Some(page) = self.page.as_mut() else {
            return;
        };
        let Some(c) = page.scrollers.get(&n).copied() else {
            return;
        };
        let before = page.offset(n);
        page.set_offset(n, (before.0, if end { c.max_y() } else { 0.0 }));
        if page.offset(n) != before {
            self.offsets_changed();
        }
    }

    /// Scrolls the ancestors of `node` (all scroll containers around it, inner to outer) so that
    /// `rect`, its box in unscrolled layout coordinates, becomes visible in each: `top` aligns
    /// its top edge to the container's (a fragment target), otherwise the least movement is
    /// made (focus). Returns the rect where it now is in document coordinates, for the page to
    /// scroll to.
    pub(crate) fn reveal_in_containers(&mut self, node: NodeId, rect: Rect, top: bool) -> Rect {
        let Some(page) = self.page.as_mut() else {
            return rect;
        };
        let chain = page.container_chain(node, true);
        let offsets: Vec<(f32, f32)> = chain.iter().map(|&n| page.offset(n)).collect();
        let mut cur = rect;
        for o in &offsets {
            cur.x -= o.0;
            cur.y -= o.1;
        }
        let mut changed = false;
        for (i, &n) in chain.iter().enumerate() {
            let Some(c) = page.scrollers.get(&n).copied() else {
                continue;
            };
            // The container itself sits where the containers outside it have scrolled it to.
            let (mut px, mut py) = (c.port.x, c.port.y);
            for o in &offsets[i + 1..] {
                px -= o.0;
                py -= o.1;
            }
            let port = Rect {
                x: px,
                y: py,
                ..c.port
            };
            let ddx = if c.scrolls_x {
                delta(cur.x, cur.width, port.x, port.width, false)
            } else {
                0.0
            };
            let ddy = if c.scrolls_y {
                delta(cur.y, cur.height, port.y, port.height, top)
            } else {
                0.0
            };
            let old = page.offset(n);
            let new = page
                .set_offset(n, (old.0 + ddx, old.1 + ddy))
                .unwrap_or(old);
            cur.x -= new.0 - old.0;
            cur.y -= new.1 - old.1;
            changed |= new != old;
        }
        if changed {
            self.offsets_changed();
        }
        cur
    }

    /// The scroll offset `(x, y)` of the scroll container generated by `node`: `None` when it
    /// has no scroll container box (`overflow` other than `hidden`, `scroll` or `auto`, no box,
    /// or an unknown handle).
    pub fn scroll_offset_of(&self, node: NodeHandle) -> Option<(f32, f32)> {
        let page = self.page.as_ref()?;
        let id = page.document.id_at(node.index())?;
        page.scrollers.get(&id)?;
        Some(page.offset(id))
    }

    /// Scrolls the container generated by `node` to `(x, y)` (clamped to its scrollable
    /// overflow area; also for `overflow: hidden`, which the user cannot scroll). Returns the
    /// offset now in effect, `None` when `node` is not a scroll container.
    pub fn set_scroll_offset_of(&mut self, node: NodeHandle, x: f32, y: f32) -> Option<(f32, f32)> {
        let page = self.page.as_mut()?;
        let id = page.document.id_at(node.index())?;
        let before = page.offset(id);
        let now = page.set_offset(id, (x, y))?;
        if now != before {
            self.offsets_changed();
        }
        Some(now)
    }
}

/// The scroll distance that brings `[start, start + len)` into `[p_start, p_start + p_len)`:
/// the start edge aligned when `align_start`, else the nearest edge (a range longer than the
/// port is aligned to the start).
fn delta(start: f32, len: f32, p_start: f32, p_len: f32, align_start: bool) -> f32 {
    if align_start || start < p_start || len > p_len {
        start - p_start
    } else if start + len > p_start + p_len {
        start + len - (p_start + p_len)
    } else {
        0.0
    }
}
