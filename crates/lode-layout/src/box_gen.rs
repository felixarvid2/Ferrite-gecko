//! Box generation: turns the styled DOM into a tree of block-level boxes, each
//! holding either block children or a flat list of inline items.
//!
//! - Elements without a computed style, and `display: none` elements, generate
//!   nothing (with their subtree). Comments, doctypes and other non-element,
//!   non-text nodes are ignored.
//! - `block` and `list-item` generate a block box; a `list-item` also carries its
//!   marker (see [`crate::list`]). The root element always generates a block box
//!   (it is blockified).
//! - Inline elements are flattened (their `opacity` is multiplied into the text items they
//!   contain): their text becomes inline items styled by the nearest element. An inline element
//!   that has a background, a border, horizontal padding or a horizontal margin is also bracketed
//!   by [`InlineItem::Open`] / [`InlineItem::Close`] markers (always balanced), which carry its
//!   style so that inline layout can reserve its start and end edges and emit one painted
//!   fragment per line (see [`crate::inline`]). Other inline elements emit no markers.
//! - `<br>` (with `display: inline`) becomes a forced line break.
//! - A flex container (`flex`, `inline-flex`; see [`crate::flex`]) generates a box whose content
//!   is the list of its flex items: each element child (blockified), and one anonymous block per
//!   contiguous run of text. `inline-flex` is atomic like `inline-block`.
//! - `inline-block` generates a block container (kind
//!   [`BoxKind::InlineBlock`]) that sits in the inline item list as one atomic
//!   item; its own contents are grouped like any block container's.
//! - Block-in-inline: a block nested in an inline element is hoisted to the
//!   enclosing block container, splitting the inline run around it. The element's markers then
//!   land in different inline runs: a `Close` without its `Open` is ignored and an `Open` without
//!   its `Close` ends with its run (the element is not re-opened after the block).
//! - A container with both block and inline children wraps each inline run in
//!   an anonymous block; runs that are only collapsible white space generate none.
//! - Element nesting deeper than [`MAX_DEPTH`] is not descended into, which keeps
//!   the recursive passes within a small, fixed stack budget.

use std::cell::Cell;

use lode_css::{
    ComputedStyle, Display, LengthPercentage, LengthPercentageAuto, StyledDocument, WhiteSpace,
};
use lode_dom::{Document, NodeData, NodeId};

use crate::BoxKind;
use crate::list::{ListCounter, MarkerSpec, marker_spec, parse_html_int};
use crate::whitespace::is_collapsible_ws;

/// Maximum element nesting depth that generates boxes; deeper content is dropped.
pub const MAX_DEPTH: usize = 256;

/// A block-level box before layout.
#[derive(Debug)]
pub(crate) struct BoxNode {
    pub kind: BoxKind,
    pub node: Option<NodeId>,
    /// Boxed: `ComputedStyle` is large (inline `calc()` data), and box generation recurses
    /// up to [`MAX_DEPTH`] levels, so values moved through those frames must stay small.
    pub style: Box<ComputedStyle>,
    pub content: BoxContent,
    /// The outside list marker of a `list-item`, if any.
    pub marker: Option<MarkerSpec>,
}

#[derive(Debug)]
pub(crate) enum BoxContent {
    Blocks(Vec<BoxNode>),
    Inline(Vec<InlineItem>),
}

/// One item of an inline formatting context.
#[derive(Debug)]
pub(crate) enum InlineItem {
    /// A text node; `style` carries the inherited properties of its nearest element (including
    /// the propagated text decorations) and, as `opacity`, the product of the opacities of the
    /// inline elements between the text and its block container.
    Text {
        node: NodeId,
        style: Box<ComputedStyle>,
    },
    /// The start of an inline element with its own box (background, border, padding or margin).
    Open(Box<OpenItem>),
    /// The end of the innermost open inline element.
    Close,
    /// A forced line break (`<br>`).
    LineBreak,
    /// An atomic inline-level box (`inline-block`).
    Atomic(Box<AtomicItem>),
}

/// An inline element whose own box is represented in the inline item list.
#[derive(Debug)]
pub(crate) struct OpenItem {
    pub node: NodeId,
    /// The element's own computed style (font, padding, border, margin, background).
    pub style: Box<ComputedStyle>,
    /// Product of the opacities of the element and the inline elements around it.
    pub alpha: f32,
}

/// An `inline-block` in an inline item list.
#[derive(Debug)]
pub(crate) struct AtomicItem {
    /// The box; its contents form a block formatting context.
    pub node: BoxNode,
    /// Soft wraps before and after the box are allowed (the surrounding
    /// inline content has `white-space: normal`).
    pub wrap: bool,
    /// Memoized min-/max-content widths of the box's content box, so that
    /// intrinsic sizing visits every box once however deeply they nest.
    pub intrinsic: Cell<Option<crate::intrinsic::Intrinsic>>,
}

enum Child {
    Inline(InlineItem),
    Block(BoxNode),
}

/// Builds the box of the root element, or `None` when it generates no box.
pub(crate) fn build_root(doc: &Document, styles: &StyledDocument) -> Option<BoxNode> {
    let root = doc.document_element()?;
    let style = styles.get(root)?;
    if style.display == Display::None {
        return None;
    }
    let builder = Builder { doc, styles };
    Some(builder.block(root, style, 1))
}

struct Builder<'a> {
    doc: &'a Document,
    styles: &'a StyledDocument,
}

impl Builder<'_> {
    fn block(&self, el: NodeId, style: &ComputedStyle, depth: usize) -> BoxNode {
        self.container(BoxKind::Block, el, style, depth)
    }

    fn container(&self, kind: BoxKind, el: NodeId, style: &ComputedStyle, depth: usize) -> BoxNode {
        if matches!(style.display, Display::Flex | Display::InlineFlex) {
            return self.flex_container(kind, el, style, depth);
        }
        let mut children = Vec::new();
        let mut counter = ListCounter::for_element(self.doc, self.styles, el);
        self.collect(el, style, 1.0, depth, &mut children, &mut counter);
        BoxNode {
            kind,
            node: Some(el),
            style: boxed_clone(style),
            content: group(children, style, self.doc),
            marker: None,
        }
    }

    /// A flex container (CSS Flexbox 1 §4): its in-flow children are the flex items, each
    /// blockified; every contiguous run of text becomes one anonymous item (a run of only
    /// collapsible white space generates none), `<br>` generates nothing.
    #[inline(never)]
    fn flex_container(
        &self,
        kind: BoxKind,
        el: NodeId,
        style: &ComputedStyle,
        depth: usize,
    ) -> BoxNode {
        let mut items = Vec::new();
        let mut counter = ListCounter::for_element(self.doc, self.styles, el);
        if depth < MAX_DEPTH {
            let mut run: Vec<InlineItem> = Vec::new();
            for c in self.doc.children(el) {
                match self.doc.data(c) {
                    NodeData::Text(_) => run.push(InlineItem::Text {
                        node: c,
                        style: boxed_text_style(style, 1.0),
                    }),
                    NodeData::Element(e) => {
                        let Some(cs) = self.styles.get(c) else {
                            continue;
                        };
                        if cs.display == Display::None
                            || (e.name == "br" && cs.display == Display::Inline)
                        {
                            continue;
                        }
                        flush_anonymous(&mut run, &mut items, style, self.doc);
                        items.push(self.flex_item(c, cs, &mut counter, depth + 1));
                    }
                    _ => {}
                }
            }
            flush_anonymous(&mut run, &mut items, style, self.doc);
        }
        BoxNode {
            kind,
            node: Some(el),
            style: boxed_clone(style),
            content: BoxContent::Blocks(items),
            marker: None,
        }
    }

    /// One element flex item: its `display` blockified (CSS Display 3 §2.7).
    #[inline(never)]
    fn flex_item(
        &self,
        c: NodeId,
        cs: &ComputedStyle,
        counter: &mut ListCounter,
        depth: usize,
    ) -> BoxNode {
        let mut item_style = boxed_clone(cs);
        item_style.display = match cs.display {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            d => d,
        };
        let mut b = self.container(BoxKind::Block, c, &item_style, depth);
        if cs.display == Display::ListItem {
            let value = match self.doc.data(c) {
                NodeData::Element(e) if e.name == "li" => e.attr("value").and_then(parse_html_int),
                _ => None,
            };
            b.marker = marker_spec(cs.list_style_type, counter.next_value(value));
        }
        b
    }

    /// The atomic inline item of an `inline-block` element. Out of line (and
    /// boxed) to keep the recursive frames small.
    #[inline(never)]
    fn atomic(
        &self,
        el: NodeId,
        style: &ComputedStyle,
        wrap: bool,
        alpha: f32,
        depth: usize,
    ) -> InlineItem {
        let mut node = self.container(BoxKind::InlineBlock, el, style, depth);
        // The opacity of the inline elements around the box applies to it as a whole.
        node.style.opacity = style.opacity.clamp(0.0, 1.0) * alpha;
        InlineItem::Atomic(Box::new(AtomicItem {
            node,
            wrap,
            intrinsic: Cell::new(None),
        }))
    }

    /// Appends the boxes and inline items generated by `parent`'s children.
    fn collect(
        &self,
        parent: NodeId,
        style: &ComputedStyle,
        alpha: f32,
        depth: usize,
        out: &mut Vec<Child>,
        counter: &mut ListCounter,
    ) {
        if depth >= MAX_DEPTH {
            return;
        }
        for c in self.doc.children(parent) {
            match self.doc.data(c) {
                NodeData::Text(_) => out.push(Child::Inline(InlineItem::Text {
                    node: c,
                    style: boxed_text_style(style, alpha),
                })),
                NodeData::Element(e) => {
                    let Some(cs) = self.styles.get(c) else {
                        continue;
                    };
                    match cs.display {
                        Display::None => {}
                        Display::Block => {
                            out.push(Child::Block(self.block(c, cs, depth + 1)));
                        }
                        Display::ListItem => {
                            let value = (e.name == "li")
                                .then(|| e.attr("value").and_then(parse_html_int))
                                .flatten();
                            let n = counter.next_value(value);
                            let mut b = self.block(c, cs, depth + 1);
                            b.marker = marker_spec(cs.list_style_type, n);
                            out.push(Child::Block(b));
                        }
                        Display::Inline if e.name == "br" => {
                            out.push(Child::Inline(InlineItem::LineBreak));
                        }
                        Display::Inline => {
                            let a = alpha * cs.opacity.clamp(0.0, 1.0);
                            let boxed = has_inline_box(cs);
                            if boxed {
                                out.push(Child::Inline(open_item(c, cs, a)));
                            }
                            self.collect(c, cs, a, depth + 1, out, counter);
                            if boxed {
                                out.push(Child::Inline(InlineItem::Close));
                            }
                        }
                        Display::Flex => {
                            out.push(Child::Block(self.block(c, cs, depth + 1)));
                        }
                        Display::InlineBlock | Display::InlineFlex => {
                            let wrap = style.white_space.wraps();
                            out.push(Child::Inline(self.atomic(c, cs, wrap, alpha, depth + 1)));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Whether an inline element needs its own box in the item list: it paints a background or
/// border, or takes horizontal space with padding or margin (vertical padding and margin alone
/// have no effect on an inline box).
fn has_inline_box(s: &ComputedStyle) -> bool {
    let zero_lp = |v: LengthPercentage| matches!(v, LengthPercentage::Px(p) if p == 0.0);
    let zero_m = |v: LengthPercentageAuto| {
        matches!(v, LengthPercentageAuto::Auto)
            || matches!(v, LengthPercentageAuto::Px(p) if p == 0.0)
    };
    let b = s.border_width;
    !s.background_color.is_transparent()
        || b.top > 0.0
        || b.right > 0.0
        || b.bottom > 0.0
        || b.left > 0.0
        || !zero_lp(s.padding.left)
        || !zero_lp(s.padding.right)
        || !zero_m(s.margin.left)
        || !zero_m(s.margin.right)
}

/// The `Open` item of an inline element; out of line so the style copy stays off the
/// recursive frames.
#[inline(never)]
fn open_item(node: NodeId, style: &ComputedStyle, alpha: f32) -> InlineItem {
    InlineItem::Open(Box::new(OpenItem {
        node,
        style: boxed_clone(style),
        alpha,
    }))
}

/// Heap copies of styles, out of line so the large `ComputedStyle` temporary lives in
/// this frame and not in the recursive ones.
#[inline(never)]
fn boxed_clone(style: &ComputedStyle) -> Box<ComputedStyle> {
    Box::new(style.clone())
}

#[inline(never)]
fn boxed_inherit(style: &ComputedStyle) -> Box<ComputedStyle> {
    Box::new(ComputedStyle::inherit_from(style))
}

/// The style of a text item: inherited from its element, with the accumulated inline opacity.
#[inline(never)]
fn boxed_text_style(style: &ComputedStyle, alpha: f32) -> Box<ComputedStyle> {
    let mut s = boxed_inherit(style);
    s.opacity = alpha;
    s
}

/// Turns a mixed child list into block content, wrapping inline runs in
/// anonymous blocks when there are block siblings. Out of line to keep the
/// recursive frames small.
#[inline(never)]
fn group(children: Vec<Child>, style: &ComputedStyle, doc: &Document) -> BoxContent {
    if !children.iter().any(|c| matches!(c, Child::Block(_))) {
        let items = children
            .into_iter()
            .filter_map(|c| match c {
                Child::Inline(i) => Some(i),
                Child::Block(_) => None,
            })
            .collect();
        return BoxContent::Inline(items);
    }
    let mut blocks = Vec::new();
    let mut run: Vec<InlineItem> = Vec::new();
    let flush = |run: &mut Vec<InlineItem>, blocks: &mut Vec<BoxNode>| {
        if run.is_empty() {
            return;
        }
        let items = std::mem::take(run);
        if items.iter().all(|i| is_collapsible_whitespace_item(i, doc)) {
            return;
        }
        blocks.push(BoxNode {
            kind: BoxKind::AnonymousBlock,
            node: None,
            style: boxed_inherit(style),
            content: BoxContent::Inline(items),
            marker: None,
        });
    };
    for c in children {
        match c {
            Child::Inline(i) => run.push(i),
            Child::Block(b) => {
                flush(&mut run, &mut blocks);
                blocks.push(b);
            }
        }
    }
    flush(&mut run, &mut blocks);
    BoxContent::Blocks(blocks)
}

/// Turns the pending text run of a flex container into an anonymous flex item.
fn flush_anonymous(
    run: &mut Vec<InlineItem>,
    items: &mut Vec<BoxNode>,
    style: &ComputedStyle,
    doc: &Document,
) {
    if run.is_empty() {
        return;
    }
    let taken = std::mem::take(run);
    if taken.iter().all(|i| is_collapsible_whitespace_item(i, doc)) {
        return;
    }
    items.push(BoxNode {
        kind: BoxKind::AnonymousBlock,
        node: None,
        style: boxed_inherit(style),
        content: BoxContent::Inline(taken),
        marker: None,
    });
}

fn is_collapsible_whitespace_item(item: &InlineItem, doc: &Document) -> bool {
    match item {
        InlineItem::Text { node, style } => {
            style.white_space == WhiteSpace::Normal
                && match doc.data(*node) {
                    NodeData::Text(t) => t.chars().all(is_collapsible_ws),
                    _ => true,
                }
        }
        InlineItem::Open(_) | InlineItem::Close => true,
        InlineItem::LineBreak | InlineItem::Atomic(_) => false,
    }
}
