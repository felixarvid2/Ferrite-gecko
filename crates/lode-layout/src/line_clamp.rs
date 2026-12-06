//! `line-clamp` and `-webkit-line-clamp` (CSS Overflow 4 §3): a block container shows at most N
//! lines, counted over the lines of its own inline content and of its in-flow block-level
//! descendants in document order. The lines after line N and every box after it are dropped (they
//! take no space and paint nothing), the content ends at the bottom of line N, and line N ends in
//! an ellipsis (U+2026, put on it by the `text-overflow` machinery, see [`crate::ellipsis`]).
//!
//! The clamp runs on the laid-out content of the clamping block (see
//! `BlockLayout::close_block`), so it needs no second layout. Boxes cut through lose their bottom
//! padding, border and margin (as `box-decoration-break: slice`) and end at line N.
//!
//! Not done: `line-clamp: auto` and the block-ellipsis forms, lines inside tables, flex or grid
//! containers, inline-blocks and floats (they count as no lines and are kept whole when they
//! come before line N), the legacy flex-like layout of `display: -webkit-box`.

use lode_css::{ComputedStyle, Direction, Display, Float, Position};
use lode_dom::NodeId;

use crate::ellipsis::{Ellipsis, apply_ellipsis};
use crate::text_system::{TextSystem, finite, non_negative};
use crate::{BoxKind, LayoutBox, LineBox};

/// Where the content of a clamped block ends.
pub(crate) struct Cut {
    /// Absolute y of the bottom of line N.
    pub(crate) bottom: f32,
    /// Absolute y of the baseline of line N.
    pub(crate) baseline: f32,
}

/// Whether the lines of `b` count towards the clamp of an ancestor: an in-flow block container.
fn counts(b: &LayoutBox) -> bool {
    let block = match b.kind {
        // The style of an anonymous block is its parent's, whatever `display` that has.
        BoxKind::AnonymousBlock => true,
        BoxKind::Block => matches!(
            b.style.display,
            Display::Block | Display::FlowRoot | Display::ListItem
        ),
        BoxKind::InlineBlock => false,
    };
    block && b.style.float == Float::None && !out_of_flow(b)
}

fn out_of_flow(b: &LayoutBox) -> bool {
    matches!(b.style.position, Position::Absolute | Position::Fixed)
}

/// The lines in `children` / `lines`, counting stops once `limit` is passed.
fn count(children: &[LayoutBox], lines: &[LineBox], limit: usize) -> usize {
    let mut n = lines.len();
    for c in children {
        if n > limit {
            break;
        }
        if counts(c) {
            n += count(&c.children, &c.lines, limit - n.min(limit));
        }
    }
    n
}

/// Clamps the content (`children`, `lines`) of the block with `style` (and element `node`) to
/// `n` lines. `None` (nothing changed) when it has at most `n` lines.
pub(crate) fn clamp<T: TextSystem>(
    text: &T,
    (style, node): (&ComputedStyle, Option<NodeId>),
    children: &mut Vec<LayoutBox>,
    lines: &mut Vec<LineBox>,
    n: u32,
) -> Option<Cut> {
    let n = n as usize;
    if count(children, lines, n) <= n {
        return None;
    }
    let mut remaining = n;
    trim(text, (style, node), children, lines, &mut remaining)
}

fn trim<T: TextSystem>(
    text: &T,
    (style, node): (&ComputedStyle, Option<NodeId>),
    children: &mut Vec<LayoutBox>,
    lines: &mut Vec<LineBox>,
    remaining: &mut usize,
) -> Option<Cut> {
    if !lines.is_empty() {
        if lines.len() < *remaining {
            *remaining -= lines.len();
            return None;
        }
        lines.truncate(*remaining);
        let last = lines.last_mut()?;
        let cx = Ellipsis {
            text,
            style,
            rtl: style.direction == Direction::Rtl,
            force: true,
            fallback: node,
        };
        let line = (last.rect.x, last.rect.width, last.baseline);
        apply_ellipsis(
            &cx,
            line,
            &mut last.fragments,
            &mut last.atomics,
            &mut last.inline_boxes,
        );
        return Some(Cut {
            bottom: finite(last.rect.y + last.rect.height),
            baseline: last.baseline,
        });
    }
    for i in 0..children.len() {
        if !counts(&children[i]) {
            continue;
        }
        let LayoutBox {
            style,
            node,
            children: cc,
            lines: cl,
            dimensions,
            ..
        } = &mut children[i];
        let Some(cut) = trim(text, (style, *node), cc, cl, remaining) else {
            continue;
        };
        // The box ends at line N; what follows it is dropped (out-of-flow boxes stay).
        dimensions.content.height = non_negative(finite(cut.bottom - dimensions.content.y));
        dimensions.padding.bottom = 0.0;
        dimensions.border.bottom = 0.0;
        dimensions.margin.bottom = 0.0;
        let later = children.split_off(i + 1);
        children.extend(later.into_iter().filter(out_of_flow));
        return Some(cut);
    }
    None
}
