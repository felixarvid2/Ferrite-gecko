//! Lodestone layout: box generation, block layout, inline text.
//!
//! CONTRACT (shared with lode-paint and lodestone): the public types in this file
//! and the signature of `layout` must not change without the architect's agreement.
//!
//! Pipeline: [`box_gen`] builds block boxes with inline item lists from the
//! styled DOM, [`whitespace`] processes white space per inline formatting
//! context, [`inline`] breaks text into line boxes and [`block`] lays out blocks
//! in normal flow with margin collapsing. `display: inline-block` boxes are
//! atomic inline items: [`intrinsic`] computes their min-/max-content widths
//! for shrink-to-fit, [`block`] lays out their contents as a block formatting
//! context and [`inline`] places them on lines. Each module documents its
//! rules and simplifications.
//!
//! Conventions: all coordinates are absolute document px (y down);
//! `LengthPercentage*::Percent(p)` is read as `p` percent (`Percent(50.0)` is 50%);
//! `Calc` resolves against the same basis as a percentage would.
//! The root's containing block is the viewport (initial containing block).
//!
//! Not supported in milestone 1: floats, positioning, `inline-flex` /
//! `inline-grid` / `inline-table` (they compute to `inline`), tables,
//! `list-style-position: inside`, list images, overflow and clipping, replaced
//! elements (`<img>`), painting of
//! inline elements' own boxes (background, border, padding, margins of inline
//! elements are ignored; `inline-block` boxes are painted), `vertical-align`
//! other than baseline, bidi and vertical writing modes. `min-*` / `max-*`
//! sizes and `box-sizing` apply to block and inline-block boxes.

mod block;
mod box_gen;
mod inline;
mod intrinsic;
mod list;
mod text_system;
mod whitespace;

#[cfg(test)]
mod tests;

use lode_css::{Color, ComputedStyle};
use lode_dom::NodeId;
use lode_text::{FontId, ShapedGlyph};

pub use box_gen::MAX_DEPTH;
pub use list::{BulletShape, ListMarker};

use block::{BlockLayout, CollapsedMargin, ContainingBlock, Flow};
use text_system::{TextSystem, finite, non_negative};

#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn expanded_by(self, e: EdgeSizes) -> Rect {
        Rect {
            x: self.x - e.left,
            y: self.y - e.top,
            width: self.width + e.left + e.right,
            height: self.height + e.top + e.bottom,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct EdgeSizes {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// The CSS box model of one box, all in absolute px (document coordinates).
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Dimensions {
    pub content: Rect,
    pub padding: EdgeSizes,
    pub border: EdgeSizes,
    pub margin: EdgeSizes,
}

impl Dimensions {
    pub fn padding_box(&self) -> Rect {
        self.content.expanded_by(self.padding)
    }
    pub fn border_box(&self) -> Rect {
        self.padding_box().expanded_by(self.border)
    }
    pub fn margin_box(&self) -> Rect {
        self.border_box().expanded_by(self.margin)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum DecorationKind {
    Underline,
    Overline,
    LineThrough,
}

/// One text decoration line of a fragment. It spans the fragment horizontally
/// (`origin.x ..= origin.x + width`).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DecorationLine {
    pub kind: DecorationKind,
    pub color: Color,
    /// Absolute y of the line's top edge, whole px.
    pub y: f32,
    /// At least 1 px, whole px.
    pub thickness: f32,
}

/// A run of shaped text placed on a line.
#[derive(Clone, Debug, PartialEq)]
pub struct TextFragment {
    /// The text node the run came from.
    pub node: NodeId,
    /// The (whitespace-processed) text of this fragment, for tests and diagnostics.
    pub text: String,
    pub font: FontId,
    pub font_size: f32,
    pub color: Color,
    /// Pen start on the baseline, absolute px.
    pub origin: Point,
    /// Glyphs; positions are relative to `origin` by accumulating `x_advance`.
    pub glyphs: Vec<ShapedGlyph>,
    pub width: f32,
    /// Text decoration lines in effect for this fragment (propagated from ancestors per CSS
    /// Text Decoration 3), positioned from the fragment's own font. Position and thickness
    /// come from the font's `post`/`OS/2` metrics (em-based fallback), rounded to whole px with
    /// a 1 px minimum. Simplification: a decoration set on an ancestor uses each fragment's
    /// own font and size rather than the decorating box's.
    pub decorations: Vec<DecorationLine>,
    /// Product of the `opacity` of the inline elements around this text (1 outside any); the
    /// opacity of block-level boxes is applied by the painter as a group.
    pub opacity: f32,
}

/// One line box of an inline formatting context.
#[derive(Clone, Debug, PartialEq)]
pub struct LineBox {
    pub rect: Rect,
    /// Absolute y of the baseline.
    pub baseline: f32,
    pub fragments: Vec<TextFragment>,
    /// Atomic inline-level boxes (`inline-block`) placed on this line, in tree
    /// order.
    pub atomics: Vec<AtomicInline>,
}

/// An atomic inline-level box placed on a line.
#[derive(Clone, Debug, PartialEq)]
pub struct AtomicInline {
    /// Tree order relative to the line's text: the box comes after the first
    /// `before_fragment` fragments and before the rest (paint in that order).
    pub before_fragment: usize,
    /// The box (kind [`BoxKind::InlineBlock`]), positioned in absolute px.
    pub layout: LayoutBox,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BoxKind {
    /// A block box generated by an element (`display: block | list-item`), or the root.
    Block,
    /// A block wrapping inline content that sits beside block siblings.
    AnonymousBlock,
    /// An `inline-block` box: atomic on its line, a block container inside.
    InlineBlock,
}

/// A block-level box. Inline content is flattened into `lines`; a box has
/// either block `children` or `lines`, never both.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutBox {
    pub kind: BoxKind,
    /// The generating element (`None` for anonymous boxes).
    pub node: Option<NodeId>,
    /// Boxed to keep `LayoutBox` small; `ComputedStyle` is large.
    pub style: Box<ComputedStyle>,
    pub dimensions: Dimensions,
    pub children: Vec<LayoutBox>,
    pub lines: Vec<LineBox>,
    /// The outside list marker of a `display: list-item` box (`None` for
    /// `list-style-type: none` and for other boxes).
    pub marker: Option<ListMarker>,
}

/// The result of laying out a document.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutTree {
    /// The box of the root element (`<html>`); `None` for a document without one
    /// or with `display: none` on the root.
    pub root: Option<LayoutBox>,
    pub viewport: Size,
    /// Height of the laid-out content (at least the viewport height).
    pub document_height: f32,
    /// Canvas background, propagated from the root element or `<body>` per CSS
    /// Backgrounds 3 §2.11.2 (white when neither sets one, or when the root
    /// generates no box). The box whose background was propagated (the root box,
    /// or the `<body>` box when the root is a transparent `html`) has its
    /// `style.background_color` set to transparent in this tree, so painting
    /// the canvas and then the boxes never paints that colour twice.
    pub canvas_background: Color,
}

/// Lays out the document for a viewport. Never panics on any DOM/style input.
pub fn layout(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    fonts: &lode_text::FontContext,
    viewport: Size,
) -> LayoutTree {
    layout_with(doc, styles, fonts, viewport)
}

/// [`layout`] over any text system (unit tests use deterministic fake fonts).
pub(crate) fn layout_with<T: TextSystem>(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    text: &T,
    viewport: Size,
) -> LayoutTree {
    let viewport = Size {
        width: non_negative(viewport.width),
        height: non_negative(viewport.height),
    };
    let mut root = box_gen::build_root(doc, styles).map(|root_box| {
        let cb = ContainingBlock {
            x: 0.0,
            width: viewport.width,
            height: Some(viewport.height),
        };
        let engine = BlockLayout { doc, text };
        engine
            .layout_block(&root_box, cb, 0.0, CollapsedMargin::default(), Flow::Root)
            .layout
    });
    let canvas_background = match root.as_mut() {
        Some(r) => propagate_background(doc, styles, r),
        None => Color::WHITE,
    };
    let content_bottom = root.as_ref().map_or(0.0, |r| {
        let m = r.dimensions.margin_box();
        m.y + m.height
    });
    let document_height = viewport.height.max(non_negative(content_bottom));
    LayoutTree {
        root,
        viewport,
        document_height,
        canvas_background,
    }
}

/// Moves a laid-out box and everything in it (children, lines, fragments and
/// atomic inlines) by (`dx`, `dy`). Iterative, so depth costs no stack.
pub(crate) fn translate(b: &mut LayoutBox, dx: f32, dy: f32) {
    let mut stack: Vec<&mut LayoutBox> = vec![b];
    while let Some(b) = stack.pop() {
        let LayoutBox {
            dimensions,
            children,
            lines,
            ..
        } = b;
        dimensions.content.x = finite(dimensions.content.x + dx);
        dimensions.content.y = finite(dimensions.content.y + dy);
        for line in lines.iter_mut() {
            line.rect.x = finite(line.rect.x + dx);
            line.rect.y = finite(line.rect.y + dy);
            line.baseline = finite(line.baseline + dy);
            for f in &mut line.fragments {
                f.origin.x = finite(f.origin.x + dx);
                f.origin.y = finite(f.origin.y + dy);
            }
            stack.extend(line.atomics.iter_mut().map(|a| &mut a.layout));
        }
        stack.extend(children.iter_mut());
    }
}

/// CSS Backgrounds 3 §2.11.2: picks the canvas background (the root's, else for
/// an HTML root the `<body>`'s, else white) and makes the box that supplied it
/// transparent so it is not painted a second time.
fn propagate_background(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    root_box: &mut LayoutBox,
) -> Color {
    let colour = |n: NodeId| {
        styles
            .get(n)
            .filter(|s| s.display != lode_css::Display::None)
            .map(|s| s.background_color)
            .filter(|c| !c.is_transparent())
    };
    let Some(root) = doc.document_element() else {
        return Color::WHITE;
    };
    if let Some(c) = colour(root) {
        root_box.style.background_color = Color::TRANSPARENT;
        return c;
    }
    if doc.is_element(root, "html")
        && let Some(body) = doc.body()
        && let Some(c) = colour(body)
    {
        if let Some(b) = root_box.children.iter_mut().find(|b| b.node == Some(body)) {
            b.style.background_color = Color::TRANSPARENT;
        }
        return c;
    }
    Color::WHITE
}
