//! Tables (CSS 2.1 §17): the automatic table layout algorithm for widths (§17.5.2.2), row heights
//! (§17.5.3), `border-spacing` (§17.6.1), collapsed borders (§17.6.2) and captions.
//!
//! Box generation ([`crate::box_gen`]) has already fixed the box tree up (anonymous table
//! objects, captions first, header group first, footer group last), so a table's content is
//! `[captions..., row groups...]`, a row group's rows, a row's cells; for `border-collapse:
//! collapse` it has also resolved the borders (see [`crate::table_grid`]). Layout then works in
//! these steps:
//!
//! 1. The cells are placed in the slot grid of the HTML table processing model
//!    ([`grid_of`]): `colspan` and `rowspan`, overlapping cells and the row group boundary for
//!    `rowspan` included.
//! 2. Each column's minimum and maximum width is the largest of the cells that span only it
//!    (content min / max plus padding and border); a cell with a definite `width` has that (at
//!    least its min) as its maximum, and its column counts as fixed. Cells that span several
//!    columns are then taken in order of increasing `colspan`: if the cell's minimum (maximum)
//!    is more than the columns it spans (and the spacing between them) already provide, the
//!    missing width is added to the spanned columns' minimum (maximum) widths in proportion to
//!    their maximum widths (equally when those are all 0), to the auto columns only unless all
//!    spanned columns are fixed.
//! 3. The table's used width (see [`BlockLayout::table_width`]) is the specified `width` (never
//!    less than the minimum), or shrink-to-fit (`min(max(min, available), max)`) when `auto`.
//!    Captions count towards the minimum and maximum like another block in the table.
//! 4. [`distribute`] gives the columns their widths: at most the table's width minus the spacing
//!    shares between the columns' minimum and maximum widths in proportion to `max - min`; more
//!    width than the maxima goes to the non-fixed columns (all columns when there are none) in
//!    proportion to their maximum width; less than the minima leaves every column at its minimum
//!    and the table overflows.
//! 5. Cells are laid out as block formatting context roots ([`Flow::Cell`]) at the width of the
//!    columns they span. A row is as tall as its tallest single-row cell (or its `height`, or a
//!    cell's `height`, which are minimums); baseline-aligned cells (`vertical-align: baseline`
//!    and every value other than `top`, `middle` and `bottom`) share a baseline, and the row is
//!    as tall as the largest height above plus the largest below it (§17.5.3). A cell that spans
//!    rows then adds what it is taller than the rows it spans (plus the spacing between them)
//!    to those rows in proportion to their heights (equally when all are 0), taking the cells in
//!    order of increasing `rowspan`.
//! 6. A table `height` is a minimum: any extra height is shared among the rows in proportion to
//!    their heights. The cells are stretched to the rows they span and their content is aligned
//!    (`top`, `middle`, `bottom`, `baseline`).
//!
//! Cells are laid out once, at the position the rows have when they are reached, and moved to
//! their final row tops afterwards (`translate`), so nested tables are laid out only once however
//! the rows grow. A cell that spans rows is a child of the last row it spans, so that it paints
//! over the backgrounds of the rows above.
//!
//! Percentage widths (a cell's `width: N%` in a column it alone spans, or a `<col>` /
//! `<colgroup>` `width`) make a column take at least N% of the column space (the table's width
//! minus the spacing): the column's width is `max(N% of the space, its minimum)` and the other
//! columns share the rest as before. Percentages over 100% in total are cut at 100%, in column
//! order. The table's maximum content width is raised so that every percentage column gets its
//! share of its maximum (`max / N%`, and the other columns' maxima over the unclaimed share), so
//! a shrink-to-fit table is wide enough. A percentage `width` on a cell that spans several
//! columns is treated as `auto`, and `calc()` mixing px and % in a column or cell `width` too.
//! A `<col>` `width` in px acts like a definite `width` on the cells of the column (the column's
//! maximum is the larger of it and the column's minimum); the `width` of a `<colgroup>` applies
//! to its columns only when it has no `<col>` children.
//!
//! `table-layout: fixed` (§17.5.2.1) applies when the table's `width` is not `auto` (otherwise
//! the automatic algorithm runs). The columns' widths then come only from the `<col>` elements
//! (`width` px or %) and the cells of the first row (a cell's `width` plus its padding and
//! border, shared equally over the columns it spans; the cell contents are never measured);
//! columns left without a width share what remains of the table's width equally, or, when every
//! column has one, the extra width is spread over them in proportion to their widths. The
//! table is as wide as the larger of its `width` and the columns' sum. Cell content wider than
//! its column overflows. The table's intrinsic widths are that sum (or the table's px `width`),
//! captions not included.
//!
//! The layers of a table paint from bottom to top as in CSS 2.1 §17.5.1: the table, column
//! groups, columns, row groups, rows, cells. A column's and a column group's background is
//! painted as boxes covering the cells of the column (the gaps between rows and columns, and
//! slots without a cell, show what is below); row and row group backgrounds fill their boxes,
//! which include the `border-spacing` between their columns. In the separated model the
//! borders and padding of rows and row groups do not apply (§17.6.1, §17.5): they take no space
//! and paint nothing. In the collapsing model the borders of rows, row groups, columns and column
//! groups take part in the conflict resolution ([`crate::table_grid`]).
//!
//! Deviations, all documented in `docs/ENGINE_ROADMAP.md`: a single box carries the table's
//! border and padding and also contains the captions (the table wrapper box is not modelled);
//! a row group without rows generates no box; a baseline-aligned cell that spans several rows
//! is aligned to the top.
//!
//! `visibility: collapse` (CSS 2.1 §17.5.5) on a row, row group, column or column group (never
//! on a table that itself computes to `collapse`, which only hides it) removes the track after
//! sizing: the columns and rows get the sizes they would have had, then a collapsed track
//! becomes 0 wide / tall and takes no `border-spacing` either, so the table loses the track and
//! one spacing (`TableOut::narrow` makes the table box itself narrower). A collapsed group
//! collapses its rows / columns whatever their own `visibility`. A cell all of whose rows or
//! columns are collapsed is not generated (even with `visibility: visible`). A cell that spans
//! some collapsed tracks is laid out at the uncollapsed size, starts where its first track now
//! is and is clipped (`overflow: hidden` on that axis) to the remaining tracks. Column and
//! column group backgrounds of collapsed columns are not painted. In the collapsing borders model
//! the resolved border lines are not re-resolved: the segments inside a collapsed row or column
//! are not painted, the lines on both sides of it end up on top of each other, and the
//! neighbouring cells keep the half borders they were given. The table's intrinsic widths
//! (shrink-to-fit parents) still count the collapsed columns, and an auto-margin table is
//! centred as if it were not narrowed.
//!
//! Caps (docs/SECURITY_MODEL.md): see [`crate::table_grid`]; the boxes painting column and column
//! group backgrounds are limited to [`MAX_COLUMN_BACKGROUND_BOXES`] per table. Column metrics are computed once per
//! table (cached by box address), so nested tables are measured once however deeply they nest.

use std::rc::Rc;

use lode_css::{
    BorderCollapse, BorderStyle, CaptionSide, Color, ComputedStyle, Display, Edges, EmptyCells,
    LengthPercentageAuto, Overflow, TableLayout, VerticalAlign, Visibility,
};

use crate::block::{
    BlockLayout, BlockResult, CollapsedMargin, ContainingBlock, Flow, PendingAbs, apply_relative,
    clamp_size, content_size, horizontal_edges, resolve_lp, resolve_margin, size_limits,
};
use crate::box_gen::{BoxContent, BoxExtra, BoxNode};
use crate::intrinsic::{Intrinsic, outer};
use crate::table_grid::{
    CellRef, ColDef, CollapsedBorders, Grid, Line, RowRef, SizeSpec, grid_of, half_after,
    half_before,
};
use crate::text_system::{TextSystem, finite, non_negative};
use crate::{BoxKind, Dimensions, EdgeSizes, LayoutBox, Rect, translate};

#[cfg(test)]
pub(crate) use crate::table_grid::{MAX_TABLE_COLUMNS, MAX_TABLE_ROWS};

/// Most boxes painting the backgrounds of columns and column groups in one table; further runs
/// of cells are not painted (each box carries a copy of the background style).
pub(crate) const MAX_COLUMN_BACKGROUND_BOXES: usize = 10_000;

/// Where a table's content box is.
#[derive(Copy, Clone, Debug)]
pub(crate) struct TableArea {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    /// The used `height` (a minimum), if definite.
    pub height: Option<f32>,
}

pub(crate) struct TableOut<'b> {
    pub children: Vec<LayoutBox>,
    /// Height of the content box (captions and grid).
    pub height: f32,
    pub abs: Vec<PendingAbs<'b>>,
    pub first_baseline: Option<f32>,
    /// How much narrower than the area the table is because of collapsed columns.
    pub narrow: f32,
}

/// Width bounds of one column.
#[derive(Copy, Clone, Debug, Default)]
struct Column {
    min: f32,
    max: f32,
    /// Some cell or the `<col>` has a definite `width` (px).
    fixed: bool,
    /// The column's percentage `width`, already cut so that all together are at most 100.
    pct: Option<f32>,
}

/// The measured columns of a table (cached per table).
#[derive(Debug)]
pub(crate) struct TableMetrics {
    columns: Vec<Column>,
    /// `table-layout: fixed` applies: the columns are widths to keep, not bounds.
    fixed_layout: bool,
    /// Min-/max-content widths of the table's content box: the columns plus spacing, or the
    /// widest caption.
    pub intrinsic: Intrinsic,
}

/// `border-spacing` of table `style`: none in the collapsing borders model (§17.6.2).
fn spacing_of(style: &ComputedStyle) -> (f32, f32) {
    if style.border_collapse == BorderCollapse::Collapse {
        (0.0, 0.0)
    } else {
        style.border_spacing
    }
}

/// Column widths for `avail` px of column space (the table's width without the spacing).
fn distribute(m: &TableMetrics, avail: f32) -> Vec<f32> {
    if m.fixed_layout {
        distribute_fixed(&m.columns, avail)
    } else if m.columns.iter().any(|c| c.pct.is_some()) {
        distribute_pct(&m.columns, avail)
    } else {
        distribute_auto(&m.columns, avail)
    }
}

/// `table-layout: fixed` (§17.5.2.1): percentage columns get their share of `avail`, columns
/// with a width keep it, the others share what is left equally; with no such column the extra
/// width goes to all of them in proportion to their widths (equally if they are all 0).
fn distribute_fixed(columns: &[Column], avail: f32) -> Vec<f32> {
    let given = |c: &Column| match c.pct {
        Some(p) => Some(finite(p / 100.0 * avail)),
        None if c.fixed => Some(c.max),
        None => None,
    };
    let assigned: f32 = columns.iter().filter_map(given).sum();
    let autos = columns.iter().filter(|c| given(c).is_none()).count();
    if autos > 0 {
        let share = non_negative(avail - assigned) / autos as f32;
        return columns
            .iter()
            .map(|c| finite(given(c).unwrap_or(share)))
            .collect();
    }
    let scale = if assigned > 0.0 && assigned < avail {
        avail / assigned
    } else {
        1.0
    };
    let equal = if assigned <= 0.0 && avail > 0.0 {
        avail / columns.len().max(1) as f32
    } else {
        0.0
    };
    columns
        .iter()
        .map(|c| finite(given(c).unwrap_or(0.0) * scale + equal))
        .collect()
}

/// Automatic layout with percentage columns: each gets `max(its share of avail, its minimum)`,
/// the other columns are distributed over the rest; when there are none, the percentage columns
/// are scaled up to fill `avail`.
fn distribute_pct(columns: &[Column], avail: f32) -> Vec<f32> {
    let mut widths: Vec<f32> = columns
        .iter()
        .map(|c| match c.pct {
            Some(p) => finite((p / 100.0 * avail).max(c.min)),
            None => 0.0,
        })
        .collect();
    let used: f32 = widths.iter().sum();
    let rest: Vec<Column> = columns
        .iter()
        .filter(|c| c.pct.is_none())
        .copied()
        .collect();
    if rest.is_empty() {
        if used > 0.0 && used < avail {
            let k = avail / used;
            for w in &mut widths {
                *w = finite(*w * k);
            }
        }
        return widths;
    }
    let mut shares = distribute_auto(&rest, non_negative(avail - used)).into_iter();
    for (w, c) in widths.iter_mut().zip(columns) {
        if c.pct.is_none() {
            *w = shares.next().unwrap_or(0.0);
        }
    }
    widths
}

/// The automatic algorithm's widths for `avail` px of column space.
fn distribute_auto(columns: &[Column], avail: f32) -> Vec<f32> {
    let sum_min: f32 = columns.iter().map(|c| c.min).sum();
    let sum_max: f32 = columns.iter().map(|c| c.max).sum();
    if avail <= sum_min {
        return columns.iter().map(|c| finite(c.min)).collect();
    }
    if avail < sum_max {
        let t = (avail - sum_min) / (sum_max - sum_min);
        return columns
            .iter()
            .map(|c| finite(c.min + (c.max - c.min) * t))
            .collect();
    }
    // Extra width goes to the auto columns, or to all of them when every column is fixed.
    let extra = avail - sum_max;
    let any_auto = columns.iter().any(|c| !c.fixed);
    let share = |c: &Column| if any_auto && c.fixed { 0.0 } else { c.max };
    let total: f32 = columns.iter().map(share).sum();
    let targets = columns
        .iter()
        .filter(|c| !any_auto || !c.fixed)
        .count()
        .max(1) as f32;
    columns
        .iter()
        .map(|c| {
            let add = if total > 0.0 {
                extra * share(c) / total
            } else if !any_auto || !c.fixed {
                extra / targets
            } else {
                0.0
            };
            finite(c.max + add)
        })
        .collect()
}

/// Raises the sum of `part(c)` over `cols` to `target` by adding the difference to the columns
/// in proportion to their maximum widths (equally when those are 0): to the auto columns, or to
/// all of them when all are fixed. A spanning cell's width distribution (CSS 2.1 §17.5.2.2 leaves
/// it open).
fn grow_columns(cols: &mut [Column], target: f32, part: fn(&mut Column) -> &mut f32) {
    let cur: f32 = cols.iter_mut().map(|c| *part(c)).sum();
    if target <= cur {
        return;
    }
    let deficit = target - cur;
    let any_auto = cols.iter().any(|c| !c.fixed);
    let in_play = |c: &Column| !any_auto || !c.fixed;
    let total: f32 = cols.iter().filter(|c| in_play(c)).map(|c| c.max).sum();
    let n = cols.iter().filter(|c| in_play(c)).count().max(1) as f32;
    for c in cols.iter_mut() {
        if !in_play(c) {
            continue;
        }
        let add = if total > 0.0 {
            deficit * c.max / total
        } else {
            deficit / n
        };
        let w = part(c);
        *w = finite(*w + add);
    }
}

/// Raises the heights of `rows` so that they and the `gap`s between them add up to `target`, in
/// proportion to their heights (equally when all are 0).
fn grow_rows(rows: &mut [f32], target: f32, gap: f32) {
    let cur: f32 = rows.iter().sum::<f32>() + gap * (rows.len() as f32 - 1.0);
    if target <= cur {
        return;
    }
    let deficit = target - cur;
    let total: f32 = rows.iter().sum();
    let n = rows.len().max(1) as f32;
    for r in rows.iter_mut() {
        let add = if total > 0.0 {
            deficit * *r / total
        } else {
            deficit / n
        };
        *r = finite(*r + add);
    }
}

/// `min-width` / `max-width` of a cell, `<col>` or `<colgroup>` as border-box px bounds
/// (`None`: not set). Percentages, mixed `calc()` and the intrinsic keywords are treated as
/// `auto`, since they would need the table's width; `width: <percentage>` is unaffected.
fn px_limits(style: &ComputedStyle, edges: f32) -> (Option<f32>, Option<f32>) {
    let one = |v: LengthPercentageAuto| match SizeSpec::of(v) {
        SizeSpec::Px(px) if !matches!(v, LengthPercentageAuto::Auto) => {
            content_size(LengthPercentageAuto::Px(px), None, edges, style.box_sizing)
                .map(|w| finite(w + edges))
        }
        _ => None,
    };
    (one(style.min_width), one(style.max_width))
}

/// Applies a column's / cell's `min-width` and `max-width` (border-box px) to the bounds `min`
/// and `max`: the minimum raises both, the maximum caps `max`, and the minimum wins over the
/// maximum (CSS 2.1 §10.4, §17.5.2.2).
fn apply_limits(min: f32, max: f32, (lo, hi): (Option<f32>, Option<f32>)) -> (f32, f32) {
    let min = lo.map_or(min, |l| min.max(l));
    let mut max = max.max(min);
    if let Some(h) = hi {
        max = max.min(h);
    }
    (min, max.max(min))
}

/// The width bounds of one cell as a border box.
#[derive(Copy, Clone, Debug)]
struct CellWidths {
    min: f32,
    max: f32,
    /// The cell's `width` is definite.
    fixed: bool,
    /// The cell's `width` is a percentage.
    pct: Option<f32>,
}

/// The columns of table `style` from the widths of the cells of `g` (in grid order), and the
/// table's intrinsic widths (the columns and spacing, or the widest caption, `captions`).
fn table_metrics_of(
    style: &ComputedStyle,
    g: &Grid<'_>,
    widths: &[CellWidths],
    captions: Intrinsic,
) -> TableMetrics {
    let (sx, _) = spacing_of(style);
    let mut columns = vec![Column::default(); g.columns];
    let mut spanning: Vec<(&CellRef, CellWidths)> = Vec::new();
    let cells = g
        .groups
        .iter()
        .flat_map(|gr| &gr.rows)
        .flat_map(|r| &r.cells);
    for (cell, w) in cells.zip(widths) {
        if cell.colspan == 1 {
            let col = &mut columns[cell.col];
            col.fixed |= w.fixed;
            col.min = col.min.max(w.min);
            col.max = col.max.max(w.max);
            col.pct = match (col.pct, w.pct) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        } else {
            spanning.push((cell, *w));
        }
    }
    for (i, col) in columns.iter_mut().enumerate() {
        match column_spec(g.col_defs.get(i)) {
            SizeSpec::Px(w) => {
                col.max = if col.fixed {
                    col.max.max(w)
                } else {
                    w.max(col.min)
                };
                col.fixed = true;
            }
            SizeSpec::Pct(p) => col.pct = Some(col.pct.map_or(p, |q| q.max(p))),
            SizeSpec::Auto => {}
        }
        let (min, max) = apply_limits(col.min, col.max, col_limits(g.col_defs.get(i)));
        col.min = min;
        col.max = max;
    }
    cut_percentages(&mut columns);
    // Narrow spans first, so that wider ones see the widths the narrow ones asked for.
    spanning.sort_by_key(|(c, _)| c.colspan);
    for (cell, w) in spanning {
        let cols = &mut columns[cell.col..cell.col + cell.colspan];
        let gaps = sx * (cell.colspan as f32 - 1.0);
        grow_columns(cols, non_negative(w.min - gaps), |c| &mut c.min);
        for c in cols.iter_mut() {
            c.max = c.max.max(c.min);
        }
        grow_columns(cols, non_negative(w.max - gaps), |c| &mut c.max);
    }
    let spacing = spacing_total(g.columns, sx);
    let min = columns.iter().map(|c| c.min).sum::<f32>() + spacing;
    let max = pct_max(&columns).max(columns.iter().map(|c| c.max).sum::<f32>()) + spacing;
    TableMetrics {
        columns,
        fixed_layout: false,
        intrinsic: Intrinsic::new(min.max(captions.min), finite(max).max(captions.max)),
    }
}

/// The width `<col>` / `<colgroup>` `def` asks for: the `col`'s own `width`, or, for a column
/// without `col` element (a `colgroup` standing for its `span`), the group's.
fn column_spec(def: Option<&ColDef<'_>>) -> SizeSpec {
    let Some(def) = def else {
        return SizeSpec::Auto;
    };
    match (def.col, def.group) {
        (Some((col, _)), _) => SizeSpec::of(col.style.width),
        (None, Some((group, _))) => SizeSpec::of(group.style.width),
        (None, None) => SizeSpec::Auto,
    }
}

/// `min-width` / `max-width` of the `<col>` of `def`, or of its `<colgroup>` for a column
/// without `col` element (as [`column_spec`]).
fn col_limits(def: Option<&ColDef<'_>>) -> (Option<f32>, Option<f32>) {
    let Some(def) = def else {
        return (None, None);
    };
    match (def.col, def.group) {
        (Some((col, _)), _) => px_limits(&col.style, 0.0),
        (None, Some((group, _))) => px_limits(&group.style, 0.0),
        (None, None) => (None, None),
    }
}

/// Cuts the percentages so that they add up to at most 100, in column order.
fn cut_percentages(columns: &mut [Column]) {
    let mut left = 100.0f32;
    for c in columns {
        if let Some(p) = c.pct {
            let p = if p.is_finite() {
                p.clamp(0.0, left)
            } else {
                0.0
            };
            c.pct = Some(p);
            left -= p;
        }
    }
}

/// The least column space in which every percentage column gets its percentage of at least its
/// maximum width and the other columns their maxima (0 without percentage columns).
fn pct_max(columns: &[Column]) -> f32 {
    let mut need = 0.0f32;
    let mut total = 0.0f32;
    let mut rest = 0.0f32;
    for c in columns {
        match c.pct {
            Some(p) => {
                total += p;
                if p > 0.0 {
                    need = need.max(c.max * 100.0 / p);
                }
            }
            None => rest += c.max,
        }
    }
    if total == 0.0 && need == 0.0 && rest == 0.0 {
        return 0.0;
    }
    if total < 100.0 && columns.iter().any(|c| c.pct.is_some()) {
        need = need.max(rest * 100.0 / (100.0 - total));
    }
    finite(need)
}

/// Whether `table-layout: fixed` applies to `style`: only when the `width` is not `auto`.
fn fixed_applies(style: &ComputedStyle) -> bool {
    style.table_layout == TableLayout::Fixed && !matches!(style.width, LengthPercentageAuto::Auto)
}

/// A specified px width clamped by `min-width` / `max-width` (the minimum wins); other specs
/// (`auto`, percentages) are unchanged: the limits only apply to the widths the fixed algorithm
/// takes from the first row and the columns.
fn clamp_spec(spec: SizeSpec, (lo, hi): (Option<f32>, Option<f32>)) -> SizeSpec {
    match spec {
        SizeSpec::Px(w) => {
            let capped = hi.map_or(w, |h| w.min(h));
            SizeSpec::Px(finite(lo.map_or(capped, |l| capped.max(l))))
        }
        other => other,
    }
}

/// The columns of a `table-layout: fixed` table (§17.5.2.1): from the `<col>` elements first,
/// then from the cells of the first row, whose `width` plus padding and border is shared equally
/// by the columns they span. Nothing is measured.
fn fixed_metrics_of(style: &ComputedStyle, g: &Grid<'_>) -> TableMetrics {
    let n = g.columns;
    let mut specs: Vec<SizeSpec> = (0..n)
        .map(|i| {
            let def = g.col_defs.get(i);
            clamp_spec(column_spec(def), col_limits(def))
        })
        .collect();
    let first = g.groups.iter().flat_map(|gr| &gr.rows).next();
    for cell in first.iter().flat_map(|r| &r.cells) {
        let cs = &cell.node.style;
        let share = match SizeSpec::of(cs.width) {
            SizeSpec::Px(_) => {
                let edges = horizontal_edges(cs, 0.0);
                content_size(cs.width, None, edges, cs.box_sizing).map(|w| {
                    let total = clamp_spec(SizeSpec::Px(finite(w + edges)), px_limits(cs, edges));
                    match total {
                        SizeSpec::Px(t) => SizeSpec::Px(t / cell.colspan as f32),
                        other => other,
                    }
                })
            }
            SizeSpec::Pct(p) => Some(SizeSpec::Pct(p / cell.colspan as f32)),
            SizeSpec::Auto => None,
        };
        if let Some(share) = share {
            for spec in &mut specs[cell.col..cell.col + cell.colspan] {
                if *spec == SizeSpec::Auto {
                    *spec = share;
                }
            }
        }
    }
    let mut columns: Vec<Column> = specs
        .iter()
        .map(|s| match *s {
            SizeSpec::Px(w) => Column {
                min: w,
                max: w,
                fixed: true,
                pct: None,
            },
            SizeSpec::Pct(p) => Column {
                pct: Some(p),
                ..Column::default()
            },
            SizeSpec::Auto => Column::default(),
        })
        .collect();
    cut_percentages(&mut columns);
    let (sx, _) = spacing_of(style);
    let sum = columns.iter().map(|c| c.max).sum::<f32>() + spacing_total(n, sx);
    let edges = horizontal_edges(style, 0.0);
    let own = content_size(style.width, None, edges, style.box_sizing).unwrap_or(0.0);
    let w = finite(sum.max(own));
    TableMetrics {
        columns,
        fixed_layout: true,
        intrinsic: Intrinsic::new(w, w),
    }
}

/// Space taken by `border-spacing` across `columns` columns (before, between and after them).
fn spacing_total(columns: usize, spacing: f32) -> f32 {
    if columns == 0 {
        0.0
    } else {
        spacing * (columns as f32 + 1.0)
    }
}

/// `style`'s border and padding height plus its `height` (a minimum) as a border-box height.
fn min_border_height(style: &ComputedStyle, cbw: f32) -> f32 {
    let vedges = resolve_lp(style.padding.top, cbw)
        + resolve_lp(style.padding.bottom, cbw)
        + non_negative(style.border_width.top)
        + non_negative(style.border_width.bottom);
    match content_size(style.height, None, vedges, style.box_sizing) {
        Some(h) => finite(h + vedges),
        None => 0.0,
    }
}

/// The style of a row or row group box: borders do not apply to them in the separated model
/// (§17.6.1).
fn internal_style(node: &BoxNode) -> Box<ComputedStyle> {
    let mut s = node.style.clone();
    s.border_width = Edges::all(0.0);
    s
}

/// How a cell's content sits in its rows (CSS 2.1 §17.5.3).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CellAlign {
    Top,
    Middle,
    Bottom,
    Baseline,
}

fn cell_align(style: &ComputedStyle) -> CellAlign {
    match style.vertical_align {
        VerticalAlign::Top => CellAlign::Top,
        VerticalAlign::Middle => CellAlign::Middle,
        VerticalAlign::Bottom => CellAlign::Bottom,
        _ => CellAlign::Baseline,
    }
}

/// A laid out cell, before the rows have their final heights.
struct LaidCell<'b> {
    layout: LayoutBox,
    abs: Vec<PendingAbs<'b>>,
    row: usize,
    rowspan: usize,
    col: usize,
    colspan: usize,
    /// Border-box height as laid out (at least the cell's `height`).
    height: f32,
    align: CellAlign,
    /// Distance from the top of the border box to the first baseline (baseline cells).
    base_off: f32,
    /// Absolute first baseline, where the cell was laid out.
    baseline: Option<f32>,
}

/// What the rows know while their cells are laid out.
#[derive(Debug)]
struct RowInfo {
    /// Where the row's top was while its cells were laid out.
    top: f32,
    /// Tallest top / middle / bottom aligned single-row cell, or the row's `height`.
    height: f32,
    /// Largest distance from the row top to the baseline of its baseline-aligned cells, and the
    /// largest from there to their bottoms.
    base: f32,
    below: f32,
}

impl RowInfo {
    fn total(&self) -> f32 {
        finite(self.height.max(self.base + self.below))
    }
}

struct Rows<'b> {
    cells: Vec<LaidCell<'b>>,
    rows: Vec<RowInfo>,
}

impl<'b> Rows<'b> {
    /// Takes the layout `r` of `cell`, which sits in the columns `cb`. Out of line: off the
    /// recursive frame of `layout_cell`.
    #[inline(never)]
    fn absorb(&mut self, r: BlockResult<'b>, cell: &CellRef<'b>, cb: ContainingBlock) {
        let mut layout = r.layout;
        let bb = layout.dimensions.border_box();
        let height = finite(bb.height.max(min_border_height(&cell.node.style, cb.width)));
        let align = match cell_align(&cell.node.style) {
            // A baseline-aligned cell that spans rows is aligned to the top.
            CellAlign::Baseline if cell.rowspan > 1 => CellAlign::Top,
            a => a,
        };
        let content = layout.dimensions.content;
        let base_off = finite(r.first_baseline.unwrap_or(content.y + content.height) - bb.y);
        apply_relative(&mut layout, cb);
        let row = &mut self.rows[cell.row];
        if cell.rowspan == 1 {
            if align == CellAlign::Baseline {
                row.base = row.base.max(base_off);
                row.below = row.below.max(non_negative(height - base_off));
            } else {
                row.height = row.height.max(height);
            }
        }
        self.cells.push(LaidCell {
            layout,
            abs: r.abs,
            row: cell.row,
            rowspan: cell.rowspan,
            col: cell.col,
            colspan: cell.colspan,
            height,
            align,
            base_off,
            baseline: r.first_baseline,
        });
    }
}

/// Which columns and rows of `g` (`columns` wide) `visibility: collapse` removes (CSS 2.1
/// §17.5.5): a row whose own or whose row group's `visibility` is `collapse`, a column whose
/// `<col>` or `<colgroup>` is (a collapsed group collapses its columns whatever they say). A
/// table that itself computes to `collapse` (inherited from an ancestor, so that it only acts
/// as `hidden`) collapses nothing.
fn collapsed_tracks(b: &BoxNode, g: &Grid<'_>, columns: usize) -> (Vec<bool>, Vec<bool>) {
    let mut colc = vec![false; columns];
    let mut rowc = vec![false; g.rows];
    if b.style.visibility == Visibility::Collapse {
        return (colc, rowc);
    }
    let is = |n: &BoxNode| n.style.visibility == Visibility::Collapse;
    for (i, d) in g.col_defs.iter().enumerate().take(columns) {
        colc[i] = d.group.is_some_and(|(n, _)| is(n)) || d.col.is_some_and(|(n, _)| is(n));
    }
    for gr in &g.groups {
        let group = is(gr.node);
        for r in &gr.rows {
            if let Some(f) = rowc.get_mut(r.index) {
                *f = group || is(r.node);
            }
        }
    }
    (colc, rowc)
}

/// The widths and left edges of the columns after collapsing `colc`, and how much narrower than
/// `area` the table gets: a collapsed column is 0 wide and takes no `border-spacing` (`sx`)
/// either, the columns after it move left, and the table loses the width of the collapsed
/// columns and their spacing (all of its width when every column is collapsed).
fn collapse_columns(
    colw: &[f32],
    colc: &[bool],
    grid_x: f32,
    sx: f32,
    area: TableArea,
) -> (Vec<f32>, Vec<f32>, f32) {
    let mut w = Vec::with_capacity(colw.len());
    let mut xs = Vec::with_capacity(colw.len() + 1);
    let mut x = grid_x;
    for (&cw, &c) in colw.iter().zip(colc) {
        xs.push(x);
        if c {
            w.push(0.0);
        } else {
            w.push(cw);
            x = finite(x + cw + sx);
        }
    }
    xs.push(finite(x - sx));
    let collapsed = colc.iter().filter(|&&c| c).count();
    let narrow = if collapsed == 0 {
        0.0
    } else if collapsed == colw.len() {
        area.width
    } else {
        non_negative(finite(area.width - (xs[colw.len()] + sx - area.x)))
    };
    (w, xs, narrow)
}

/// How many of the `count` tracks from `first` are not collapsed.
fn visible_tracks(flags: &[bool], first: usize, count: usize) -> usize {
    (first..first + count)
        .filter(|&i| !flags.get(i).copied().unwrap_or(false))
        .count()
}

/// The measured and placed table, built once per layout (boxed: off the recursive frames).
struct TableCtx<'b> {
    g: Grid<'b>,
    sy: f32,
    collapse: bool,
    /// Horizontal `border-spacing`.
    sx: f32,
    /// Column widths and left edges as the cells are laid out: collapsed columns count (their
    /// cells are laid out at the uncollapsed width). The last `colx` entry is the right edge of
    /// the last column.
    colw: Vec<f32>,
    colx: Vec<f32>,
    /// The same after `visibility: collapse`: a collapsed column is 0 wide and has no spacing.
    col_w: Vec<f32>,
    col_x: Vec<f32>,
    /// Which columns and rows are collapsed (`visibility: collapse`, CSS 2.1 §17.5.5).
    colc: Vec<bool>,
    rowc: Vec<bool>,
    /// How much narrower than the area the table is because of the collapsed columns.
    narrow: f32,
    grid_x: f32,
    /// `direction: rtl`: column 0 is the rightmost, so the arrays above are mirrored (a column's
    /// entry is where that column is, whatever its index).
    rtl: bool,
}

impl TableCtx<'_> {
    /// The spanned column that is leftmost on the page.
    fn leftmost(&self, col: usize, colspan: usize) -> usize {
        if self.rtl { col + colspan - 1 } else { col }
    }

    /// x and width of the columns `cell` spans.
    fn cell_columns(&self, cell: &CellRef<'_>) -> (f32, f32) {
        let left = self.leftmost(cell.col, cell.colspan);
        let right = if self.rtl {
            cell.col
        } else {
            cell.col + cell.colspan - 1
        };
        let x = self.colx[left];
        (x, finite(self.colx[right] + self.colw[right] - x))
    }
}

/// Mirrors the columns' left edges `xs` (`colw.len() + 1` entries, the last the right edge of
/// the grid) within the grid, which starts at `grid_x`, for an `rtl` table. The last entry stays.
fn mirror_columns(colw: &[f32], xs: &mut [f32], grid_x: f32) {
    let total = xs.last().map_or(0.0, |&end| end - grid_x);
    for (x, &w) in xs.iter_mut().zip(colw) {
        *x = finite(grid_x + total - (*x - grid_x) - w);
    }
}

/// The captions below the grid, laid out where the grid will end (moved when it does).
#[derive(Default)]
struct BottomCaptions<'b> {
    boxes: Vec<LayoutBox>,
    abs: Vec<PendingAbs<'b>>,
    /// Where they were laid out and the height they take with their margins.
    start: f32,
    height: f32,
}

impl<T: TextSystem> BlockLayout<'_, T> {
    /// The flow of the in-flow block child `child`: a block-level table gets its shrink-to-fit
    /// or specified width here.
    #[inline]
    pub(crate) fn child_flow(&self, child: &BoxNode, cb: ContainingBlock) -> Flow {
        if child.style.display == Display::Table && matches!(child.content, BoxContent::Blocks(_)) {
            Flow::Table {
                width: self.table_width(child, cb.width),
            }
        } else {
            Flow::Normal
        }
    }

    /// The column metrics of table `b`, measured once.
    pub(crate) fn table_metrics(&self, b: &BoxNode) -> Rc<TableMetrics> {
        let key = std::ptr::from_ref(b) as usize;
        if let Some(m) = self.table_cache.borrow().get(&key) {
            return Rc::clone(m);
        }
        let m = Rc::new(self.measure_table(b));
        self.table_cache.borrow_mut().insert(key, Rc::clone(&m));
        m
    }

    /// The minimum and maximum width of `cell` as a border box, and whether its `width` is
    /// definite.
    #[inline(never)]
    fn cell_widths(&self, cell: &BoxNode) -> CellWidths {
        let style = &cell.style;
        let edges = horizontal_edges(style, 0.0);
        let c = self.content_intrinsic(cell);
        let min = finite(c.min + edges);
        let mut max = finite(c.max + edges).max(min);
        let mut fixed = false;
        let pct = match SizeSpec::of(style.width) {
            SizeSpec::Pct(p) => Some(p),
            _ => None,
        };
        if let Some(w) = content_size(style.width, None, edges, style.box_sizing) {
            // A definite `width` is the cell's maximum, never below its minimum.
            max = finite(w + edges).max(min);
            fixed = true;
        }
        let (min, max) = apply_limits(min, max, px_limits(style, edges));
        CellWidths {
            min,
            max,
            fixed,
            pct,
        }
    }

    /// The metrics of table `b`. A thin driver like [`Self::layout_table`]: measuring the cells
    /// and captions recurses into nested tables, so only those two loops are on the stack then.
    #[inline(never)]
    fn measure_table(&self, b: &BoxNode) -> TableMetrics {
        let BoxContent::Blocks(boxes) = &b.content else {
            return TableMetrics {
                columns: Vec::new(),
                fixed_layout: false,
                intrinsic: Intrinsic::default(),
            };
        };
        let g = grid_of(boxes, self.doc);
        if fixed_applies(&b.style) {
            return fixed_metrics_of(&b.style, &g);
        }
        let cells = self.measure_cells(&g);
        let captions = self.measure_captions(&g);
        table_metrics_of(&b.style, &g, &cells, captions)
    }

    /// The width bounds of every placed cell of `g`, in grid order.
    #[inline(never)]
    fn measure_cells(&self, g: &Grid<'_>) -> Vec<CellWidths> {
        g.groups
            .iter()
            .flat_map(|gr| &gr.rows)
            .flat_map(|r| &r.cells)
            .map(|cell| self.cell_widths(cell.node))
            .collect()
    }

    /// The widest caption's min- and max-content width (0 without captions).
    #[inline(never)]
    fn measure_captions(&self, g: &Grid<'_>) -> Intrinsic {
        let mut acc = Intrinsic::default();
        for cap in &g.captions {
            let o = outer(&cap.style, || self.content_intrinsic(cap));
            acc = Intrinsic::new(acc.min.max(o.min), acc.max.max(o.max));
        }
        acc
    }

    /// Min-/max-content widths of a table's content box.
    pub(crate) fn table_intrinsic(&self, b: &BoxNode) -> Intrinsic {
        self.table_metrics(b).intrinsic
    }

    /// The used content width of a block-level table in a containing block `cbw` wide (CSS 2.1
    /// §17.5.2.2): its `width` (a border-box width under `box-sizing: border-box`, which the UA
    /// style sheet sets), or shrink-to-fit when `auto`, never below the minimum content width,
    /// then clamped by `min-width` / `max-width` (again not below the minimum).
    pub(crate) fn table_width(&self, b: &BoxNode, cbw: f32) -> f32 {
        let style = &b.style;
        let edges = horizontal_edges(style, cbw);
        let margins = resolve_margin(style.margin.left, cbw).unwrap_or(0.0)
            + resolve_margin(style.margin.right, cbw).unwrap_or(0.0);
        let c = self.table_intrinsic(b);
        let width = match content_size(style.width, Some(cbw), edges, style.box_sizing) {
            Some(w) => w.max(c.min),
            None => c.min.max(non_negative(cbw - margins - edges)).min(c.max),
        };
        let limits = size_limits(style, style.min_width, style.max_width, Some(cbw), edges);
        finite(clamp_size(width, limits).max(c.min))
    }

    /// Places the cells and sizes the columns of table `b` for `area`.
    #[inline(never)]
    fn table_ctx<'b>(&self, b: &BoxNode, boxes: &'b [BoxNode], area: TableArea) -> TableCtx<'b> {
        let metrics = self.table_metrics(b);
        let g = grid_of(boxes, self.doc);
        let (sx, sy) = spacing_of(&b.style);
        let columns = metrics.columns.len();
        let colw = distribute(
            &metrics,
            non_negative(area.width - spacing_total(columns, sx)),
        );
        let grid_x = finite(area.x + sx);
        let mut colx = Vec::with_capacity(columns + 1);
        let mut x = grid_x;
        for w in &colw {
            colx.push(x);
            x = finite(x + w + sx);
        }
        colx.push(finite(x - sx));
        let (colc, rowc) = collapsed_tracks(b, &g, columns);
        let (col_w, mut col_x, narrow) = collapse_columns(&colw, &colc, grid_x, sx, area);
        let rtl = b.style.direction == lode_css::Direction::Rtl;
        if rtl {
            mirror_columns(&colw, &mut colx, grid_x);
            mirror_columns(&col_w, &mut col_x, grid_x);
        }
        TableCtx {
            g,
            sy,
            collapse: b.style.border_collapse == BorderCollapse::Collapse,
            sx,
            colw,
            colx,
            col_w,
            col_x,
            colc,
            rowc,
            narrow,
            grid_x,
            rtl,
        }
    }

    /// Lays out the captions and the grid of table `b` (whose content is `boxes`) in `area`.
    ///
    /// A thin driver: the steps are out of line so that only small frames stay on the stack while
    /// the cells (and the tables nested in them) are laid out.
    #[inline(never)]
    pub(crate) fn layout_table<'b>(
        &self,
        b: &'b BoxNode,
        boxes: &'b [BoxNode],
        area: TableArea,
    ) -> TableOut<'b> {
        let ctx = Box::new(self.table_ctx(b, boxes, area));
        let mut out = TableOut {
            children: Vec::new(),
            height: 0.0,
            abs: Vec::new(),
            first_baseline: None,
            narrow: ctx.narrow,
        };
        let mut bottom = BottomCaptions::default();
        // The captions are as wide as the table is after collapsing columns.
        let caption_area = TableArea {
            width: non_negative(area.width - ctx.narrow),
            ..area
        };
        let grid_top = self.table_captions(&ctx.g, caption_area, &mut out, &mut bottom);
        let laid = self.table_rows(&ctx, finite(grid_top + ctx.sy));
        table_assemble(b, &ctx, laid, area, grid_top, bottom, &mut out);
        out
    }

    /// Lays out the captions with `caption-side: top` above the grid, and those with `bottom`
    /// into `bottom` (where the grid would end if it were empty). Returns the y where the grid
    /// starts.
    #[inline(never)]
    fn table_captions<'b>(
        &self,
        g: &Grid<'b>,
        area: TableArea,
        out: &mut TableOut<'b>,
        bottom: &mut BottomCaptions<'b>,
    ) -> f32 {
        let cb = ContainingBlock {
            x: area.x,
            width: area.width,
            height: None,
        };
        let top: Vec<&BoxNode> = g
            .captions
            .iter()
            .copied()
            .filter(|c| c.style.caption_side == CaptionSide::Top)
            .collect();
        let end = self.caption_run(&top, cb, area.y, &mut out.children, &mut out.abs);
        let below: Vec<&BoxNode> = g
            .captions
            .iter()
            .copied()
            .filter(|c| c.style.caption_side == CaptionSide::Bottom)
            .collect();
        bottom.start = end;
        let after = self.caption_run(&below, cb, end, &mut bottom.boxes, &mut bottom.abs);
        bottom.height = finite(after - end);
        end
    }

    /// Lays out `captions` one below the other from `y`, collapsing their margins. Returns the y
    /// below the last one including its bottom margin.
    #[inline(never)]
    fn caption_run<'b>(
        &self,
        captions: &[&'b BoxNode],
        cb: ContainingBlock,
        y: f32,
        children: &mut Vec<LayoutBox>,
        abs: &mut Vec<PendingAbs<'b>>,
    ) -> f32 {
        let mut cursor = y;
        let mut pending = CollapsedMargin::default();
        for cap in captions {
            let r = self.layout_block(cap, cb, cursor, pending, Flow::Normal);
            abs.extend(r.abs);
            let mut cap_box = r.layout;
            if !r.collapsed_through {
                let bb = cap_box.dimensions.border_box();
                cursor = finite(bb.y + bb.height);
            }
            pending = r.margin_out;
            apply_relative(&mut cap_box, cb);
            children.push(cap_box);
        }
        finite(cursor + pending.resolve())
    }

    /// Lays out every row top to bottom, the first row's top at `y`. The rows are as tall as
    /// their single-row cells make them; spans and extra table height come later.
    #[inline(never)]
    fn table_rows<'b>(&self, ctx: &TableCtx<'b>, y: f32) -> Rows<'b> {
        let mut laid = Rows {
            cells: Vec::new(),
            rows: Vec::with_capacity(ctx.g.rows),
        };
        let mut y = y;
        for row in ctx.g.groups.iter().flat_map(|gr| &gr.rows) {
            laid.rows.push(RowInfo {
                top: y,
                height: min_border_height(&row.node.style, 0.0),
                base: 0.0,
                below: 0.0,
            });
            self.layout_row(ctx, row, &mut laid);
            y = finite(y + laid.rows[row.index].total() + ctx.sy);
        }
        laid
    }

    /// Lays out the cells that start in `row`, whose top is `laid.rows[row.index].top`; the
    /// cells are not stretched yet.
    #[inline(never)]
    fn layout_row<'b>(&self, ctx: &TableCtx<'b>, row: &RowRef<'b>, laid: &mut Rows<'b>) {
        for cell in &row.cells {
            self.layout_cell(cell, ctx.cell_columns(cell), laid);
        }
    }

    /// Lays out one cell in the columns `column` (x, width) at the top of its row and adds it to
    /// `laid`.
    #[inline(never)]
    fn layout_cell<'b>(&self, cell: &CellRef<'b>, column: (f32, f32), laid: &mut Rows<'b>) {
        let cb = ContainingBlock {
            x: column.0,
            width: column.1,
            height: None,
        };
        let r = self.layout_block(
            cell.node,
            cb,
            laid.rows[cell.row].top,
            CollapsedMargin::default(),
            Flow::Cell { width: cb.width },
        );
        laid.absorb(r, cell, cb);
    }
}

/// Gives the table its final geometry: row heights (spans and extra table height), the cells'
/// positions and alignment, the row and row group boxes, the captions below the grid and the
/// collapsed border lines. Nothing is laid out here, so it never recurses.
#[inline(never)]
fn table_assemble<'b>(
    b: &BoxNode,
    ctx: &TableCtx<'b>,
    laid: Rows<'b>,
    area: TableArea,
    grid_top: f32,
    mut bottom: BottomCaptions<'b>,
    out: &mut TableOut<'b>,
) {
    let Rows {
        mut cells,
        rows: infos,
    } = laid;
    let n = infos.len();
    let sy = ctx.sy;
    let mut rh: Vec<f32> = infos.iter().map(RowInfo::total).collect();
    // Cells that span rows add what they are taller than their rows, fewest rows first.
    let mut spanning: Vec<usize> = (0..cells.len()).filter(|&k| cells[k].rowspan > 1).collect();
    spanning.sort_by_key(|&k| cells[k].rowspan);
    for k in spanning {
        let c = &cells[k];
        grow_rows(&mut rh[c.row..c.row + c.rowspan], c.height, sy);
    }
    let collapsed_row = |i: usize| ctx.rowc.get(i).copied().unwrap_or(false);
    // Collapsed rows were sized like the others (cells that span into them count) and now give
    // their height back. Cells that start in or span only collapsed tracks are not shown.
    for (i, h) in rh.iter_mut().enumerate() {
        if collapsed_row(i) {
            *h = 0.0;
        }
    }
    cells.retain(|c| {
        visible_tracks(&ctx.rowc, c.row, c.rowspan) > 0
            && visible_tracks(&ctx.colc, c.col, c.colspan) > 0
    });
    let nv = (0..n).filter(|&i| !collapsed_row(i)).count();
    let rows_h: f32 = rh.iter().sum();
    let grid_h = if nv == 0 {
        0.0
    } else {
        finite(rows_h + sy * (nv as f32 + 1.0))
    };
    let used = finite(grid_top - area.y + grid_h + bottom.height);
    let extra = if nv == 0 {
        0.0
    } else {
        non_negative(area.height.unwrap_or(0.0) - used)
    };
    if extra > 0.0 {
        for (i, h) in rh.iter_mut().enumerate() {
            let share = if rows_h > 0.0 {
                extra * *h / rows_h
            } else if collapsed_row(i) {
                0.0
            } else {
                extra / nv as f32
            };
            *h = finite(*h + share);
        }
    }
    // Final row tops; `tops[n]` is the bottom of the grid with the spacing below the last row.
    let mut tops = Vec::with_capacity(n + 1);
    let mut y = finite(grid_top + sy);
    for (i, h) in rh.iter().enumerate() {
        tops.push(y);
        if !collapsed_row(i) {
            y = finite(y + h + sy);
        }
    }
    tops.push(y);
    let grid_bottom = if nv == 0 { grid_top } else { tops[n] };

    for cell in &mut cells {
        let info = &infos[cell.row];
        let dy = finite(tops[cell.row] - info.top);
        // The rows and columns the cell shows in: a cell that spans collapsed tracks keeps its
        // layout at the uncollapsed size, starts where its first track now is and is clipped to
        // the tracks that remain.
        let vis_rows = visible_tracks(&ctx.rowc, cell.row, cell.rowspan);
        let vis_cols = visible_tracks(&ctx.colc, cell.col, cell.colspan);
        let span_h = finite(
            rh[cell.row..cell.row + cell.rowspan].iter().sum::<f32>()
                + sy * (vis_rows as f32 - 1.0).max(0.0),
        );
        let span_w = finite(
            ctx.col_w[cell.col..cell.col + cell.colspan]
                .iter()
                .sum::<f32>()
                + ctx.sx * (vis_cols as f32 - 1.0).max(0.0),
        );
        let lead = ctx.leftmost(cell.col, cell.colspan);
        let dx = finite(ctx.col_x[lead] - ctx.colx[lead]);
        let content = cell.layout.dimensions.content;
        let bb = cell.layout.dimensions.border_box();
        let free = non_negative(span_h - bb.height);
        let v = match cell.align {
            CellAlign::Top => 0.0,
            CellAlign::Middle => free / 2.0,
            CellAlign::Bottom => free,
            CellAlign::Baseline => non_negative(info.base - cell.base_off).min(free),
        };
        let shift = finite(dy + v);
        // The box stretches over its rows; its content moves by `v` within.
        if shift != 0.0 || dx != 0.0 {
            translate(&mut cell.layout, dx, shift);
        }
        let clip_x = vis_cols < cell.colspan;
        let clip_y = vis_rows < cell.rowspan;
        let d = &mut cell.layout.dimensions.content;
        d.y = finite(content.y + dy);
        d.height = if clip_y {
            non_negative(finite(content.height + span_h - bb.height))
        } else {
            finite(content.height + free)
        };
        if clip_x {
            d.width = non_negative(finite(content.width + span_w - bb.width));
            cell.layout.style.overflow_x = Overflow::Hidden;
        }
        if clip_y {
            cell.layout.style.overflow_y = Overflow::Hidden;
        }
        for p in &mut cell.abs {
            p.shift(dx, shift);
        }
        if out.first_baseline.is_none() {
            out.first_baseline = cell.baseline.map(|bl| finite(bl + shift));
        }
        if !ctx.collapse
            && cell.layout.style.empty_cells == EmptyCells::Hide
            && is_empty_box(&cell.layout)
        {
            hide_box_painting(&mut cell.layout.style);
        }
    }

    // A cell is a child of the last row it spans, after the rows it spans in paint order.
    cells.sort_by_key(|c| c.row + c.rowspan);
    let mut cells = cells.into_iter().peekable();
    let columns = ctx.colw.len();
    let grid_w = if columns == 0 {
        0.0
    } else {
        non_negative(finite(ctx.col_x[columns] - ctx.grid_x))
    };
    let cb = ContainingBlock {
        x: ctx.grid_x,
        width: grid_w,
        height: None,
    };
    column_backgrounds(ctx, &tops, &rh, &mut out.children);
    for group in &ctx.g.groups {
        let mut rows_out = Vec::with_capacity(group.rows.len());
        for row in &group.rows {
            let mut children = Vec::new();
            while let Some(mut c) = cells.next_if(|c| c.row + c.rowspan == row.index + 1) {
                out.abs.append(&mut c.abs);
                children.push(c.layout);
            }
            let top = tops[row.index];
            for a in &row.node.abs {
                out.abs.push(PendingAbs::new(&a.node, ctx.grid_x, top));
            }
            rows_out.push(internal_box(
                row.node,
                ctx.grid_x,
                top,
                grid_w,
                rh[row.index],
                children,
                cb,
            ));
        }
        if rows_out.is_empty() {
            continue;
        }
        // A group spans from its first row's top to its last row's bottom.
        let first = rows_out[0].dimensions.content.y;
        let last = rows_out.last().map_or(first, |r| {
            r.dimensions.content.y + r.dimensions.content.height
        });
        for a in &group.node.abs {
            out.abs.push(PendingAbs::new(&a.node, ctx.grid_x, first));
        }
        out.children.push(internal_box(
            group.node,
            ctx.grid_x,
            first,
            grid_w,
            finite(last - first),
            rows_out,
            cb,
        ));
    }

    let delta = finite(grid_bottom - bottom.start);
    for c in &mut bottom.boxes {
        translate(c, 0.0, delta);
    }
    for p in &mut bottom.abs {
        p.shift(0.0, delta);
    }
    out.abs.append(&mut bottom.abs);
    out.children.append(&mut bottom.boxes);
    if let Some(BoxExtra::Collapsed(c)) = b.extra.as_deref()
        && c.rows == n
        && c.cols == columns
    {
        collapsed_lines(c, ctx, &tops, &mut out.children);
    }
    out.height = finite(grid_bottom - area.y + bottom.height).max(area.height.unwrap_or(0.0));
}

/// Whether `style` paints a background.
fn paints_background(style: &ComputedStyle) -> bool {
    !style.background_color.is_transparent()
        || !style.background_image.is_empty()
        || style.background_urls.iter().any(Option::is_some)
}

/// The box painting the background of `style` over `rect`.
fn background_box(style: &ComputedStyle, rect: Rect) -> LayoutBox {
    let mut s = Box::new(ComputedStyle::default());
    s.display = Display::Block;
    s.visibility = style.visibility;
    s.background_color = style.background_color;
    s.background_image = style.background_image.clone();
    s.background_urls = style.background_urls.clone();
    s.background_layers = style.background_layers.clone();
    s.background_color_clip = style.background_color_clip;
    LayoutBox {
        kind: BoxKind::AnonymousBlock,
        node: None,
        style: s,
        dimensions: Dimensions {
            content: rect,
            ..Dimensions::default()
        },
        children: Vec::new(),
        lines: Vec::new(),
        marker: None,
        replaced: None,
    }
}

/// Boxes for the backgrounds of the column groups and columns (CSS 2.1 §17.5.1: above the table,
/// below the row groups), pushed to `out`: for each column its group's, then its own, over the
/// cells of the column. A run is the rows of one cell that spans them, or any run of rows with
/// cells in this column when there is no spacing between rows. At most
/// [`MAX_COLUMN_BACKGROUND_BOXES`] boxes.
#[inline(never)]
fn column_backgrounds(ctx: &TableCtx<'_>, tops: &[f32], rh: &[f32], out: &mut Vec<LayoutBox>) {
    let defs = &ctx.g.col_defs;
    let paints = |d: &ColDef<'_>| {
        d.group.is_some_and(|(b, _)| paints_background(&b.style))
            || d.col.is_some_and(|(b, _)| paints_background(&b.style))
    };
    let cols = ctx.colw.len();
    let n = rh.len();
    if !defs.iter().take(cols).any(paints) || n == 0 {
        return;
    }
    // The cell at each slot.
    let mut slot = vec![u32::MAX; n * cols];
    let cells = ctx
        .g
        .groups
        .iter()
        .flat_map(|gr| &gr.rows)
        .flat_map(|r| &r.cells);
    for (k, c) in cells.enumerate() {
        for r in c.row..(c.row + c.rowspan).min(n) {
            slot[r * cols + c.col..r * cols + c.col + c.colspan].fill(k as u32);
        }
    }
    let mut made = 0usize;
    for (ci, def) in defs.iter().enumerate().take(cols) {
        let layers: Vec<&ComputedStyle> = [def.group, def.col]
            .into_iter()
            .flatten()
            .map(|(b, _)| &*b.style)
            .filter(|s| paints_background(s))
            .collect();
        if layers.is_empty() || ctx.colc[ci] {
            continue;
        }
        let mut r = 0;
        while r < n {
            let first = slot[r * cols + ci];
            if first == u32::MAX {
                r += 1;
                continue;
            }
            let mut e = r;
            while e + 1 < n {
                let next = slot[(e + 1) * cols + ci];
                if next == u32::MAX || (ctx.sy > 0.0 && next != first) {
                    break;
                }
                e += 1;
            }
            let rect = Rect {
                x: ctx.col_x[ci],
                y: tops[r],
                width: ctx.col_w[ci],
                height: finite(tops[e] + rh[e] - tops[r]),
            };
            for style in &layers {
                if made >= MAX_COLUMN_BACKGROUND_BOXES {
                    return;
                }
                made += 1;
                out.push(background_box(style, rect));
            }
            r = e + 1;
        }
    }
}

/// Whether a laid out cell has nothing to show (no boxes, text, atomic boxes or marker): its
/// background and borders are not painted under `empty-cells: hide`.
fn is_empty_box(b: &LayoutBox) -> bool {
    b.children.is_empty()
        && b.marker.is_none()
        && b.lines
            .iter()
            .all(|l| l.fragments.is_empty() && l.atomics.is_empty() && l.inline_boxes.is_empty())
}

/// Removes a box's own background, borders and shadow from painting (its layout stays).
fn hide_box_painting(style: &mut ComputedStyle) {
    style.background_color = Color::TRANSPARENT;
    style.background_image.clear();
    style.background_urls.clear();
    style.background_layers.clear();
    style.box_shadow.clear();
    style.border_style = Edges::all(BorderStyle::None);
    style.border_image = lode_css::BorderImage::default();
}

/// Boxes that paint the resolved border lines of a collapsed table, as children of the table:
/// one box per run of equal segments along a grid line, with only the border on the side of the
/// line set (so they paint like any border: dashed, double and so on). `colx` and `rowy` are the
/// positions of the vertical and horizontal grid lines. A segment ends at the middle of the line
/// it meets; the ends reach over the crossing line's half width, so that corners are filled
/// (horizontal lines are painted last and win the corner square).
fn collapsed_lines(
    c: &CollapsedBorders,
    ctx: &TableCtx<'_>,
    rowy: &[f32],
    out: &mut Vec<LayoutBox>,
) {
    let (rows, cols) = (c.rows, c.cols);
    // A collapsed row or column paints none of its line segments; the lines around it stay as
    // resolved (no re-resolution against the neighbours), so they sit on top of each other.
    // The grid's column of the column `k` counted from the left.
    let phys = |k: usize| if c.rtl { cols - 1 - k } else { k };
    let gone = |flags: &[bool], i: usize| flags.get(i).copied().unwrap_or(false);
    let none = |l: Line| Line { width: 0.0, ..l };
    let v = |i: usize, r: usize| {
        let l = c.vertical[i * rows + r];
        if gone(&ctx.rowc, r) { none(l) } else { l }
    };
    let h = |j: usize, k: usize| {
        let l = c.horizontal[j * cols + k];
        if gone(&ctx.colc, phys(k)) { none(l) } else { l }
    };
    // The left edges of the columns from the left, the last entry the right edge of the grid.
    let colx: Vec<f32> = (0..=cols)
        .map(|k| {
            if k == cols {
                ctx.col_x[cols]
            } else {
                ctx.col_x[phys(k)]
            }
        })
        .collect();
    for (i, &x) in colx.iter().enumerate() {
        // The widest horizontal line at the vertex of vertical line `i` and horizontal line `j`.
        let meet = |j: usize| {
            let left = if i > 0 { h(j, i - 1).width } else { 0.0 };
            let right = if i < cols { h(j, i).width } else { 0.0 };
            left.max(right)
        };
        let mut r = 0;
        while r < rows {
            let line = v(i, r);
            if line.width <= 0.0 {
                r += 1;
                continue;
            }
            let mut e = r + 1;
            while e < rows && v(i, e) == line {
                e += 1;
            }
            let start = rowy[r] - half_before(meet(r));
            let end = rowy[e] + half_after(meet(e));
            out.push(line_box(true, line, x, start, end - start));
            r = e;
        }
    }
    for (j, &y) in rowy.iter().enumerate().take(rows + 1) {
        let meet = |k: usize| {
            let above = if j > 0 { v(k, j - 1).width } else { 0.0 };
            let below = if j < rows { v(k, j).width } else { 0.0 };
            above.max(below)
        };
        let mut k = 0;
        while k < cols {
            let line = h(j, k);
            if line.width <= 0.0 {
                k += 1;
                continue;
            }
            let mut e = k + 1;
            while e < cols && h(j, e) == line {
                e += 1;
            }
            let start = colx[k] - half_before(meet(k));
            let end = colx[e] + half_after(meet(e));
            out.push(line_box(false, line, y, start, end - start));
            k = e;
        }
    }
}

/// The box of one run of a border line centred on `pos` (x for a vertical line, y for a
/// horizontal one), from `start` for `len` px along it.
fn line_box(vertical: bool, line: Line, pos: f32, start: f32, len: f32) -> LayoutBox {
    let w = finite(line.width);
    let lo = half_before(w);
    let mut style = Box::new(ComputedStyle::default());
    style.display = Display::Block;
    let mut dimensions = Dimensions::default();
    if vertical {
        style.border_width.left = w;
        style.border_style.left = line.style;
        style.border_color.left = line.color;
        dimensions.border = EdgeSizes {
            left: w,
            ..EdgeSizes::default()
        };
        dimensions.content = Rect {
            x: finite(pos - lo + w),
            y: finite(start),
            width: 0.0,
            height: non_negative(finite(len)),
        };
    } else {
        style.border_width.top = w;
        style.border_style.top = line.style;
        style.border_color.top = line.color;
        dimensions.border = EdgeSizes {
            top: w,
            ..EdgeSizes::default()
        };
        dimensions.content = Rect {
            x: finite(start),
            y: finite(pos - lo + w),
            width: non_negative(finite(len)),
            height: 0.0,
        };
    }
    LayoutBox {
        kind: BoxKind::AnonymousBlock,
        node: None,
        style,
        dimensions,
        children: Vec::new(),
        lines: Vec::new(),
        marker: None,
        replaced: None,
    }
}

/// The box of a row or row group at (`x`, `y`), `width` by `height`, holding `children`.
fn internal_box(
    node: &BoxNode,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    children: Vec<LayoutBox>,
    cb: ContainingBlock,
) -> LayoutBox {
    let mut b = LayoutBox {
        kind: node.kind,
        node: node.node,
        style: internal_style(node),
        dimensions: Dimensions {
            content: Rect {
                x,
                y,
                width,
                height,
            },
            ..Dimensions::default()
        },
        children,
        lines: Vec::new(),
        marker: None,
        replaced: None,
    };
    apply_relative(&mut b, cb);
    b
}
