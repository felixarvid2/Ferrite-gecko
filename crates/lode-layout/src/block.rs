//! Block layout in normal flow (CSS 2.1 §10.3.3 widths, §10.6.3 heights,
//! §8.3.1 margin collapsing).
//!
//! Margin collapsing is implemented for: adjacent siblings; a parent and its
//! first in-flow child when no top border or padding separates them; a parent
//! with `height: auto` and its last in-flow child when no bottom border or
//! padding separates them; and boxes that collapse through (no height, no
//! border/padding, no line boxes, no non-empty children). Positive margins
//! combine by maximum, negative ones by minimum, and the result is their sum.
//! The margins of a box that establishes a block formatting context never collapse with its
//! children's and it is never collapsed through (see [`establishes_bfc`]); the root does too.
//! Simplifications: a box that collapses through is placed at the
//! position its top margin resolves to without its own bottom margin (as if it
//! had a bottom border). `min-height` above zero prevents collapsing through, and
//! a `min-height`/`max-height` that changes an auto height keeps the last child's bottom
//! margin inside the box.
//!
//! Out-of-flow boxes (`position: absolute | fixed`, CSS 2.1 §9.6) are not laid out with their
//! parent's flow. While the in-flow tree is laid out each one is recorded with its static
//! position ([`PendingAbs`]); the nearest ancestor that is positioned (any `position` other than
//! `static`) or has a `transform` or `filter` (for `fixed` boxes too, CSS Transforms 1 §3), or an
//! `inline-block`, then lays them out against its padding box once its own size
//! is known (§10.1, §10.3.7, §10.6.4) and appends them to its `children` (so they paint after the
//! in-flow content and are clipped by that box's `overflow`, as §11.1.1 requires). Boxes nothing
//! claims (and every `fixed` box) are laid out by the caller against the initial containing
//! block. The count of such boxes is capped at [`MAX_ABS_BOXES`].
//!
//! Floating block boxes (`float: left | right`, CSS 2.1 §9.5) are laid out in their parent's
//! flow order but take no space in it: a float is placed at the flow position (the top of the
//! next line box) against the left or right content edge, with its §10.3.5 width (shrink-to-fit
//! when `auto`, auto margins 0), and moved below the floats laid out before it that it does not
//! fit beside. Its margins do not collapse, it does not advance the flow cursor or the parent's
//! height, and it adds nothing to the parent's intrinsic widths. At most [`MAX_FLOATS`] per block
//! formatting context are laid out; further ones stay in flow. A float paints in tree order with
//! the in-flow content and is not a containing block. The floats of a block formatting context
//! live in [`BlockLayout::floats`] (absolute coordinates) and are shared by the in-flow blocks
//! nested in it that do not establish one themselves; [`BlockLayout::layout_block`] swaps in an
//! empty set for a box that does. A box that establishes a block formatting context is as tall as
//! its own floats (CSS 2.1 §10.6.7): an auto height grows to the bottom margin edge of the lowest
//! one, unless it has a definite height or size containment (the floats then overflow it), and
//! `min-height` / `max-height` clamp the grown height (§10.7). Inline layout shortens its lines by
//! the floats (see [`crate::inline`]) and a block that establishes a formatting context is
//! narrowed beside them ([`BlockLayout::avoid_floats`]).
//!
//! `clear` (CSS 2.1 §9.5.2) moves a block-level box down so that its top border edge is
//! below the bottom margin edge of the floats it clears; its own top margin still collapses
//! with the preceding margins above the clearance. A cleared float starts below the floats it
//! clears; the floats of the whole block formatting context are considered, the ancestors'
//! included.
//!
//! Boxes that establish a block formatting context (the root, `inline-block` boxes, flex
//! items, table cells, out-of-flow boxes, floats, `overflow` other than `visible`/`clip`, `flow-root`
//! and transformed boxes, see [`Flow`] and [`establishes_bfc`]) and flex containers (see [`crate::flex`]) never collapse margins with
//! their children. An `inline-block` gets its used width from the inline layout
//! (shrink-to-fit, CSS 2.1 §10.3.9) and its auto margins are 0.
//!
//! Tables (see [`crate::table`]) are formatting-context roots too: a block-level `table` gets its
//! width from [`BlockLayout::child_flow`] ([`Flow::Table`], auto margins centre it) and its
//! cells are laid out as [`Flow::Cell`] boxes by the table algorithm.

use lode_css::{
    BoxSizing, Clear, ComputedStyle, Display, Float, LengthPercentage, LengthPercentageAuto,
    Overflow, Position, SizeKeyword,
};
use lode_dom::Document;
use std::cell::Cell;
use std::collections::VecDeque;

use crate::box_gen::{BoxContent, BoxExtra, BoxNode};
use crate::flex::FlexArea;
use crate::inline::{layout_inline, vertical_metrics};
use crate::intrinsic::Intrinsic;
use crate::list::place_marker;
use crate::table::{TableArea, TableMetrics};
use crate::text_system::{MAX_COORD, TextSystem, finite, non_negative};
use crate::{Dimensions, EdgeSizes, LayoutBox, LineBox, ListMarker, Rect, translate};

/// A set of adjoining margins being collapsed: the largest positive and the
/// most negative margin seen so far.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct CollapsedMargin {
    positive: f32,
    negative: f32,
}

impl CollapsedMargin {
    pub fn new(m: f32) -> Self {
        CollapsedMargin::default().join(m)
    }

    pub fn join(self, m: f32) -> Self {
        CollapsedMargin {
            positive: self.positive.max(m),
            negative: self.negative.min(m),
        }
    }

    fn join_set(self, other: CollapsedMargin) -> Self {
        CollapsedMargin {
            positive: self.positive.max(other.positive),
            negative: self.negative.min(other.negative),
        }
    }

    /// The resulting margin.
    pub fn resolve(self) -> f32 {
        self.positive + self.negative
    }
}

/// The containing block of a box: its content box's x, width and (definite) height.
#[derive(Copy, Clone, Debug)]
pub(crate) struct ContainingBlock {
    pub x: f32,
    pub width: f32,
    pub height: Option<f32>,
}

/// Most out-of-flow boxes laid out per document; further ones generate no box. Each box is laid
/// out once, so this bounds the work they cause (see docs/SECURITY_MODEL.md).
pub(crate) const MAX_ABS_BOXES: usize = 10_000;

/// Most floats laid out in one block's flow. A float is placed by scanning the floats laid out
/// before it, so the further ones are laid out in flow like a block instead (see
/// docs/SECURITY_MODEL.md).
pub(crate) const MAX_FLOATS: usize = 128;

/// Most times per layout pass a float that follows text is laid out ahead and the text before
/// it laid out a second time so that the float sits beside the text's last line (see
/// [`BlockLayout::flow_blocks`]); further floats go below that text. Bounds the repeated work
/// (docs/SECURITY_MODEL.md).
pub(crate) const MAX_FLOAT_RELAYOUTS: usize = 256;

/// The margin box of a float laid out in a block formatting context, in absolute px.
#[derive(Copy, Clone, Debug)]
pub(crate) struct FloatRect {
    side: Float,
    x: f32,
    width: f32,
    top: f32,
    bottom: f32,
}

impl FloatRect {
    /// Whether the margin box intersects the vertical extent `y .. y + h` (a zero or tiny `h`
    /// is a point at `y`). Floats without height intersect nothing.
    fn intersects(&self, y: f32, h: f32) -> bool {
        self.bottom > self.top && self.bottom > y && self.top < y + h.max(FIT_EPSILON)
    }
}

/// The floats laid out so far in a block formatting context, in tree order (CSS 2.1 §9.5.1),
/// in absolute coordinates. The boxes of the context that do not establish a block formatting
/// context themselves share it (see [`BlockLayout::floats`]), so a float reaches the lines and
/// blocks that follow it in nested blocks too. Every query is a scan of at most [`MAX_FLOATS`]
/// rectangles.
#[derive(Default, Clone)]
pub(crate) struct Floats {
    rects: Vec<FloatRect>,
}

impl Floats {
    pub(crate) fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.rects.len()
    }

    /// The horizontal range `(left, right)` left for content in the vertical extent
    /// `y .. y + h` of a containing block spanning `left ..= right`: inside the margin boxes of
    /// the left floats and the right floats that intersect the extent (CSS 2.1 §9.5). Never
    /// negative in width (`right >= left`).
    pub(crate) fn range(&self, y: f32, h: f32, left: f32, right: f32) -> (f32, f32) {
        let (mut l, mut r) = (finite(left), finite(right));
        for f in &self.rects {
            if !f.intersects(y, h) {
                continue;
            }
            match f.side {
                Float::Right => r = r.min(f.x),
                _ => l = l.max(finite(f.x + f.width)),
            }
        }
        (l, r.max(l))
    }

    /// The lowest margin edge among the floats nearest below `y` that intersect `y .. y + h`:
    /// where a line that does not fit beside them moves to. Always below `y`.
    pub(crate) fn next_bottom(&self, y: f32, h: f32) -> Option<f32> {
        self.rects
            .iter()
            .filter(|f| f.intersects(y, h))
            .map(|f| f.bottom)
            .reduce(f32::min)
    }

    /// The bottom margin edge of the lowest float: the height a block formatting context grows
    /// to include (CSS 2.1 §10.6.7). `None` without floats.
    pub(crate) fn lowest_bottom(&self) -> Option<f32> {
        self.rects.iter().map(|f| f.bottom).reduce(f32::max)
    }

    /// Places a `side` float with a `w` x `h` margin box at the flow position `y` (the top of
    /// the next line box) against the left or right edge of the containing block spanning
    /// `cb_x ..= cb_x + cbw`, below the floats it does not fit beside (CSS 2.1 §9.5.1). Returns
    /// the absolute x and y of its margin box.
    ///
    /// Each move down skips at least one float, so the loop runs at most once per float laid
    /// out so far. A float wider than the space beside the floats is placed at its edge and
    /// overflows (CSS 2.1: "it is shifted downward until either it fits or there are no more
    /// floats present").
    fn place(
        &mut self,
        side: Float,
        (w, h): (f32, f32),
        y: f32,
        (cb_x, cbw): (f32, f32),
    ) -> (f32, f32) {
        let (w, h) = (non_negative(w), non_negative(h));
        let mut top = finite(y);
        for _ in 0..=self.rects.len() {
            let mut left = finite(cb_x);
            let mut right = finite(cb_x + cbw);
            let mut lowest: Option<f32> = None;
            for f in &self.rects {
                if f.bottom <= top || f.top >= top + h {
                    continue;
                }
                lowest = Some(lowest.map_or(f.bottom, |b: f32| b.max(f.bottom)));
                match f.side {
                    Float::Right => right = right.min(f.x),
                    _ => left = left.max(finite(f.x + f.width)),
                }
            }
            let Some(bottom) = lowest else {
                // Nothing beside it: it goes against its edge, overflowing if it is wider.
                return self.record(side, w, h, top, (cb_x, cbw));
            };
            if w <= right - left + FIT_EPSILON {
                let x = match side {
                    Float::Right => finite(right - w),
                    _ => left,
                };
                return self.record_at(side, x, w, h, top);
            }
            if bottom <= top {
                break;
            }
            top = bottom;
        }
        // No room beside the floats: it overflows on its side.
        self.record(side, w, h, top, (cb_x, cbw))
    }

    /// Records a float of margin box width `w` and height `h` at y `top`, against its edge.
    fn record(
        &mut self,
        side: Float,
        w: f32,
        h: f32,
        top: f32,
        (cb_x, cbw): (f32, f32),
    ) -> (f32, f32) {
        let x = match side {
            Float::Right => finite(finite(cb_x + cbw) - w),
            _ => finite(cb_x),
        };
        self.record_at(side, x, w, h, top)
    }

    /// Records a float of margin box width `w` and height `h` at `x` and `top`.
    fn record_at(&mut self, side: Float, x: f32, w: f32, h: f32, top: f32) -> (f32, f32) {
        self.rects.push(FloatRect {
            side,
            x,
            width: w,
            top,
            bottom: finite(top + h),
        });
        (x, top)
    }

    /// The clearance a block-level box with `clear` whose hypothetical top border edge is at
    /// `border_edge` needs so that its top border edge is below the floats it clears (CSS 2.1
    /// §9.5.2), or 0 when it is already past them. Only the floats on the cleared side,
    /// laid out before the box, are considered.
    ///
    /// The box only moves when the hypothetical position is not past a relevant float; the
    /// amount then places its border edge at the bottom of the lowest such float, and its own
    /// top margin still collapses with the preceding margins above the clearance.
    fn clearance(&self, clear: Clear, border_edge: f32) -> f32 {
        let border_edge = finite(border_edge);
        let mut lowest = border_edge;
        for f in &self.rects {
            let cleared = match clear {
                Clear::None => false,
                Clear::Left => f.side == Float::Left,
                Clear::Right => f.side == Float::Right,
                Clear::Both => true,
            };
            if cleared {
                lowest = lowest.max(finite(f.bottom));
            }
        }
        non_negative(finite(lowest - border_edge))
    }
}

/// Tolerance when testing whether a float fits beside the floats laid out so far.
const FIT_EPSILON: f32 = 1e-3;

/// An out-of-flow box waiting for its containing block, with its static position (the margin
/// box's top-left corner where it would have been in flow, absolute px).
pub(crate) struct PendingAbs<'b> {
    node: &'b BoxNode,
    x: f32,
    y: f32,
}

impl<'b> PendingAbs<'b> {
    /// An out-of-flow box whose static position is (`x`, `y`).
    pub(crate) fn new(node: &'b BoxNode, x: f32, y: f32) -> Self {
        PendingAbs { node, x, y }
    }
}

impl PendingAbs<'_> {
    /// Moves the static position (the box it belongs to was moved).
    pub(crate) fn shift(&mut self, dx: f32, dy: f32) {
        self.x = finite(self.x + dx);
        self.y = finite(self.y + dy);
    }
}

/// The solved geometry of an out-of-flow box (CSS 2.1 §10.3.7, §10.6.4).
#[derive(Copy, Clone, Debug)]
pub(crate) struct AbsFlow {
    /// Left edge of the margin box.
    x: f32,
    width: f32,
    margin_h: (f32, f32),
    margin_v: (f32, f32),
    /// Used content height when it does not depend on the content (clamped).
    height: Option<f32>,
}

/// How a box takes part in layout.
#[derive(Copy, Clone, Debug)]
pub(crate) enum Flow {
    /// A block-level box in normal flow.
    Normal,
    /// The root box; it establishes a block formatting context.
    Root,
    /// An `inline-block` box with its used content width already decided; it
    /// establishes a block formatting context and its auto margins are 0.
    Atomic { width: f32 },
    /// A flex item laid out by [`crate::flex`]: like `Atomic` (a formatting context root with
    /// auto margins 0, which the flex algorithm resolves itself), and `height`, when set, is the
    /// used content height (the main size or the stretched cross size decided by the flex
    /// algorithm; `min-height` / `max-height` were applied there).
    Flex { width: f32, height: Option<f32> },
    /// An out-of-flow box with its geometry decided; it establishes a block formatting context.
    Abs(AbsFlow),
    /// A floating box with its used content width (CSS 2.1 §10.3.5: shrink-to-fit, auto
    /// margins 0). It establishes a block formatting context, its margins never collapse and it
    /// takes no space in the flow.
    Float { width: f32 },
    /// A block-level table with its used content width decided by [`crate::table`]; auto margins
    /// centre it (§10.3.3 with that width).
    Table { width: f32 },
    /// A table cell: `width` is the used border-box width (the column width); margins are 0.
    Cell { width: f32 },
}

/// The box model of one block, resolved before its content is laid out.
#[derive(Clone)]
struct Geometry {
    h: Horizontal,
    pt: f32,
    pb: f32,
    bt: f32,
    bb: f32,
    mt: f32,
    mb: f32,
    min_h: f32,
    max_h: Option<f32>,
    /// The used content height when it is definite.
    specified_height: Option<f32>,
    is_flex: bool,
    is_grid: bool,
    /// A table box: its `height` is a minimum applied by the table module (CSS 2.1 §17.5.3).
    is_table: bool,
    table_height: Option<f32>,
    /// `specified_height` came from `aspect-ratio` and `min-height: auto` is the automatic
    /// minimum size: the box grows to fit its content (see [`ratio_grown_height`]).
    ratio_grow: bool,
    separated_top: bool,
    separated_bottom: bool,
    /// The box establishes a block formatting context: it has floats of its own and its
    /// content does not see those of the surrounding context.
    bfc: bool,
    /// Whether this box is the containing block of the out-of-flow boxes inside it.
    claims: bool,
    /// A transformed or filtered box is also the containing block of `fixed` descendants
    /// (CSS Transforms 1 §3, Filter Effects 1 §2).
    takes_fixed: bool,
}

impl Geometry {
    /// `h` clamped by `min-height` / `max-height`.
    fn clamp_h(&self, h: f32) -> f32 {
        let h = self.max_h.map_or(h, |m| h.min(m));
        finite(h.max(self.min_h))
    }
}

/// Whether the style alone makes a block box establish a new block formatting context (CSS 2.1
/// §9.4.1, CSS Display 3 §2.7): `display: flow-root`, `overflow` other than `visible` and `clip`
/// on either axis, and `float` other than `none`. The other roots follow from how the box takes
/// part in layout (see [`Flow`]: the root, `inline-block`, flex items, out-of-flow boxes, floats,
/// table cells) or its `display` (flex and table containers). `transform` and `filter` make a
/// stacking context and a containing block but not a BFC, so margins still collapse through
/// them. `contain` does not exist yet.
fn establishes_bfc(style: &ComputedStyle) -> bool {
    let scrolls = |o| !matches!(o, Overflow::Visible | Overflow::Clip);
    style.display == Display::FlowRoot
        || style.float != Float::None
        || scrolls(style.overflow_x)
        || scrolls(style.overflow_y)
        || style.is_multicol()
}

#[inline(never)]
fn geometry(
    style: &ComputedStyle,
    cb: ContainingBlock,
    flow: Flow,
    intr: Option<Intrinsic>,
) -> Geometry {
    let is_root = !matches!(flow, Flow::Normal);
    let h = horizontal(style, cb, flow, intr);
    let cbw = cb.width;
    let pt = resolve_lp(style.padding.top, cbw);
    let pb = resolve_lp(style.padding.bottom, cbw);
    let bt = non_negative(style.border_width.top);
    let bb = non_negative(style.border_width.bottom);
    let (mt, mb) = match flow {
        Flow::Abs(a) => a.margin_v,
        Flow::Cell { .. } => (0.0, 0.0),
        _ => (
            resolve_margin(style.margin.top, cbw).unwrap_or(0.0),
            resolve_margin(style.margin.bottom, cbw).unwrap_or(0.0),
        ),
    };
    let vedges = pt + pb + bt + bb;
    let hsize = |v| content_size(v, cb.height, vedges, style.box_sizing);
    // min/max-height (§10.7): a percentage of an indefinite height is none / 0.
    let min_h = hsize(style.min_height).unwrap_or(0.0);
    let max_h = hsize(style.max_height);
    let mut g = Geometry {
        h,
        pt,
        pb,
        bt,
        bb,
        mt,
        mb,
        min_h,
        max_h,
        specified_height: None,
        is_flex: matches!(style.display, Display::Flex | Display::InlineFlex),
        is_grid: matches!(style.display, Display::Grid | Display::InlineGrid),
        is_table: style.display.is_table(),
        table_height: None,
        ratio_grow: false,
        separated_top: false,
        separated_bottom: false,
        bfc: false,
        claims: false,
        takes_fixed: false,
    };
    g.table_height = match flow {
        Flow::Flex { height, .. } => height,
        Flow::Abs(a) => a.height,
        _ => hsize(style.height),
    };
    g.specified_height = match flow {
        _ if g.is_table || matches!(flow, Flow::Cell { .. }) => None,
        Flow::Flex {
            height: Some(h), ..
        } => Some(non_negative(h)),
        Flow::Abs(a) => a.height,
        _ => hsize(style.height).map(|h| g.clamp_h(h)),
    };
    if let Some(r) = style.aspect_ratio
        && g.specified_height.is_none()
        && matches!(
            flow,
            Flow::Normal | Flow::Atomic { .. } | Flow::Float { .. }
        )
    {
        apply_ratio_height(style, &mut g, r);
    }
    // A box that establishes a block formatting context does not collapse its margins with its
    // children's (CSS 2.1 §8.3.1), nor is it collapsed through.
    let bfc = is_root || g.is_flex || g.is_grid || g.is_table || establishes_bfc(style);
    g.bfc = bfc;
    g.separated_top = bfc || pt > 0.0 || bt > 0.0;
    g.separated_bottom = bfc || pb > 0.0 || bb > 0.0;
    // A `filter` also makes the box the containing block of absolute and fixed descendants
    // (Filter Effects 1 §2).
    let transformed = !style.transform.is_empty() || !style.filter.is_empty();
    g.claims = match flow {
        Flow::Root => false,
        Flow::Normal
        | Flow::Float { .. }
        | Flow::Flex { .. }
        | Flow::Table { .. }
        | Flow::Cell { .. } => {
            matches!(style.position, Position::Relative | Position::Sticky) || transformed
        }
        Flow::Atomic { .. } | Flow::Abs(_) => true,
    };
    g.takes_fixed = transformed && !matches!(flow, Flow::Root);
    g
}

/// `aspect-ratio` with an auto height (CSS Box Sizing 4 §7, see [`crate::aspect`]): the height
/// follows from the used width, clamped by `min-height` / `max-height`.
#[inline(never)]
fn apply_ratio_height(style: &ComputedStyle, g: &mut Geometry, ratio: f32) {
    let hedges = g.h.padding.0 + g.h.padding.1 + g.h.border.0 + g.h.border.1;
    let h = crate::aspect::height_from_width(
        ratio,
        g.h.width,
        hedges,
        g.pt + g.pb + g.bt + g.bb,
        style.box_sizing,
    );
    g.specified_height = Some(g.clamp_h(h));
    g.ratio_grow = matches!(style.min_height, LengthPercentageAuto::Auto)
        && style.overflow_y == Overflow::Visible;
}

/// The automatic minimum size of a box whose height came from `aspect-ratio` (§7.2): at least
/// the height of its content (`content_h`), but never beyond `max-height`.
fn ratio_grown_height(g: &Geometry, height: f32, content_h: f32) -> f32 {
    if !g.ratio_grow {
        return height;
    }
    let content = g.max_h.map_or(content_h, |m| content_h.min(m));
    finite(height.max(content))
}

/// What the layout of a box's content has produced so far.
struct Flowed<'b> {
    children: Vec<LayoutBox>,
    lines: Vec<LineBox>,
    abs: Vec<PendingAbs<'b>>,
    /// Where the content box starts, once known.
    content_y: Option<f32>,
    /// Bottom of the in-flow content (border-box bottom of the last resolved child or last line).
    cursor: f32,
    /// Margins pending after the last in-flow content.
    pending: CollapsedMargin,
    has_content: bool,
    baseline: Option<f32>,
    first_baseline: Option<f32>,
    /// Index of the next out-of-flow child of the box to record.
    next_abs: usize,
}

impl<'b> Flowed<'b> {
    fn new(g: &Geometry, y: f32, top_set: CollapsedMargin) -> Self {
        let content_y = g
            .separated_top
            .then(|| finite(y + top_set.resolve() + g.bt + g.pt));
        Flowed {
            children: Vec::new(),
            lines: Vec::new(),
            abs: Vec::new(),
            content_y,
            cursor: content_y.unwrap_or(y),
            pending: if g.separated_top {
                CollapsedMargin::default()
            } else {
                top_set
            },
            has_content: false,
            baseline: None,
            first_baseline: None,
            next_abs: 0,
        }
    }

    /// Records the out-of-flow children of `b` anchored at or before `upto` (static position: the
    /// content box's left edge, and `at_y`).
    fn record_abs(&mut self, b: &'b BoxNode, g: &Geometry, upto: usize, at_y: f32) {
        while let Some(a) = b.abs.get(self.next_abs).filter(|a| a.anchor <= upto) {
            self.abs.push(PendingAbs {
                node: &a.node,
                x: g.h.content_x,
                y: at_y,
            });
            self.next_abs += 1;
        }
    }

    /// Takes the layout of the next in-flow block child, moved down by `clearance`.
    fn absorb(&mut self, r: BlockResult<'b>, child_cb: ContainingBlock, clearance: f32) {
        self.abs.extend(r.abs);
        let mut child_box = r.layout;
        if r.baseline.is_some() {
            self.baseline = r.baseline;
        }
        if !r.collapsed_through {
            let border_box = child_box.dimensions.border_box();
            if self.content_y.is_none() {
                self.content_y = Some(border_box.y);
            }
            self.cursor = finite(border_box.y + border_box.height);
            self.has_content = true;
        } else if clearance > 0.0 {
            // A collapsed-through box still moves down: the clearance above it is content
            // of this flow and its bottom edge reaches the float it clears (CSS 2.1 §9.5.2).
            let border_box = child_box.dimensions.border_box();
            self.cursor = finite(border_box.y + border_box.height);
            self.has_content = true;
        }
        self.pending = r.margin_out;
        self.first_baseline = self.first_baseline.or(r.first_baseline);
        // After the flow position was taken: siblings and the parent's height
        // do not see the offset.
        apply_relative(&mut child_box, child_cb);
        self.children.push(child_box);
    }
}

pub(crate) struct BlockResult<'b> {
    pub layout: LayoutBox,
    /// Absolute y of the baseline of the last line box in this box's normal
    /// flow, if it has any (the baseline of an `inline-block`).
    pub baseline: Option<f32>,
    /// Margins that adjoin whatever follows this box (its bottom margin, possibly
    /// collapsed with its last child's and with margins collapsed through it).
    pub margin_out: CollapsedMargin,
    /// The box collapsed through: the incoming margins were not resolved and
    /// are part of `margin_out`.
    pub collapsed_through: bool,
    /// Baseline of the first line box in this box or its in-flow descendants.
    pub first_baseline: Option<f32>,
    /// Out-of-flow descendants not claimed by a positioned box inside this one (all of them for
    /// a non-positioned box), in tree order.
    pub abs: Vec<PendingAbs<'b>>,
}

pub(crate) struct BlockLayout<'a, T> {
    pub doc: &'a Document,
    pub text: &'a T,
    /// Shaped text kept between layouts of the document (see [`crate::LayoutCache`]).
    pub cache: Option<&'a crate::LayoutCache>,
    /// Flex item re-layouts still allowed in this layout pass (see
    /// [`crate::flex::MAX_FLEX_RELAYOUTS`]).
    pub flex_budget: std::cell::Cell<usize>,
    /// Work done so far in this pass (boxes laid out, plus the text of their lines); the flex
    /// and grid re-layouts are charged by it.
    pub block_layouts: Cell<usize>,
    /// Work the flex item re-layouts may still spend
    /// ([`crate::flex::MAX_FLEX_RELAYOUT_WORK`]).
    pub flex_relayout_work: Cell<usize>,
    /// Work the re-layouts of stretched grid items may still spend
    /// ([`crate::grid::MAX_GRID_RELAYOUT_WORK`]).
    pub grid_relayout_work: Cell<usize>,
    /// Tracks grid containers may still create in this layout pass
    /// ([`crate::grid::MAX_GRID_TRACK_BUDGET`]).
    pub grid_track_budget: Cell<usize>,
    /// Out-of-flow boxes laid out so far (against [`MAX_ABS_BOXES`]).
    pub abs_count: Cell<usize>,
    /// The floats of the block formatting context being laid out, in absolute coordinates. A
    /// box that establishes a block formatting context swaps in an empty set while its content
    /// is laid out ([`Self::layout_block`]); the others, in normal flow, share the set of their
    /// parent, so floats reach nested blocks (CSS 2.1 §9.5).
    pub floats: std::cell::RefCell<Floats>,
    /// Floats laid out ahead of the text before them that may still be (see
    /// [`MAX_FLOAT_RELAYOUTS`]).
    pub float_relayouts: Cell<usize>,
    /// Content intrinsic widths by box address ([`Self::content_intrinsic`]), so that every box
    /// is measured once per layout, not once per ancestor that measures it.
    pub intrinsics:
        std::cell::RefCell<std::collections::HashMap<usize, crate::intrinsic::Intrinsic>>,
    /// What the auto-height layouts of flex and grid items measured, by box address and the
    /// sizes they were laid out at ([`Self::measure_auto`]), so that a container laid out again
    /// (for example with a stretched height) does not lay its items' subtrees out again only to
    /// measure them.
    pub item_sizes: std::cell::RefCell<
        std::collections::HashMap<crate::flex::ItemSizeKey, crate::flex::ItemSize>,
    >,
    /// Column metrics of the tables measured so far, by box address (see [`crate::table`]).
    pub table_cache:
        std::cell::RefCell<std::collections::HashMap<usize, std::rc::Rc<TableMetrics>>>,
}

pub(crate) fn resolve_lp(v: LengthPercentage, base: f32) -> f32 {
    match v {
        LengthPercentage::Px(px) => non_negative(px),
        LengthPercentage::Percent(p) => non_negative(p / 100.0 * base),
        LengthPercentage::Calc(c) => non_negative(c.resolve(base)),
    }
}

/// Margins: auto resolves to `None` (decided by the caller), percentages
/// against the containing block width; negative values are allowed.
pub(crate) fn resolve_margin(v: LengthPercentageAuto, base: f32) -> Option<f32> {
    match v {
        LengthPercentageAuto::Px(px) => Some(finite(px)),
        LengthPercentageAuto::Percent(p) => Some(finite(p / 100.0 * base)),
        LengthPercentageAuto::Calc(c) => Some(finite(c.resolve(base))),
        LengthPercentageAuto::Auto => None,
    }
}

pub(crate) fn resolve_size(v: LengthPercentageAuto, base: Option<f32>) -> Option<f32> {
    match v {
        LengthPercentageAuto::Px(px) => Some(non_negative(px)),
        LengthPercentageAuto::Percent(p) => base.map(|b| non_negative(p / 100.0 * b)),
        // Like a percentage, a calc() with one is `auto` when the basis is unknown.
        LengthPercentageAuto::Calc(c) => base.map(|b| non_negative(c.resolve(b))),
        LengthPercentageAuto::Auto => None,
    }
}

/// Horizontal box model (CSS 2.1 §10.3.3): returns content x, width and the
/// horizontal edges (padding, border, margin) as (left, right) pairs.
#[derive(Clone, Copy)]
struct Horizontal {
    content_x: f32,
    width: f32,
    padding: (f32, f32),
    border: (f32, f32),
    margin: (f32, f32),
}

/// A `width`/`height`-like value as a content-box size: `border-box` sizes lose the
/// padding and border (floored at 0). `None` for `auto`/`none` and for percentages of
/// an indefinite base.
pub(crate) fn content_size(
    v: LengthPercentageAuto,
    base: Option<f32>,
    edges: f32,
    sizing: BoxSizing,
) -> Option<f32> {
    let s = resolve_size(v, base)?;
    Some(match sizing {
        BoxSizing::ContentBox => s,
        BoxSizing::BorderBox => non_negative(s - edges),
    })
}

/// `lp` as a [`LengthPercentageAuto`], for the shared size resolution.
pub(crate) fn lp_to_lpa(v: LengthPercentage) -> LengthPercentageAuto {
    match v {
        LengthPercentage::Px(p) => LengthPercentageAuto::Px(p),
        LengthPercentage::Percent(p) => LengthPercentageAuto::Percent(p),
        LengthPercentage::Calc(c) => LengthPercentageAuto::Calc(c),
    }
}

/// An intrinsic size keyword as a content-box width (CSS Box Sizing 3 §2.1; `c` is the content
/// box's min-/max-content width, which already excludes padding and border, so `box-sizing` only
/// matters for the `L` of `fit-content(L)`). `avail` is the space left in the containing block
/// for `fit-content`; without one (intrinsic contributions) it and `fit-content(%)` against an
/// unknown `base` act as `auto` (`None`).
pub(crate) fn keyword_width(
    kw: SizeKeyword,
    c: Intrinsic,
    avail: Option<f32>,
    base: Option<f32>,
    edges: f32,
    sizing: BoxSizing,
) -> Option<f32> {
    let fit = |limit: f32| finite(c.max.min(c.min.max(limit)));
    match kw {
        SizeKeyword::None => None,
        SizeKeyword::MinContent => Some(c.min),
        SizeKeyword::MaxContent => Some(c.max),
        SizeKeyword::FitContent => avail.map(fit),
        SizeKeyword::FitContentLp(l) => content_size(lp_to_lpa(l), base, edges, sizing).map(fit),
    }
}

/// A box's `width`, `min-width` and `max-width` as content-box sizes (`None`: `auto` / `none`).
pub(crate) struct WidthSizes {
    pub width: Option<f32>,
    pub min: Option<f32>,
    pub max: Option<f32>,
}

/// Resolves the three width properties, using the keywords of `style.size_keywords` with the
/// content measure `c` (only needed, and only given, when a keyword is set).
pub(crate) fn width_sizes(
    style: &ComputedStyle,
    base: Option<f32>,
    edges: f32,
    avail: Option<f32>,
    c: Option<Intrinsic>,
) -> WidthSizes {
    let one = |v: LengthPercentageAuto, kw: SizeKeyword| match (kw, c) {
        (SizeKeyword::None, _) => content_size(v, base, edges, style.box_sizing),
        (kw, Some(c)) => keyword_width(kw, c, avail, base, edges, style.box_sizing),
        (_, None) => None,
    };
    let k = &style.size_keywords;
    WidthSizes {
        width: one(style.width, k.width),
        min: one(style.min_width, k.min_width),
        max: one(style.max_width, k.max_width),
    }
}

/// Content-box (minimum, maximum) from a `min-*` / `max-*` pair: `auto`
/// minimums are 0, `none` maximums unlimited, and percentages (or `calc()`
/// with one) of an unknown `base` are ignored.
pub(crate) fn size_limits(
    style: &ComputedStyle,
    min: LengthPercentageAuto,
    max: LengthPercentageAuto,
    base: Option<f32>,
    edges: f32,
) -> (f32, f32) {
    let lo = content_size(min, base, edges, style.box_sizing).unwrap_or(0.0);
    let hi = content_size(max, base, edges, style.box_sizing).unwrap_or(MAX_COORD);
    (lo, hi)
}

/// CSS 2.1 §10.4 / §10.7: the maximum applies first, then the minimum (which
/// wins when the two conflict).
pub(crate) fn clamp_size(v: f32, (lo, hi): (f32, f32)) -> f32 {
    non_negative(v.min(hi).max(lo))
}

/// Horizontal padding plus border of a box (percentages against `cbw`).
pub(crate) fn horizontal_edges(style: &ComputedStyle, cbw: f32) -> f32 {
    resolve_lp(style.padding.left, cbw)
        + resolve_lp(style.padding.right, cbw)
        + non_negative(style.border_width.left)
        + non_negative(style.border_width.right)
}

/// CSS 2.1 §10.3.3 for a tentative `width` (`None` is `auto`): the used content
/// width and the resolved left/right margins.
fn solve_width(
    cbw: f32,
    edges: f32,
    width: Option<f32>,
    mut ml: Option<f32>,
    mut mr: Option<f32>,
) -> (f32, f32, f32) {
    let width = match width {
        Some(w) => {
            let used = w + edges + ml.unwrap_or(0.0) + mr.unwrap_or(0.0);
            if used > cbw {
                // Over-wide: auto margins are treated as zero.
                ml = ml.or(Some(0.0));
                mr = mr.or(Some(0.0));
            }
            let remaining = |m: Option<f32>| cbw - w - edges - m.unwrap_or(0.0);
            match (ml, mr) {
                (None, None) => {
                    let half = (cbw - w - edges) / 2.0;
                    ml = Some(half);
                    mr = Some(half);
                }
                (None, Some(_)) => ml = Some(remaining(mr)),
                // One auto right margin, or over-constrained: margin-right absorbs.
                (Some(_), _) => mr = Some(remaining(ml)),
            }
            w
        }
        None => {
            let l = ml.unwrap_or(0.0);
            let r = mr.unwrap_or(0.0);
            let w = finite(cbw - edges - l - r);
            ml = Some(l);
            if w < 0.0 {
                // Width cannot be negative; the right margin absorbs the overflow.
                mr = Some(cbw - edges - l);
                0.0
            } else {
                mr = Some(r);
                w
            }
        }
    };
    (width, finite(ml.unwrap_or(0.0)), finite(mr.unwrap_or(0.0)))
}

/// Horizontal box model (CSS 2.1 §10.3.3 with the §10.4 min/max constraints): the
/// width is computed as if unconstrained; when it exceeds `max-width` the algorithm
/// runs again with `width: max-width`, and when the result is below `min-width` again
/// with `width: min-width` (so `min-width` wins over `max-width`).
fn horizontal(
    style: &ComputedStyle,
    cb: ContainingBlock,
    flow: Flow,
    intr: Option<Intrinsic>,
) -> Horizontal {
    let cbw = cb.width;
    if let Flow::Atomic { width } | Flow::Flex { width, .. } | Flow::Float { width } = flow {
        let pl = resolve_lp(style.padding.left, cbw);
        let bl = non_negative(style.border_width.left);
        let ml = resolve_margin(style.margin.left, cbw).unwrap_or(0.0);
        return Horizontal {
            content_x: finite(cb.x + ml + bl + pl),
            width: non_negative(width),
            padding: (pl, resolve_lp(style.padding.right, cbw)),
            border: (bl, non_negative(style.border_width.right)),
            margin: (ml, resolve_margin(style.margin.right, cbw).unwrap_or(0.0)),
        };
    }
    if let Flow::Cell { width } = flow {
        let pl = resolve_lp(style.padding.left, cbw);
        let pr = resolve_lp(style.padding.right, cbw);
        let bl = non_negative(style.border_width.left);
        let br = non_negative(style.border_width.right);
        return Horizontal {
            content_x: finite(cb.x + bl + pl),
            width: non_negative(width - pl - pr - bl - br),
            padding: (pl, pr),
            border: (bl, br),
            margin: (0.0, 0.0),
        };
    }
    if let Flow::Abs(a) = flow {
        let pl = resolve_lp(style.padding.left, cbw);
        let bl = non_negative(style.border_width.left);
        return Horizontal {
            content_x: finite(a.x + a.margin_h.0 + bl + pl),
            width: a.width,
            padding: (pl, resolve_lp(style.padding.right, cbw)),
            border: (bl, non_negative(style.border_width.right)),
            margin: a.margin_h,
        };
    }
    let pl = resolve_lp(style.padding.left, cbw);
    let pr = resolve_lp(style.padding.right, cbw);
    let bl = non_negative(style.border_width.left);
    let br = non_negative(style.border_width.right);
    let ml = resolve_margin(style.margin.left, cbw);
    let mr = resolve_margin(style.margin.right, cbw);
    let edges = pl + pr + bl + br;
    // `fit-content` fills the space left by the margins (auto ones count 0).
    let avail = non_negative(cbw - edges - ml.unwrap_or(0.0) - mr.unwrap_or(0.0));
    let sizes = width_sizes(style, Some(cbw), edges, Some(avail), intr);

    let mut solved = if let Flow::Table { width } = flow {
        // The table algorithm already applied `width`, `min-width` and `max-width`.
        solve_width(cbw, edges, Some(width), ml, mr)
    } else {
        solve_width(cbw, edges, sizes.width, ml, mr)
    };
    if !matches!(flow, Flow::Table { .. }) {
        if let Some(max) = sizes.max
            && solved.0 > max
        {
            solved = solve_width(cbw, edges, Some(max), ml, mr);
        }
        let min = sizes.min.unwrap_or(0.0);
        if solved.0 < min {
            solved = solve_width(cbw, edges, Some(min), ml, mr);
        }
    }
    let (width, ml, mr) = solved;
    Horizontal {
        content_x: finite(cb.x + ml + bl + pl),
        width,
        padding: (pl, pr),
        border: (bl, br),
        margin: (ml, mr),
    }
}

/// Whether the in-flow block `child` must not overlap the floats beside it: it establishes a
/// block formatting context (CSS 2.1 §9.5): by its style (see [`establishes_bfc`]), or as a flex
/// container, grid container or table.
fn avoids_floats(child: &BoxNode) -> bool {
    // A float past the cap stays in flow as a plain block (see [`MAX_FLOATS`]).
    child.style.float == Float::None
        && (establishes_bfc(&child.style)
            || matches!(
                child.style.display,
                Display::Flex | Display::Grid | Display::Table
            ))
}

/// Whether `child` is laid out as a float: a block-level block box with `float` other than
/// `none`. A flex container's items and the other block-level boxes (flex containers, grids,
/// tables) do not float (CSS 2.1 §9.5, documented deviation).
fn is_float(child: &BoxNode) -> bool {
    child.style.float != Float::None
        && matches!(
            child.style.display,
            Display::Block | Display::FlowRoot | Display::ListItem
        )
}

/// A block-level in-flow child with `column-span: all` (a float is not a spanner).
fn is_spanner(child: &BoxNode) -> bool {
    child.style.column_span == lode_css::ColumnSpan::All && child.style.float == Float::None
}

/// The used content width of the floating block `child` in a containing block `cbw` wide
/// (CSS 2.1 §10.3.5): the declared width or shrink-to-fit `min(max(min-content,
/// available), max-content)`, clamped by `min-width` / `max-width`. Auto horizontal margins
/// are 0. Out of line so its locals stay off the recursive frame.
#[inline(never)]
fn float_width<T: TextSystem>(
    engine: &BlockLayout<'_, T>,
    child: &BoxNode,
    cbw: f32,
    cbh: Option<f32>,
) -> f32 {
    let style = &child.style;
    let edges = horizontal_edges(style, cbw);
    let margins = resolve_margin(style.margin.left, cbw).unwrap_or(0.0)
        + resolve_margin(style.margin.right, cbw).unwrap_or(0.0);
    let available = non_negative(cbw - margins - edges);
    let sizes = width_sizes(
        style,
        Some(cbw),
        edges,
        Some(available),
        style
            .size_keywords
            .any()
            .then(|| engine.box_intrinsic(child)),
    );
    // A replaced element's width follows the replaced sizing rules (CSS 2.2 §10.3.2).
    if let Some(r) = child.replaced() {
        return crate::replaced::used_size(style, r.natural(), Some(cbw), cbh).0;
    }
    let limits = (sizes.min.unwrap_or(0.0), sizes.max.unwrap_or(MAX_COORD));
    let definite = sizes
        .width
        .or_else(|| crate::aspect::atomic_width_from_height(style, cbw, cbh));
    let width = match definite {
        Some(w) => w,
        None => {
            let c = engine.box_intrinsic(child);
            c.min.max(available).min(c.max)
        }
    };
    clamp_size(width, limits)
}

impl<T: TextSystem> BlockLayout<'_, T> {
    /// Lays out `b` whose margin box starts after content ending at `y`, with
    /// `incoming` margins (previous siblings' bottom margins, or the parent's
    /// top margin when they collapse) adjoining its top margin.
    ///
    /// Split into out-of-line steps so that only this thin frame and [`Self::flow_content`] stay on
    /// the stack while the children are laid out: nested boxes cost little stack (see
    /// docs/SECURITY_MODEL.md).
    pub fn layout_block<'b>(
        &self,
        b: &'b BoxNode,
        cb: ContainingBlock,
        y: f32,
        incoming: CollapsedMargin,
        flow: Flow,
    ) -> BlockResult<'b> {
        self.block_layouts.set(self.block_layouts.get() + 1);
        // Only block-level boxes in normal flow take their width from the style, so only they
        // need the content measure for a keyword (memoized, see `content_intrinsic`).
        let intr = (b.style.size_keywords.any() && matches!(flow, Flow::Normal | Flow::Root))
            .then(|| self.content_intrinsic(b));
        // A replaced block-level box in normal flow takes its width from the replaced sizing
        // rules (CSS 2.2 §10.3.4) and then the margin rules of §10.3.3, which the table flow
        // runs for a decided width (auto margins centre the box).
        let replaced = b.replaced().map(|r| r.natural());
        let flow = match (replaced, flow) {
            (Some(nat), Flow::Normal) => Flow::Table {
                width: crate::replaced::used_size(&b.style, nat, Some(cb.width), cb.height).0,
            },
            (_, f) => f,
        };
        let mut g = geometry(&b.style, cb, flow, intr);
        if let Some(nat) = replaced {
            self.replaced_height(&b.style, nat, cb, flow, &mut g);
        }
        let top_set = incoming.join(g.mt);
        let mut st = Flowed::new(&g, y, top_set);
        // A block formatting context has floats of its own (and contains those of its content).
        let outer = g.bfc.then(|| self.floats.take());
        match &b.content {
            BoxContent::Blocks(boxes) if g.is_table => {
                self.flow_table(b, boxes, &mut g, y, &mut st)
            }
            _ => self.flow_content(b, &g, y, top_set, &mut st),
        }
        let mut floats_bottom = None;
        if let Some(outer) = outer {
            // The floats of this formatting context: captured before the surrounding ones return.
            floats_bottom = self.floats.borrow().lowest_bottom();
            self.floats.replace(outer);
        }
        self.close_block(b, &g, y, top_set, st, floats_bottom)
    }

    /// The content height of a replaced box (CSS 2.2 §10.6.2). A height decided by the flex or
    /// absolute-positioning algorithm stays; otherwise it follows from the used width.
    #[inline(never)]
    fn replaced_height(
        &self,
        style: &ComputedStyle,
        natural: Option<(f32, f32)>,
        cb: ContainingBlock,
        flow: Flow,
        g: &mut Geometry,
    ) {
        let h = match flow {
            Flow::Flex {
                height: Some(_), ..
            } => return,
            Flow::Abs(a) if a.height.is_some() => return,
            // The width was decided by the algorithm of the flow (stretch, shrink-to-fit, ...).
            Flow::Flex { width, .. } | Flow::Float { width } | Flow::Atomic { width } => {
                crate::replaced::height_for_width(style, natural, width, Some(cb.width), cb.height)
            }
            Flow::Abs(a) => crate::replaced::height_for_width(
                style,
                natural,
                a.width,
                Some(cb.width),
                cb.height,
            ),
            _ => crate::replaced::used_size(style, natural, Some(cb.width), cb.height).1,
        };
        g.specified_height = Some(g.clamp_h(h));
        g.table_height = g.specified_height;
    }

    /// Lays out the grid of the table `b` into `st` (a separate step so that nested tables do not
    /// pay for the frame of [`Self::flow_content`]).
    #[inline(never)]
    fn flow_table<'b>(
        &self,
        b: &'b BoxNode,
        boxes: &'b [BoxNode],
        g: &mut Geometry,
        y: f32,
        st: &mut Flowed<'b>,
    ) {
        let start = st.content_y.unwrap_or(y);
        st.record_abs(b, g, usize::MAX, start);
        let out = self.layout_table(
            b,
            boxes,
            TableArea {
                x: g.h.content_x,
                y: start,
                width: g.h.width,
                height: g.table_height,
            },
        );
        // Collapsed columns (`visibility: collapse`) make the table narrower.
        g.h.width = non_negative(finite(g.h.width - out.narrow));
        st.abs.extend(out.abs);
        st.children = out.children;
        st.first_baseline = out.first_baseline;
        st.baseline = out.first_baseline;
        st.content_y = Some(start);
        st.cursor = finite(start + out.height);
        st.pending = CollapsedMargin::default();
        // A table is never collapsed through: its height is final.
        st.has_content = true;
    }

    /// Lays out the content of `b` (flex items, block children or lines) into `st`. Only picks
    /// the step: each one is out of line so that its locals stay off the recursive frame.
    #[inline(never)]
    fn flow_content<'b>(
        &self,
        b: &'b BoxNode,
        g: &Geometry,
        y: f32,
        top_set: CollapsedMargin,
        st: &mut Flowed<'b>,
    ) {
        match &b.content {
            BoxContent::Blocks(boxes) if g.is_grid => self.flow_grid(b, boxes, g, y, st),
            BoxContent::Blocks(boxes) if g.is_flex => self.flow_flex(b, boxes, g, y, st),
            _ if b.style.is_multicol() && !g.is_table => self.flow_multicol(b, g, y, top_set, st),
            BoxContent::Blocks(boxes) => self.flow_blocks(b, boxes, g, st),
            BoxContent::Inline(items) => self.flow_inline(b, items, g, y, top_set, st),
        }
    }

    /// The grid items of `b`.
    #[inline(never)]
    fn flow_grid<'b>(
        &self,
        b: &'b BoxNode,
        boxes: &'b [BoxNode],
        g: &Geometry,
        y: f32,
        st: &mut Flowed<'b>,
    ) {
        let start = st.content_y.unwrap_or(y);
        st.record_abs(b, g, usize::MAX, start);
        let out = self.layout_grid(
            b,
            boxes,
            FlexArea {
                x: g.h.content_x,
                y: start,
                width: g.h.width,
                height: g.specified_height,
                min_height: g.min_h,
                max_height: g.max_h,
            },
        );
        st.abs.extend(out.abs);
        st.children = out.children;
        st.first_baseline = out.first_baseline;
        st.baseline = out.first_baseline;
        st.content_y = Some(start);
        st.cursor = finite(start + out.height);
        st.pending = CollapsedMargin::default();
        st.has_content = true;
    }

    /// The flex items of `b`.
    #[inline(never)]
    fn flow_flex<'b>(
        &self,
        b: &'b BoxNode,
        boxes: &'b [BoxNode],
        g: &Geometry,
        y: f32,
        st: &mut Flowed<'b>,
    ) {
        let start = st.content_y.unwrap_or(y);
        st.record_abs(b, g, usize::MAX, start);
        let out = self.layout_flex(
            b,
            boxes,
            FlexArea {
                x: g.h.content_x,
                y: start,
                width: g.h.width,
                height: g.specified_height,
                min_height: g.min_h,
                max_height: g.max_h,
            },
        );
        st.abs.extend(out.abs);
        st.children = out.children;
        st.first_baseline = out.first_baseline;
        st.baseline = out.first_baseline;
        st.content_y = Some(start);
        st.cursor = finite(start + out.height);
        st.pending = CollapsedMargin::default();
        // The container is never collapsed through: its height is final.
        st.has_content = true;
    }

    /// The content of the multicol container `b`: laid out as one column of the used column
    /// width, then distributed over the columns (see [`crate::multicol`]).
    #[inline(never)]
    fn flow_multicol<'b>(
        &self,
        b: &'b BoxNode,
        g: &Geometry,
        y: f32,
        top_set: CollapsedMargin,
        st: &mut Flowed<'b>,
    ) {
        let style = &b.style;
        let gap = match style.column_gap {
            lode_css::Gap::Normal => non_negative(finite(style.font_size)),
            lode_css::Gap::Size(lp) => non_negative(resolve_lp(lp, g.h.width)),
        };
        let columns = crate::multicol::resolve_columns(
            g.h.width,
            style.column_count,
            style.column_width,
            gap,
        );
        let mut one = g.clone();
        one.h.width = columns.width;
        if let BoxContent::Blocks(boxes) = &b.content
            && boxes.iter().any(is_spanner)
        {
            self.flow_multicol_spans(b, boxes, (g, &one), (columns, gap), st);
            return;
        }
        match &b.content {
            BoxContent::Blocks(boxes) => self.flow_blocks(b, boxes, &one, st),
            BoxContent::Inline(items) => self.flow_inline(b, items, &one, y, top_set, st),
        }
        let Some(top) = st.content_y else {
            return;
        };
        if st.children.is_empty() && st.lines.is_empty() {
            return;
        }
        let out = crate::multicol::layout_columns(
            style,
            crate::multicol::Input {
                children: std::mem::take(&mut st.children),
                lines: std::mem::take(&mut st.lines),
                x: g.h.content_x,
                top,
                bottom: st.cursor,
                columns,
                gap,
                height: g.specified_height.or(g.max_h),
            },
        );
        st.children = out.children;
        st.cursor = finite(top + out.height);
        // The margin after the last content is truncated, and the box is never collapsed through.
        st.pending = CollapsedMargin::default();
        st.has_content = true;
    }

    /// A multicol container with `column-span: all` children: the children before, between and
    /// after the (at most [`crate::multicol::MAX_SPANNERS`]) spanners are each laid out in
    /// columns and balanced on their own (`height` does not apply to them), and each spanner is
    /// laid out at the full content width between them.
    #[inline(never)]
    fn flow_multicol_spans<'b>(
        &self,
        b: &'b BoxNode,
        boxes: &'b [BoxNode],
        (g, one): (&Geometry, &Geometry),
        (columns, gap): (crate::multicol::Columns, f32),
        st: &mut Flowed<'b>,
    ) {
        let spanners: Vec<usize> = (0..boxes.len())
            .filter(|&i| is_spanner(&boxes[i]))
            .take(crate::multicol::MAX_SPANNERS)
            .collect();
        let mut start = 0;
        for end in spanners.iter().copied().chain([boxes.len()]) {
            if start < end {
                let outer_top = st.content_y.take();
                let mark = st.children.len();
                self.flow_blocks_range(b, boxes, start..end, one, st);
                let seg_top = st.content_y.take();
                st.content_y = outer_top.or(seg_top);
                let children = st.children.split_off(mark);
                if let Some(top) = seg_top
                    && !children.is_empty()
                {
                    let out = crate::multicol::layout_columns(
                        &b.style,
                        crate::multicol::Input {
                            children,
                            lines: Vec::new(),
                            x: g.h.content_x,
                            top,
                            bottom: st.cursor,
                            columns,
                            gap,
                            height: None,
                        },
                    );
                    st.children.extend(out.children);
                    st.cursor = finite(top + out.height);
                    // The margin after the last column content is truncated.
                    st.pending = CollapsedMargin::default();
                    st.has_content = true;
                } else {
                    st.children.extend(children);
                }
            }
            if end < boxes.len() {
                self.flow_blocks_range(b, boxes, end..end + 1, g, st);
            }
            start = end + 1;
        }
        st.has_content = true;
    }

    /// The block-level children of `b`.
    ///
    /// Floats and `clear` use the floats of the block formatting context ([`Self::floats`]), so
    /// they see those of the ancestors this box shares it with. A child that establishes a block
    /// formatting context of its own is narrowed to fit beside them ([`Self::avoid_floats`]).
    ///
    /// A float that follows text in an inline formatting context (the text is an anonymous block
    /// box before the float, see `box_gen`) is placed beside the last line of that text when it
    /// fits on it, as browsers do: the float is laid out ahead, registered at the top of the line,
    /// and the text laid out again so that the line is shortened around it. At most
    /// [`MAX_FLOAT_RELAYOUTS`] times per layout pass; otherwise (and when it does not fit on the
    /// line) the float is placed below the text, at the flow position. Deviation: the text after
    /// the float is a separate block, so it starts on a new line even where the browser would
    /// continue the line the float's anchor is on.
    #[inline(never)]
    fn flow_blocks<'b>(
        &self,
        b: &'b BoxNode,
        boxes: &'b [BoxNode],
        g: &Geometry,
        st: &mut Flowed<'b>,
    ) {
        self.flow_blocks_range(b, boxes, 0..boxes.len(), g, st);
    }

    /// [`Self::flow_blocks`] for the children `range` of `boxes` only (the segments of a multicol
    /// container around its spanners). Pending absolute boxes anchored after the range are left
    /// for the next call; the last range records the rest.
    #[inline(never)]
    fn flow_blocks_range<'b>(
        &self,
        b: &'b BoxNode,
        boxes: &'b [BoxNode],
        range: std::ops::Range<usize>,
        g: &Geometry,
        st: &mut Flowed<'b>,
    ) {
        let last_range = range.end >= boxes.len();
        let child_cb = ContainingBlock {
            x: g.h.content_x,
            width: g.h.width,
            height: g.specified_height,
        };
        // A float laid out ahead of its turn, with the index of its box.
        let mut ready: Option<(usize, Box<BlockResult<'b>>)> = None;
        for (i, child) in boxes.iter().enumerate().take(range.end).skip(range.start) {
            st.record_abs(b, g, i, finite(st.cursor + st.pending.resolve()));
            let floated = is_float(child) && self.floats.borrow().len() < MAX_FLOATS;
            // `clear` moves the box below the floats it clears (CSS 2.1 §9.5.2). Its
            // hypothetical top border edge is where it would be without `clear`: its top
            // margin collapses with the preceding margins in flow, but not around a float.
            let mt = resolve_margin(child.style.margin.top, child_cb.width).unwrap_or(0.0);
            let hypothetical = if floated {
                finite(st.cursor + st.pending.resolve() + mt)
            } else {
                finite(st.cursor + st.pending.join(mt).resolve())
            };
            let clearance = if child.style.clear == Clear::None {
                0.0
            } else {
                self.floats
                    .borrow()
                    .clearance(child.style.clear, hypothetical)
            };
            if floated {
                let r = match ready.take() {
                    Some((j, r)) if j == i => *r,
                    _ => {
                        let y = finite(st.cursor + st.pending.resolve() + clearance);
                        self.layout_float(child, child_cb, y)
                    }
                };
                st.abs.extend(r.abs);
                // Floats paint in tree order with the in-flow content (see `lode-paint`).
                st.children.push(r.layout);
                continue;
            }
            // A block that establishes a block formatting context does not overlap the floats
            // beside it (CSS 2.1 §9.5): it is narrowed to the space beside them or moved below.
            let mut cb = child_cb;
            let mut clearance = clearance;
            if avoids_floats(child) && !self.floats.borrow().is_empty() {
                let (narrowed, down) =
                    self.avoid_floats(child, child_cb, finite(hypothetical + clearance));
                cb = narrowed;
                clearance = finite(clearance + down);
            }
            if clearance > 0.0 && st.content_y.is_none() {
                // The clearance is inside this flow: the content starts above it (the
                // parent's own top margins resolve there), not at the moved child.
                st.content_y = Some(finite(st.cursor + st.pending.resolve()));
            }
            let flow = self.child_flow(child, cb);
            let y = finite(st.cursor + clearance);
            let mut r = self.layout_block(child, cb, y, st.pending, flow);
            if child.kind == crate::BoxKind::AnonymousBlock
                && let Some(next) = boxes.get(i + 1)
                && is_float(next)
                && let Some(f) = self.float_beside_text(
                    &mut r,
                    (child, next),
                    (cb, child_cb),
                    y,
                    st.pending,
                    flow,
                )
            {
                ready = Some((i + 1, f));
            }
            st.absorb(r, child_cb, clearance);
        }
        if last_range {
            st.record_abs(b, g, usize::MAX, finite(st.cursor + st.pending.resolve()));
        }
    }

    /// When `next`, the float after the anonymous block `child` whose layout is `r`, fits beside
    /// the last line of `child`'s text (see [`Self::flow_blocks`]), lays the float out, registered
    /// at the top of that line, lays `child` out again around it into `r` and returns the float
    /// for its turn. A separate function so that the frames of the recursive layout stay small.
    #[inline(never)]
    fn float_beside_text<'b>(
        &self,
        r: &mut BlockResult<'b>,
        (child, next): (&'b BoxNode, &'b BoxNode),
        (cb, parent_cb): (ContainingBlock, ContainingBlock),
        y: f32,
        pending: CollapsedMargin,
        flow: Flow,
    ) -> Option<Box<BlockResult<'b>>> {
        if !matches!(child.content, BoxContent::Inline(_))
            || next.style.clear != Clear::None
            || self.floats.borrow().len() >= MAX_FLOATS
            || self.float_relayouts.get() == 0
        {
            return None;
        }
        let line_y = self.line_beside_float(r, next, parent_cb)?;
        // The float fits beside the last line of the text: place it there, and lay the text out
        // again around it.
        self.float_relayouts.set(self.float_relayouts.get() - 1);
        let fr = self.layout_float(next, parent_cb, line_y);
        *r = self.layout_block(child, cb, y, pending, flow);
        Some(Box::new(fr))
    }

    /// Where the float `next` goes when it fits beside the last line of the text laid out in `r`:
    /// the top of that line. `None` when it does not fit on the line next to the text already
    /// there (or the text has no lines).
    #[inline(never)]
    fn line_beside_float(
        &self,
        r: &BlockResult<'_>,
        next: &BoxNode,
        cb: ContainingBlock,
    ) -> Option<f32> {
        let line = r.layout.lines.last()?;
        let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
        for f in &line.fragments {
            lo = lo.min(f.origin.x);
            hi = hi.max(f.origin.x + f.width);
        }
        for a in &line.atomics {
            let m = a.layout.dimensions.margin_box();
            lo = lo.min(m.x);
            hi = hi.max(m.x + m.width);
        }
        let used = if hi > lo { finite(hi - lo) } else { 0.0 };
        let style = &next.style;
        let margins = resolve_margin(style.margin.left, cb.width).unwrap_or(0.0)
            + resolve_margin(style.margin.right, cb.width).unwrap_or(0.0);
        let w = float_width(self, next, cb.width, cb.height)
            + horizontal_edges(style, cb.width)
            + margins;
        (used + non_negative(w) <= line.rect.width + FIT_EPSILON).then_some(line.rect.y)
    }

    /// The containing block for the in-flow block `child` that establishes a block formatting
    /// context and whose hypothetical top border edge is at `edge` (CSS 2.1 §9.5): the space
    /// beside the floats that intersect that edge, with the amount to move down when the box
    /// does not fit there (below the floats, at the next float bottom that leaves room, or past
    /// all of them). Only the floats at the top edge are avoided (the height is not known before
    /// the box is laid out), and a percentage `margin` resolves against the narrowed width.
    /// Widths from an intrinsic keyword count as `auto`; an `auto` width fills the space beside
    /// the floats, and does not go beside a float that leaves it no room.
    #[inline(never)]
    fn avoid_floats(
        &self,
        child: &BoxNode,
        cb: ContainingBlock,
        edge: f32,
    ) -> (ContainingBlock, f32) {
        let style = &child.style;
        let floats = self.floats.borrow();
        let edges = horizontal_edges(style, cb.width);
        let margins = resolve_margin(style.margin.left, cb.width).unwrap_or(0.0)
            + resolve_margin(style.margin.right, cb.width).unwrap_or(0.0);
        let sizes = width_sizes(style, Some(cb.width), edges, None, None);
        let limits = (sizes.min.unwrap_or(0.0), sizes.max.unwrap_or(MAX_COORD));
        let fixed = sizes.width.map(|w| clamp_size(w, limits));
        let need = finite(fixed.unwrap_or(limits.0) + edges + margins);
        let (cb_left, cb_right) = (cb.x, finite(cb.x + cb.width));
        let mut y = edge;
        for _ in 0..=floats.len() {
            let Some(bottom) = floats.next_bottom(y, FIT_EPSILON) else {
                // No float at this edge: the normal containing block.
                return (cb, finite(y - edge));
            };
            let (l, r) = floats.range(y, FIT_EPSILON, cb_left, cb_right);
            let room = r - l;
            if need <= room + FIT_EPSILON && (fixed.is_some() || room > FIT_EPSILON) {
                let narrowed = ContainingBlock {
                    x: l,
                    width: room,
                    height: cb.height,
                };
                return (narrowed, finite(y - edge));
            }
            y = bottom;
        }
        (cb, finite(y - edge))
    }

    /// Lays out and places the floating block `child` at the flow position `y`, against the
    /// left or right edge of `cb` and below the floats of the block formatting context it does
    /// not fit beside (CSS 2.1 §10.3.5, §10.6.5, §9.5.1). Its margins do not collapse and it
    /// takes no space in the flow: the caller keeps the flow cursor and the parent's height
    /// untouched.
    #[inline(never)]
    fn layout_float<'b>(&self, child: &'b BoxNode, cb: ContainingBlock, y: f32) -> BlockResult<'b> {
        let width = float_width(self, child, cb.width, cb.height);
        let mut r = self.layout_block(
            child,
            cb,
            y,
            CollapsedMargin::default(),
            Flow::Float { width },
        );
        let m = r.layout.dimensions.margin_box();
        let (x, top) = self.floats.borrow_mut().place(
            child.style.float,
            (m.width, m.height),
            y,
            (cb.x, cb.width),
        );
        let (dx, dy) = (finite(x - m.x), finite(top - m.y));
        if dx != 0.0 || dy != 0.0 {
            translate(&mut r.layout, dx, dy);
            for a in &mut r.abs {
                a.shift(dx, dy);
            }
        }
        apply_relative(&mut r.layout, cb);
        r
    }

    /// The lines of `b`.
    #[inline(never)]
    fn flow_inline<'b>(
        &self,
        b: &'b BoxNode,
        items: &'b [crate::box_gen::InlineItem],
        g: &Geometry,
        y: f32,
        top_set: CollapsedMargin,
        st: &mut Flowed<'b>,
    ) {
        let start = st
            .content_y
            .unwrap_or_else(|| finite(y + top_set.resolve()));
        st.record_abs(b, g, 0, start);
        // `text-overflow: ellipsis` needs a clipping block; the anonymous blocks of a
        // clipping block carry its value (see `box_gen`).
        let style = &b.style;
        let ellipsis = style.text_overflow == lode_css::TextOverflow::Ellipsis
            && (style.overflow_x != lode_css::Overflow::Visible
                || b.kind == crate::BoxKind::AnonymousBlock);
        st.lines = layout_inline(
            items,
            style,
            b.first_line.as_deref(),
            ellipsis,
            self,
            (g.h.content_x, start, g.h.width),
            g.specified_height,
        );
        let text_work: usize = st
            .lines
            .iter()
            .flat_map(|l| &l.fragments)
            .map(|f| 1 + f.glyphs.len() / 4)
            .sum();
        self.block_layouts
            .set(self.block_layouts.get().saturating_add(text_work));
        st.first_baseline = st.lines.first().map(|l| l.baseline);
        if let Some(last) = st.lines.last() {
            st.baseline = Some(last.baseline);
            st.content_y = Some(start);
            st.cursor = finite(last.rect.y + last.rect.height);
            st.pending = CollapsedMargin::default();
            st.has_content = true;
        }
        st.record_abs(b, g, usize::MAX, finite(st.cursor.max(start)));
    }

    /// Resolves the height and margins of `b` once its content is laid out in `st` and builds the
    /// result. `floats_bottom` is the bottom margin edge of the lowest float of the block
    /// formatting context that `b` establishes, if it establishes one and has floats.
    #[inline(never)]
    fn close_block<'b>(
        &self,
        b: &'b BoxNode,
        g: &Geometry,
        y: f32,
        top_set: CollapsedMargin,
        mut st: Flowed<'b>,
        floats_bottom: Option<f32>,
    ) -> BlockResult<'b> {
        // `line-clamp`: the content ends after line N.
        if let Some(n) = b.style.effective_line_clamp()
            && let Some(cut) = crate::line_clamp::clamp(
                self.text,
                (&b.style, b.node),
                &mut st.children,
                &mut st.lines,
                n,
            )
        {
            st.cursor = cut.bottom;
            st.baseline = Some(cut.baseline);
            st.pending = CollapsedMargin::default();
        }
        let zero_height = g.specified_height.is_none_or(|h| h == 0.0) && g.min_h == 0.0;
        if !st.has_content && !g.separated_top && !g.separated_bottom && zero_height {
            // Collapses through: top and bottom margins (and those of the empty
            // children) all adjoin.
            let border_y = finite(y + top_set.resolve());
            let dims = dimensions(g, border_y, 0.0);
            let margin_out = st.pending.join(g.mb);
            return self.finish(b, dims, st, g, (margin_out, true));
        }

        let content_y = match st.content_y {
            Some(cy) => cy,
            None => {
                // Not collapsing through but nothing resolved the top margins yet:
                // they (including empty children's) resolve above this box.
                let cy = finite(y + st.pending.resolve());
                st.cursor = cy;
                st.pending = CollapsedMargin::default();
                cy
            }
        };
        let (cursor, pending) = (st.cursor, st.pending);
        // Size containment (`container-type: size`, CSS Containment 2 §3): an `auto` height
        // ignores the contents, which overflow.
        let contained = b.style.container_type == lode_css::ContainerType::Size;
        let (height, margin_out) = match g.specified_height {
            None if contained => (g.clamp_h(0.0), CollapsedMargin::new(g.mb)),
            Some(hgt) => (
                ratio_grown_height(g, hgt, cursor + pending.resolve() - content_y),
                CollapsedMargin::new(g.mb),
            ),
            None if !g.separated_bottom && g.clamp_h(cursor - content_y) == cursor - content_y => {
                // The last child's bottom margin collapses with ours.
                (
                    cursor - content_y,
                    pending.join_set(CollapsedMargin::new(g.mb)),
                )
            }
            None => (
                g.clamp_h(finite(cursor + pending.resolve() - content_y)),
                CollapsedMargin::new(g.mb),
            ),
        };
        // A block formatting context is as tall as its floats (CSS 2.1 §10.6.7): an auto
        // content height grows to the bottom margin edge of the lowest one. A definite height
        // and size containment ignore the floats (they overflow the box), and `min-height` /
        // `max-height` clamp the grown height (CSS 2.1 §10.7).
        let height = match floats_bottom {
            Some(bottom) if g.specified_height.is_none() && !contained => {
                g.clamp_h(finite(height.max(finite(bottom - content_y))))
            }
            _ => height,
        };
        let border_y = finite(content_y - g.bt - g.pt);
        let dims = dimensions(g, border_y, non_negative(height));
        self.finish(b, dims, st, g, (margin_out, false))
    }

    /// Builds the result of [`Self::layout_block`]: the marker, the claimed out-of-flow boxes and
    /// the box itself. Out of line so the box under construction does not enlarge the frames of
    /// the recursive block layout.
    #[inline(never)]
    fn finish<'b>(
        &self,
        b: &'b BoxNode,
        dims: Dimensions,
        mut st: Flowed<'b>,
        g: &Geometry,
        (margin_out, collapsed_through): (CollapsedMargin, bool),
    ) -> BlockResult<'b> {
        let marker = self.marker(b, &dims, st.first_baseline);
        let abs = if g.claims {
            self.claim(st.abs, dims.padding_box(), &mut st.children, g.takes_fixed)
        } else {
            st.abs
        };
        BlockResult {
            layout: LayoutBox {
                kind: b.kind,
                node: b.node,
                style: b.style.clone(),
                dimensions: dims,
                children: st.children,
                lines: st.lines,
                marker,
                replaced: b.replaced().cloned(),
            },
            baseline: st.baseline,
            margin_out,
            collapsed_through,
            first_baseline: st.first_baseline,
            abs,
        }
    }

    /// Lays out the pending out-of-flow boxes whose containing block is `cb` (a padding box) and
    /// appends them to `children`. `fixed` boxes are laid out only when `take_fixed` (against the
    /// initial containing block); otherwise they, and the `fixed` descendants of the boxes laid
    /// out here, are returned for the caller to pass up.
    pub fn claim<'b>(
        &self,
        pending: Vec<PendingAbs<'b>>,
        cb: Rect,
        children: &mut Vec<LayoutBox>,
        take_fixed: bool,
    ) -> Vec<PendingAbs<'b>> {
        let mut rest = Vec::new();
        let mut work: VecDeque<PendingAbs<'b>> = pending.into();
        while let Some(p) = work.pop_front() {
            if p.node.style.position == Position::Fixed && !take_fixed {
                rest.push(p);
                continue;
            }
            if let Some((laid_out, more)) = self.resolve_abs(p, cb) {
                children.push(laid_out);
                work.extend(more);
            }
        }
        rest
    }

    /// CSS 2.1 §10.3.7 and §10.6.4: sizes and places one out-of-flow box against the padding
    /// box `cb` of its containing block. Returns the box and the `fixed` descendants it did not
    /// claim, or `None` past [`MAX_ABS_BOXES`].
    ///
    /// The static position is the margin box's top-left corner as if the box were a block in
    /// flow right after the preceding in-flow siblings (or below the lines of an inline
    /// context); line position, `text-align` and inline position within a line are not
    /// considered.
    fn resolve_abs<'b>(
        &self,
        p: PendingAbs<'b>,
        cb: Rect,
    ) -> Option<(LayoutBox, Vec<PendingAbs<'b>>)> {
        if self.abs_count.get() >= MAX_ABS_BOXES {
            return None;
        }
        self.abs_count.set(self.abs_count.get() + 1);
        let node = p.node;
        let style = &node.style;
        let (cbw, cbh) = (non_negative(cb.width), non_negative(cb.height));
        let pl = resolve_lp(style.padding.left, cbw);
        let pr = resolve_lp(style.padding.right, cbw);
        let pt = resolve_lp(style.padding.top, cbw);
        let pb = resolve_lp(style.padding.bottom, cbw);
        let bw = style.border_width;
        let hedges = pl + pr + non_negative(bw.left) + non_negative(bw.right);
        let vedges = pt + pb + non_negative(bw.top) + non_negative(bw.bottom);
        let ml = resolve_margin(style.margin.left, cbw);
        let mr = resolve_margin(style.margin.right, cbw);
        let mt = resolve_margin(style.margin.top, cbw);
        let mb = resolve_margin(style.margin.bottom, cbw);
        let inset = |v| resolve_inset(v, Some(cbw));
        let (left, right) = (inset(style.inset.left), inset(style.inset.right));
        let vinset = |v| resolve_inset(v, Some(cbh));
        let (top, bottom) = (vinset(style.inset.top), vinset(style.inset.bottom));

        // Horizontal (§10.3.7, with the §10.4 min/max re-runs).
        let wsz = |v| content_size(v, Some(cbw), hedges, style.box_sizing);
        let intrinsic: Option<Intrinsic> = (wsz(style.width).is_none()
            && !(left.is_some() && right.is_some()))
        .then(|| self.box_intrinsic(node));
        // Static left edge, relative to the containing block.
        let static_left = finite(p.x - cb.x);
        let shrink = |available: f32| {
            let a = non_negative(available);
            intrinsic.map_or(a, |c| c.min.max(a).min(c.max))
        };
        // (left, width, margin-left, margin-right) for a tentative width.
        let solve_h = |width: Option<f32>| -> (f32, f32, f32, f32) {
            if let (Some(l), Some(w), Some(r)) = (left, width, right) {
                let free = cbw - l - r - w - hedges;
                let (ml, mr) = match (ml, mr) {
                    (None, None) if free >= 0.0 => (free / 2.0, free / 2.0),
                    // Negative: `direction: ltr` zeroes the left margin.
                    (None, None) => (0.0, free),
                    (None, Some(mr)) => (free - mr, mr),
                    (Some(ml), None) => (ml, free - ml),
                    // Over-constrained: `right` is ignored.
                    (Some(ml), Some(mr)) => (ml, mr),
                };
                return (l, w, ml, mr);
            }
            let (ml, mr) = (ml.unwrap_or(0.0), mr.unwrap_or(0.0));
            let rest = ml + mr + hedges;
            match (left, width, right) {
                (None, None, None) => {
                    let l = static_left;
                    (l, shrink(cbw - l - rest), ml, mr)
                }
                (None, None, Some(r)) => {
                    let w = shrink(cbw - r - rest);
                    (cbw - r - w - rest, w, ml, mr)
                }
                (None, Some(w), None) => (static_left, w, ml, mr),
                (Some(l), None, None) => (l, shrink(cbw - l - rest), ml, mr),
                (None, Some(w), Some(r)) => (cbw - r - w - rest, w, ml, mr),
                (Some(l), None, Some(r)) => (l, non_negative(cbw - l - r - rest), ml, mr),
                (Some(l), Some(w), None) => (l, w, ml, mr),
                // Handled above.
                (Some(l), Some(w), Some(_)) => (l, w, ml, mr),
            }
        };
        let mut solved = solve_h(wsz(style.width));
        if let Some(max) = wsz(style.max_width)
            && solved.1 > max
        {
            solved = solve_h(Some(max));
        }
        let min = wsz(style.min_width).unwrap_or(0.0);
        if solved.1 < min {
            solved = solve_h(Some(min));
        }
        let (left, width, ml, mr) = solved;

        // Vertical (§10.6.4).
        let vsz = |v| content_size(v, Some(cbh), vedges, style.box_sizing);
        let min_h = vsz(style.min_height).unwrap_or(0.0);
        let max_h = vsz(style.max_height);
        let clamp_h = |h: f32| finite(max_h.map_or(h, |m| h.min(m)).max(min_h));
        let mut height = vsz(style.height).map(clamp_h);
        let (mt, mb) = match (top, height, bottom) {
            (Some(t), Some(hgt), Some(bt)) => {
                let free = cbh - t - bt - hgt - vedges;
                match (mt, mb) {
                    (None, None) => (free / 2.0, free / 2.0),
                    (None, Some(mb)) => (free - mb, mb),
                    (Some(mt), None) => (mt, free - mt),
                    (Some(mt), Some(mb)) => (mt, mb),
                }
            }
            _ => (mt.unwrap_or(0.0), mb.unwrap_or(0.0)),
        };
        if let (None, Some(t), Some(bt)) = (height, top, bottom) {
            // Auto height between two offsets stretches to fill the containing block.
            height = Some(clamp_h(non_negative(cbh - t - bt - mt - mb - vedges)));
        }
        // Top of the margin box, relative to the containing block's top padding edge, for a
        // content height `h`.
        let margin_top = |h: f32| match (top, bottom) {
            (Some(t), _) => t,
            (None, Some(bt)) => cbh - bt - (mt + vedges + h + mb),
            (None, None) => finite(p.y - cb.y),
        };
        let known_y = (top.is_some() || bottom.is_none() || height.is_some())
            .then(|| finite(cb.y + margin_top(height.unwrap_or(0.0))));
        let flow = Flow::Abs(AbsFlow {
            x: finite(cb.x + left),
            width,
            margin_h: (ml, mr),
            margin_v: (mt, mb),
            height,
        });
        let cbk = ContainingBlock {
            x: cb.x,
            width: cbw,
            height: Some(cbh),
        };
        let mut r = self.layout_block(
            node,
            cbk,
            known_y.unwrap_or(0.0),
            CollapsedMargin::default(),
            flow,
        );
        if known_y.is_none() {
            // `bottom` with an auto height: the height is known only now.
            let h = r.layout.dimensions.content.height;
            let dy = finite(cb.y + margin_top(h) - r.layout.dimensions.margin_box().y);
            if dy != 0.0 {
                translate(&mut r.layout, 0.0, dy);
                for q in &mut r.abs {
                    q.y = finite(q.y + dy);
                }
            }
        }
        Some((r.layout, r.abs))
    }

    /// The positioned marker of a list item: on the first line's baseline, or
    /// as if a line started at the top of the content box.
    fn marker(
        &self,
        b: &BoxNode,
        dims: &Dimensions,
        first_baseline: Option<f32>,
    ) -> Option<ListMarker> {
        let Some(BoxExtra::Marker(spec, ms)) = b.extra.as_deref() else {
            return None;
        };
        let baseline = first_baseline.unwrap_or_else(|| {
            finite(dims.content.y + vertical_metrics(self.text, &b.style).above)
        });
        let style = ms.as_deref().unwrap_or(&b.style);
        // The marker is on the inline-start side: the right of the content box when the item
        // is right to left.
        let rtl = b.style.direction == lode_css::Direction::Rtl;
        let edge = if rtl {
            dims.content.x + dims.content.width
        } else {
            dims.content.x
        };
        place_marker(
            self.text,
            b.node,
            style,
            spec,
            (finite(edge), rtl),
            baseline,
        )
    }
}

/// An inset (`top`/`right`/`bottom`/`left`) in px; `None` for `auto`, and for a percentage
/// (or `calc()` with one) of an indefinite basis, which computes to `auto`.
pub(crate) fn resolve_inset(v: LengthPercentageAuto, base: Option<f32>) -> Option<f32> {
    match v {
        LengthPercentageAuto::Px(px) => Some(finite(px)),
        LengthPercentageAuto::Percent(p) => base.map(|b| finite(p / 100.0 * b)),
        LengthPercentageAuto::Calc(c) => base.map(|b| finite(c.resolve(b))),
        LengthPercentageAuto::Auto => None,
    }
}

/// The offset of a relatively positioned box (CSS 2.1 §9.4.3). `left` and `right` resolve
/// against the containing block's width, `top` and `bottom` against its height (`auto` when
/// that is indefinite). Both set: `left` wins (`direction` is always `ltr`) and `top` wins.
/// Only one set: `right` moves the box by `-right`, `bottom` by `-bottom`.
fn relative_offset(style: &ComputedStyle, cb: ContainingBlock) -> (f32, f32) {
    let axis = |start: LengthPercentageAuto, end: LengthPercentageAuto, base: Option<f32>| match (
        resolve_inset(start, base),
        resolve_inset(end, base),
    ) {
        (Some(s), _) => s,
        (None, Some(e)) => -e,
        (None, None) => 0.0,
    };
    (
        axis(style.inset.left, style.inset.right, Some(cb.width)),
        axis(style.inset.top, style.inset.bottom, cb.height),
    )
}

/// Moves a `position: relative` box with its whole subtree by its offset. A no-op otherwise.
#[inline(never)]
pub(crate) fn apply_relative(b: &mut LayoutBox, cb: ContainingBlock) {
    if b.style.position == Position::Relative {
        let (dx, dy) = relative_offset(&b.style, cb);
        if dx != 0.0 || dy != 0.0 {
            translate(b, dx, dy);
        }
    }
}

fn dimensions(g: &Geometry, border_y: f32, height: f32) -> Dimensions {
    let (h, padding, border, margin) = (&g.h, (g.pt, g.pb), (g.bt, g.bb), (g.mt, g.mb));
    Dimensions {
        content: Rect {
            x: h.content_x,
            y: border_y + border.0 + padding.0,
            width: h.width,
            height,
        },
        padding: EdgeSizes {
            top: padding.0,
            right: h.padding.1,
            bottom: padding.1,
            left: h.padding.0,
        },
        border: EdgeSizes {
            top: border.0,
            right: h.border.1,
            bottom: border.1,
            left: h.border.0,
        },
        margin: EdgeSizes {
            top: margin.0,
            right: h.margin.1,
            bottom: margin.1,
            left: h.margin.0,
        },
    }
}
