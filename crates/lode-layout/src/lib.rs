//! Lodestone layout: box generation, block layout, inline text.
//!
//! CONTRACT (shared with lode-paint and lodestone): the public types in this file
//! and the signature of `layout` must not change without the architect's agreement.
//!
//! Pipeline: [`box_gen`] builds block boxes with inline item lists from the
//! styled DOM, [`whitespace`] processes white space per inline formatting
//! context, [`inline`] breaks text into line boxes and [`block`] lays out blocks
//! in normal flow with margin collapsing. `display: inline-block` boxes are
//! atomic inline items, and `display: flex | inline-flex` containers are laid out by [`flex`]
//! (CSS Flexbox 1 §9, with `flex-wrap`, `order` and `gap`) `display: grid | inline-grid` boxes by [`grid`] (CSS Grid 1, part 1) and `display: table | inline-table` boxes by
//! [`table`] (CSS 2.1 §17, separated borders, automatic layout; `colspan` / `rowspan` are
//! ignored); [`intrinsic`] computes the min-/max-content widths
//! that shrink-to-fit needs, [`block`] lays out atomic inlines' contents as a block formatting
//! context and [`inline`] places them on lines. Each module documents its
//! rules and simplifications.
//!
//! Conventions: all coordinates are absolute document px (y down);
//! `LengthPercentage*::Percent(p)` is read as `p` percent (`Percent(50.0)` is 50%);
//! `Calc` resolves against the same basis as a percentage would.
//! The root's containing block is the viewport (initial containing block).
//!
//! Positioning: `position: relative` with `top`/`right`/`bottom`/`left` (CSS 2.1 §9.4.3) offsets
//! a box and its whole subtree (line boxes, text, decorations, `inline-block` boxes and list
//! markers) after layout; siblings and the parent's height are computed from the unshifted
//! position. Only block-level boxes are offset (a relatively positioned inline element's text
//! is not; a relatively positioned `inline-block` is not offset either).
//! `position: sticky` (CSS Positioned Layout 3 §3.4) is laid out in flow like `relative` without an
//! offset and is a containing block for absolute descendants; [`apply_sticky`] then moves each
//! one for a scroll offset (see the `sticky` module for the rules and limits). There is no z-index: relatively positioned boxes paint in normal tree order (CSS
//! 2.1 Appendix E would paint them above in-flow non-positioned content).
//!
//! `position: absolute | fixed` (CSS 2.1 §9.6, §10.3.7, §10.6.4): the box leaves normal flow and
//! is laid out, after its containing block's size is known, against the padding box of the
//! nearest block-level ancestor with `position` other than `static` (or the initial containing
//! block: the viewport at the origin). It is appended to that box's `children`, so it paints after
//! the box's in-flow content and is clipped only by that box's `overflow` and its ancestors'
//! (§11.1.1); such a box may therefore have both `lines` and `children`. Deviations: `fixed` is
//! `absolute` against the initial containing block and scrolls with the page; an `inline-block`
//! is a containing block for its out-of-flow descendants; the static position is where a block
//! would start after the preceding in-flow siblings (below the lines for inline content);
//! out-of-flow boxes do not grow `document_height`; at most `block::MAX_ABS_BOXES` per document.
//!
//! Overflow: `overflow-x`/`overflow-y` are carried in the computed style and painted as a clip
//! to the padding box on each clipping axis (see lode-paint); a box with `overflow` other than
//! `visible` or `clip` establishes a block formatting context (its margins do not collapse with
//! its children's, see [`block`]) but is otherwise laid out as before. The root's and (for an
//! HTML root) the `<body>`'s values are reset to `visible` as they belong to the viewport. There are no
//! scrollbars: `scroll` and `auto` behave like `hidden`.
//!
//! Replaced elements: `<img>` is a replaced element (see [`replaced`]): atomic inline by default,
//! or a block when `display: block`, sized from the decoded image (passed in as an [`ImageMap`]
//! to [`layout_with_images`]) and the CSS sizing properties; the box carries
//! [`LayoutBox::replaced`] for painting. Other replaced elements (`<video>`, `<canvas>`,
//! `<iframe>`, `<svg>`) are not supported.
//!
//! Not supported in milestone 1: `clear` and float containment, //! `colspan` / `rowspan` and collapsed borders in tables,
//! `list-style-position: inside`, list images, painting of
//! inline elements' own boxes (background, border, padding, margins of inline
//! elements are ignored; `inline-block` boxes are painted), bidi and vertical writing modes. `min-*` / `max-*`
//! sizes and `box-sizing` apply to block and inline-block boxes.

mod aspect;
mod bidi;
mod block;
mod box_gen;
mod cache;
mod counters;
mod ellipsis;
mod emphasis;
mod first_letter;
mod first_line;
mod flex;
mod grid;
mod inline;
mod intrinsic;
mod line_clamp;
mod list;
mod multicol;
mod replaced;
mod scroll;
mod sticky;
mod table;
mod table_grid;
mod text_system;
mod timing;
mod whitespace;

#[cfg(test)]
mod tests;

use lode_css::{Color, ComputedStyle, Overflow};
use lode_dom::NodeId;
use lode_text::{FontId, ShapedGlyph};

pub use box_gen::MAX_DEPTH;
pub use emphasis::{EmphasisMarks, MAX_EMPHASIS_MARKS};
pub use list::{BulletShape, ListMarker};
pub use replaced::{ControlMark, ImageMap, ReplacedContent};
pub use scroll::{ScrollContainer, apply_scroll, scroll_containers};
pub use sticky::{apply_sticky, has_sticky};

use block::{BlockLayout, CollapsedMargin, ContainingBlock, Flow};
pub use cache::{LayoutCache, MAX_CACHE_BYTES};
use text_system::{TextSystem, finite, non_negative};
pub use timing::LayoutTimings;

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
    /// `text-decoration-style`. `thickness` is the thickness of one stroke; a `Double` line
    /// occupies three times it (two strokes and a gap), a `Wavy` one about three times it.
    pub style: lode_css::TextDecorationStyle,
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
    /// `text-shadow` layers in effect (inherited), first (topmost) to last; they also cover
    /// the decorations. A `None` colour is `currentcolor`, the fragment's `color`.
    pub shadows: Vec<lode_css::TextShadow>,
    /// Product of the `opacity` of the inline elements around this text (1 outside any); the
    /// opacity of block-level boxes is applied by the painter as a group.
    pub opacity: f32,
    /// `visibility` is `visible`; a hidden fragment keeps its place on the line but is not painted.
    pub visible: bool,
    /// `pointer-events` is not `none`: the fragment is a hit target.
    pub hittable: bool,
    /// Horizontal shear of a synthetic oblique (`font-style: italic | oblique`, see
    /// `FontStyle::skew`); 0 for upright text. Advances and `width` are those of the upright
    /// glyphs; painting skews the outlines about the baseline.
    pub skew: f32,
    /// `text-emphasis` marks over or under this fragment's characters, if it has any.
    pub emphasis: Option<Box<EmphasisMarks>>,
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
    /// The line's share of every inline element that paints a background or border, outer
    /// elements first (tree order); see [`InlineBoxFragment`].
    pub inline_boxes: Vec<InlineBoxFragment>,
}

/// The part of an inline element's box on one line (CSS 2.1 §10.8; `box-decoration-break:
/// slice`): its start edge (left padding, border) exists only on the element's first fragment and
/// its end edge only on the last. Only elements that paint a background or border get one.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineBoxFragment {
    /// The element.
    pub node: NodeId,
    /// Tree order relative to the line's text: paint after the first `before_fragment` text
    /// fragments and before the rest (before any atomic inline at the same position).
    pub before_fragment: usize,
    /// Border box of this fragment, absolute px: from the font's ascent above to its descent
    /// below the baseline (the content area), grown by the padding and border.
    pub rect: Rect,
    /// Border widths on this fragment (left / right are 0 on a fragment without that edge).
    pub border: EdgeSizes,
    pub background_color: Color,
    pub border_color: lode_css::Edges<Color>,
    pub border_style: lode_css::Edges<lode_css::BorderStyle>,
    /// Product of the `opacity` of the element and the inline elements around it, applied to the
    /// background and border like [`TextFragment::opacity`].
    pub opacity: f32,
    /// The element's `visibility` is `visible`.
    pub visible: bool,
    /// The element's `pointer-events` is not `none`: the fragment is a hit target.
    pub hittable: bool,
    /// The element's outline, drawn as one ring around this fragment (CSS UI 4 §4.1 allows a
    /// ring per line fragment). Elements with an outline get a fragment even without a
    /// background or border.
    pub outline: Option<InlineOutline>,
}

/// The outline of an inline element, as painted around each of its line fragments.
#[derive(Clone, Debug, PartialEq)]
pub struct InlineOutline {
    pub width: f32,
    pub offset: f32,
    pub style: lode_css::BorderStyle,
    pub color: Color,
    /// The element's `border-radius`, resolved against each fragment's border box.
    pub radius: lode_css::BorderRadius,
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
/// either in-flow block `children` or `lines`, never both. The exception is out-of-flow boxes
/// (`position: absolute | fixed`), which are appended to `children` of their containing block.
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
    /// The content of a replaced element (`<img>`): its content box ([`Dimensions::content`])
    /// shows this instead of children or lines. `None` for every other box.
    pub replaced: Option<ReplacedContent>,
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
    layout_with(doc, styles, fonts, viewport, None)
}

/// [`layout`] that reuses and fills `cache`: shaped text that does not depend on the width is
/// kept between calls, so laying out the same document again (a resize) shapes nothing that is
/// unchanged. The tree is identical to the one [`layout`] returns, whatever the cache holds
/// (an entry is used only for exactly the text and font it was made for, see [`LayoutCache`]).
/// Use one cache per document and one `FontContext` for its whole life; clear it when the
/// document is rebuilt.
pub fn layout_cached(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    fonts: &lode_text::FontContext,
    viewport: Size,
    cache: &LayoutCache,
) -> LayoutTree {
    layout_with(doc, styles, fonts, viewport, Some(cache))
}

/// [`layout`] or, with a cache, [`layout_cached`], that also times the stages of the pass (see
/// [`LayoutTimings`]). For benchmarks and `lode-shell --timings`; the tree is identical to the
/// one without timing.
pub fn layout_timed(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    fonts: &lode_text::FontContext,
    viewport: Size,
    cache: Option<&LayoutCache>,
) -> (LayoutTree, LayoutTimings) {
    let began = timing::start();
    let tree = layout_with(doc, styles, fonts, viewport, cache);
    (tree, timing::finish(began))
}

/// [`layout_timed`] with the decoded images of the document's `<img>` elements: `images` maps an
/// `<img>` element to its image (an `<img>` without an entry is a broken image: a replaced box
/// that paints nothing and has no natural size). The tree equals [`layout`]'s for a document
/// without `<img>`.
pub fn layout_with_images(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    fonts: &lode_text::FontContext,
    viewport: Size,
    cache: Option<&LayoutCache>,
    images: &ImageMap,
) -> (LayoutTree, LayoutTimings) {
    let began = timing::start();
    let tree = layout_images(doc, styles, fonts, viewport, cache, images);
    (tree, timing::finish(began))
}

/// [`layout`] over any text system (unit tests use deterministic fake fonts).
pub(crate) fn layout_with<T: TextSystem>(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    text: &T,
    viewport: Size,
    cache: Option<&LayoutCache>,
) -> LayoutTree {
    layout_images(doc, styles, text, viewport, cache, &ImageMap::new())
}

/// [`layout_with`] with the images of `<img>` elements.
pub(crate) fn layout_images<T: TextSystem>(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    text: &T,
    viewport: Size,
    cache: Option<&LayoutCache>,
    images: &ImageMap,
) -> LayoutTree {
    let viewport = Size {
        width: non_negative(viewport.width),
        height: non_negative(viewport.height),
    };
    let built = {
        let _t = timing::scope(timing::Stage::BoxGen);
        box_gen::build_root(doc, styles, images)
    };
    let mut root = built.map(|root_box| {
        let cb = ContainingBlock {
            x: 0.0,
            width: viewport.width,
            height: Some(viewport.height),
        };
        let engine = BlockLayout {
            doc,
            text,
            cache,
            abs_count: std::cell::Cell::new(0),
            floats: Default::default(),
            float_relayouts: std::cell::Cell::new(block::MAX_FLOAT_RELAYOUTS),
            flex_budget: std::cell::Cell::new(flex::MAX_FLEX_RELAYOUTS),
            block_layouts: std::cell::Cell::new(0),
            flex_relayout_work: std::cell::Cell::new(flex::MAX_FLEX_RELAYOUT_WORK),
            table_cache: Default::default(),
            intrinsics: Default::default(),
            item_sizes: Default::default(),
            grid_relayout_work: std::cell::Cell::new(grid::MAX_GRID_RELAYOUT_WORK),
            grid_track_budget: std::cell::Cell::new(grid::MAX_GRID_TRACK_BUDGET),
        };
        let r = engine.layout_block(&root_box, cb, 0.0, CollapsedMargin::default(), Flow::Root);
        let mut laid_out = r.layout;
        block::apply_relative(&mut laid_out, cb);
        // Out-of-flow boxes without a positioned ancestor, and every `fixed` one, use the
        // initial containing block (the viewport at the canvas origin).
        let icb = Rect {
            x: 0.0,
            y: 0.0,
            width: viewport.width,
            height: viewport.height,
        };
        engine.claim(r.abs, icb, &mut laid_out.children, true);
        laid_out
    });
    let canvas_background = match root.as_mut() {
        Some(r) => {
            propagate_overflow(doc, styles, r);
            propagate_background(doc, styles, r)
        }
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

/// The content-box size `(node, width, height)` of every query container (`container-type`
/// other than `normal`) that generated a box, in tree order. Feed it to
/// [`lode_css::ContainerSizes`] for the next style pass (CSS Containment 3 §5). Iterative.
pub fn container_sizes(tree: &LayoutTree) -> Vec<(NodeId, f32, f32)> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut stack: Vec<&LayoutBox> = tree.root.iter().collect();
    while let Some(b) = stack.pop() {
        if let Some(n) = b.node
            && b.style.container_type != lode_css::ContainerType::Normal
            && seen.insert(n)
        {
            let c = b.dimensions.content;
            out.push((n, c.width, c.height));
        }
        for line in &b.lines {
            stack.extend(line.atomics.iter().map(|a| &a.layout));
        }
        stack.extend(b.children.iter().rev());
    }
    out
}

/// The distinct `background-image: url()` strings of the boxes of `tree` (as written in the
/// styles, see [`lode_css::ComputedStyle::background_urls`]), in tree order. At most `max`
/// are returned (the rest is dropped). Iterative.
pub fn background_urls(tree: &LayoutTree, max: usize) -> Vec<std::sync::Arc<str>> {
    let mut out: Vec<std::sync::Arc<str>> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut stack: Vec<&LayoutBox> = tree.root.iter().collect();
    while let Some(b) = stack.pop() {
        for url in b.style.background_urls.iter().flatten() {
            if out.len() < max && seen.insert(std::sync::Arc::clone(url)) {
                out.push(std::sync::Arc::clone(url));
            }
        }
        for line in &b.lines {
            stack.extend(line.atomics.iter().map(|a| &a.layout));
        }
        stack.extend(b.children.iter().rev());
    }
    out
}

/// CSS Overflow 3 §3.3: the root's `overflow` (else, for an HTML root, the `<body>`'s) belongs
/// to the viewport, which is the only thing that scrolls here, so the box that supplied it
/// computes to `visible` in this tree and does not clip.
fn propagate_overflow(
    doc: &lode_dom::Document,
    styles: &lode_css::StyledDocument,
    root_box: &mut LayoutBox,
) {
    if root_box.style.overflow_x.clips() || root_box.style.overflow_y.clips() {
        root_box.style.overflow_x = Overflow::Visible;
        root_box.style.overflow_y = Overflow::Visible;
        return;
    }
    if let Some(root) = doc.document_element()
        && doc.is_element(root, "html")
        && let Some(body) = doc.body()
        && styles
            .get(body)
            .is_some_and(|s| s.overflow_x.clips() || s.overflow_y.clips())
        && let Some(b) = root_box.children.iter_mut().find(|b| b.node == Some(body))
    {
        b.style.overflow_x = Overflow::Visible;
        b.style.overflow_y = Overflow::Visible;
    }
}

/// Moves a laid-out box and everything in it (children, lines, fragments, decorations, atomic
/// inlines and list markers) by (`dx`, `dy`). Iterative, so depth costs no stack.
pub(crate) fn translate(b: &mut LayoutBox, dx: f32, dy: f32) {
    let (dx, dy) = (finite(dx), finite(dy));
    let mut stack: Vec<&mut LayoutBox> = vec![b];
    while let Some(b) = stack.pop() {
        let LayoutBox {
            dimensions,
            children,
            lines,
            marker,
            ..
        } = b;
        dimensions.content.x = finite(dimensions.content.x + dx);
        dimensions.content.y = finite(dimensions.content.y + dy);
        match marker {
            Some(ListMarker::Bullet { rect, .. }) => {
                rect.x = finite(rect.x + dx);
                rect.y = finite(rect.y + dy);
            }
            Some(ListMarker::Text(f)) => shift_fragment(f, dx, dy),
            None => {}
        }
        for line in lines.iter_mut() {
            line.rect.x = finite(line.rect.x + dx);
            line.rect.y = finite(line.rect.y + dy);
            line.baseline = finite(line.baseline + dy);
            for f in &mut line.fragments {
                shift_fragment(f, dx, dy);
            }
            for ib in &mut line.inline_boxes {
                ib.rect.x = finite(ib.rect.x + dx);
                ib.rect.y = finite(ib.rect.y + dy);
            }
            stack.extend(line.atomics.iter_mut().map(|a| &mut a.layout));
        }
        stack.extend(children.iter_mut());
    }
}

fn shift_fragment(f: &mut TextFragment, dx: f32, dy: f32) {
    f.origin.x = finite(f.origin.x + dx);
    f.origin.y = finite(f.origin.y + dy);
    for d in &mut f.decorations {
        d.y = finite(d.y + dy);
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
