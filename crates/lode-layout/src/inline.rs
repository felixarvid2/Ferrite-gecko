//! Inline layout: line breaking and line box construction for one inline
//! formatting context (CSS 2.1 §9.4.2, §10.8; CSS Text 3 §5).
//!
//! - Each paragraph (text between forced breaks) is split at the UAX #14 break
//!   opportunities that `white-space` allows. Within one run the run's own
//!   policy applies; at a boundary between two runs a break is allowed when
//!   either side allows wrapping (an approximation of "the nearest common
//!   ancestor decides").
//! - Every segment is shaped per run separately, so kerning and ligatures across
//!   break opportunities and run boundaries are lost.
//! - Lines are filled greedily against the available width. A segment that does
//!   not fit on an empty line is placed alone and overflows. Collapsible spaces
//!   at the end of a line are removed and do not count towards fitting.
//! - Vertical metrics use the half-leading model: every fragment contributes its
//!   font's ascent and descent plus half the leading of its `line-height`, and so
//!   does the block's strut.
//! - `vertical-align` (CSS 2.1 §10.8.1) positions each inline element and each atomic inline
//!   relative to its parent's baseline: `sub` lowers by 0.2em and `super` raises by 0.34em of the
//!   parent's font size (fixed factors, no font subscript metrics); `middle` puts the vertical
//!   midpoint of the box (leading included) at the parent's baseline plus half its x-height, with
//!   the x-height of the parent's font (the same as its `ex` unit); `text-top` / `text-bottom` align
//!   the box's content area (font ascent / descent, the margin box of an atomic inline) with the
//!   parent's; a `<length>` raises and a `<percentage>` raises by that part of the element's own
//!   used `line-height`. Descendants keep their offsets relative to the element, so nested
//!   elements add up. `top` / `bottom` (the element with everything in it) are resolved last:
//!   the line box first fits all other boxes, then grows to the tallest top / bottom aligned
//!   box (the extra is added below the baseline), and those boxes are placed against the line
//!   box's top / bottom edge. A nested top / bottom element is aligned on its own, not with its
//!   ancestor. An element's own empty box (no text, no atomic inside) never changes the line
//!   height. An element with `vertical-align` always gets `Open` / `Close` items.
//! - `text-align` shifts each line; overflowing lines are start-aligned. `justify` (CSS Text 3
//!   §6.4) adds the line's free space equally to its word separators (U+0020 and U+00A0, including
//!   preserved spaces of `pre-wrap`) by widening their glyph advances, so painting and inline
//!   element backgrounds follow without extra work. It applies to lines that end in a soft wrap
//!   only: the last line of a block and lines before a forced break use `text-align-last`
//!   (`auto`: `justify` becomes start). Lines without separators or without free space, and
//!   hanging trailing spaces, are left alone. There is no inter-character justification.
//! - Adjacent pieces from the same inline item on one line are merged into one
//!   fragment.
//! - Inline elements with their own box (background, border, horizontal padding or margin; see
//!   [`crate::box_gen`]) are bracketed by `Open` / `Close` items. Their start and end edges (the
//!   sum of padding, border and margin on that side) are zero-text pieces in the line: they take
//!   width, count when fitting, and stick to the text next to them (a start edge to the following
//!   text, an end edge to the preceding one), so a break never separates an edge from its content.
//!   When the element is split over lines, the start edge exists on the first fragment only and the
//!   end edge on the last (`box-decoration-break: slice`). Every line gets one
//!   [`InlineBoxFragment`] per element with a background or border that is open on it (outer
//!   first), spanning from the start edge (or the line start) to the end edge (or the line end).
//!   Vertically it covers the element's own font ascent and descent around the baseline plus
//!   vertical padding and border; none of that changes the line height (CSS 2.1 §10.6.1), and an
//!   element's own font or `line-height` does not enlarge the line either. Deviations:
//!   `border-radius` is ignored on inline fragments (they stay rectangular).
//! - `::first-line` (see [`crate::first_line`]): when the block has a first-line style, the first
//!   line is found first. The paragraphs are processed with the first-line styles of the items
//!   ([`crate::whitespace::Styling::probe`]), laid out until the first line is finished, and the
//!   end of that line is taken back to a source position (item, byte). Then the paragraphs are
//!   processed again with the first-line styles up to that position only, and the paragraph is
//!   ended there, so the first line is laid out with the first-line styles and the rest with
//!   the normal ones. A first-line styled item or element is referred to as `items.len() +
//!   index` in runs, marks and pieces (see [`InlineContext::real`]). The strut of the first line
//!   is that of the first-line style (its `font-size` and `line-height`), and its
//!   `background-color` is painted as an inline box around the content of the line. The first
//!   line is justified like any soft-wrapped line.
//! - Floats (CSS 2.1 §9.5): the range of a line is the content box minus the margin boxes of the
//!   left and right floats of the block formatting context that intersect the line's vertical
//!   extent, taken from the line's top edge and the height of its strut (the line's real height
//!   is known only once its content is placed; a line that turns out taller keeps the range of
//!   the estimate). `text-indent`, `text-align`, justification and bidi reordering work within
//!   that range. When the first unbreakable piece of a line does not fit beside the floats, the
//!   line moves down to the next float bottom and tries again, until it fits or no float is
//!   beside it (at most once per float). Emergency breaks of a long word size the following
//!   lines by the range at the top of each, estimated with the strut height.
//! - Atomic inlines (`inline-block`, CSS 2.1 §10.3.9, §10.6.6, §10.8.1) are laid
//!   out before line breaking: the used width is the specified width or
//!   shrink-to-fit `min(max(min-content, available), max-content)` (available =
//!   the line width minus the box's margins, borders and padding), clamped by
//!   `min-width` / `max-width`; the contents are laid out as a block formatting
//!   context. Each is one unbreakable piece as wide as its margin box, with a
//!   soft wrap opportunity before and after it where the surrounding
//!   `white-space` allows wrapping (CSS Text 3 §5.1). Its baseline is the
//!   baseline of its last line box, or its bottom margin edge when it has none;
//!   it is aligned on the line's baseline and the line box grows to contain its
//!   margin box. Its margins never collapse. Once the line is placed, the box
//!   is moved into position, so a box nested `d` inline-blocks deep is moved
//!   `d` times (at most [`crate::MAX_DEPTH`]).

use std::ops::Range;

use lode_css::{
    ComputedStyle, Direction, LengthPercentage, LineHeight, Overflow, OverflowWrap, TabSize,
    TextAlign, TextAlignLast, TextDecoration, TextDecorationThickness, TextUnderlineOffset,
    TextUnderlinePosition, VerticalAlign, WordBreak,
};
use lode_text::{FontId, ShapedGlyph};

use crate::bidi::{self, MAX_BIDI_RUNS_PER_LINE, ParaBidi};
use crate::block::{
    BlockLayout, BlockResult, CollapsedMargin, ContainingBlock, Floats, Flow, clamp_size,
    horizontal_edges, resolve_lp, resolve_margin, width_sizes,
};
use crate::box_gen::FirstLine;
use crate::box_gen::{AtomicItem, InlineItem, OpenItem};
use crate::cache::ShapeKey;
use crate::text_system::{
    MAX_COORD, TextSystem, finite, font_size, non_negative, select_font, shape_spaced,
};
use crate::whitespace::{OBJECT_REPLACEMENT, Paragraph, SMALL_CAPS_SCALE, Styling, process_with};
use crate::{
    AtomicInline, DecorationKind, DecorationLine, EdgeSizes, InlineBoxFragment, LayoutBox,
    LayoutCache, LineBox, Point, Rect, TextFragment, translate,
};

/// Largest `text-decoration-thickness` kept, px.
const MAX_DECORATION_THICKNESS: f32 = 1000.0;

/// Largest distance `text-underline-offset` moves an underline from its base position, px (both ways).
const MAX_UNDERLINE_OFFSET: f32 = 1000.0;

/// Tolerance when testing whether content fits on a line.
const FIT_EPSILON: f32 = 1e-3;

/// Lines of an inline formatting context laid out in the content box starting
/// at (`x`, `y`) with `width` available (the `(x, y, width)` tuple), with `text-overflow:
/// ellipsis` when `ellipsis`. Kept out of line so its locals do not
/// grow the frames of the recursive block layout.
#[inline(never)]
pub(crate) fn layout_inline<T: TextSystem>(
    items: &[InlineItem],
    block_style: &ComputedStyle,
    first_line: Option<&FirstLine>,
    ellipsis: bool,
    engine: &BlockLayout<'_, T>,
    (x, y, width): (f32, f32, f32),
    cb_height: Option<f32>,
) -> Vec<LineBox> {
    let width = non_negative(width);
    // A first-line style matters only when an item has a style of its own for the first line.
    let first_line = first_line.filter(|_| {
        items.iter().any(|i| match i {
            InlineItem::Text { first_line, .. } => first_line.is_some(),
            InlineItem::Open(o) => o.first_line.is_some(),
            _ => false,
        })
    });
    // The floats of the block formatting context the lines are in (empty without any).
    let floats = engine.floats.borrow().clone();
    let make = |atomics, probe| {
        let mut cx = InlineContext {
            items,
            text: engine.text,
            cache: engine.cache,
            atomics,
            fonts: vec![None; items.len() * 2],
            shaping_open: Vec::new(),
            open: Vec::new(),
            carry: Vec::new(),
            strut: vertical_metrics(engine.text, block_style),
            first_strut: first_line.map(|f| vertical_metrics(engine.text, &f.style)),
            first_line,
            probe,
            cut: None,
            ellipsis: ellipsis.then_some(block_style),
            align: block_style.text_align,
            align_last: block_style.text_align_last,
            block: block_style,
            rtl: block_style.direction == Direction::Rtl,
            bidi: None,
            open_levels: vec![0; items.len() * 2],
            x,
            y,
            width,
            indent: resolve_indent(block_style.text_indent, width),
            lines: Vec::new(),
            range: (x, finite(x + width)),
            floats: floats.clone(),
        };
        cx.refresh_range();
        cx
    };
    let mut atomics = None;
    let mut styling = Styling::default();
    if first_line.is_some() {
        // Find where the first line ends with the first-line styles on everything.
        let probe = process_with(items, engine.doc, Styling::probe());
        if probe.is_empty() {
            return Vec::new();
        }
        let mut cx = make(layout_atomics(engine, items, width, cb_height), true);
        let mut end = (items.len(), 0);
        for p in &probe {
            cx.layout_paragraph(p);
            if let Some(cut) = cx.cut {
                end = p.source_after(cut).unwrap_or(end);
                break;
            }
        }
        atomics = Some(std::mem::take(&mut cx.atomics));
        styling = Styling::until(end);
    }
    let paragraphs = process_with(items, engine.doc, styling);
    if paragraphs.is_empty() {
        return Vec::new();
    }
    let atomics = atomics.unwrap_or_else(|| layout_atomics(engine, items, width, cb_height));
    let mut cx = make(atomics, false);
    for p in &paragraphs {
        cx.layout_paragraph(p);
    }
    cx.lines
}

/// The index of the item behind `item`, which is `items.len() + index` for the first-line style
/// of item `index`.
fn real_item(items: &[InlineItem], item: usize) -> usize {
    if item >= items.len() {
        item - items.len()
    } else {
        item
    }
}

/// The style of the text item `item` (a first-line item has the first-line style).
fn text_style(items: &[InlineItem], item: usize) -> Option<&ComputedStyle> {
    match items.get(real_item(items, item)) {
        Some(InlineItem::Text {
            style, first_line, ..
        }) => Some(if item >= items.len() {
            first_line.as_deref().unwrap_or(style)
        } else {
            style
        }),
        _ => None,
    }
}

/// The atomic inlines among `items` laid out by item index (empty when there are none). A plain
/// loop in its own frame: iterator adapter chains cost several frames per nesting level.
#[inline(never)]
fn layout_atomics<T: TextSystem>(
    engine: &BlockLayout<'_, T>,
    items: &[InlineItem],
    width: f32,
    cb_height: Option<f32>,
) -> Vec<Option<Box<PlacedAtomic>>> {
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if let InlineItem::Atomic(a) = item {
            if out.is_empty() {
                out.resize_with(items.len(), || None);
            }
            out[i] = Some(layout_atomic(engine, a, width, cb_height));
        }
    }
    out
}

/// `text-indent` in px against the block container's content width `base`; negative values are
/// kept (unlike [`crate::block::resolve_lp`]).
pub(crate) fn resolve_indent(v: LengthPercentage, base: f32) -> f32 {
    finite(match v {
        LengthPercentage::Px(px) => px,
        LengthPercentage::Percent(p) => p / 100.0 * base,
        LengthPercentage::Calc(c) => c.resolve(base),
    })
}

/// Font and vertical extent (above / below the baseline, half-leading included)
/// of one style.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ItemFont {
    font: FontId,
    size: f32,
    pub(crate) above: f32,
    below: f32,
    /// Font ascent and descent (the content area, no leading); for an atomic inline its
    /// margin box above and below the baseline.
    ascent: f32,
    descent: f32,
    /// Used `line-height` in px (the basis of `vertical-align` percentages).
    line_height: f32,
    /// The x-height of the font in px (`ex`), for `vertical-align: middle`.
    x_height: f32,
}

/// The used `line-height` of `style` in px (`normal`: the font's ascent + descent + line gap).
fn used_line_height<T: TextSystem>(text: &T, style: &ComputedStyle) -> f32 {
    vertical_metrics(text, style).line_height
}

pub(crate) fn vertical_metrics<T: TextSystem>(text: &T, style: &ComputedStyle) -> ItemFont {
    let size = font_size(style);
    let font = select_font(text, style);
    let m = text.metrics(font, size);
    let (ascent, descent) = (finite(m.ascent), finite(m.descent));
    let content = finite(ascent + descent);
    let line_height = match style.line_height {
        LineHeight::Normal => finite(content + finite(m.line_gap)),
        LineHeight::Px(v) => non_negative(v),
    };
    let half_leading = finite((line_height - content) / 2.0);
    ItemFont {
        font,
        size,
        above: finite(ascent + half_leading),
        below: finite(descent + half_leading),
        ascent,
        descent,
        line_height,
        x_height: finite(
            size * lode_css::font_unit_ratios(style.font_family, style.font_weight).ex,
        ),
    }
}

/// Widths of the start and end edges (padding + border + margin on that side) of an inline element
/// whose containing block is `cbw` wide. Auto margins are 0; a negative margin may make an edge
/// negative.
pub(crate) fn edge_widths(style: &ComputedStyle, cbw: f32, flipped: bool) -> (f32, f32) {
    let margin = |m| resolve_margin(m, cbw).unwrap_or(0.0);
    let start = resolve_lp(style.padding.left, cbw)
        + non_negative(style.border_width.left)
        + margin(style.margin.left);
    let end = resolve_lp(style.padding.right, cbw)
        + non_negative(style.border_width.right)
        + margin(style.margin.right);
    if flipped {
        (finite(end), finite(start))
    } else {
        (finite(start), finite(end))
    }
}

/// An atomic inline laid out with its margin box's top left corner at (0, 0),
/// waiting to be placed on a line.
#[derive(Debug)]
struct PlacedAtomic {
    layout: LayoutBox,
    /// Margin box width (its advance on the line).
    advance: f32,
    /// Margin box extent above and below its baseline.
    above: f32,
    below: f32,
}

/// Sizes and lays out an `inline-block` in a line of width `cbw`. Out of line
/// to keep the recursive frames small.
#[inline(never)]
fn layout_atomic<T: TextSystem>(
    engine: &BlockLayout<'_, T>,
    a: &AtomicItem,
    cbw: f32,
    cb_height: Option<f32>,
) -> Box<PlacedAtomic> {
    let width = atomic_width(engine, a, cbw, cb_height);
    let cb = ContainingBlock {
        x: 0.0,
        width: cbw,
        height: cb_height,
    };
    let r = engine.layout_block(
        &a.node,
        cb,
        0.0,
        CollapsedMargin::default(),
        Flow::Atomic { width },
    );
    place_atomic(&a.node.style, r)
}

/// The used content width of an atomic inline in a line of width `cbw`. Out of line so that
/// its locals stay off the recursive frame of [`layout_atomic`].
#[inline(never)]
fn atomic_width<T: TextSystem>(
    engine: &BlockLayout<'_, T>,
    a: &AtomicItem,
    cbw: f32,
    cb_height: Option<f32>,
) -> f32 {
    let style = &a.node.style;
    // A replaced element (`<img>`): CSS 2.2 §10.3.2, see [`crate::replaced`].
    if let Some(r) = a.node.replaced() {
        return crate::replaced::used_size(style, r.natural(), Some(cbw), cb_height).0;
    }
    let edges = horizontal_edges(style, cbw);
    let margins = resolve_margin(style.margin.left, cbw).unwrap_or(0.0)
        + resolve_margin(style.margin.right, cbw).unwrap_or(0.0);
    let available = non_negative(cbw - margins - edges);
    // An intrinsic size keyword (CSS Box Sizing 3 §2.1) overrides the shrink-to-fit width.
    let sizes = width_sizes(
        style,
        Some(cbw),
        edges,
        Some(available),
        style.size_keywords.any().then(|| engine.atomic_content(a)),
    );
    let limits = (sizes.min.unwrap_or(0.0), sizes.max.unwrap_or(MAX_COORD));
    // With `aspect-ratio` and a definite height an auto width follows from the height (CSS Box
    // Sizing 4 §7).
    let definite = sizes
        .width
        .or_else(|| crate::aspect::atomic_width_from_height(style, cbw, cb_height));
    let width = match definite {
        Some(w) => w,
        // Shrink-to-fit (CSS 2.1 §10.3.5); auto margins are 0.
        None => {
            let c = engine.atomic_content(a);
            c.min.max(available).min(c.max)
        }
    };
    // An `inline-table` is never narrower than its min-content width (CSS 2.1 §17.5.2.2).
    let width = if style.display.is_table() {
        width.max(engine.atomic_content(a).min)
    } else {
        width
    };
    clamp_size(width, limits)
}

/// The placed atomic inline for the laid-out box `r`.
#[inline(never)]
fn place_atomic(style: &ComputedStyle, r: BlockResult<'_>) -> Box<PlacedAtomic> {
    let m = r.layout.dimensions.margin_box();
    let height = finite(m.height);
    // CSS 2.1 §10.8.1: with `overflow` other than `visible` the baseline is the bottom margin edge.
    let above = match r.baseline {
        Some(b)
            if style.overflow_x == Overflow::Visible && style.overflow_y == Overflow::Visible =>
        {
            finite(b - m.y)
        }
        _ => height,
    };
    Box::new(PlacedAtomic {
        advance: non_negative(m.width),
        above,
        below: finite(height - above),
        layout: r.layout,
    })
}

/// What a [`Piece`] is besides text.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Edge {
    /// Text or an atomic inline.
    None,
    /// The start edge of an inline element (item: its `Open`).
    Open,
    /// The end edge of an inline element (item: its `Close`).
    Close,
}

/// A shaped slice of a paragraph belonging to one inline item.
#[derive(Debug)]
struct Piece {
    edge: Edge,
    item: usize,
    text: String,
    glyphs: Vec<ShapedGlyph>,
    width: f32,
    /// Synthesized small capitals: shaped and drawn at `SMALL_CAPS_SCALE` of the item's size.
    small: bool,
    /// A space at the end of a segment that does not count towards fitting at the end of a line.
    hang: bool,
    /// With `hang`: preserved (`pre-wrap`), so it stays on the line, only excluded from
    /// alignment; otherwise a collapsible space, removed at the end of a line.
    keep: bool,
    /// A preserved space hanging at the end of the line (set when the line is finished): it is
    /// not part of alignment and gets no justification.
    hung: bool,
    /// The bidi embedding level (UAX #9; 0 without bidi text). Odd levels are shaped right to
    /// left and are not merged with their neighbours (see [`InlineContext::finish_line`]).
    level: u8,
}

struct InlineContext<'a, T> {
    items: &'a [InlineItem],
    text: &'a T,
    /// Shaped text kept across layouts, if the caller passed one (see [`crate::LayoutCache`]).
    cache: Option<&'a LayoutCache>,
    /// Laid-out atomic inlines by item index (empty when there are none);
    /// taken when placed on a line.
    atomics: Vec<Option<Box<PlacedAtomic>>>,
    fonts: Vec<Option<ItemFont>>,
    /// `Open` items whose `Close` has not been shaped yet (to size the end edge).
    shaping_open: Vec<usize>,
    /// `Open` items of the elements open at the end of the lines finished so far.
    open: Vec<usize>,
    /// Start edges of the line finished last that belong on the next one (see
    /// [`Self::finish_line`]), for the next paragraph when the line ended its paragraph.
    carry: Vec<Piece>,
    strut: ItemFont,
    /// The first-line style of the block (see the module docs) and the strut it gives the
    /// first line.
    first_line: Option<&'a FirstLine>,
    first_strut: Option<ItemFont>,
    /// Only the first line is wanted, as far as where it ends (`cut`: the paragraph offset
    /// where it ended): nothing is placed.
    probe: bool,
    cut: Option<usize>,
    /// The block's style when `text-overflow: ellipsis` is in effect (see [`Self::apply_ellipsis`]).
    ellipsis: Option<&'a ComputedStyle>,
    align: TextAlign,
    align_last: TextAlignLast,
    /// The block's own style (its `direction` and `unicode-bidi` start the bidi analysis).
    block: &'a ComputedStyle,
    /// The block's `direction` is `rtl`: `text-align: start | end` and `text-indent` follow it.
    rtl: bool,
    /// The bidi levels of the paragraph being laid out (`None`: plain left-to-right text).
    bidi: Option<ParaBidi>,
    /// The bidi level of the edges of each `Open` item (by item index), set when its start edge
    /// is made so that the end edge gets the same one.
    open_levels: Vec<u8>,
    x: f32,
    y: f32,
    width: f32,
    /// `text-indent`: applies to the first line of the context only (px, may be negative).
    indent: f32,
    lines: Vec<LineBox>,
    /// The floats of the block formatting context (absolute coordinates).
    floats: Floats,
    /// The horizontal range `(left, right)` of the line being built: the content box minus the
    /// margin boxes of the floats beside the line (see [`Self::refresh_range`]).
    range: (f32, f32),
}

impl<T: TextSystem> InlineContext<'_, T> {
    /// Computes the range of the line being built, at `self.y` (CSS 2.1 §9.5: the line is
    /// shortened by the left and right floats whose margin boxes intersect its vertical
    /// extent). The extent is the line's top edge plus the height of the line's strut, the
    /// height the line has before its content is known; a line that turns out taller (a
    /// bigger font, an atomic inline) keeps the range of that estimate, so a float that
    /// starts below the estimate does not shorten it. Call after changing `self.y`.
    fn refresh_range(&mut self) {
        let right = finite(self.x + self.width);
        self.range = if self.floats.is_empty() {
            (self.x, right)
        } else {
            let strut = self.cur_strut();
            self.floats
                .range(self.y, finite(strut.above + strut.below), self.x, right)
        };
    }

    /// The width available to a line whose top edge is at `y`, with the strut's height as its
    /// extent (see [`Self::refresh_range`]).
    fn width_at(&self, y: f32) -> f32 {
        let strut = self.cur_strut();
        let right = finite(self.x + self.width);
        let (l, r) = self
            .floats
            .range(y, finite(strut.above + strut.below), self.x, right);
        non_negative(r - l)
    }

    /// Moves the line being built, which holds no content yet, down to the next float bottom
    /// until `need` (the width of its first unbreakable piece, with the indent not counted)
    /// fits beside the floats, or no float is beside it any more (CSS 2.1 §9.5: "If a shortened
    /// line box is too small to contain any content, then the line box is shifted downward
    /// until either some content fits or there are no more floats present"). Each step passes
    /// at least one float bottom, so it runs at most once per float.
    fn move_below_floats(&mut self, need: f32) {
        for _ in 0..=self.floats.len() {
            if need <= self.line_width() + FIT_EPSILON {
                return;
            }
            let strut = self.cur_strut();
            let Some(bottom) = self
                .floats
                .next_bottom(self.y, finite(strut.above + strut.below))
            else {
                return;
            };
            self.y = finite(bottom);
            self.refresh_range();
        }
    }

    /// The indent of the line being built: `text-indent` on the first line, else 0.
    fn line_indent(&self) -> f32 {
        if self.lines.is_empty() {
            self.indent
        } else {
            0.0
        }
    }

    /// Available width of the line being built (the indent is taken off the first line).
    fn line_width(&self) -> f32 {
        non_negative(self.range.1 - self.range.0 - self.line_indent())
    }

    /// Left edge of the line being built (the indent is at the right end in a right-to-left
    /// block).
    fn line_x(&self) -> f32 {
        if self.rtl {
            finite(self.range.0)
        } else {
            finite(self.range.0 + self.line_indent())
        }
    }

    /// The paragraph level of the paragraph being laid out (0 without bidi text).
    fn base_level(&self) -> u8 {
        self.bidi.as_ref().map_or(0, |b| b.base)
    }

    /// The bidi level of the character at byte `offset` of the paragraph.
    fn level_at(&self, offset: usize) -> u8 {
        self.bidi.as_ref().map_or(0, |b| b.level_at(offset))
    }

    /// The end and level of the stretch of `at..hi` of the paragraph text that has one level.
    fn level_span(&self, at: usize, hi: usize) -> (usize, u8) {
        let Some(b) = &self.bidi else {
            return (hi, 0);
        };
        let level = b.level_at(at);
        let end = (at + 1..hi).find(|&i| b.level_at(i) != level).unwrap_or(hi);
        (end, level)
    }

    /// The bidi level of the edges of the element opened by `item` at paragraph offset `offset`.
    /// An element that sets up its own embedding or isolate takes the level of its content;
    /// others sit at the lower level of what is around them, so that their edges end up on the
    /// outside of their content when the line is reordered.
    fn open_edge_level(&self, item: usize, offset: usize) -> u8 {
        let Some(b) = &self.bidi else {
            return 0;
        };
        let next = b.level_at(offset);
        let sets_up = self
            .open_style(item)
            .is_some_and(|s| s.unicode_bidi != lode_css::UnicodeBidi::Normal);
        if sets_up {
            next
        } else {
            let prev = offset.checked_sub(1).map_or(b.base, |o| b.level_at(o));
            prev.min(next)
        }
    }

    /// The strut of the line being built.
    fn cur_strut(&self) -> ItemFont {
        match (self.lines.is_empty(), self.first_strut) {
            (true, Some(f)) => f,
            _ => self.strut,
        }
    }

    /// The item behind `item`, which is `items.len() + index` for the first-line style of
    /// item `index` (see the module docs).
    fn real(&self, item: usize) -> usize {
        real_item(self.items, item)
    }

    fn item_style(&self, item: usize) -> Option<&ComputedStyle> {
        text_style(self.items, item)
    }

    /// In probe mode, notes that the first line ended at paragraph offset `at` if a line is
    /// finished; true when it did.
    fn probe_hit(&mut self, at: usize) -> bool {
        if self.probe && self.cut.is_none() && !self.lines.is_empty() {
            self.cut = Some(at);
            true
        } else {
            false
        }
    }

    fn item_font(&mut self, item: usize) -> ItemFont {
        if let Some(Some(f)) = self.fonts.get(item) {
            return *f;
        }
        let f = match self.item_style(item) {
            Some(style) => vertical_metrics(self.text, style),
            None => self.cur_strut(),
        };
        if let Some(slot) = self.fonts.get_mut(item) {
            *slot = Some(f);
        }
        f
    }

    /// The decoration lines of one fragment with font `f` on `baseline`, whole px.
    fn decoration_lines(
        &self,
        decorations: &[TextDecoration],
        f: ItemFont,
        baseline: f32,
    ) -> Vec<DecorationLine> {
        if decorations.is_empty() {
            return Vec::new();
        }
        let dm = self.text.decoration_metrics(f.font, f.size);
        let fm = self.text.metrics(f.font, f.size);
        let ascent = finite(fm.ascent);
        let descent = finite(fm.descent);
        let mut out = Vec::new();
        for d in decorations {
            // `auto` and `from-font` use the font's metric of the kind of line; lengths are
            // used as given and percentages are of 1em of this fragment's font.
            let line = |kind, top: f32, font_thickness: f32| {
                let thickness = match d.thickness {
                    TextDecorationThickness::Auto | TextDecorationThickness::FromFont => {
                        font_thickness
                    }
                    TextDecorationThickness::Px(v) => v,
                    TextDecorationThickness::Em(v) => v * f.size,
                };
                DecorationLine {
                    kind,
                    color: d.color,
                    style: d.style,
                    y: finite(top.round()),
                    thickness: finite(thickness.round()).clamp(1.0, MAX_DECORATION_THICKNESS),
                }
            };
            if d.line.underline {
                // `auto` offset: the font's underline position (below the descent for
                // `under`). A given offset is measured from the baseline, or from the
                // descent for `under`; positive moves the line down, negative up.
                let under = d.underline_position == TextUnderlinePosition::Under;
                let given = match d.underline_offset {
                    TextUnderlineOffset::Auto => None,
                    TextUnderlineOffset::Px(v) => Some(v),
                    TextUnderlineOffset::Em(v) => Some(v * f.size),
                };
                let given =
                    given.map(|v| finite(v).clamp(-MAX_UNDERLINE_OFFSET, MAX_UNDERLINE_OFFSET));
                let top = match (under, given) {
                    (false, None) => baseline + finite(dm.underline_offset),
                    (false, Some(v)) => baseline + v,
                    (true, v) => baseline + descent + v.unwrap_or(0.0),
                };
                out.push(line(DecorationKind::Underline, top, dm.underline_thickness));
            }
            if d.line.overline {
                let top = baseline - ascent;
                out.push(line(DecorationKind::Overline, top, dm.underline_thickness));
            }
            if d.line.line_through {
                let top = baseline + finite(dm.strikeout_offset);
                out.push(line(
                    DecorationKind::LineThrough,
                    top,
                    dm.strikeout_thickness,
                ));
            }
        }
        out
    }

    fn layout_paragraph(&mut self, p: &Paragraph) {
        if p.text.is_empty() && !p.forced_end && !p.marks.iter().any(|m| m.open) {
            // Only end edges of elements opened earlier: nothing to show, no line.
            for _ in &p.marks {
                self.open.pop();
                self.shaping_open.pop();
            }
            return;
        }
        self.bidi = {
            let open: Vec<&ComputedStyle> = self
                .open
                .iter()
                .filter_map(|&i| self.open_style(i))
                .collect();
            bidi::analyze(p, self.block, &open, |item| self.open_style(item))
        };
        let cuts = break_cuts(self.text, p);
        let mut line: Vec<Piece> = std::mem::take(&mut self.carry);
        let mut line_width = line.iter().map(|p| p.width).sum::<f32>();
        let mut start = 0;
        // The item of a soft hyphen the line built so far ends at: shown when the line breaks.
        let mut pending_hyphen: Option<usize> = None;
        // Whether any run may break inside a word that overflows (`overflow-wrap`).
        let emergency = p
            .runs
            .iter()
            .any(|r| r.wrap && r.overflow_wrap != OverflowWrap::Normal);
        // Tabs are laid out against their position on the line, so a segment that holds one is
        // shaped again when it moves to a new line.
        let tabs = p.text.contains('\t');
        for &(end, mandatory) in &cuts {
            let open_before = (emergency || tabs).then(|| self.shaping_open.clone());
            let origin = finite(self.line_indent() + line_width);
            let mut segment = self.shape_segment(p, start..end, origin);
            let mut body: f32 = segment.iter().filter(|s| !s.hang).map(|s| s.width).sum();
            // A segment ending at a soft hyphen needs room for the hyphen it shows if the line
            // ends there.
            let shy_item = (!mandatory && p.is_shy_cut(end))
                .then(|| p.run_at(end - 1).map(|r| r.item))
                .flatten();
            let hyphen = shy_item.map_or(0.0, |item| self.hyphen_piece(item).width);
            if !line.is_empty() && line_width + body + hyphen > self.line_width() + FIT_EPSILON {
                if let Some(item) = pending_hyphen.take() {
                    let h = self.hyphen_piece(item);
                    insert_hyphen(&mut line, h);
                }
                // Start edges left dangling at the end of the line move to the next one.
                line = self.finish_line(std::mem::take(&mut line), true);
                if self.probe_hit(start) {
                    return;
                }
                line_width = line.iter().map(|p| p.width).sum();
                if tabs && let Some(before) = open_before.clone() {
                    self.shaping_open = before;
                    let origin = finite(self.line_indent() + line_width);
                    segment = self.shape_segment(p, start..end, origin);
                    body = segment.iter().filter(|s| !s.hang).map(|s| s.width).sum();
                }
            }
            // A first piece that does not fit beside the floats moves the line below them.
            if !self.floats.is_empty() && line.iter().all(|p| p.edge != Edge::None) {
                self.move_below_floats(line_width + body + hyphen);
            }
            if emergency
                && let Some(open_before) = open_before
                && body > self.line_width() + FIT_EPSILON
            {
                // The word does not fit a line of its own: break it between clusters.
                if let Some(last) =
                    self.break_word(p, start..end, &mut line, &mut line_width, open_before)
                {
                    segment = last;
                }
                if self.cut.is_some() {
                    return;
                }
            }
            start = end;
            let full: f32 = segment.iter().map(|s| s.width).sum();
            line.extend(segment);
            line_width += full;
            pending_hyphen = shy_item;
            if mandatory {
                self.finish_line(std::mem::take(&mut line), false);
                if self.probe_hit(end) {
                    return;
                }
                line_width = 0.0;
            }
        }
        if !line.is_empty() || p.forced_end {
            // The end of the first line shows the hyphen of a soft hyphen it ends at.
            let len = p.text.len();
            if p.soft_end
                && p.ends_at_shy()
                && let Some(item) = p.run_at(len.saturating_sub(1)).map(|r| r.item)
            {
                let h = self.hyphen_piece(item);
                insert_hyphen(&mut line, h);
            }
            self.carry = self.finish_line(line, p.soft_end);
            self.probe_hit(len);
        }
    }

    /// Breaks the segment `range`, which is wider than a line, at cluster boundaries that
    /// `overflow-wrap` allows (CSS Text 3 §5.5): every chunk but the last fills `line` (which holds
    /// only carried edges) and is finished as a line. Returns the pieces of the last chunk for the
    /// caller to put on the current line, or `None` (nothing changed) when no break is possible.
    /// `open_before` is the `shaping_open` state before the segment was first shaped.
    ///
    /// Chunks are chosen greedily from the widths of single clusters, so kerning between clusters
    /// is ignored when deciding where to break (the chunks themselves are shaped whole). Work is
    /// linear in the length of the word.
    fn break_word(
        &mut self,
        p: &Paragraph,
        range: Range<usize>,
        line: &mut Vec<Piece>,
        line_width: &mut f32,
        open_before: Vec<usize>,
    ) -> Option<Vec<Piece>> {
        let body_end = p.hang_start(range.start, range.end);
        let clusters = cluster_widths(self.text, p, range.start..body_end, |item| {
            let f = self.item_font(item);
            let spacing = self
                .item_style(item)
                .map_or((0.0, 0.0), |s| (s.letter_spacing, s.word_spacing));
            let atomic = self
                .atomics
                .get(item)
                .and_then(|a| a.as_ref())
                .map(|a| a.advance);
            (f.font, f.size, spacing, atomic)
        });
        let allowed: Vec<bool> = clusters.iter().map(|c| emergency_allowed(p, c.0)).collect();
        let first_avail = self.line_width();
        // The lines after the first are fitted against the range at the top of each, assuming
        // the height of the strut (an approximation: they are finished with their real ones).
        let est = {
            let s = self.cur_strut();
            finite(s.above + s.below)
        };
        let mut next_y = finite(self.y + est);
        let (mut avail, mut acc) = (first_avail, *line_width);
        let mut cuts: Vec<usize> = Vec::new();
        let (mut chunk, mut candidate, mut j) = (0usize, None, 0usize);
        while j < clusters.len() {
            if j > chunk && allowed[j] {
                candidate = Some(j);
            }
            if j > chunk
                && acc + clusters[j].1 > avail + FIT_EPSILON
                && let Some(c) = candidate
            {
                cuts.push(clusters[c].0);
                (chunk, j, acc, avail, candidate) = (c, c, 0.0, self.width_at(next_y), None);
                next_y = finite(next_y + est);
                continue;
            }
            acc = finite(acc + clusters[j].1);
            j += 1;
        }
        if cuts.is_empty() {
            return None;
        }
        self.shaping_open = open_before;
        let mut from = range.start;
        for cut in cuts {
            let origin = self.origin_after(line);
            line.extend(self.shape_segment(p, from..cut, origin));
            *line = self.finish_line(std::mem::take(line), true);
            if self.probe_hit(cut) {
                return None;
            }
            from = cut;
        }
        *line_width = line.iter().map(|p| p.width).sum();
        let origin = self.origin_after(line);
        Some(self.shape_segment(p, from..range.end, origin))
    }

    /// The hyphen shown at the end of a line that breaks at a soft hyphen (CSS Text 3 §5.4.1),
    /// in the font and spacing of `item`.
    fn hyphen_piece(&mut self, item: usize) -> Piece {
        let f = self.item_font(item);
        let spacing = self
            .item_style(item)
            .map_or((0.0, 0.0), |s| (s.letter_spacing, s.word_spacing));
        let (text, shaped) = hyphen_run(self.text, f.font, f.size, spacing);
        Piece {
            edge: Edge::None,
            item,
            text,
            width: non_negative(shaped.width),
            glyphs: shaped.glyphs,
            small: false,
            hang: false,
            keep: false,
            hung: false,
            level: self.base_level(),
        }
    }

    /// Where the next piece goes on the line holding `line`, from the content edge (tab stops are
    /// measured from there; the `text-indent` of the first line counts).
    fn origin_after(&self, line: &[Piece]) -> f32 {
        finite(self.line_indent() + line.iter().map(|p| p.width).sum::<f32>())
    }

    /// Shapes `range` of the paragraph, one piece per run, splitting off
    /// trailing collapsible spaces as hanging pieces. `origin` is the distance from the content
    /// edge to where the segment starts on its line (for tab stops); each tab becomes a piece of
    /// its own with one invisible glyph.
    fn shape_segment(&mut self, p: &Paragraph, range: Range<usize>, origin: f32) -> Vec<Piece> {
        let mut x = origin;
        let body_end = p.hang_start(range.start, range.end);
        let mut pieces = Vec::new();
        // Element edges, emitted in front of the first run starting at or after their offset.
        let marks: Vec<(usize, usize, bool)> = p
            .segment_marks(range.start, range.end)
            .map(|m| (m.offset, m.item, m.open))
            .collect();
        let mut next_mark = 0;
        for (part, hang) in [(range.start..body_end, false), (body_end..range.end, true)] {
            if part.is_empty() {
                continue;
            }
            // Runs are sorted and disjoint: start at the first one reaching `part`.
            let first = p.runs.partition_point(|r| r.range.end <= part.start);
            for run in p.runs[first..]
                .iter()
                .take_while(|r| r.range.start < part.end)
            {
                let lo = part.start.max(run.range.start);
                let hi = part.end.min(run.range.end);
                if lo >= hi {
                    continue;
                }
                while let Some(&(offset, item, open)) = marks.get(next_mark)
                    && offset <= lo
                {
                    let e = self.edge_piece(item, open, offset);
                    x = finite(x + e.width);
                    pieces.push(e);
                    next_mark += 1;
                }
                if run.atomic {
                    let width = self
                        .atomics
                        .get(run.item)
                        .and_then(|a| a.as_ref())
                        .map_or(0.0, |a| a.advance);
                    x = finite(x + width);
                    pieces.push(Piece {
                        edge: Edge::None,
                        item: run.item,
                        text: OBJECT_REPLACEMENT.to_string(),
                        glyphs: Vec::new(),
                        width,
                        small: false,
                        hang,
                        keep: false,
                        hung: false,
                        level: self.level_at(lo),
                    });
                    continue;
                }
                let mut f = self.item_font(run.item);
                if run.small {
                    f.size *= SMALL_CAPS_SCALE;
                }
                let (spacing, tab) = self
                    .item_style(run.item)
                    .map_or(((0.0, 0.0), TabSize::Count(8.0)), |s| {
                        ((s.letter_spacing, s.word_spacing), s.tab_size)
                    });
                let tab_ctx = p.text[lo..hi]
                    .contains('\t')
                    .then(|| TabContext::new(self.text, f.font, f.size, spacing));
                // One level at a time: a run is shaped in the direction of its level.
                let mut at = lo;
                while at < hi {
                    let (end, level) = self.level_span(at, hi);
                    let slice = &p.text[at..end];
                    let mut chunk_at = at;
                    at = end;
                    for chunk in slice.split_inclusive('\t') {
                        let body_at = chunk_at;
                        chunk_at += chunk.len();
                        let (body, is_tab) = match chunk.strip_suffix('\t') {
                            Some(b) => (b, true),
                            None => (chunk, false),
                        };
                        if !body.is_empty() {
                            let shaped = self.shape_cached(
                                run.item,
                                body_at,
                                body,
                                (f.font, f.size),
                                spacing,
                                level % 2 == 1,
                            );
                            let width = non_negative(shaped.width);
                            x = finite(x + width);
                            pieces.push(Piece {
                                edge: Edge::None,
                                item: run.item,
                                text: body.to_string(),
                                glyphs: shaped.glyphs,
                                width,
                                small: run.small,
                                hang,
                                keep: !run.collapsible,
                                hung: false,
                                level,
                            });
                        }
                        if let (true, Some(ctx)) = (is_tab, &tab_ctx) {
                            let width = ctx.advance(tab, x);
                            x = finite(x + width);
                            pieces.push(Piece {
                                edge: Edge::None,
                                item: run.item,
                                text: "\t".to_string(),
                                glyphs: vec![ctx.glyph(width)],
                                width,
                                small: false,
                                hang,
                                keep: !run.collapsible,
                                hung: false,
                                level,
                            });
                        }
                    }
                }
            }
        }
        for &(offset, item, open) in &marks[next_mark..] {
            pieces.push(self.edge_piece(item, open, offset));
        }
        pieces
    }

    /// [`shape_spaced`] through the page's [`LayoutCache`]. `at` is the offset of `body` in the
    /// paragraph text and `item` the inline item it belongs to; the key is the item's text node,
    /// so nothing is cached for text without one.
    fn shape_cached(
        &self,
        item: usize,
        at: usize,
        body: &str,
        (font, size): (FontId, f32),
        spacing: (f32, f32),
        rtl: bool,
    ) -> lode_text::ShapedRun {
        let key = match (self.cache, self.items.get(real_item(self.items, item))) {
            (Some(cache), Some(InlineItem::Text { node, .. })) => u32::try_from(node.index())
                .ok()
                .zip(u32::try_from(at).ok())
                .map(|(node, offset)| {
                    (
                        cache,
                        ShapeKey {
                            node,
                            offset,
                            font,
                            size_bits: size.to_bits(),
                            letter_spacing_bits: spacing.0.to_bits(),
                            word_spacing_bits: spacing.1.to_bits(),
                            rtl,
                        },
                    )
                }),
            _ => None,
        };
        let Some((cache, key)) = key else {
            return shape_spaced(self.text, font, size, body, spacing, rtl);
        };
        if let Some(hit) = cache.get(&key, body) {
            return hit;
        }
        let shaped = shape_spaced(self.text, font, size, body, spacing, rtl);
        cache.put(key, body, &shaped);
        shaped
    }

    /// The zero-text piece for the start (`open`) or end edge of an inline element.
    ///
    /// At an odd bidi level the edges swap sides: the start edge (the first one in logical
    /// order) is then the element's physical right one.
    fn edge_piece(&mut self, item: usize, open: bool, offset: usize) -> Piece {
        let (level, width) = if open {
            let level = self.open_edge_level(item, offset);
            if let Some(slot) = self.open_levels.get_mut(item) {
                *slot = level;
            }
            self.shaping_open.push(item);
            let width = self
                .open_style(item)
                .map_or(0.0, |s| edge_widths(s, self.width, level % 2 == 1).0);
            (level, width)
        } else {
            let opener = self.shaping_open.pop();
            let level = opener
                .and_then(|i| self.open_levels.get(i).copied())
                .unwrap_or_else(|| self.base_level());
            let width = opener
                .and_then(|i| self.open_style(i))
                .map_or(0.0, |s| edge_widths(s, self.width, level % 2 == 1).1);
            (level, width)
        };
        Piece {
            edge: if open { Edge::Open } else { Edge::Close },
            item,
            text: String::new(),
            glyphs: Vec::new(),
            width,
            small: false,
            hang: false,
            keep: false,
            hung: false,
            level,
        }
    }

    fn open_item(&self, item: usize) -> Option<&OpenItem> {
        match self.items.get(self.real(item)) {
            Some(InlineItem::Open(o)) => Some(o),
            _ => None,
        }
    }

    /// The style of the element opened by `item`: its first-line style for a first-line item.
    fn open_style(&self, item: usize) -> Option<&ComputedStyle> {
        self.open_item(item).map(|o| {
            if item >= self.items.len() {
                o.first_line.as_deref().unwrap_or(&o.style)
            } else {
                &o.style
            }
        })
    }

    /// The fragment of the element opened by item `open` on the line being finished, if it
    /// paints. `x` is the left of its margin box when `first` (it starts on this line) and the
    /// line's pen start otherwise.
    fn start_box(
        &self,
        open: usize,
        x: f32,
        baseline: f32,
        before_fragment: usize,
        first: bool,
    ) -> Option<InlineBoxFragment> {
        let o = self.open_item(open)?;
        let s = self.open_style(open)?;
        let bw = s.border_width;
        let has_border = [bw.top, bw.right, bw.bottom, bw.left]
            .iter()
            .any(|w| *w > 0.0);
        let outline = inline_outline(s);
        if s.background_color.is_transparent() && !has_border && outline.is_none() {
            return None;
        }
        let f = vertical_metrics(self.text, s);
        let m = self.text.metrics(f.font, f.size);
        let (ascent, descent) = (finite(m.ascent), finite(m.descent));
        let padding = EdgeSizes {
            top: resolve_lp(s.padding.top, self.width),
            right: resolve_lp(s.padding.right, self.width),
            bottom: resolve_lp(s.padding.bottom, self.width),
            left: resolve_lp(s.padding.left, self.width),
        };
        let border = EdgeSizes {
            top: non_negative(bw.top),
            right: 0.0,
            bottom: non_negative(bw.bottom),
            left: if first { non_negative(bw.left) } else { 0.0 },
        };
        let margin_left = if first {
            resolve_margin(s.margin.left, self.width).unwrap_or(0.0)
        } else {
            0.0
        };
        let top = baseline - ascent - padding.top - border.top;
        Some(InlineBoxFragment {
            node: o.node,
            before_fragment,
            rect: Rect {
                x: finite(x + margin_left),
                y: finite(top),
                width: 0.0,
                height: finite(
                    ascent + descent + padding.top + padding.bottom + border.top + border.bottom,
                ),
            },
            border,
            background_color: s.background_color,
            border_color: s.border_color,
            border_style: s.border_style,
            opacity: o.alpha.clamp(0.0, 1.0),
            visible: s.visibility == lode_css::Visibility::Visible,
            outline,
        })
    }

    /// Vertical placement of the content of one line (CSS 2.1 §10.8): the offset of every run's
    /// baseline from its frame's baseline, the frames (the line's baseline and one per `top` /
    /// `bottom` aligned element) and the resulting line box height. `runs` are the merged runs
    /// of the line; the elements in `self.open` are open at its start. Linear in the number of
    /// runs and open elements.
    fn align_line(&mut self, runs: &[LineRun]) -> LineAlign {
        let strut = self.cur_strut();
        let mut frames = vec![Frame {
            top_bottom: None,
            extent: Some((strut.above, strut.below)),
            baseline: 0.0,
        }];
        let mut stack: Vec<(ItemFont, usize, f32)> = Vec::new();
        let mut start = Vec::new();
        for i in 0..self.open.len() {
            let item = self.open[i];
            let placed = self.enter_element(item, &stack, &mut frames);
            start.push((placed.1, placed.2));
            stack.push(placed);
        }
        let mut placed_runs = Vec::with_capacity(runs.len());
        for (item, ..) in runs {
            let (frame, dy) = match self.items.get(self.real(*item)) {
                Some(InlineItem::Open(_)) => {
                    let placed = self.enter_element(*item, &stack, &mut frames);
                    stack.push(placed);
                    (placed.1, placed.2)
                }
                Some(InlineItem::Close) => {
                    stack.pop();
                    (0, 0.0)
                }
                other => {
                    let (own, va) =
                        match (other, self.atomics.get(*item).and_then(|a| a.as_deref())) {
                            (Some(InlineItem::Atomic(a)), Some(placed)) => {
                                let mut f = strut;
                                let lh = used_line_height(self.text, &a.node.style);
                                (f.above, f.below) = (placed.above, placed.below);
                                (f.ascent, f.descent, f.line_height) =
                                    (placed.above, placed.below, lh);
                                (f, a.node.style.vertical_align)
                            }
                            _ => (self.item_font(*item), VerticalAlign::Baseline),
                        };
                    let place = place_box(va, &own, stack.last().unwrap_or(&(strut, 0, 0.0)));
                    let (frame, dy) = match place {
                        Place::Shift(frame, dy) => (frame, dy),
                        Place::Aligned(kind) => {
                            frames.push(Frame {
                                top_bottom: Some(kind),
                                extent: None,
                                baseline: 0.0,
                            });
                            (frames.len() - 1, 0.0)
                        }
                    };
                    if let Some(f) = frames.get_mut(frame) {
                        let (a, b) = (own.above - dy, own.below + dy);
                        f.extent = Some(f.extent.map_or((a, b), |(x, y)| (x.max(a), y.max(b))));
                    }
                    (frame, dy)
                }
            };
            placed_runs.push((frame, dy));
        }
        // The line fits everything in the root frame, then grows to the tallest aligned box
        // (the extra goes below the baseline).
        let (above, below) = frames[0].extent.unwrap_or((strut.above, strut.below));
        let mut height = finite(above + below);
        for f in &frames[1..] {
            if let Some((a, b)) = f.extent {
                height = height.max(finite(a + b));
            }
        }
        let root_baseline = finite(self.y + above);
        for f in &mut frames {
            f.baseline = match (f.top_bottom, f.extent) {
                (Some(VerticalAlign::Top), Some((a, _))) => finite(self.y + a),
                (Some(_), Some((_, b))) => finite(self.y + height - b),
                _ => root_baseline,
            };
        }
        LineAlign {
            height,
            root_baseline,
            frames,
            start,
            runs: placed_runs,
        }
    }

    /// Enters the inline element opened by item `item` inside `stack`'s top: its font and the
    /// frame and offset of its own baseline.
    fn enter_element(
        &self,
        item: usize,
        stack: &[(ItemFont, usize, f32)],
        frames: &mut Vec<Frame>,
    ) -> (ItemFont, usize, f32) {
        let Some(style) = self.open_style(item) else {
            return stack.last().copied().unwrap_or((self.cur_strut(), 0, 0.0));
        };
        let own = vertical_metrics(self.text, style);
        let parent = stack.last().copied().unwrap_or((self.cur_strut(), 0, 0.0));
        match place_box(style.vertical_align, &own, &parent) {
            Place::Shift(frame, dy) => (own, frame, dy),
            Place::Aligned(kind) => {
                frames.push(Frame {
                    top_bottom: Some(kind),
                    extent: None,
                    baseline: 0.0,
                });
                (own, frames.len() - 1, 0.0)
            }
        }
    }

    /// `text-overflow: ellipsis` (CSS Overflow 3 §5.1): when the content of a finished line
    /// (`line` = left edge, available width and baseline) extends past its right edge, removes
    /// whole shaping clusters (and atomic inlines that do not fit entirely) from the end until
    /// the U+2026 of the block's own font fits after what is left, and appends the ellipsis.
    /// Inline element boxes are cut where the remaining content ends (their end edge is dropped
    /// with the removed content). If not even the ellipsis fits it is placed at the line start and
    /// clipped by the block's `overflow`. Deviations: the ellipsis has no text decoration, and
    /// clusters are the shaper's (a base with its combining marks stays together, but ligature
    /// pieces may separate). Linear in the line's glyphs. A right-to-left block truncates at its
    /// left edge instead ([`Self::apply_ellipsis_rtl`]).
    fn apply_ellipsis(
        &self,
        style: &ComputedStyle,
        line: (f32, f32, f32),
        fragments: &mut Vec<TextFragment>,
        atomics: &mut Vec<AtomicInline>,
        boxes: &mut [InlineBoxFragment],
    ) {
        let (left, avail, baseline) = line;
        let limit = finite(left + avail);
        if self.rtl {
            self.apply_ellipsis_rtl(style, line, fragments, atomics, boxes);
            return;
        }
        let right_of = |a: &AtomicInline| {
            let m = a.layout.dimensions.margin_box();
            finite(m.x + m.width)
        };
        let content_end = fragments
            .iter()
            .map(|f| finite(f.origin.x + f.width))
            .chain(atomics.iter().map(right_of))
            .fold(f32::MIN, f32::max);
        if content_end <= limit + FIT_EPSILON {
            return;
        }
        let Some(node) = fragments.last().map(|f| f.node).or_else(|| {
            self.items.iter().find_map(|i| match i {
                InlineItem::Text { node, .. } => Some(*node),
                _ => None,
            })
        }) else {
            return;
        };
        let font = select_font(self.text, style);
        let size = font_size(style);
        let run = self.text.shape(font, size, "\u{2026}");
        let budget = finite(limit - non_negative(finite(run.width))).max(left) + FIT_EPSILON;
        // Fragments: keep those that fit, cut the first that does not at a cluster boundary, and
        // drop everything after it.
        let mut kept = Vec::with_capacity(fragments.len());
        for mut f in std::mem::take(fragments) {
            if finite(f.origin.x + f.width) > budget {
                let room = budget - f.origin.x;
                let (mut width, mut n) = (0.0f32, 0);
                while let Some(first) = f.glyphs.get(n) {
                    let cluster = first.cluster;
                    let group = f.glyphs[n..]
                        .iter()
                        .take_while(|g| g.cluster == cluster)
                        .count();
                    let advance: f32 = f.glyphs[n..n + group].iter().map(|g| g.x_advance).sum();
                    if width + advance > room {
                        let mut cut = (cluster as usize).min(f.text.len());
                        while !f.text.is_char_boundary(cut) {
                            cut -= 1;
                        }
                        f.text.truncate(cut);
                        f.glyphs.truncate(n);
                        f.width = finite(width);
                        break;
                    }
                    width += advance;
                    n += group;
                }
                if !f.glyphs.is_empty() {
                    kept.push(f);
                }
                break;
            }
            kept.push(f);
        }
        *fragments = kept;
        atomics.retain(|a| right_of(a) <= budget);
        let end = fragments
            .iter()
            .map(|f| finite(f.origin.x + f.width))
            .chain(atomics.iter().map(right_of))
            .fold(left, f32::max);
        for b in boxes.iter_mut() {
            if b.rect.x + b.rect.width > end {
                b.rect.width = non_negative(finite(end - b.rect.x));
                b.border.right = 0.0;
            }
            b.before_fragment = b.before_fragment.min(fragments.len());
        }
        for a in atomics.iter_mut() {
            a.before_fragment = a.before_fragment.min(fragments.len());
        }
        fragments.push(TextFragment {
            node,
            text: "\u{2026}".to_string(),
            font,
            font_size: size,
            color: style.color,
            origin: Point {
                x: end,
                y: baseline,
            },
            glyphs: run.glyphs,
            width: run.width,
            decorations: Vec::new(),
            shadows: style.text_shadow.clone(),
            opacity: 1.0,
            visible: style.visibility == lode_css::Visibility::Visible,
            skew: style.synthetic_skew(),
        });
    }

    /// [`Self::apply_ellipsis`] for a right-to-left block: the end edge is the left one. Content
    /// that extends past it (an overflowing line is aligned to the right edge) is removed from
    /// its visual left end, by whole clusters, until the ellipsis fits to the left of what is
    /// left, and the ellipsis is put there. Fragments are in logical order but placed visually,
    /// so they are told apart by position. Linear in the line's glyphs.
    fn apply_ellipsis_rtl(
        &self,
        style: &ComputedStyle,
        line: (f32, f32, f32),
        fragments: &mut Vec<TextFragment>,
        atomics: &mut Vec<AtomicInline>,
        boxes: &mut [InlineBoxFragment],
    ) {
        let (left, avail, baseline) = line;
        let limit = finite(left + avail);
        let left_of = |a: &AtomicInline| finite(a.layout.dimensions.margin_box().x);
        let content_start = fragments
            .iter()
            .map(|f| finite(f.origin.x))
            .chain(atomics.iter().map(left_of))
            .fold(f32::MAX, f32::min);
        if content_start >= left - FIT_EPSILON {
            return;
        }
        let Some(node) = fragments.first().map(|f| f.node).or_else(|| {
            self.items.iter().find_map(|i| match i {
                InlineItem::Text { node, .. } => Some(*node),
                _ => None,
            })
        }) else {
            return;
        };
        let font = select_font(self.text, style);
        let size = font_size(style);
        let run = self.text.shape(font, size, "\u{2026}");
        let budget = finite(left + non_negative(finite(run.width))).min(limit) - FIT_EPSILON;
        // Fragments (in order): keep those that start at or right of the budget, cut the one
        // that crosses it at a cluster boundary, drop those left of it. `map[i]` is how many
        // fragments before the original `i` are kept (to fix up the indices below).
        let mut map = Vec::with_capacity(fragments.len() + 1);
        let mut kept = Vec::with_capacity(fragments.len());
        for mut f in std::mem::take(fragments) {
            map.push(kept.len());
            if finite(f.origin.x) >= budget {
                kept.push(f);
                continue;
            }
            if finite(f.origin.x + f.width) <= budget {
                continue;
            }
            // Drop the leading clusters that start left of the budget.
            let mut x = f.origin.x;
            let mut n = 0;
            while let Some(first) = f.glyphs.get(n) {
                if x >= budget {
                    break;
                }
                let cluster = first.cluster;
                let group = f.glyphs[n..]
                    .iter()
                    .take_while(|g| g.cluster == cluster)
                    .count();
                x = finite(
                    x + f.glyphs[n..n + group]
                        .iter()
                        .map(|g| g.x_advance)
                        .sum::<f32>(),
                );
                n += group;
            }
            if n >= f.glyphs.len() {
                continue;
            }
            let descending =
                f.glyphs.len() > 1 && f.glyphs[0].cluster > f.glyphs[f.glyphs.len() - 1].cluster;
            if n > 0 {
                if descending {
                    // A right-to-left run: the glyphs on the left are the end of the text.
                    let mut cut = (f.glyphs[n - 1].cluster as usize).min(f.text.len());
                    while !f.text.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    f.text.truncate(cut);
                } else {
                    let mut cut = (f.glyphs[n].cluster as usize).min(f.text.len());
                    while !f.text.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    f.text.drain(..cut);
                    let cut = u32::try_from(cut).unwrap_or(u32::MAX);
                    for g in &mut f.glyphs[n..] {
                        g.cluster = g.cluster.saturating_sub(cut);
                    }
                }
                f.glyphs.drain(..n);
                f.width = non_negative(finite(f.origin.x + f.width - x));
                f.origin.x = x;
            }
            kept.push(f);
        }
        map.push(kept.len());
        *fragments = kept;
        atomics.retain(|a| left_of(a) >= budget);
        let start = fragments
            .iter()
            .map(|f| finite(f.origin.x))
            .chain(atomics.iter().map(left_of))
            .fold(limit, f32::min);
        for b in boxes.iter_mut() {
            if b.rect.x < start {
                b.rect.width = non_negative(finite(b.rect.x + b.rect.width - start));
                b.rect.x = start;
                b.border.left = 0.0;
            }
            b.before_fragment = map[b.before_fragment.min(map.len() - 1)];
        }
        for a in atomics.iter_mut() {
            a.before_fragment = map[a.before_fragment.min(map.len() - 1)];
        }
        fragments.push(TextFragment {
            node,
            text: "\u{2026}".to_string(),
            font,
            font_size: size,
            color: style.color,
            origin: Point {
                x: finite(start - run.width),
                y: baseline,
            },
            glyphs: run.glyphs,
            width: run.width,
            decorations: Vec::new(),
            shadows: style.text_shadow.clone(),
            opacity: 1.0,
            visible: style.visibility == lode_css::Visibility::Visible,
            skew: style.font_style.skew(),
        });
    }

    /// Lays out the pieces of one line. With `carry`, start edges left at the end of the line (no
    /// content follows them on it) are taken off and returned for the next line.
    fn finish_line(&mut self, mut pieces: Vec<Piece>, carry: bool) -> Vec<Piece> {
        // Hanging spaces after the last content go; end edges after them stay.
        let last_content = pieces.iter().rposition(|p| !p.hang && p.edge == Edge::None);
        let mut index = 0;
        let mut hanging = 0.0f32;
        pieces.retain_mut(|p| {
            index += 1;
            let trailing = !last_content.is_some_and(|k| index <= k + 1);
            if p.hang && trailing && p.keep {
                // Preserved trailing spaces stay but take no part in alignment.
                hanging += p.width;
                p.hung = true;
            }
            !p.hang || !trailing || p.keep
        });
        let mut carried = Vec::new();
        if carry && let Some(k) = pieces.iter().rposition(|p| p.edge != Edge::Open) {
            carried = pieces.split_off(k + 1);
        }
        let (line_x, avail) = (self.line_x(), self.line_width());
        // Soft-wrapped lines follow `text-align`; the last line of the block and lines before a
        // forced break (the calls without `carry`) follow `text-align-last`.
        // `start` / `end` are the left / right side of a left-to-right block and the right / left
        // side of a right-to-left one (CSS Text 3 §6.1).
        let (start, end) = if self.rtl {
            (TextAlign::Right, TextAlign::Left)
        } else {
            (TextAlign::Left, TextAlign::Right)
        };
        let align = if carry {
            self.align
        } else {
            match self.align_last {
                TextAlignLast::Auto if self.align == TextAlign::Justify => TextAlign::Start,
                TextAlignLast::Auto => self.align,
                TextAlignLast::Left => TextAlign::Left,
                TextAlignLast::Right => TextAlign::Right,
                TextAlignLast::Start => TextAlign::Start,
                TextAlignLast::End => TextAlign::End,
                TextAlignLast::Center => TextAlign::Center,
                TextAlignLast::Justify => TextAlign::Justify,
            }
        };
        let align = match align {
            TextAlign::Start => start,
            TextAlign::End => end,
            a => a,
        };
        // Bidi: the line's pieces are reordered visually below when any of them is not at
        // level 0 or the paragraph is right to left.
        let line_bidi = self.base_level() != 0 || pieces.iter().any(|p| p.level != 0);
        if line_bidi {
            // L1: white space at the end of the line takes the paragraph level.
            let base = self.base_level();
            for p in pieces.iter_mut().rev() {
                if p.edge != Edge::None {
                    continue;
                }
                if !p.text.is_empty() && p.text.chars().all(char::is_whitespace) {
                    p.level = base;
                } else {
                    break;
                }
            }
        }
        if align == TextAlign::Justify {
            justify(&mut pieces, avail);
        }
        // (item, text, glyphs, width, small capitals, bidi level). Pieces at an odd level are not
        // merged: their glyphs are in visual order, so joining two would swap them.
        let mut runs: Vec<LineRun> = Vec::new();
        for piece in pieces {
            let piece_text = piece.text;
            match runs.last_mut() {
                Some(last)
                    if last.0 == piece.item
                        && last.4 == piece.small
                        && last.5 == piece.level
                        && piece.level % 2 == 0 =>
                {
                    let offset = u32::try_from(last.1.len()).unwrap_or(u32::MAX);
                    last.1.push_str(&piece_text);
                    last.2.extend(piece.glyphs.into_iter().map(|mut g| {
                        g.cluster = g.cluster.saturating_add(offset);
                        g
                    }));
                    last.3 += piece.width;
                }
                _ => runs.push((
                    piece.item,
                    piece_text,
                    piece.glyphs,
                    piece.width,
                    piece.small,
                    piece.level,
                )),
            }
        }
        let content_width = non_negative(finite(runs.iter().map(|r| r.3).sum::<f32>() - hanging));
        let slack = non_negative(avail - content_width);
        let shift = match align {
            // A justified line is already full; one that could not be stretches from the start.
            TextAlign::Left | TextAlign::Justify | TextAlign::Start | TextAlign::End => 0.0,
            TextAlign::Right => slack,
            TextAlign::Center => slack / 2.0,
        };
        // A line that overflows starts at the start edge, which is the right one in a
        // right-to-left block.
        let shift = if self.rtl && content_width > avail {
            finite(avail - content_width)
        } else {
            shift
        };
        let align = self.align_line(&runs);
        let height = align.height;
        let baseline = align.root_baseline;
        let mut pen = finite(line_x + shift);
        // Bidi lines: the left edge of every run after the visual reordering (L2), and the
        // extent of the line's content. Runs stay in logical order below, so the bookkeeping of
        // open elements is unchanged; only their positions come from here.
        let xs: Option<Vec<f32>> = (line_bidi && runs.len() <= MAX_BIDI_RUNS_PER_LINE).then(|| {
            let levels: Vec<u8> = runs.iter().map(|r| r.5).collect();
            let mut xs = vec![0.0; runs.len()];
            let mut x = pen;
            for i in bidi::visual_order(&levels) {
                xs[i] = x;
                x = finite(x + runs[i].3);
            }
            xs
        });
        let content = xs
            .as_ref()
            .map(|_| (pen, finite(pen + runs.iter().map(|r| r.3).sum::<f32>())));
        let mut spans: Vec<BoxSpan> = Vec::new();
        let mut fragments = Vec::with_capacity(runs.len());
        let mut atomics = Vec::new();
        // Inline element fragments of this line (tree order), and for the elements open on it,
        // innermost last: the index in `boxes` of the fragment, when the element paints one.
        let mut boxes: Vec<InlineBoxFragment> = Vec::new();
        let mut active: Vec<Option<usize>> = Vec::new();
        for i in 0..self.open.len() {
            let open = self.open[i];
            let own = align.baseline(align.start.get(i).copied());
            active.push(self.start_box(open, pen, own, 0, false).map(|b| {
                boxes.push(b);
                spans.push(BoxSpan::new(open, self.open_levels.get(open)));
                boxes.len() - 1
            }));
        }
        let mut first_pen = pen;
        for (run_index, (item, text, glyphs, width, small, _)) in runs.into_iter().enumerate() {
            let base = align.baseline(align.runs.get(run_index).copied());
            if let Some(xs) = &xs {
                pen = xs[run_index];
            }
            match self.items.get(self.real(item)) {
                Some(InlineItem::Open(_)) => {
                    self.open.push(item);
                    active.push(
                        self.start_box(item, pen, base, fragments.len(), true)
                            .map(|b| {
                                boxes.push(b);
                                let mut span = BoxSpan::new(item, self.open_levels.get(item));
                                span.opened = Some((pen, width));
                                spans.push(span);
                                boxes.len() - 1
                            }),
                    );
                    pen = finite(pen + width);
                    continue;
                }
                Some(InlineItem::Close) => {
                    if let Some(Some(slot)) = active.last()
                        && let Some(span) = spans.get_mut(*slot)
                    {
                        span.closed = Some((pen, width));
                    }
                    if let (Some(open), Some(slot)) = (self.open.pop(), active.pop())
                        && let Some(b) = slot.and_then(|i| boxes.get_mut(i))
                        && let Some(os) = self.open_style(open)
                    {
                        let right = non_negative(os.border_width.right);
                        let pad = resolve_lp(os.padding.right, self.width);
                        b.border.right = right;
                        b.rect.width = finite(pen + pad + right - b.rect.x);
                    }
                    pen = finite(pen + width);
                    continue;
                }
                _ => {}
            }
            let Some(InlineItem::Text { node, .. }) = self.items.get(self.real(item)) else {
                if self.probe {
                    continue;
                }
                if let Some(mut placed) = self.atomics.get_mut(item).and_then(Option::take) {
                    translate(&mut placed.layout, pen, finite(base - placed.above));
                    atomics.push(AtomicInline {
                        before_fragment: fragments.len(),
                        layout: placed.layout,
                    });
                }
                pen = finite(pen + width);
                continue;
            };
            let Some(style) = text_style(self.items, item) else {
                continue;
            };
            let f = self.item_font(item);
            let decorations = if width > 0.0 {
                self.decoration_lines(&style.text_decorations, f, base)
            } else {
                Vec::new()
            };
            fragments.push(TextFragment {
                node: *node,
                text,
                font: f.font,
                font_size: if small {
                    f.size * SMALL_CAPS_SCALE
                } else {
                    f.size
                },
                color: style.color,
                origin: Point { x: pen, y: base },
                glyphs,
                width,
                decorations,
                shadows: style.text_shadow.clone(),
                opacity: style.opacity.clamp(0.0, 1.0),
                visible: style.visibility == lode_css::Visibility::Visible,
                skew: style.synthetic_skew(),
            });
            pen = finite(pen + width);
        }
        // Elements still open continue on the next line: their fragment ends here, without an
        // end edge.
        for slot in active.into_iter().flatten() {
            if let Some(b) = boxes.get_mut(slot) {
                b.rect.width = finite(pen - b.rect.x);
            }
        }
        // Bidi lines: the inline boxes span their own edges (and the line's content where an
        // edge is on another line), on the sides their direction gives them. A box whose
        // content is split visually by the reordering is drawn as one rectangle over its extent.
        if let Some((lo, hi)) = content {
            for (b, sp) in boxes.iter_mut().zip(&spans) {
                let Some(os) = self.open_style(sp.item) else {
                    continue;
                };
                let margin = |m| resolve_margin(m, self.width).unwrap_or(0.0);
                let (ml, mr) = (margin(os.margin.left), margin(os.margin.right));
                let bw = os.border_width;
                let (left, right);
                if sp.rtl {
                    right = sp.opened.map_or(hi, |(x, w)| x + w - mr);
                    left = sp.closed.map_or(lo, |(x, _)| x + ml);
                    b.border.right = if sp.opened.is_some() {
                        non_negative(bw.right)
                    } else {
                        0.0
                    };
                    b.border.left = if sp.closed.is_some() {
                        non_negative(bw.left)
                    } else {
                        0.0
                    };
                } else {
                    left = sp.opened.map_or(lo, |(x, _)| x + ml);
                    right = sp.closed.map_or(hi, |(x, w)| x + w - mr);
                    b.border.left = if sp.opened.is_some() {
                        non_negative(bw.left)
                    } else {
                        0.0
                    };
                    b.border.right = if sp.closed.is_some() {
                        non_negative(bw.right)
                    } else {
                        0.0
                    };
                }
                b.rect.x = finite(left);
                b.rect.width = finite(right - left);
            }
            first_pen = lo;
            pen = hi;
        }
        // The background of the `::first-line` wrapper: an inline box around the whole line.
        if self.lines.is_empty()
            && !self.probe
            && let Some(fl) = self.first_line
            && !fl.style.background_color.is_transparent()
            && pen > first_pen
        {
            let f = vertical_metrics(self.text, &fl.style);
            boxes.insert(
                0,
                InlineBoxFragment {
                    node: fl.node,
                    before_fragment: 0,
                    rect: Rect {
                        x: first_pen,
                        y: finite(baseline - f.ascent),
                        width: finite(pen - first_pen),
                        height: finite(f.ascent + f.descent),
                    },
                    border: EdgeSizes::default(),
                    background_color: fl.style.background_color,
                    border_color: fl.style.border_color,
                    border_style: fl.style.border_style,
                    opacity: 1.0,
                    visible: fl.style.visibility == lode_css::Visibility::Visible,
                    outline: None,
                },
            );
        }
        if let Some(style) = self.ellipsis {
            self.apply_ellipsis(
                style,
                (line_x, avail, baseline),
                &mut fragments,
                &mut atomics,
                &mut boxes,
            );
        }
        boxes.retain(|b| b.rect.width > 0.0);
        self.lines.push(LineBox {
            rect: Rect {
                x: line_x,
                y: self.y,
                width: avail,
                height,
            },
            baseline,
            fragments,
            atomics,
            inline_boxes: boxes,
        });
        self.y = finite(self.y + height);
        self.refresh_range();
        carried
    }
}

/// The outline an inline element paints around each fragment, if it has a visible one.
fn inline_outline(s: &ComputedStyle) -> Option<crate::InlineOutline> {
    let w = s.outline_width;
    (s.outline_style != lode_css::BorderStyle::None
        && w.is_finite()
        && w > 0.0
        && s.outline_offset.is_finite()
        && !s.outline_color.is_transparent())
    .then_some(crate::InlineOutline {
        width: w,
        offset: s.outline_offset,
        style: s.outline_style,
        color: s.outline_color,
        radius: s.border_radius,
    })
}

/// A merged run of a line: `(item, text, glyphs, width, small capitals, bidi level)`.
type LineRun = (usize, String, Vec<ShapedGlyph>, f32, bool, u8);

/// Where the edges of an inline box that paints are on a reordered line (see
/// [`InlineContext::finish_line`]): `(left, width)` of its start and end edge pieces when they
/// are on the line.
#[derive(Debug, Clone, Copy)]
struct BoxSpan {
    /// The `Open` item of the element.
    item: usize,
    opened: Option<(f32, f32)>,
    closed: Option<(f32, f32)>,
    /// The edges are at an odd bidi level: the start edge is the right one.
    rtl: bool,
}

impl BoxSpan {
    fn new(item: usize, level: Option<&u8>) -> BoxSpan {
        BoxSpan {
            item,
            opened: None,
            closed: None,
            rtl: level.is_some_and(|l| l % 2 == 1),
        }
    }
}

/// A reference frame of a line for `vertical-align` offsets: the line's baseline (frame 0) or the
/// `top` / `bottom` aligned element whose content is positioned relative to it.
#[derive(Debug)]
struct Frame {
    /// `Top` or `Bottom` for an aligned element, `None` for the root frame.
    top_bottom: Option<VerticalAlign>,
    /// Extent above and below the frame's baseline of the boxes in it, once it has any.
    extent: Option<(f32, f32)>,
    /// Absolute y of the frame's baseline.
    baseline: f32,
}

/// The result of [`InlineContext::align_line`].
struct LineAlign {
    height: f32,
    root_baseline: f32,
    frames: Vec<Frame>,
    /// (frame, offset) of the elements open at the start of the line.
    start: Vec<(usize, f32)>,
    /// (frame, offset) of every run of the line (for `Open` runs: of the element).
    runs: Vec<(usize, f32)>,
}

impl LineAlign {
    /// Absolute baseline of a (frame, offset below the frame's baseline) placement.
    fn baseline(&self, placed: Option<(usize, f32)>) -> f32 {
        let (frame, dy) = placed.unwrap_or((0, 0.0));
        let base = self
            .frames
            .get(frame)
            .map_or(self.root_baseline, |f| f.baseline);
        finite(base + dy)
    }
}

enum Place {
    /// In a frame, `dy` px below its baseline.
    Shift(usize, f32),
    /// `top` / `bottom`: a new frame, aligned with the line box edge.
    Aligned(VerticalAlign),
}

/// `sub` lowers the baseline by this part of the parent's font size.
const SUB_SHIFT: f32 = 0.2;
/// `super` raises the baseline by this part of the parent's font size.
const SUPER_SHIFT: f32 = 0.34;

/// Where a box with metrics `own` and `vertical-align: va` goes inside `parent` (its font, frame
/// and baseline offset in that frame). Offsets are y-down: positive lowers the box.
fn place_box(va: VerticalAlign, own: &ItemFont, parent: &(ItemFont, usize, f32)) -> Place {
    let (pf, frame, pdy) = parent;
    let shift = match va {
        VerticalAlign::Top | VerticalAlign::Bottom => return Place::Aligned(va),
        VerticalAlign::Baseline => 0.0,
        VerticalAlign::Sub => pf.size * SUB_SHIFT,
        VerticalAlign::Super => -pf.size * SUPER_SHIFT,
        VerticalAlign::TextTop => own.ascent - pf.ascent,
        VerticalAlign::TextBottom => pf.descent - own.descent,
        VerticalAlign::Middle => -pf.x_height / 2.0 - (own.below - own.above) / 2.0,
        VerticalAlign::Length(lp) => -match lp {
            LengthPercentage::Px(px) => px,
            LengthPercentage::Percent(p) => p / 100.0 * own.line_height,
            LengthPercentage::Calc(c) => c.resolve(own.line_height),
        },
    };
    Place::Shift(*frame, finite(pdy + finite(shift)))
}

/// The largest tab stop distance in px. `tab-size` is already clamped to 1e7 (px or spaces) when
/// computed; a count times a wide space advance is clamped to this again. Placing a tab is a
/// division and a remainder, so it costs the same however large the value is.
pub(crate) const MAX_TAB_STOP: f32 = 1e7;

/// What a tab needs from its run's font: the advance of U+0020 (with `letter-spacing` and
/// `word-spacing`) and an
/// invisible glyph to carry the tab's width.
pub(crate) struct TabContext {
    space: f32,
    glyph: ShapedGlyph,
}

impl TabContext {
    pub(crate) fn new<T: TextSystem>(
        text: &T,
        font: FontId,
        size: f32,
        spacing: (f32, f32),
    ) -> Self {
        let shaped = shape_spaced(text, font, size, " ", spacing, false);
        let glyph = shaped.glyphs.first().copied().unwrap_or(ShapedGlyph {
            font,
            glyph_id: 0,
            cluster: 0,
            x_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
        });
        TabContext {
            space: non_negative(shaped.width),
            glyph,
        }
    }

    /// The width of a tab at distance `x` from the content edge: up to the next multiple of the
    /// tab stop distance (CSS Text 3 §4.2), a whole stop when `x` is on one, and 0 when `tab-size`
    /// is 0.
    pub(crate) fn advance(&self, tab: TabSize, x: f32) -> f32 {
        let stop = match tab {
            TabSize::Count(n) => finite(n) * self.space,
            TabSize::Length(l) => finite(l),
        };
        let stop = if stop.is_finite() {
            stop.clamp(0.0, MAX_TAB_STOP)
        } else {
            0.0
        };
        if stop <= 0.0 {
            return 0.0;
        }
        non_negative((stop - finite(x).rem_euclid(stop)).clamp(0.0, stop))
    }

    /// The glyph for a tab `width` px wide: the space glyph with the tab's advance.
    pub(crate) fn glyph(&self, width: f32) -> ShapedGlyph {
        ShapedGlyph {
            cluster: 0,
            x_advance: width,
            x_offset: 0.0,
            y_offset: 0.0,
            ..self.glyph
        }
    }
}

/// The width of `s` laid out from distance `x` from the content edge, tabs included.
pub(crate) fn tabbed_width<T: TextSystem>(
    text: &T,
    font: FontId,
    size: f32,
    spacing: (f32, f32),
    tab: TabSize,
    s: &str,
    x: f32,
) -> f32 {
    if !s.contains('\t') {
        return non_negative(shape_spaced(text, font, size, s, spacing, false).width);
    }
    let ctx = TabContext::new(text, font, size, spacing);
    let mut at = x;
    for chunk in s.split_inclusive('\t') {
        let body = chunk.strip_suffix('\t');
        let plain = body.unwrap_or(chunk);
        if !plain.is_empty() {
            at = finite(
                at + non_negative(shape_spaced(text, font, size, plain, spacing, false).width),
            );
        }
        if body.is_some() {
            at = finite(at + ctx.advance(tab, at));
        }
    }
    non_negative(at - x)
}

/// What [`cluster_widths`] needs to know about an inline item: font, size, (letter, word) spacing and, for
/// an atomic inline, its advance.
pub(crate) type RunInfo = (FontId, f32, (f32, f32), Option<f32>);

/// The grapheme clusters of `range` of the paragraph as (start offset, width px), in text order:
/// the shaper's clusters per run, one cluster per atomic inline. A run boundary is a cluster
/// boundary. Cost is linear in the length of the range.
pub(crate) fn cluster_widths<T: TextSystem>(
    text: &T,
    p: &Paragraph,
    range: Range<usize>,
    mut info: impl FnMut(usize) -> RunInfo,
) -> Vec<(usize, f32)> {
    let mut out: Vec<(usize, f32)> = Vec::new();
    let first = p.runs.partition_point(|r| r.range.end <= range.start);
    for run in p.runs[first..]
        .iter()
        .take_while(|r| r.range.start < range.end)
    {
        let lo = range.start.max(run.range.start);
        let hi = range.end.min(run.range.end);
        let Some(slice) = p.text.get(lo..hi).filter(|s| !s.is_empty()) else {
            continue;
        };
        let (font, mut size, spacing, atomic) = info(run.item);
        if run.small {
            size *= SMALL_CAPS_SCALE;
        }
        if run.atomic {
            out.push((lo, non_negative(atomic.unwrap_or(0.0))));
            continue;
        }
        let shaped = shape_spaced(text, font, size, slice, spacing, false);
        let mut run_clusters: Vec<(usize, f32)> = Vec::new();
        for g in &shaped.glyphs {
            let at = lo.saturating_add(usize::try_from(g.cluster).unwrap_or(usize::MAX));
            if !p.text.is_char_boundary(at) || at >= hi {
                continue;
            }
            match run_clusters.last_mut() {
                Some(c) if c.0 == at => c.1 += g.x_advance,
                _ => run_clusters.push((at, g.x_advance)),
            }
        }
        // Right-to-left shaping lists clusters in descending order.
        run_clusters.sort_by_key(|c| c.0);
        run_clusters.dedup_by(|later, kept| {
            let same = later.0 == kept.0;
            if same {
                kept.1 += later.1;
            }
            same
        });
        if run_clusters.first().is_none_or(|c| c.0 != lo) {
            // The shaper reported nothing at the start (no glyphs): one zero-width cluster.
            run_clusters.insert(0, (lo, 0.0));
        }
        out.extend(run_clusters.into_iter().map(|(o, w)| (o, non_negative(w))));
    }
    out
}

/// Whether `overflow-wrap` lets a line break at byte `offset` (strictly inside the paragraph)
/// when a word does not fit: wrapping is on and the run before or after (the one that decides
/// when both belong to one item) has `break-word` or `anywhere`.
fn emergency_allowed(p: &Paragraph, offset: usize) -> bool {
    if offset == 0 || offset >= p.text.len() {
        return false;
    }
    let breaks = |r: &crate::whitespace::Run| r.wrap && r.overflow_wrap != OverflowWrap::Normal;
    match (p.run_at(offset - 1), p.run_at(offset)) {
        (Some(a), Some(b)) if a.item == b.item => breaks(a),
        (Some(a), Some(b)) => breaks(a) || breaks(b),
        _ => false,
    }
}

/// Whether `c` is a word separator that justification may stretch (CSS Text 3 §6.4.1; of the
/// word-separator characters only U+0020 and U+00A0 are handled).
fn is_word_separator(c: char) -> bool {
    c == ' ' || c == '\u{a0}'
}

/// Distributes the free space of a line `avail` px wide equally over its justification
/// opportunities by widening the glyph advance of each separator cluster (the last glyph of the
/// cluster). Does nothing when the line overflows, is full or has no opportunity, and skips
/// hanging spaces.
fn justify(pieces: &mut [Piece], avail: f32) {
    let used: f32 = pieces.iter().filter(|p| !p.hung).map(|p| p.width).sum();
    let free = finite(avail - used);
    // The glyph that takes the extra space of each separator cluster.
    let slots = |p: &Piece| -> Vec<usize> {
        if p.hung {
            return Vec::new();
        }
        let mut out = Vec::new();
        for (i, g) in p.glyphs.iter().enumerate() {
            let ends_cluster = p.glyphs.get(i + 1).is_none_or(|n| n.cluster != g.cluster);
            let sep = usize::try_from(g.cluster)
                .ok()
                .and_then(|c| p.text.get(c..))
                .and_then(|t| t.chars().next())
                .is_some_and(is_word_separator);
            if ends_cluster && sep {
                out.push(i);
            }
        }
        out
    };
    let count: usize = pieces.iter().map(|p| slots(p).len()).sum();
    if free <= FIT_EPSILON || count == 0 {
        return;
    }
    let extra = finite(free / count as f32);
    for p in pieces.iter_mut() {
        let slots = slots(p);
        for &i in &slots {
            if let Some(g) = p.glyphs.get_mut(i) {
                g.x_advance = finite(g.x_advance + extra);
            }
        }
        p.width = finite(p.width + extra * slots.len() as f32);
    }
}

/// The hyphen of a soft hyphen break: U+2010 if the font has a glyph for it, else U+002D.
pub(crate) fn hyphen_run<T: TextSystem>(
    text: &T,
    font: FontId,
    size_px: f32,
    spacing: (f32, f32),
) -> (String, lode_text::ShapedRun) {
    let first = shape_spaced(text, font, size_px, "\u{2010}", spacing, false);
    if !first.glyphs.is_empty() && first.glyphs.iter().all(|g| g.glyph_id != 0) {
        return ("\u{2010}".to_string(), first);
    }
    (
        "-".to_string(),
        shape_spaced(text, font, size_px, "-", spacing, false),
    )
}

/// Puts the hyphen `h` after the last content of `line`, before trailing element edges.
fn insert_hyphen(line: &mut Vec<Piece>, h: Piece) {
    let at = line
        .iter()
        .rposition(|p| p.edge == Edge::None)
        .map_or(line.len(), |k| k + 1);
    line.insert(at, h);
}

/// The cuts of a paragraph: allowed break offsets in increasing order (`true`
/// marks a mandatory break), ending with the paragraph end.
pub(crate) fn break_cuts<T: TextSystem>(text: &T, p: &Paragraph) -> Vec<(usize, bool)> {
    let _t = crate::timing::scope(crate::timing::Stage::LineBreaking);
    let len = p.text.len();
    let mut cuts: Vec<(usize, bool)> = Vec::new();
    for bo in text.break_opportunities(&p.text) {
        let o = bo.offset;
        if o == 0 || o >= len || !p.text.is_char_boundary(o) {
            continue;
        }
        if bo.mandatory || (wrap_allowed(p, o) && !kept_together(p, o)) {
            cuts.push((o, bo.mandatory));
        }
    }
    // Soft hyphens (`hyphens: manual`).
    for &o in &p.shy {
        if o > 0 && o < len && p.is_shy_cut(o) && wrap_allowed(p, o) {
            cuts.push((o, false));
        }
    }
    // `word-break: break-all`: letters and digits break like ideographs.
    if p.runs
        .iter()
        .any(|r| r.wrap && r.word_break == WordBreak::BreakAll)
    {
        for bo in text.break_opportunities_break_all(&p.text) {
            let o = bo.offset;
            if o > 0
                && o < len
                && p.text.is_char_boundary(o)
                && !bo.mandatory
                && break_all_at(p, o)
                && wrap_allowed(p, o)
            {
                cuts.push((o, false));
            }
        }
    }
    // CSS Text 3 §5.1: soft wrap opportunities before and after each atomic
    // inline. Not before a space that follows it: the opportunity after that
    // space serves, and a line never starts with a collapsible space.
    let bytes = p.text.as_bytes();
    for r in p.runs.iter().filter(|r| r.atomic) {
        for o in [r.range.start, r.range.end] {
            if o > 0 && o < len && bytes.get(o) != Some(&b' ') && wrap_allowed(p, o) {
                cuts.push((o, false));
            }
        }
    }
    // `break-spaces`: a soft wrap opportunity after every preserved space.
    for r in p.runs.iter().filter(|r| r.break_spaces) {
        for o in r.range.clone() {
            if bytes.get(o) == Some(&b' ') && o + 1 < len && wrap_allowed(p, o + 1) {
                cuts.push((o + 1, false));
            }
        }
    }
    cuts.sort_by_key(|c| c.0);
    cuts.dedup_by(|later, kept| {
        let same = later.0 == kept.0;
        if same {
            kept.1 |= later.1;
        }
        same
    });
    cuts.push((len, false));
    cuts
}

/// Whether `word-break: break-all` applies at `offset`: the run before or after (the one that
/// decides when both belong to one item) has it.
fn break_all_at(p: &Paragraph, offset: usize) -> bool {
    let all = |r: &crate::whitespace::Run| r.word_break == WordBreak::BreakAll;
    match (p.run_at(offset - 1), p.run_at(offset)) {
        (Some(a), Some(b)) if a.item == b.item => all(a),
        (Some(a), Some(b)) => all(a) || all(b),
        _ => false,
    }
}

/// `word-break: keep-all`: no soft wrap opportunity between two letters or digits (which in this
/// line breaker only exist between ideographs, kana and Hangul) when both sides are `keep-all`.
fn kept_together(p: &Paragraph, offset: usize) -> bool {
    let keep = |r: &crate::whitespace::Run| r.word_break == WordBreak::KeepAll;
    let (Some(a), Some(b)) = (p.run_at(offset - 1), p.run_at(offset)) else {
        return false;
    };
    if !(keep(a) && keep(b)) {
        return false;
    }
    let before = p.text[..offset].chars().next_back();
    let after = p.text[offset..].chars().next();
    before.is_some_and(char::is_alphanumeric) && after.is_some_and(char::is_alphanumeric)
}

/// Whether a soft wrap at byte `offset` (strictly inside the paragraph) is allowed.
fn wrap_allowed(p: &Paragraph, offset: usize) -> bool {
    match (p.run_at(offset - 1), p.run_at(offset)) {
        (Some(a), Some(b)) if a.item == b.item => a.wrap,
        (Some(a), Some(b)) => a.wrap || b.wrap,
        _ => true,
    }
}
