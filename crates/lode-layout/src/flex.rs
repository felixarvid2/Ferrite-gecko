//! Flexbox layout (CSS Flexbox 1 §9), single- and multi-line.
//!
//! Implemented: `flex-direction` (all four values), `flex-grow`, `flex-shrink`, `flex-basis`
//! (`auto`, `content`, lengths and percentages) and the `flex` shorthand, `justify-content`,
//! `align-items` / `align-self` (`stretch`, `flex-start`, `flex-end`, `center`, `baseline`,
//! `start`, `end`), auto margins on flex items (§8.1), the automatic minimum size of flex items
//! (§4.5), `min-*` / `max-*` clamping with the freeze loop of §9.7, anonymous flex items for
//! text runs (see [`crate::box_gen`]), `flex-wrap` with multi-line containers (§9.3 collecting
//! into lines, §9.4 cross sizes per line, §9.6 `align-content` including `stretch`), `order`
//! (§5.4) and `row-gap` / `column-gap`.
//!
//! The steps follow §9.2 to §9.6 in order:
//! 1. Each item's margins, padding and border are resolved (percentages against the container's
//!    width; auto margins are tracked separately).
//! 2. Flex base size: a definite `flex-basis` (or, for `auto`, the item's `width` / `height`),
//!    else the content size: the max-content width in a row, the height of a layout of the item
//!    at its cross size in a column. The hypothetical main size clamps it by the item's `min-*`
//!    and `max-*`; `min-width: auto` is the content-based minimum (the smaller of the item's
//!    definite main size and its min-content size, clamped by `max-*`; `0` when the item's
//!    `overflow` is not `visible`).
//! 3. The container's main size is its definite `width` / `height`; an auto-height column uses
//!    the sum of the items' outer hypothetical main sizes (clamped by `min-height` /
//!    `max-height`).
//! 4. Resolving flexible lengths (§9.7) with the freeze loop: at most one pass per item, since
//!    every pass freezes at least one.
//! 5. Cross sizes: a row lays each item out at its main size and reads its height; a column
//!    sizes the item's width without a layout (definite width, stretch, or fit-content). The
//!    line's cross size is the container's definite cross size, else the largest outer cross
//!    size (with baseline-aligned items taken together), clamped by `min-height` /
//!    `max-height`.
//! 6. Main-axis alignment (auto margins, then `justify-content`; `space-around` and
//!    `space-evenly` act as `center` and `space-between` as `flex-start` when the free space is
//!    negative), then cross-axis alignment. The reverse directions place the items from the
//!    other end of the main axis; `start` / `end` stay on the same physical side.
//!
//! Deviations (each is deliberate and bounded):
//! - Out-of-flow children (`position: absolute | fixed`) are not items: box generation keeps them
//!   in the container's `abs` list (anchor 0), so their static position is the start of the
//!   content box. The unclaimed out-of-flow descendants of the items are carried up with their
//!   static positions shifted along with the item.
//! - (z-index on a static flex item creates a stacking context: lode-paint `is_item_context`.)
//!   `position`).
//! - `order` sorts the items stably before layout, so the layout tree (hit testing, paint order)
//!   follows it as §5.4 asks; out-of-flow children keep their own list. A generated `::before` /
//!   `::after` that is plain text becomes an anonymous item that takes the pseudo-element's
//!   `order` only (its other flex properties do not apply to it).
//! - Lines are collected by the items' outer hypothetical main sizes plus the gaps (§9.3); an
//!   auto-height column container wraps only at its `max-height`. In a wrapping column a
//!   stretched item (auto width) is measured at its fit-content width, then re-laid out at the
//!   line's cross size (a re-layout counted against [`MAX_FLEX_RELAYOUTS`]; when the budget is
//!   spent it keeps its fit-content width). `align-content` has no effect on `nowrap`
//!   containers (their one line is the whole cross size).
//! - A percentage `gap` resolves against the content width (`column-gap`) and the definite
//!   content height (`row-gap`; an indefinite height counts 0). Gaps are capped like all
//!   lengths ([`MAX_COORD`]).
//! - In a `wrap-reverse` container `flex-start` / `flex-end` swap for `align-items`,
//!   `align-self` and `align-content`, while `start` / `end` stay on the same physical side;
//!   baseline-aligned items sit against the line's cross-end then. `align-content:
//!   space-around | space-evenly | space-between` with negative free space start-align the
//!   lines.
//! - An item's min-/max-content contribution uses [`crate::intrinsic`]'s block rules (a nested
//!   flex row adds up its items); it does not look at flex factors, so a row of shrinkable items
//!   may report a larger min-content width than a browser.
//! - A column item that needs its height decided (grow, shrink, `stretch`ed row item) is laid
//!   out a second time at the final size. Re-layouts are bounded per layout pass by
//!   [`MAX_FLEX_RELAYOUTS`] and by the work they cost ([`MAX_FLEX_RELAYOUT_WORK`]); once either
//!   is spent, the first layout is kept and only the box's content
//!   height is set to the final size (descendants with percentage heights or flex factors do not
//!   see it). The auto-height measures of flex and grid items are memoized per layout pass
//!   ([`BlockLayout::measure_auto`]), so a container that is laid out again does not lay its
//!   items out again only to measure them: nested stretched items cost each level about two
//!   layouts, not one per ancestor.
//! - Baseline alignment applies in rows only (a column falls back to `flex-start`); an item
//!   without a baseline of its own uses the bottom of its border box. `last baseline` does not
//!   exist.
//! - The first baseline of a flex container is that of its first baseline-aligned item, else of
//!   its first item.

use lode_css::{
    AlignContent, AlignItems, ComputedStyle, FlexBasis, FlexDirection, FlexWrap, Gap,
    JustifyContent, LengthPercentageAuto, SizeKeyword,
};

use crate::LayoutBox;
use crate::block::{
    BlockLayout, CollapsedMargin, ContainingBlock, Flow, PendingAbs, apply_relative, clamp_size,
    content_size, horizontal_edges, lp_to_lpa, resolve_lp, resolve_margin, size_limits,
    width_sizes,
};
use crate::box_gen::BoxNode;
use crate::intrinsic::Intrinsic;
use crate::text_system::{MAX_COORD, TextSystem, finite, non_negative};
use crate::translate;

/// How many flex items may be laid out a second time in one layout pass (see the module
/// documentation).
pub(crate) const MAX_FLEX_RELAYOUTS: usize = 1024;

/// The work (boxes laid out, plus about one unit per four glyphs of their lines) that the flex
/// item re-layouts of one layout pass may spend together. [`MAX_FLEX_RELAYOUTS`] alone does not
/// bound the time: each re-layout costs the item's whole subtree, which can hold thousands of
/// boxes, and a re-layout of an item that holds nested flex containers re-measures them all.
/// Once spent, items keep their first layout as when the count runs out.
pub(crate) const MAX_FLEX_RELAYOUT_WORK: usize = 200_000;

/// The content box of a flex container.
#[derive(Copy, Clone, Debug)]
pub(crate) struct FlexArea {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// The used content height when it is definite (already clamped by `min-` / `max-height`).
    pub height: Option<f32>,
    pub min_height: f32,
    pub max_height: Option<f32>,
}

pub(crate) struct FlexOutput<'b> {
    pub children: Vec<LayoutBox>,
    /// The used content height of the container.
    pub height: f32,
    pub first_baseline: Option<f32>,
    /// The out-of-flow descendants of the items, and the container's own out-of-flow children are
    /// added by the caller.
    pub abs: Vec<PendingAbs<'b>>,
}

#[derive(Copy, Clone)]
struct Axis {
    row: bool,
    /// Main-start is at the far end (right or bottom): `row-reverse`, `column-reverse`, or a row
    /// in an `rtl` container (but not both: `row-reverse` in `rtl` runs left to right).
    reverse: bool,
    /// The container's `direction` is `rtl`. The cross axis of a column then starts on the right.
    rtl: bool,
}

/// An item laid out with its margin box's top left corner at (0, 0) and auto margins 0.
pub(crate) struct Measured<'b> {
    pub layout: LayoutBox,
    /// First baseline relative to the margin box's top edge.
    pub baseline: Option<f32>,
    /// Out-of-flow descendants nobody inside the item claimed (static positions relative to the
    /// item's current place).
    pub abs: Vec<PendingAbs<'b>>,
}

/// What a container needs from the auto-height layout of an item (see
/// [`BlockLayout::measure_auto`]).
#[derive(Copy, Clone, Debug)]
pub(crate) struct ItemSize {
    /// The content height of the layout.
    pub height: f32,
    /// Its first baseline relative to the margin box's top edge.
    pub baseline: Option<f32>,
    /// The bottom of its border box relative to the margin box's top edge (not made finite).
    pub border_bottom: f32,
}

/// An item's box address, content width, containing block width and containing block height
/// (bit patterns): the inputs of an auto-height [`BlockLayout::measure_item`].
pub(crate) type ItemSizeKey = (usize, u32, u32, Option<u32>);

/// Logical margins (main-start, main-end, cross-start, cross-end); `None` is `auto`.
#[derive(Copy, Clone)]
struct Margins {
    ms: Option<f32>,
    me: Option<f32>,
    cs: Option<f32>,
    ce: Option<f32>,
}

struct Item<'a> {
    node: &'a BoxNode,
    margins: Margins,
    main_pb: f32,
    cross_pb: f32,
    base: f32,
    min: f32,
    max: f32,
    hyp: f32,
    target: f32,
    frozen: bool,
    align: AlignItems,
    /// A stretched item of a wrapping column: its width is the line's cross size, known only
    /// once the lines are.
    stretch_pending: bool,
    /// Content-box cross size (a row learns it from the layout).
    cross: f32,
    /// A column item's content height (its layout at the cross size).
    natural: Option<f32>,
    /// The item's content min-/max-content widths, once measured.
    intrinsic: Option<Intrinsic>,
    /// The content width the item was measured at (auto height) and what that layout gave.
    measured_width: f32,
    size: Option<ItemSize>,
    /// That layout, unless it was measured earlier in the pass (see
    /// [`BlockLayout::measure_auto`]).
    measured: Option<Box<Measured<'a>>>,
}

impl Item<'_> {
    fn main_margins(&self) -> f32 {
        self.margins.ms.unwrap_or(0.0) + self.margins.me.unwrap_or(0.0)
    }
    fn cross_margins(&self) -> f32 {
        self.margins.cs.unwrap_or(0.0) + self.margins.ce.unwrap_or(0.0)
    }
    fn outer_main(&self, size: f32) -> f32 {
        finite(size + self.main_pb + self.main_margins())
    }
    fn outer_cross(&self) -> f32 {
        finite(self.cross + self.cross_pb + self.cross_margins())
    }
    fn auto_cross(&self) -> bool {
        self.margins.cs.is_none() || self.margins.ce.is_none()
    }
    fn flex_factor(&self, grow: bool) -> f32 {
        if grow {
            self.node.style.flex_grow
        } else {
            self.node.style.flex_shrink
        }
    }
}

pub(crate) fn vertical_edges(style: &ComputedStyle, cbw: f32) -> f32 {
    resolve_lp(style.padding.top, cbw)
        + resolve_lp(style.padding.bottom, cbw)
        + non_negative(style.border_width.top)
        + non_negative(style.border_width.bottom)
}

/// The physical margins (top, right, bottom, left) of logical ones.
fn physical(axis: Axis, ms: f32, me: f32, cs: f32, ce: f32) -> (f32, f32, f32, f32) {
    if axis.row {
        let (l, r) = if axis.reverse { (me, ms) } else { (ms, me) };
        (cs, r, ce, l)
    } else {
        let (t, b) = if axis.reverse { (me, ms) } else { (ms, me) };
        let (l, r) = if axis.rtl { (ce, cs) } else { (cs, ce) };
        (t, r, b, l)
    }
}

/// The justification of the main axis: (leading space, space between items) for `free` px.
/// `start` / `end` are the container's inline-start / end side (physical left / right for a
/// row, the right / left in an `rtl` one); the leading space is measured from main-start, which
/// is the far end when the axis is reversed.
fn justify(j: JustifyContent, axis: Axis, free: f32, n: usize) -> (f32, f32) {
    // A row's start side is the right one in `rtl`; a column's is always the top.
    let start_far = axis.row && axis.rtl;
    let j = match (j, axis.reverse == start_far) {
        (JustifyContent::Start, true) | (JustifyContent::End, false) => JustifyContent::FlexStart,
        (JustifyContent::End, true) | (JustifyContent::Start, false) => JustifyContent::FlexEnd,
        (j, _) => j,
    };
    let n = n as f32;
    match j {
        JustifyContent::Normal
        | JustifyContent::Stretch
        | JustifyContent::FlexStart
        | JustifyContent::Start
        | JustifyContent::End => (0.0, 0.0),
        JustifyContent::FlexEnd => (free, 0.0),
        JustifyContent::Center => (free / 2.0, 0.0),
        JustifyContent::SpaceBetween => {
            if free > 0.0 && n > 1.0 {
                (0.0, free / (n - 1.0))
            } else {
                (0.0, 0.0)
            }
        }
        JustifyContent::SpaceAround => {
            if free > 0.0 && n > 1.0 {
                (free / n / 2.0, free / n)
            } else {
                (free / 2.0, 0.0)
            }
        }
        JustifyContent::SpaceEvenly => {
            if free > 0.0 && n > 1.0 {
                (free / (n + 1.0), free / (n + 1.0))
            } else {
                (free / 2.0, 0.0)
            }
        }
    }
}

/// Where everything goes: the container's resolved geometry.
#[derive(Copy, Clone)]
struct Frame {
    axis: Axis,
    area: FlexArea,
    main_size: f32,
    line_cross: f32,
    /// The line's physical offset from the content box's cross start.
    line_pos: f32,
    /// `wrap-reverse`: cross-start and cross-end are swapped.
    flip: bool,
    /// The largest baseline offset of the baseline-aligned items (from the line's cross start),
    /// and the largest extent below the baseline.
    baseline_before: f32,
    baseline_after: f32,
    /// What each auto main margin gets.
    auto_share: f32,
    lead: f32,
    between: f32,
}

/// Where one item goes and how big it is.
struct Placement {
    /// Used content width and (forced) content height.
    width: f32,
    forced: Option<f32>,
    /// Top left of the margin box.
    x: f32,
    y: f32,
    /// Resolved margins.
    margin: crate::EdgeSizes,
    outer_main: f32,
    baseline_aligned: bool,
}

/// An item's first baseline measured from the top of its margin box (the bottom of its border
/// box when it has none).
fn baseline_offset(it: &Item) -> f32 {
    let Some(s) = it.size else {
        return 0.0;
    };
    s.baseline.unwrap_or_else(|| finite(s.border_bottom))
}

fn aligns_baseline(axis: Axis, it: &Item) -> bool {
    axis.row && it.align == AlignItems::Baseline && !it.auto_cross()
}

/// A flex line: items `start..end` of the (ordered) item list.
#[derive(Copy, Clone)]
struct Line {
    start: usize,
    end: usize,
    /// The line's cross size.
    cross: f32,
    /// The baseline group's extent above and below the baseline.
    before: f32,
    after: f32,
    /// The physical offset of the line from the content box's cross start.
    pos: f32,
}

/// A computed `gap` in px; `basis` is the percentage base (`None`: indefinite, counts 0).
pub(crate) fn gap_px(g: Gap, basis: Option<f32>) -> f32 {
    match g {
        Gap::Normal => 0.0,
        Gap::Size(lp) => non_negative(resolve_lp(lp, basis.unwrap_or(0.0))),
    }
}

/// §9.3: the item ranges of the lines. A `nowrap` container has one line; a wrapping one breaks
/// before the item that no longer fits in `avail` (the first item of a line always stays).
#[inline(never)]
fn collect_lines(items: &[Item], wrap: bool, avail: f32, gap: f32) -> Vec<std::ops::Range<usize>> {
    if items.is_empty() {
        return Vec::new();
    }
    if !wrap {
        return std::iter::once(0..items.len()).collect();
    }
    let mut lines = Vec::new();
    let (mut start, mut used) = (0, 0.0f32);
    for (i, it) in items.iter().enumerate() {
        let outer = it.outer_main(it.hyp);
        if i > start && finite(used + gap + outer) > avail {
            lines.push(start..i);
            start = i;
            used = outer;
        } else if i == start {
            used = outer;
        } else {
            used = finite(used + gap + outer);
        }
    }
    lines.push(start..items.len());
    lines
}

/// The sum of the items' outer hypothetical main sizes and the gaps between them.
fn hypothetical_line_size(items: &[Item], gap: f32) -> f32 {
    let sum: f32 = items.iter().map(|i| i.outer_main(i.hyp)).sum();
    finite(sum + gap * items.len().saturating_sub(1) as f32)
}

/// A line's content cross size and its baseline group's extent above and below the baseline.
#[inline(never)]
fn line_geometry(items: &[Item], axis: Axis) -> Line {
    let (mut before, mut after, mut other) = (0.0f32, 0.0f32, 0.0f32);
    for it in items {
        if aligns_baseline(axis, it) {
            let off = baseline_offset(it);
            before = before.max(off);
            after = after.max(it.outer_cross() - off);
        } else {
            other = other.max(it.outer_cross());
        }
    }
    Line {
        start: 0,
        end: 0,
        cross: finite(other.max(before + after)),
        before,
        after,
        pos: 0.0,
    }
}

/// §9.4 and §9.6: the container's cross size, and the lines' cross sizes and offsets.
#[inline(never)]
fn arrange_lines(
    lines: &mut [Line],
    axis: Axis,
    area: FlexArea,
    cs: &ComputedStyle,
    gap: f32,
    clamp_height: impl Fn(f32) -> f32,
) -> f32 {
    let n = lines.len();
    let gaps = gap * n.saturating_sub(1) as f32;
    let content = finite(lines.iter().map(|l| l.cross).sum::<f32>() + gaps);
    let container = non_negative(if axis.row {
        area.height.unwrap_or_else(|| clamp_height(content))
    } else {
        area.width
    });
    if cs.flex_wrap == FlexWrap::NoWrap {
        // The one line is the container's whole cross size (`align-content` does not apply).
        if let Some(l) = lines.first_mut() {
            l.cross = container;
        }
        return container;
    }
    let flip = cs.flex_wrap == FlexWrap::WrapReverse;
    let mut free = finite(container - content);
    if cs.align_content == AlignContent::Stretch && free > 0.0 && n > 0 {
        let share = free / n as f32;
        for l in lines.iter_mut() {
            l.cross = finite(l.cross + share);
        }
        free = 0.0;
    }
    // In the order of the lines: `start` is where the first line sits.
    let (lead, between) = {
        use AlignContent::*;
        let nf = n as f32;
        match (cs.align_content, flip) {
            (Stretch | FlexStart, _) | (Start, false) | (End, true) => (0.0, 0.0),
            (FlexEnd, _) | (End, false) | (Start, true) => (free, 0.0),
            (Center, _) => (free / 2.0, 0.0),
            (SpaceBetween, _) if free > 0.0 && n > 1 => (0.0, free / (nf - 1.0)),
            (SpaceAround, _) if free > 0.0 => (free / nf / 2.0, free / nf),
            (SpaceEvenly, _) if free > 0.0 => (free / (nf + 1.0), free / (nf + 1.0)),
            _ => (0.0, 0.0),
        }
    };
    let mut at = lead;
    for l in lines.iter_mut() {
        l.pos = finite(if flip { container - at - l.cross } else { at });
        at = finite(at + l.cross + gap + between);
    }
    container
}

/// Decides where item `it` goes (§9.5 and §9.6), given its logical main offset `offset`.
#[inline(never)]
fn plan_item(it: &mut Item, f: &Frame, offset: f32) -> Placement {
    let axis = f.axis;
    let ms = it.margins.ms.unwrap_or(f.auto_share);
    let me = it.margins.me.unwrap_or(f.auto_share);
    let outer_main = finite(it.target + it.main_pb + ms + me);

    let st = &it.node.style;
    let free_cross = finite(f.line_cross - it.outer_cross());
    let (mut cs, mut ce) = (it.margins.cs.unwrap_or(0.0), it.margins.ce.unwrap_or(0.0));
    let mut cross_offset = 0.0;
    let mut stretched = false;
    if it.auto_cross() {
        if free_cross > 0.0 {
            let autos = usize::from(it.margins.cs.is_none()) + usize::from(it.margins.ce.is_none());
            let share = free_cross / autos as f32;
            if it.margins.cs.is_none() {
                cs = share;
            }
            if it.margins.ce.is_none() {
                ce = share;
            }
        }
    } else {
        match it.align {
            AlignItems::Stretch if axis.row => {
                let pv = it.cross_pb;
                let h = f.area.height;
                if content_size(st.height, h, pv, st.box_sizing).is_none() {
                    let limits = size_limits(st, st.min_height, st.max_height, h, pv);
                    it.cross = clamp_size(f.line_cross - it.cross_margins() - pv, limits);
                    stretched = true;
                }
                // An item that does not fill the line acts as `flex-start`.
                if f.flip {
                    cross_offset = finite(f.line_cross - it.outer_cross());
                }
            }
            AlignItems::Stretch => {
                // A column item's stretched width was decided with its cross size, except in a
                // wrapping column, where the line decides it.
                if it.stretch_pending {
                    let sizes =
                        width_sizes(st, Some(f.area.width), it.cross_pb, None, it.intrinsic);
                    let limits = (sizes.min.unwrap_or(0.0), sizes.max.unwrap_or(MAX_COORD));
                    it.cross = clamp_size(f.line_cross - it.cross_margins() - it.cross_pb, limits);
                }
                if f.flip {
                    cross_offset = finite(f.line_cross - it.outer_cross());
                }
            }
            AlignItems::FlexStart => {
                if f.flip {
                    cross_offset = free_cross;
                }
            }
            AlignItems::FlexEnd => {
                if !f.flip {
                    cross_offset = free_cross;
                }
            }
            AlignItems::Start => {}
            AlignItems::End => cross_offset = free_cross,
            AlignItems::Center => cross_offset = free_cross / 2.0,
            AlignItems::Baseline => {
                if axis.row {
                    cross_offset = if f.flip {
                        // Flush against the line's cross end (its physical top).
                        finite(f.line_cross - f.baseline_after - baseline_offset(it))
                    } else {
                        f.baseline_before - baseline_offset(it)
                    };
                }
            }
        }
    }

    let (main_origin, cross_origin) = if axis.row {
        (f.area.x, f.area.y)
    } else {
        (f.area.y, f.area.x)
    };
    let along = if axis.reverse {
        main_origin + f.main_size - offset - outer_main
    } else {
        main_origin + offset
    };
    let across = if axis.rtl && !axis.row {
        // A column's cross-start is its right edge in `rtl`: the offsets above count from there.
        let outer_cross = finite(it.cross + it.cross_pb + cs + ce);
        cross_origin + f.area.width - f.line_pos - cross_offset - outer_cross
    } else {
        cross_origin + f.line_pos + cross_offset
    };
    let (mt, mr, mb, ml) = physical(axis, ms, me, cs, ce);
    let (x, y) = if axis.row {
        (along, across)
    } else {
        (across, along)
    };
    let (width, forced) = if axis.row {
        (it.target, stretched.then_some(it.cross))
    } else {
        (it.cross, Some(it.target))
    };
    Placement {
        width,
        forced,
        x: finite(x),
        y: finite(y),
        margin: crate::EdgeSizes {
            top: mt,
            right: mr,
            bottom: mb,
            left: ml,
        },
        outer_main,
        baseline_aligned: aligns_baseline(axis, it),
    }
}

/// Moves a laid-out item (margin box at the origin, auto margins 0) to its place and records
/// its resolved margins. Returns the item's first baseline in absolute coordinates.
#[inline(never)]
fn place_item(m: &mut Measured<'_>, p: &Placement) -> f32 {
    let old = m.layout.dimensions.margin;
    let (dx, dy) = (p.x + p.margin.left - old.left, p.y + p.margin.top - old.top);
    translate(&mut m.layout, dx, dy);
    for a in &mut m.abs {
        a.shift(dx, dy);
    }
    m.layout.dimensions.margin = p.margin;
    match m.baseline {
        Some(b) => finite(b + dy),
        None => {
            let bb = m.layout.dimensions.border_box();
            finite(bb.y + bb.height)
        }
    }
}

impl<T: TextSystem> BlockLayout<'_, T> {
    /// Lays `node` out as a flex item at content width `width` (content height `height` when
    /// forced), with its margin box's top left corner at (0, 0).
    #[inline(never)]
    pub(crate) fn measure_item<'b>(
        &self,
        node: &'b BoxNode,
        width: f32,
        height: Option<f32>,
        cbw: f32,
        cb_height: Option<f32>,
    ) -> Box<Measured<'b>> {
        let cb = ContainingBlock {
            x: 0.0,
            width: cbw,
            height: cb_height,
        };
        let r = self.layout_block(
            node,
            cb,
            0.0,
            CollapsedMargin::default(),
            Flow::Flex { width, height },
        );
        Box::new(Measured {
            layout: r.layout,
            baseline: r.first_baseline.map(finite),
            abs: r.abs,
        })
    }

    /// Measures `node` laid out as an item at content width `width` with an auto height
    /// ([`Self::measure_item`] with no forced height), memoized per layout pass by the box and
    /// the sizes. Returns the layout too when it was made now; on a memo hit there is none, and
    /// the caller lays the item out when it places it (as it would after a re-layout anyway).
    ///
    /// Without it, a stretched item whose final height differs from its measured one is laid
    /// out again, and that layout measures the item's own items once more at the same sizes: a
    /// chain of nested grid or flex items with stretched heights lays out each subtree once per
    /// ancestor (quadratic in the nesting depth). With it every level is measured once and laid
    /// out once more at most.
    #[inline(never)]
    pub(crate) fn measure_auto<'b>(
        &self,
        node: &'b BoxNode,
        width: f32,
        cbw: f32,
        cb_height: Option<f32>,
    ) -> (ItemSize, Option<Box<Measured<'b>>>) {
        // With an auto height, the containing block's height reaches the layout only through a
        // percentage `min-height` / `max-height` of the item itself (see `geometry`: its own
        // percentage `height` is not used, and its children's percentages resolve against its
        // indefinite height), so it is left out of the key otherwise. A container laid out
        // again at a definite height then still finds its items' measures.
        let st = &node.style;
        let pct = |v: LengthPercentageAuto| {
            matches!(
                v,
                LengthPercentageAuto::Percent(_) | LengthPercentageAuto::Calc(_)
            )
        };
        let uses_cb_height = pct(st.min_height) || pct(st.max_height);
        let key = (
            std::ptr::from_ref(node) as usize,
            width.to_bits(),
            cbw.to_bits(),
            cb_height.filter(|_| uses_cb_height).map(f32::to_bits),
        );
        if let Some(s) = self.item_sizes.borrow().get(&key) {
            return (*s, None);
        }
        let m = self.measure_item(node, width, None, cbw, cb_height);
        let bb = m.layout.dimensions.border_box();
        let size = ItemSize {
            height: m.layout.dimensions.content.height,
            baseline: m.baseline,
            border_bottom: bb.y + bb.height,
        };
        self.item_sizes.borrow_mut().insert(key, size);
        (size, Some(m))
    }

    /// The item's final layout: the measured one when it already has the used size, else a
    /// new one (see [`MAX_FLEX_RELAYOUTS`] and [`MAX_FLEX_RELAYOUT_WORK`]). The decision uses
    /// the measured size, so an item whose measured layout was not kept (see
    /// [`Self::measure_auto`]) is laid out once, not first at its measured size again.
    #[inline(never)]
    fn final_item<'b>(
        &self,
        it: &mut Item<'b>,
        p: &Placement,
        cbw: f32,
        cb_height: Option<f32>,
    ) -> Box<Measured<'b>> {
        let size = match it.size {
            Some(s) => s,
            None => {
                let (s, m) = self.measure_auto(it.node, p.width, cbw, cb_height);
                it.measured_width = p.width;
                it.measured = m;
                s
            }
        };
        let width_differs = (it.measured_width - p.width).abs() > 0.01;
        let height_differs = p.forced.is_some_and(|h| (size.height - h).abs() > 0.01);
        if width_differs || height_differs {
            let budget = self.flex_budget.get();
            let work = self.flex_relayout_work.get();
            if budget > 0 && work > 0 {
                self.flex_budget.set(budget - 1);
                let before = self.block_layouts.get();
                let m = self.measure_item(it.node, p.width, p.forced, cbw, cb_height);
                let spent = self.block_layouts.get().saturating_sub(before);
                self.flex_relayout_work
                    .set(self.flex_relayout_work.get().saturating_sub(spent));
                return m;
            }
        }
        let mut m = match it.measured.take() {
            Some(m) => m,
            None => self.measure_item(it.node, it.measured_width, None, cbw, cb_height),
        };
        if let (true, Some(h)) = (height_differs, p.forced) {
            m.layout.dimensions.content.height = non_negative(h);
        }
        m
    }

    /// Lays out the flex items `boxes` of `container` in `area`.
    ///
    /// Kept small on purpose: only this frame, [`Self::measure_item`] and the block layout stay
    /// on the stack while an item is laid out (the work between layouts is done by leaf
    /// functions), so deeply nested flex containers cost little stack.
    #[inline(never)]
    pub(crate) fn layout_flex<'b>(
        &self,
        container: &'b BoxNode,
        boxes: &'b [BoxNode],
        area: FlexArea,
    ) -> FlexOutput<'b> {
        let cs = &container.style;
        let row = matches!(
            cs.flex_direction,
            FlexDirection::Row | FlexDirection::RowReverse
        );
        let rtl = cs.direction == lode_css::Direction::Rtl;
        let axis = Axis {
            row,
            // CSS Flexbox §5.1: in an `rtl` container a row's main-start is the right edge, so
            // `row` runs right to left and `row-reverse` left to right.
            reverse: matches!(
                cs.flex_direction,
                FlexDirection::RowReverse | FlexDirection::ColumnReverse
            ) != (row && rtl),
            rtl,
        };
        let cbw = area.width;
        let wrap = cs.flex_wrap != FlexWrap::NoWrap;
        // §5.4: items are laid out, and so painted, in `order` (a stable sort).
        let mut ordered: Vec<&'b BoxNode> = boxes.iter().collect();
        ordered.sort_by_key(|b| b.style.order);
        let mut items: Vec<Item<'b>> = ordered
            .into_iter()
            .map(|b| self.prepare_item(b, cs, axis, area, wrap))
            .collect();
        let column_gap = gap_px(cs.column_gap, Some(cbw));
        let row_gap = gap_px(cs.row_gap, area.height);
        let (main_gap, cross_gap) = if axis.row {
            (column_gap, row_gap)
        } else {
            (row_gap, column_gap)
        };
        if !axis.row {
            // The content height of a column item is the layout of it at its cross size.
            for it in &mut items {
                let (size, m) = self.measure_auto(it.node, it.cross, cbw, area.height);
                it.natural = Some(non_negative(size.height));
                it.measured_width = it.cross;
                it.size = Some(size);
                it.measured = m;
            }
        }
        for it in &mut items {
            self.size_item(it, axis, area);
        }

        let clamp_height =
            |v: f32| clamp_size(v, (area.min_height, area.max_height.unwrap_or(MAX_COORD)));
        // The main space lines are broken at (a column of auto height wraps at `max-height`).
        let avail = if axis.row {
            cbw
        } else {
            area.height.or(area.max_height).unwrap_or(MAX_COORD)
        };
        let ranges = collect_lines(&items, wrap, avail, main_gap);
        let main_size = if axis.row {
            cbw
        } else {
            area.height.unwrap_or_else(|| {
                let longest = ranges
                    .iter()
                    .map(|r| hypothetical_line_size(&items[r.clone()], main_gap))
                    .fold(0.0, f32::max);
                clamp_height(longest)
            })
        };
        for r in &ranges {
            let gaps = main_gap * (r.len() - 1) as f32;
            resolve_flexible_lengths(&mut items[r.clone()], finite(main_size - gaps));
        }

        if axis.row {
            for it in &mut items {
                let (size, m) = self.measure_auto(it.node, it.target, cbw, area.height);
                it.cross = non_negative(size.height);
                it.measured_width = it.target;
                it.size = Some(size);
                it.measured = m;
            }
        }

        let mut lines: Vec<Line> = ranges
            .iter()
            .map(|r| Line {
                start: r.start,
                end: r.end,
                ..line_geometry(&items[r.clone()], axis)
            })
            .collect();
        let cross_size = arrange_lines(&mut lines, axis, area, cs, cross_gap, clamp_height);

        let child_cb = ContainingBlock {
            x: area.x,
            width: cbw,
            height: area.height,
        };
        let mut children = Vec::with_capacity(items.len());
        let mut first_baseline = None;
        let mut abs = Vec::new();
        let mut baseline_found = false;
        for (line_idx, line) in lines.iter().enumerate() {
            let frame = main_axis_frame(
                &items[line.start..line.end],
                cs,
                axis,
                area,
                main_size,
                line,
                main_gap,
            );
            let mut offset = frame.lead;
            for (idx, it) in items[line.start..line.end].iter_mut().enumerate() {
                let p = plan_item(it, &frame, offset);
                let mut m = self.final_item(it, &p, cbw, area.height);
                let baseline = place_item(&mut m, &p);
                if line_idx == 0 {
                    if p.baseline_aligned && !baseline_found {
                        first_baseline = Some(baseline);
                        baseline_found = true;
                    } else if idx == 0 && !baseline_found {
                        first_baseline = Some(baseline);
                    }
                }
                abs.append(&mut m.abs);
                let mut layout = m.layout;
                apply_relative(&mut layout, child_cb);
                children.push(layout);
                offset = finite(offset + p.outer_main + frame.between);
            }
        }

        FlexOutput {
            children,
            height: non_negative(if axis.row { cross_size } else { main_size }),
            first_baseline,
            abs,
        }
    }

    /// Resolves the item's margins and edges and (in a column) its cross size. No layout.
    #[inline(never)]
    fn prepare_item<'a>(
        &self,
        node: &'a BoxNode,
        container: &ComputedStyle,
        axis: Axis,
        area: FlexArea,
        wrap: bool,
    ) -> Item<'a> {
        let st = &node.style;
        let cbw = area.width;
        let ph = horizontal_edges(st, cbw);
        let pv = vertical_edges(st, cbw);
        let (ml, mr) = (
            resolve_margin(st.margin.left, cbw),
            resolve_margin(st.margin.right, cbw),
        );
        let (mt, mb) = (
            resolve_margin(st.margin.top, cbw),
            resolve_margin(st.margin.bottom, cbw),
        );
        let margins = if axis.row {
            let (ms, me) = if axis.reverse { (mr, ml) } else { (ml, mr) };
            Margins {
                ms,
                me,
                cs: mt,
                ce: mb,
            }
        } else {
            let (ms, me) = if axis.reverse { (mb, mt) } else { (mt, mb) };
            // Cross-start of a column is the right side in an `rtl` container.
            let (cs, ce) = if axis.rtl { (mr, ml) } else { (ml, mr) };
            Margins { ms, me, cs, ce }
        };
        let (main_pb, cross_pb) = if axis.row { (ph, pv) } else { (pv, ph) };
        let align = match st.align_self.unwrap_or(container.align_items) {
            // Baseline alignment applies along the row axis only.
            AlignItems::Baseline if !axis.row => AlignItems::FlexStart,
            a => a,
        };

        // Column: the cross size (width) needs no layout.
        let mut cross = 0.0;
        let mut intrinsic = None;
        let mut stretch_pending = false;
        if !axis.row {
            let avail =
                non_negative(cbw - ph - margins.cs.unwrap_or(0.0) - margins.ce.unwrap_or(0.0));
            // An intrinsic size keyword needs the item's content measure (memoized).
            let kw_intr = st.size_keywords.any().then(|| self.content_intrinsic(node));
            intrinsic = kw_intr;
            let sizes = width_sizes(st, Some(cbw), ph, Some(avail), kw_intr);
            let limits = (sizes.min.unwrap_or(0.0), sizes.max.unwrap_or(MAX_COORD));
            let wants_stretch =
                align == AlignItems::Stretch && margins.cs.is_some() && margins.ce.is_some();
            // A wrapping column stretches to its line, not to the container.
            let stretch = wants_stretch && !wrap;
            stretch_pending = wants_stretch && wrap;
            let w = match sizes.width {
                Some(w) => {
                    stretch_pending = false;
                    w
                }
                None if stretch => avail,
                None => {
                    let i = self.content_intrinsic(node);
                    intrinsic = Some(i);
                    i.min.max(avail).min(i.max)
                }
            };
            cross = clamp_size(w, limits);
        }
        Item {
            node,
            margins,
            main_pb,
            cross_pb,
            base: 0.0,
            min: 0.0,
            max: MAX_COORD,
            hyp: 0.0,
            target: 0.0,
            frozen: false,
            align,
            stretch_pending,
            cross,
            natural: None,
            intrinsic,
            measured_width: 0.0,
            size: None,
            measured: None,
        }
    }

    /// The item's flex base size, min and max main sizes and hypothetical main size (§9.2
    /// step 3, §4.5). No layout (a column's content height was measured already).
    #[inline(never)]
    fn size_item(&self, it: &mut Item, axis: Axis, area: FlexArea) {
        let st = &it.node.style;
        let main_base = if axis.row {
            Some(area.width)
        } else {
            area.height
        };
        let (main_prop, min_prop, max_prop) = if axis.row {
            (st.width, st.min_width, st.max_width)
        } else {
            (st.height, st.min_height, st.max_height)
        };
        let size = |v| content_size(v, main_base, it.main_pb, st.box_sizing);
        // Width keywords (`min-content`, ...) on a row item need its content measure.
        let kw = axis.row && st.size_keywords.any();
        if kw && it.intrinsic.is_none() {
            it.intrinsic = Some(self.content_intrinsic(it.node));
        }
        let ws = kw.then(|| {
            let avail = non_negative(
                area.width
                    - it.main_pb
                    - it.margins.ms.unwrap_or(0.0)
                    - it.margins.me.unwrap_or(0.0),
            );
            width_sizes(st, main_base, it.main_pb, Some(avail), it.intrinsic)
        });
        let main_size = ws.as_ref().map_or_else(|| size(main_prop), |w| w.width);
        let basis = match st.flex_basis {
            FlexBasis::Content => None,
            FlexBasis::Auto => main_size,
            FlexBasis::Size(lp) => size(lp_to_lpa(lp)),
        };
        let max = non_negative(
            ws.as_ref()
                .map_or_else(|| size(max_prop), |w| w.max)
                .unwrap_or(MAX_COORD),
        );
        let min_auto = matches!(min_prop, LengthPercentageAuto::Auto)
            && (!axis.row || st.size_keywords.min_width == SizeKeyword::None);
        let wants_content =
            basis.is_none() || (min_auto && !st.overflow_x.clips() && !st.overflow_y.clips());
        if it.natural.is_none() && it.intrinsic.is_none() && wants_content {
            it.intrinsic = Some(self.content_intrinsic(it.node));
        }
        // The content size (max-content width in a row, height in a column) and its minimum.
        let content_max = it.natural.or(it.intrinsic.map(|i| i.max)).unwrap_or(0.0);
        let content_min = it.natural.or(it.intrinsic.map(|i| i.min)).unwrap_or(0.0);
        let base = non_negative(finite(basis.unwrap_or(content_max)));
        let min = if min_auto {
            if !st.overflow_x.clips() && !st.overflow_y.clips() {
                // Content-based minimum (§4.5).
                let suggestion = main_size.map_or(content_min, |s| s.min(content_min));
                suggestion.min(max)
            } else {
                0.0
            }
        } else {
            ws.as_ref()
                .map_or_else(|| size(min_prop), |w| w.min)
                .unwrap_or(0.0)
        };
        let min = non_negative(finite(min));
        it.base = base;
        it.min = min;
        it.max = max;
        it.hyp = clamp_size(base, (min, max));
        it.target = it.hyp;
    }
}

/// The main-axis free space and its distribution (§9.5) for the items of one line.
#[inline(never)]
fn main_axis_frame(
    items: &[Item],
    cs: &ComputedStyle,
    axis: Axis,
    area: FlexArea,
    main_size: f32,
    line: &Line,
    gap: f32,
) -> Frame {
    let auto_main: usize = items
        .iter()
        .map(|i| usize::from(i.margins.ms.is_none()) + usize::from(i.margins.me.is_none()))
        .sum();
    let used: f32 = items.iter().map(|i| i.outer_main(i.target)).sum();
    let free = finite(main_size - used - gap * items.len().saturating_sub(1) as f32);
    let (lead, between, auto_share) = if auto_main > 0 && free > 0.0 {
        (0.0, 0.0, free / auto_main as f32)
    } else {
        let (lead, between) = justify(cs.justify_content, axis, free, items.len());
        (lead, between, 0.0)
    };
    Frame {
        axis,
        area,
        main_size,
        line_cross: line.cross,
        line_pos: line.pos,
        flip: cs.flex_wrap == FlexWrap::WrapReverse,
        baseline_before: line.before,
        baseline_after: line.after,
        auto_share,
        lead: finite(lead),
        between: finite(between + gap),
    }
}

/// §9.7: sizes the items' main sizes (`target`) to fill `main_size`.
fn resolve_flexible_lengths(items: &mut [Item], main_size: f32) {
    let hyp_sum: f32 = items.iter().map(|i| i.outer_main(i.hyp)).sum();
    let grow = hyp_sum < main_size;
    for it in items.iter_mut() {
        let factor = it.flex_factor(grow);
        it.frozen = factor <= 0.0 || (grow && it.base > it.hyp) || (!grow && it.base < it.hyp);
        it.target = if it.frozen { it.hyp } else { it.base };
    }
    let sum_outer = |items: &[Item]| -> f32 {
        items
            .iter()
            .map(|i| i.outer_main(if i.frozen { i.target } else { i.base }))
            .sum()
    };
    let initial_free = finite(main_size - sum_outer(items));
    // Every pass freezes at least one item, so this ends after at most `items.len()` passes.
    for _ in 0..=items.len() {
        if items.iter().all(|i| i.frozen) {
            break;
        }
        let mut free = finite(main_size - sum_outer(items));
        let factor_sum: f32 = items
            .iter()
            .filter(|i| !i.frozen)
            .map(|i| i.flex_factor(grow))
            .sum();
        if factor_sum < 1.0 {
            let scaled = initial_free * factor_sum;
            if scaled.abs() < free.abs() {
                free = scaled;
            }
        }
        let scaled_sum: f32 = items
            .iter()
            .filter(|i| !i.frozen)
            .map(|i| i.flex_factor(false) * i.base)
            .sum();
        for it in items.iter_mut().filter(|i| !i.frozen) {
            it.target = if free == 0.0 {
                it.base
            } else if grow {
                it.base + free * it.flex_factor(true) / factor_sum
            } else if scaled_sum > 0.0 {
                it.base + free * (it.flex_factor(false) * it.base) / scaled_sum
            } else {
                it.base
            };
            it.target = finite(it.target);
        }
        // Fix min / max violations.
        let mut total = 0.0f32;
        let mut violations = vec![0.0f32; items.len()];
        for (it, v) in items.iter_mut().zip(violations.iter_mut()) {
            if it.frozen {
                continue;
            }
            let clamped = clamp_size(it.target, (it.min, it.max));
            *v = clamped - it.target;
            total += *v;
            it.target = clamped;
        }
        let mut froze_any = false;
        for (it, v) in items.iter_mut().zip(&violations) {
            if it.frozen {
                continue;
            }
            let freeze = if total == 0.0 {
                true
            } else if total > 0.0 {
                *v > 0.0
            } else {
                *v < 0.0
            };
            if freeze {
                it.frozen = true;
                froze_any = true;
            }
        }
        if !froze_any {
            for it in items.iter_mut() {
                it.frozen = true;
            }
        }
    }
}
