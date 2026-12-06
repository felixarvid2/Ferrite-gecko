//! `::first-line` (CSS Pseudo-Elements 4 §2.1, CSS 2.1 §5.12.1): the first formatted line of a
//! block container is styled by the `::first-line` rules.
//!
//! The styles come from the cascade ([`lode_css::StyledDocument::first_line`]): every text item
//! and inline element in a first-line context carries the style it has when it is on the first
//! line (see [`crate::box_gen::InlineItem`]). This module decides which block holds the first
//! line, in [`apply`]; the line breaking itself is in [`crate::inline`].
//!
//! - The first line is in the container itself when its content is inline, or else in its first
//!   in-flow block child that holds a line, recursively (CSS 2.1 §5.12.1: the first line of a
//!   nested block is the first line of the outer block too). The search enters plain blocks
//!   (`display: block`, and the anonymous block around a run of text) and skips floats and
//!   children without anything to put on a line (empty ones, white space only); a table, a flex
//!   or grid container, a list item, a `flow-root`, a block with its own generated box or any
//!   other box ends the search without a first line. Out-of-flow boxes are not in the lists. The
//!   first line of an `inline-block`, a table or a float is not the first line of the block that
//!   contains it, and the text inside such a box does not get the first-line style.
//! - When the block that holds the line has `::first-line` rules itself they win over those of
//!   the blocks around it (the nearest block with rules is used, as browsers do); the rules
//!   of an outer block apply to the line of the inner one, with the inner block's style as the
//!   parent. The first-line style of the block is read by the strut of the first line and by its
//!   background, see [`crate::box_gen::FirstLine`].
//! - The search visits at most [`MAX_WORK`] boxes and items per block with rules.

use lode_css::{Display, Float, StyledDocument, WhiteSpace};
use lode_dom::{Document, NodeData, NodeId};

use crate::BoxKind;
use crate::box_gen::{BoxContent, BoxNode, FirstLine, InlineItem};
use crate::whitespace::is_collapsible_ws;

/// Most boxes and inline items the search for the block of the first line looks at.
const MAX_WORK: usize = 100_000;

/// How the search for the block of the first line ended.
enum Outcome {
    /// The block was found.
    Done,
    /// There is no first line to style.
    Stop,
    /// Nothing that could hold the line was seen: look in the next sibling.
    Empty,
}

/// Marks the block that holds the first line of the block `el` with content `content` (see the
/// module docs), if `el` has `::first-line` rules. Returns the first-line style for `el`'s own
/// box when the line is in `el` itself; nested boxes are marked in place.
pub(crate) fn apply(
    doc: &Document,
    styles: &StyledDocument,
    el: NodeId,
    content: &mut BoxContent,
) -> Option<Box<FirstLine>> {
    if !styles.has_first_line(el) {
        return None;
    }
    let mut work = MAX_WORK;
    match content {
        BoxContent::Inline(items) => {
            if has_line_content(doc, items, &mut work) == Some(true) {
                make(styles, el)
            } else {
                None
            }
        }
        BoxContent::Blocks(blocks) => {
            search(doc, styles, el, blocks, &mut work);
            None
        }
    }
}

fn make(styles: &StyledDocument, el: NodeId) -> Option<Box<FirstLine>> {
    styles.first_line(el).map(|s| {
        Box::new(FirstLine {
            node: el,
            style: s.clone(),
        })
    })
}

/// Looks for the block of the first line among `blocks`, the children of the box of `cur`.
fn search(
    doc: &Document,
    styles: &StyledDocument,
    cur: NodeId,
    blocks: &mut [BoxNode],
    work: &mut usize,
) -> Outcome {
    for b in blocks {
        if *work == 0 {
            return Outcome::Stop;
        }
        *work -= 1;
        // A float is out of flow: it is not the block's first line.
        if b.style.float != Float::None {
            continue;
        }
        let plain = b.kind == BoxKind::AnonymousBlock
            || (b.kind == BoxKind::Block && b.style.display == Display::Block && b.node.is_some());
        if !plain {
            return Outcome::Stop;
        }
        // The nested block has rules of its own (or an inner one found its line already).
        if b.first_line.is_some() {
            return Outcome::Done;
        }
        let owner = b.node.unwrap_or(cur);
        match &mut b.content {
            BoxContent::Inline(items) => match has_line_content(doc, items, work) {
                Some(true) => {
                    b.first_line = make(styles, owner);
                    return if b.first_line.is_some() {
                        Outcome::Done
                    } else {
                        Outcome::Stop
                    };
                }
                Some(false) => {}
                None => return Outcome::Stop,
            },
            BoxContent::Blocks(inner) => match search(doc, styles, owner, inner, work) {
                Outcome::Empty => {}
                done => return done,
            },
        }
    }
    Outcome::Empty
}

/// Whether `items` put anything on a line: an atomic inline, a forced break or text other than
/// collapsible white space. `None` when the work budget ran out.
fn has_line_content(doc: &Document, items: &[InlineItem], work: &mut usize) -> Option<bool> {
    for item in items {
        if *work == 0 {
            return None;
        }
        *work -= 1;
        match item {
            InlineItem::Open(_) | InlineItem::Close => {}
            InlineItem::LineBreak | InlineItem::Atomic(_) => return Some(true),
            InlineItem::Text {
                node,
                style,
                generated,
                ..
            } => {
                let text: &str = match (generated, doc.data(*node)) {
                    (Some(g), _) => g,
                    (None, NodeData::Text(t)) => t,
                    _ => continue,
                };
                let collapses = matches!(
                    style.white_space,
                    WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine
                );
                let content = if collapses {
                    text.chars().any(|c| !is_collapsible_ws(c))
                } else {
                    !text.is_empty()
                };
                if content {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}
