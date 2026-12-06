//! Multi-column layout (CSS Multicol 1) on top of the single-column block layout.
//!
//! There is no fragmentation engine. A multicol container lays its content out once as one tall
//! column of the used column width ([`resolve_columns`], §3.4), then this module chooses where to
//! break that column and moves each slice into its own column:
//!
//! * Break opportunities are only between sibling block boxes and between line boxes (never
//!   inside a line). A box is monolithic and moves whole (it can overflow its column, and is
//!   clipped there) when it is a table, flex or grid container, clips its overflow, is
//!   transformed or filtered, is an inline-block, a float, an out-of-flow box, an inner multicol
//!   container, has no children and no lines, or is nested deeper than [`MAX_FRAG_DEPTH`] boxes
//!   inside the container. No `break-*`, `orphans` or `widows`: every line gap is a break.
//! * `column-fill: balance` (and `auto` with an auto height) searches the smallest column height
//!   that fits the content in `column-count` columns (a bounded bisection over the break
//!   opportunities). With a definite height (`height`, else `max-height`) the columns are at most
//!   that tall: `auto` fills sequentially, `balance` balances up to that height, and content that
//!   still does not fit goes into overflow columns to the inline end, [`MAX_COLUMNS`] in all.
//!   Whatever is left past the last column stays in it (and is clipped).
//! * A box that crosses a break is cut into one fragment per column (like `box-decoration-break:
//!   slice`): the cut edges have no border, padding, margin or rounded corners, the background
//!   covers the fragment. The margin between two boxes at a break is truncated (the next column
//!   starts at the border edge of the box that follows), and so is the last margin of the
//!   content. A list marker stays with the first fragment.
//! * The fragments of a column are translated into place and wrapped in an anonymous box that
//!   clips vertically to the column; column rules are boxes with a left border in the gaps
//!   between two columns that have content (painted by the ordinary border painter).

use std::collections::BTreeMap;

use lode_css::{
    BorderRadius, ColumnFill, ComputedStyle, Display, Float, MAX_COLUMN_COUNT, Overflow, Position,
};

use crate::text_system::{finite, non_negative};
use crate::{BoxKind, Dimensions, EdgeSizes, LayoutBox, LineBox, Rect, translate};

/// The most columns a container lays out, overflow columns included.
pub(crate) const MAX_COLUMNS: usize = MAX_COLUMN_COUNT as usize;
/// The most `column-span: all` children of one container that split its columns; further ones
/// act as `column-span: none`.
pub(crate) const MAX_SPANNERS: usize = 64;
/// Boxes nested deeper than this inside a container are not cut across columns.
const MAX_FRAG_DEPTH: usize = 64;
/// Bisection steps of the balancing search.
const BALANCE_STEPS: usize = 40;
/// Tolerance for comparing positions.
const EPS: f32 = 1e-3;

/// The used number and width of the columns (CSS Multicol 1 §3.4).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Columns {
    pub count: usize,
    pub width: f32,
}

/// The used column count and width for a container `avail` px wide with gap `gap`, from the
/// computed `column-count` and `column-width` (at least one is not `auto`), §3.4:
///
/// * only a count `N`: `width = max(0, (avail - (N - 1) gap) / N)`;
/// * a width `W` (with an `auto` count, or a count as the maximum):
///   `N = max(1, floor((avail + gap) / (W + gap)))` (at most the count), then
///   `width = (avail + gap) / N - gap`.
///
/// The count never exceeds [`MAX_COLUMNS`].
pub(crate) fn resolve_columns(
    avail: f32,
    count: Option<u32>,
    width: Option<f32>,
    gap: f32,
) -> Columns {
    let avail = non_negative(finite(avail));
    let gap = non_negative(finite(gap));
    let cap = MAX_COLUMNS as f32;
    let n = match (count, width) {
        (None, None) => 1.0,
        (Some(n), None) => (n as f32).clamp(1.0, cap),
        (count, Some(w)) => {
            let fit = ((avail + gap) / (w.max(f32::MIN_POSITIVE) + gap))
                .floor()
                .clamp(1.0, cap);
            count.map_or(fit, |c| fit.min((c as f32).clamp(1.0, cap)))
        }
    };
    let width = match (count, width) {
        (Some(_), None) => (avail - (n - 1.0) * gap) / n,
        _ => (avail + gap) / n - gap,
    };
    Columns {
        count: n as usize,
        width: non_negative(finite(width)),
    }
}

/// What [`layout_columns`] needs to know about the container.
pub(crate) struct Input {
    /// The content laid out as one column: block children or lines.
    pub children: Vec<LayoutBox>,
    pub lines: Vec<LineBox>,
    /// Content box: left edge, top, and the bottom of the single-column content.
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
    pub columns: Columns,
    pub gap: f32,
    /// The definite content height (`height`, else `max-height`), if any.
    pub height: Option<f32>,
}

/// The container's new children and the height the columns take.
pub(crate) struct Output {
    pub children: Vec<LayoutBox>,
    pub height: f32,
}

/// A place the column may break: before a block or line at `top`, after content reaching
/// `prev_bottom`.
#[derive(Copy, Clone, Debug)]
struct Candidate {
    top: f32,
    prev_bottom: f32,
}

#[derive(Default)]
struct Collect {
    cands: Vec<Candidate>,
    /// The lowest bottom edge of the content visited so far.
    last_bottom: f32,
}

impl Collect {
    fn leaf(&mut self, bottom: f32) {
        self.last_bottom = self.last_bottom.max(finite(bottom));
    }

    fn candidate(&mut self, top: f32, floor: f32) {
        let prev = self.cands.last().map_or(floor, |c| c.top);
        if top <= prev + EPS {
            return;
        }
        let prev_bottom = self
            .cands
            .last()
            .map_or(self.last_bottom, |c| c.prev_bottom.max(self.last_bottom));
        self.cands.push(Candidate {
            top: finite(top),
            prev_bottom,
        });
    }
}

fn out_of_flow(b: &LayoutBox) -> bool {
    matches!(b.style.position, Position::Absolute | Position::Fixed)
}

/// A box that is moved whole, never cut.
fn monolithic(b: &LayoutBox) -> bool {
    let s = &b.style;
    b.kind == BoxKind::InlineBlock
        || (b.kind == BoxKind::Block
            && (s.display.is_table()
                || s.display.is_table_internal()
                || matches!(
                    s.display,
                    Display::Flex | Display::InlineFlex | Display::Grid | Display::InlineGrid
                )))
        || s.overflow_x != Overflow::Visible
        || s.overflow_y != Overflow::Visible
        || s.is_multicol()
        || !s.transform.is_empty()
        || !s.filter.is_empty()
        || s.float != Float::None
        || out_of_flow(b)
        || (b.children.is_empty() && b.lines.is_empty())
}

fn splittable(b: &LayoutBox, depth: usize) -> bool {
    depth < MAX_FRAG_DEPTH && !monolithic(b)
}

/// Break opportunities among the lines and in-flow children of one box (and below).
fn collect(lines: &[LineBox], children: &[LayoutBox], depth: usize, top: f32, acc: &mut Collect) {
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            acc.candidate(l.rect.y, top);
        }
        acc.leaf(l.rect.y + l.rect.height);
    }
    let mut seen = 0usize;
    for c in children {
        let bb = c.dimensions.border_box();
        if c.style.float != Float::None || out_of_flow(c) {
            continue;
        }
        if seen > 0 {
            acc.candidate(bb.y, top);
        }
        seen += 1;
        if splittable(c, depth + 1) {
            collect(&c.lines, &c.children, depth + 1, top, acc);
        } else {
            acc.leaf(bb.y + bb.height);
        }
    }
}

/// The column starts for columns of at most `height`, filled in order: the first is `top`, each
/// following one is the last break opportunity such that the content before it fits, or, when
/// not even one block fits, the first one (that content overflows). Also the tallest column's
/// content height.
struct Fill {
    breaks: Vec<f32>,
    /// Content bottom of every column.
    extent: f32,
}

fn fill(cands: &[Candidate], top: f32, bottom: f32, height: f32, max_cols: usize) -> Fill {
    let mut breaks = vec![top];
    let mut extent = 0.0f32;
    let mut s = top;
    loop {
        let rest = bottom - s;
        let next = cands.partition_point(|c| c.top <= s + EPS);
        if rest <= height + EPS || next >= cands.len() || breaks.len() >= max_cols {
            extent = extent.max(rest);
            break;
        }
        let fits = cands[next..].partition_point(|c| c.prev_bottom <= s + height + EPS);
        let pick = next + fits.saturating_sub(1);
        extent = extent.max(cands[pick].prev_bottom - s);
        s = cands[pick].top;
        breaks.push(s);
    }
    Fill {
        breaks,
        extent: non_negative(finite(extent)),
    }
}

/// Chooses the column starts and the column height.
fn plan(input: &Input, fill_mode: ColumnFill, cands: &[Candidate]) -> (Vec<f32>, f32) {
    let total = non_negative(input.bottom - input.top);
    let n = input.columns.count.max(1);
    if let (Some(h), ColumnFill::Auto) = (input.height, fill_mode) {
        let f = fill(cands, input.top, input.bottom, h, MAX_COLUMNS);
        return (f.breaks, h);
    }
    // Balance: the smallest height whose columns fit in `n` columns without overflowing.
    let fits = |h: f32| {
        let f = fill(cands, input.top, input.bottom, h, n + 1);
        (f.breaks.len() <= n && f.extent <= h + EPS).then_some(f)
    };
    let upper = input.height.map_or(total, |h| h.min(total));
    if input.height.is_some() && fits(upper).is_none() {
        // Does not fit even at the definite height: sequential fill with overflow columns.
        let h = input.height.unwrap_or(upper);
        let f = fill(cands, input.top, input.bottom, h, MAX_COLUMNS);
        return (f.breaks, h);
    }
    let (mut lo, mut hi) = (0.0f32, upper);
    for _ in 0..BALANCE_STEPS {
        if hi - lo <= EPS {
            break;
        }
        let mid = (lo + hi) / 2.0;
        if fits(mid).is_some() {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let f = fits(hi).unwrap_or_else(|| fill(cands, input.top, input.bottom, hi, n));
    let height = input.height.unwrap_or(f.extent);
    (f.breaks, height)
}

/// The column of a block or line starting at `y`.
fn column_of(breaks: &[f32], y: f32) -> usize {
    breaks
        .partition_point(|b| *b <= y + EPS)
        .saturating_sub(1)
        .min(breaks.len().saturating_sub(1))
}

/// Cuts `b` at the column starts: one fragment per column with content in it, in order.
fn split(b: LayoutBox, breaks: &[f32], depth: usize) -> Vec<(usize, LayoutBox)> {
    if !splittable(&b, depth) {
        return vec![(column_of(breaks, b.dimensions.border_box().y), b)];
    }
    let LayoutBox {
        kind,
        node,
        style,
        dimensions,
        children,
        lines,
        mut marker,
        replaced,
    } = b;
    type Group = (Vec<LineBox>, Vec<LayoutBox>);
    let mut groups: BTreeMap<usize, Group> = BTreeMap::new();
    for l in lines {
        groups
            .entry(column_of(breaks, l.rect.y))
            .or_default()
            .0
            .push(l);
    }
    for c in children {
        if c.style.float == Float::None && !out_of_flow(&c) && splittable(&c, depth + 1) {
            for (col, f) in split(c, breaks, depth + 1) {
                groups.entry(col).or_default().1.push(f);
            }
        } else {
            let col = column_of(breaks, c.dimensions.border_box().y);
            groups.entry(col).or_default().1.push(c);
        }
    }
    let whole = dimensions.border_box();
    let total = groups.len();
    let mut out = Vec::with_capacity(total);
    if total == 0 {
        let col = column_of(breaks, whole.y);
        out.push((
            col,
            LayoutBox {
                kind,
                node,
                style,
                dimensions,
                children: Vec::new(),
                lines: Vec::new(),
                marker,
                replaced,
            },
        ));
        return out;
    }
    let last_key = groups.keys().next_back().copied().unwrap_or(0);
    for (i, (col, (lines, children))) in groups.into_iter().enumerate() {
        let (first, last) = (i == 0, col == last_key);
        let mut f = LayoutBox {
            kind,
            node,
            style: style.clone(),
            dimensions,
            children,
            lines,
            marker: if first { marker.take() } else { None },
            replaced: if first { replaced.clone() } else { None },
        };
        if total > 1 {
            let bottom = if last {
                whole.y + whole.height
            } else {
                breaks
                    .get(col + 1)
                    .copied()
                    .unwrap_or(whole.y + whole.height)
            };
            slice_box(&mut f, first, last, breaks[col], bottom);
        }
        out.push((col, f));
    }
    out
}

/// Makes `f` the fragment of a box that continues in the previous (`!first`) and / or the next
/// (`!last`) column: the cut sides lose margin, border, padding and rounded corners, and the box
/// ends at `bottom` (and starts at the column start `top` when it is not the first fragment).
fn slice_box(f: &mut LayoutBox, first: bool, last: bool, top: f32, bottom: f32) {
    let d = &mut f.dimensions;
    let s = &mut f.style;
    if !first {
        d.margin.top = 0.0;
        d.border.top = 0.0;
        d.padding.top = 0.0;
        s.border_width.top = 0.0;
        s.border_radius.top_left = BorderRadius::ZERO.top_left;
        s.border_radius.top_right = BorderRadius::ZERO.top_right;
        d.content.y = finite(top);
    }
    if !last {
        d.margin.bottom = 0.0;
        d.border.bottom = 0.0;
        d.padding.bottom = 0.0;
        s.border_width.bottom = 0.0;
        s.border_radius.bottom_left = BorderRadius::ZERO.bottom_left;
        s.border_radius.bottom_right = BorderRadius::ZERO.bottom_right;
    }
    d.content.height = non_negative(finite(
        bottom - d.border.bottom - d.padding.bottom - d.content.y,
    ));
}

/// An anonymous box over `rect` that clips its content vertically.
fn column_box(rect: Rect, children: Vec<LayoutBox>, lines: Vec<LineBox>) -> LayoutBox {
    let mut style = Box::new(ComputedStyle::default());
    style.display = Display::Block;
    style.overflow_y = Overflow::Hidden;
    LayoutBox {
        kind: BoxKind::AnonymousBlock,
        node: None,
        style,
        dimensions: Dimensions {
            content: rect,
            ..Dimensions::default()
        },
        children,
        lines,
        marker: None,
        replaced: None,
    }
}

/// The column rule between two columns: a box whose only visible part is a left border.
fn rule_box(style: &ComputedStyle, x: f32, y: f32, height: f32) -> LayoutBox {
    let w = style.column_rule_width;
    let mut s = Box::new(ComputedStyle::default());
    s.display = Display::Block;
    s.border_width.left = w;
    s.border_style.left = style.column_rule_style;
    s.border_color.left = style.column_rule_color;
    LayoutBox {
        kind: BoxKind::AnonymousBlock,
        node: None,
        style: s,
        dimensions: Dimensions {
            content: Rect {
                x: finite(x + w),
                y: finite(y),
                width: 0.0,
                height: non_negative(finite(height)),
            },
            border: EdgeSizes {
                left: w,
                ..EdgeSizes::default()
            },
            ..Dimensions::default()
        },
        children: Vec::new(),
        lines: Vec::new(),
        marker: None,
        replaced: None,
    }
}

/// Distributes the single-column content of a container over its columns.
pub(crate) fn layout_columns(style: &ComputedStyle, input: Input) -> Output {
    let mut acc = Collect {
        last_bottom: input.top,
        ..Collect::default()
    };
    collect(&input.lines, &input.children, 0, input.top, &mut acc);
    let (breaks, height) = plan(&input, style.column_fill, &acc.cands);
    let height = non_negative(finite(height));
    let stride = finite(input.columns.width + input.gap);

    let mut cols: BTreeMap<usize, (Vec<LayoutBox>, Vec<LineBox>)> = BTreeMap::new();
    for l in input.lines {
        cols.entry(column_of(&breaks, l.rect.y))
            .or_default()
            .1
            .push(l);
    }
    for c in input.children {
        if c.style.float == Float::None && !out_of_flow(&c) && splittable(&c, 1) {
            for (col, f) in split(c, &breaks, 1) {
                cols.entry(col).or_default().0.push(f);
            }
        } else {
            let col = column_of(&breaks, c.dimensions.border_box().y);
            cols.entry(col).or_default().0.push(c);
        }
    }

    let mut wrappers = Vec::with_capacity(cols.len());
    let mut used = Vec::with_capacity(cols.len());
    for (col, (children, lines)) in cols {
        let start = breaks.get(col).copied().unwrap_or(input.top);
        // Built where the slice is in the single column, then moved into its column.
        let mut w = column_box(
            Rect {
                x: input.x,
                y: start,
                width: input.columns.width,
                height,
            },
            children,
            lines,
        );
        translate(
            &mut w,
            finite(col as f32 * stride),
            finite(input.top - start),
        );
        wrappers.push(w);
        used.push(col);
    }
    let mut out = wrappers;
    if style.column_rule_width > 0.0 && style.column_rule_style.paints() {
        for pair in used.windows(2) {
            if pair[1] != pair[0] + 1 {
                continue;
            }
            let left_edge = input.x + pair[0] as f32 * stride + input.columns.width;
            let x = left_edge + (input.gap - style.column_rule_width) / 2.0;
            out.push(rule_box(style, x, input.top, height));
        }
    }
    Output {
        children: out,
        height,
    }
}
