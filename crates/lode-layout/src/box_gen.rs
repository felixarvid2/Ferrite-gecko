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
//! - `inline-block` generates a block container (kind
//!   [`BoxKind::InlineBlock`]) that sits in the inline item list as one atomic
//!   item; its own contents are grouped like any block container's.
//! - Block-in-inline: a block nested in an inline element is hoisted to the
//!   enclosing block container, splitting the inline run around it. The element's markers then
//!   land in different inline runs: a `Close` without its `Open` is ignored and an `Open` without
//!   its `Close` ends with its run (the element is not re-opened after the block).
//! - A container with both block and inline children wraps each inline run in
//!   an anonymous block; runs that are only collapsible white space generate none.
//! - Generated content: an element's `::before` / `::after` style (see
//!   [`StyledDocument::pseudo`]) becomes the first / last child of its box, as an inline run
//!   (text, bracketed like an inline element when it paints a box), an `inline-block` atomic
//!   item or a block box, by its `display`. The DOM is untouched: generated text items carry
//!   their string and the originating element as their node. The box of a block pseudo-element
//!   has no node.
//! - Element nesting deeper than [`MAX_DEPTH`] is not descended into, which keeps
//!   the recursive passes within a small, fixed stack budget.

use std::cell::Cell;
use std::sync::Arc;

use lode_css::{
    ComputedStyle, Display, LengthPercentage, LengthPercentageAuto, PseudoElement, StyledDocument,
    VerticalAlign, WhiteSpace,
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
        /// The text of generated content (`::before` / `::after`); `node` is then the
        /// originating element. `None`: the text of the DOM text node `node`.
        generated: Option<Arc<str>>,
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
        self.generated(parent, PseudoElement::Before, style, alpha, out);
        for c in self.doc.children(parent) {
            match self.doc.data(c) {
                NodeData::Text(_) => out.push(Child::Inline(InlineItem::Text {
                    node: c,
                    style: boxed_text_style(style, alpha),
                    generated: None,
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
                        Display::InlineBlock => {
                            let wrap = style.white_space.wraps();
                            out.push(Child::Inline(self.atomic(c, cs, wrap, alpha, depth + 1)));
                        }
                    }
                }
                _ => {}
            }
        }
        self.generated(parent, PseudoElement::After, style, alpha, out);
    }

    /// Appends the box generated by `el`'s `::before` / `::after`, if it has one.
    #[inline(never)]
    fn generated(
        &self,
        el: NodeId,
        which: PseudoElement,
        parent_style: &ComputedStyle,
        alpha: f32,
        out: &mut Vec<Child>,
    ) {
        let Some(ps) = self.styles.pseudo(el, which) else {
            return;
        };
        let Some(text) = ps.content.as_ref() else {
            return;
        };
        // `<br>` has no content to put the box in.
        if self.doc.element(el).is_some_and(|e| e.name == "br") {
            return;
        }
        let run = |opacity: f32| -> Vec<Child> {
            if text.is_empty() {
                return Vec::new();
            }
            vec![Child::Inline(InlineItem::Text {
                node: el,
                style: boxed_text_style(ps, opacity),
                generated: Some(text.clone()),
            })]
        };
        match ps.display {
            Display::None => {}
            Display::Block | Display::ListItem => out.push(Child::Block(BoxNode {
                kind: BoxKind::Block,
                node: None,
                style: boxed_clone(ps),
                content: group(run(1.0), ps, self.doc),
                marker: None,
            })),
            Display::InlineBlock => {
                let mut node = BoxNode {
                    kind: BoxKind::InlineBlock,
                    node: None,
                    style: boxed_clone(ps),
                    content: group(run(1.0), ps, self.doc),
                    marker: None,
                };
                // The opacity of the inline elements around the box applies to it as a whole.
                node.style.opacity = ps.opacity.clamp(0.0, 1.0) * alpha;
                out.push(Child::Inline(InlineItem::Atomic(Box::new(AtomicItem {
                    node,
                    wrap: parent_style.white_space.wraps(),
                    intrinsic: Cell::new(None),
                }))));
            }
            Display::Inline => {
                let a = alpha * ps.opacity.clamp(0.0, 1.0);
                let boxed = has_inline_box(ps);
                if boxed {
                    out.push(Child::Inline(open_item(el, ps, a)));
                }
                out.extend(run(a));
                if boxed {
                    out.push(Child::Inline(InlineItem::Close));
                }
            }
        }
    }
}

/// Whether an inline element needs its own box in the item list: it paints a background or
/// border, takes horizontal space with padding or margin (vertical padding and margin alone
/// have no effect on an inline box), or has a `vertical-align` other than `baseline` (the
/// content in it is shifted relative to the element's baseline).
fn has_inline_box(s: &ComputedStyle) -> bool {
    let zero_lp = |v: LengthPercentage| matches!(v, LengthPercentage::Px(p) if p == 0.0);
    let zero_m = |v: LengthPercentageAuto| {
        matches!(v, LengthPercentageAuto::Auto)
            || matches!(v, LengthPercentageAuto::Px(p) if p == 0.0)
    };
    let b = s.border_width;
    s.vertical_align != VerticalAlign::Baseline
        || !s.background_color.is_transparent()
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

fn is_collapsible_whitespace_item(item: &InlineItem, doc: &Document) -> bool {
    match item {
        InlineItem::Text {
            node,
            style,
            generated,
        } => {
            style.white_space == WhiteSpace::Normal
                && match (generated, doc.data(*node)) {
                    (Some(t), _) => t.chars().all(is_collapsible_ws),
                    (None, NodeData::Text(t)) => t.chars().all(is_collapsible_ws),
                    _ => true,
                }
        }
        InlineItem::Open(_) | InlineItem::Close => true,
        InlineItem::LineBreak | InlineItem::Atomic(_) => false,
    }
}
