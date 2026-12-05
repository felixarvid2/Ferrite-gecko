//! Tables (CSS 2.1 §17): the automatic table layout algorithm for widths (§17.5.2.2), row heights
//! (§17.5.3) and `border-spacing` (§17.6.1, the separated borders model).
//!
//! Box generation ([`crate::box_gen`]) has already fixed the box tree up (anonymous table
//! objects, captions first, header group first, footer group last), so a table's content is
//! `[captions..., row groups...]`, a row group's rows, a row's cells. Layout then works in these
//! steps:
//!
//! 1. Each column's minimum and maximum width is the largest of its cells' (content min / max
//!    plus padding and border); a cell with a definite `width` has that (at least its min) as its
//!    maximum, and its column counts as fixed. Columns are the cell indices of the rows
//!    (`colspan` and `rowspan` are ignored: every cell spans 1 row and 1 column).
//! 2. The table's used width (see [`BlockLayout::table_width`]) is the specified `width` (never
//!    less than the minimum), or shrink-to-fit (`min(max(min, available), max)`) when `auto`.
//!    Captions count towards the minimum and maximum like another block in the table.
//! 3. [`distribute`] gives the columns their widths: at most the table's width minus the spacing
//!    shares between the columns' minimum and maximum widths in proportion to `max - min`; more
//!    width than the maxima goes to the non-fixed columns (all columns when there are none) in
//!    proportion to their maximum width; less than the minima leaves every column at its minimum
//!    and the table overflows.
//! 4. Cells are laid out as block formatting context roots ([`Flow::Cell`]) at their column's
//!    width; a row is as tall as its tallest cell (or its `height`, or a cell's `height`, which
//!    are minimums) and the cells are stretched to it. All cells are top aligned.
//! 5. A table `height` is a minimum: any extra height is shared among the rows in proportion to
//!    their heights.
//!
//! Deviations, all documented in `docs/ENGINE_ROADMAP.md`: a single box carries the table's
//! border and padding and also contains the captions (the table wrapper box is not modelled);
//! percentage cell widths, `min-width` / `max-width` of cells, `<col>` / `<colgroup>` widths and
//! backgrounds, `colspan` / `rowspan`, `border-collapse: collapse`, `caption-side`,
//! `table-layout: fixed` and `vertical-align` in cells are not supported; borders and padding
//! on rows and row groups are ignored; a row group without rows generates no box.
//!
//! Caps (docs/SECURITY_MODEL.md): [`MAX_TABLE_COLUMNS`] cells per row and [`MAX_TABLE_ROWS`] rows
//! per table, further ones generate no layout box. Column metrics are computed once per table
//! (cached by box address), so nested tables are measured once however deeply they nest.

use std::rc::Rc;

use lode_css::{ComputedStyle, Display};

use crate::block::{
    BlockLayout, BlockResult, CollapsedMargin, ContainingBlock, Flow, PendingAbs, apply_relative,
    clamp_size, content_size, horizontal_edges, resolve_lp, resolve_margin, size_limits,
};
use crate::box_gen::{BoxContent, BoxNode};
use crate::intrinsic::{Intrinsic, outer};
use crate::text_system::{TextSystem, finite, non_negative};
use crate::{Dimensions, LayoutBox, Rect, translate};

/// Most cells laid out in one row; further cells generate no box.
pub(crate) const MAX_TABLE_COLUMNS: usize = 1000;
/// Most rows laid out in one table; further rows generate no box.
pub(crate) const MAX_TABLE_ROWS: usize = 65_534;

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
}

/// Width bounds of one column.
#[derive(Copy, Clone, Debug, Default)]
struct Column {
    min: f32,
    max: f32,
    /// Some cell has a definite `width`.
    fixed: bool,
}

/// The measured columns of a table (cached per table).
#[derive(Debug)]
pub(crate) struct TableMetrics {
    columns: Vec<Column>,
    /// Min-/max-content widths of the table's content box: the columns plus spacing, or the
    /// widest caption.
    pub intrinsic: Intrinsic,
}

struct RowRef<'b> {
    node: &'b BoxNode,
    cells: Vec<&'b BoxNode>,
}

struct GroupRef<'b> {
    node: &'b BoxNode,
    rows: Vec<RowRef<'b>>,
}

struct Grid<'b> {
    captions: Vec<&'b BoxNode>,
    groups: Vec<GroupRef<'b>>,
    columns: usize,
}

/// The captions, groups, rows and cells of a table's box, within the row and column caps.
fn grid_of(boxes: &[BoxNode]) -> Grid<'_> {
    let mut g = Grid {
        captions: Vec::new(),
        groups: Vec::new(),
        columns: 0,
    };
    let mut rows = 0;
    for child in boxes {
        match child.style.display {
            Display::TableCaption => g.captions.push(child),
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup => {
                let BoxContent::Blocks(group_rows) = &child.content else {
                    continue;
                };
                let mut group = GroupRef {
                    node: child,
                    rows: Vec::new(),
                };
                for row in group_rows {
                    if rows >= MAX_TABLE_ROWS {
                        break;
                    }
                    let BoxContent::Blocks(cells) = &row.content else {
                        continue;
                    };
                    let cells: Vec<&BoxNode> = cells
                        .iter()
                        .filter(|c| c.style.display == Display::TableCell)
                        .take(MAX_TABLE_COLUMNS)
                        .collect();
                    rows += 1;
                    g.columns = g.columns.max(cells.len());
                    group.rows.push(RowRef { node: row, cells });
                }
                g.groups.push(group);
            }
            _ => {}
        }
    }
    g
}

/// Column widths for `avail` px of column space (the table's width without the spacing).
fn distribute(columns: &[Column], avail: f32) -> Vec<f32> {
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

/// The style of a row or row group box: borders do not apply to them (§17.6.1).
fn internal_style(node: &BoxNode) -> Box<ComputedStyle> {
    let mut s = node.style.clone();
    s.border_width = lode_css::Edges::all(0.0);
    s
}

impl<'b> RowOut<'b> {
    #[inline(never)]
    fn new(row: &RowRef<'b>) -> Self {
        RowOut {
            cells: Vec::with_capacity(row.cells.len()),
            height: min_border_height(&row.node.style, 0.0),
            abs: Vec::new(),
            baseline: None,
        }
    }

    /// Stretches every cell to the row's height (top aligned content) and adds the row's own
    /// absolutely positioned children. Out of line: off the recursive frame of `layout_row`.
    #[inline(never)]
    fn finish_row(&mut self, row: &RowRef<'b>, grid_x: f32, y: f32) {
        for cell in &mut self.cells {
            let bb = cell.dimensions.border_box();
            cell.dimensions.content.height =
                finite(cell.dimensions.content.height + non_negative(self.height - bb.height));
        }
        for a in &row.node.abs {
            self.abs.push(PendingAbs::new(&a.node, grid_x, y));
        }
    }

    /// Takes the layout `r` of `cell`, which sits in the column `cb`.
    #[inline(never)]
    fn absorb(&mut self, r: BlockResult<'b>, cell: &BoxNode, cb: ContainingBlock) {
        self.abs.extend(r.abs);
        self.baseline = self.baseline.or(r.first_baseline);
        let mut cell_box = r.layout;
        let bb = cell_box.dimensions.border_box();
        self.height = self
            .height
            .max(bb.height)
            .max(min_border_height(&cell.style, cb.width));
        apply_relative(&mut cell_box, cb);
        self.cells.push(cell_box);
    }
}

struct RowOut<'b> {
    cells: Vec<LayoutBox>,
    height: f32,
    abs: Vec<PendingAbs<'b>>,
    baseline: Option<f32>,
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

    #[inline(never)]
    fn measure_table(&self, b: &BoxNode) -> TableMetrics {
        let BoxContent::Blocks(boxes) = &b.content else {
            return TableMetrics {
                columns: Vec::new(),
                intrinsic: Intrinsic::default(),
            };
        };
        let g = grid_of(boxes);
        let mut columns = vec![Column::default(); g.columns];
        for row in g.groups.iter().flat_map(|gr| &gr.rows) {
            for (col, cell) in columns.iter_mut().zip(&row.cells) {
                let style = &cell.style;
                let edges = horizontal_edges(style, 0.0);
                let c = self.content_intrinsic(cell);
                let min = finite(c.min + edges);
                let mut max = finite(c.max + edges).max(min);
                if let Some(w) = content_size(style.width, None, edges, style.box_sizing) {
                    // A definite `width` is the cell's maximum, never below its minimum.
                    max = finite(w + edges).max(min);
                    col.fixed = true;
                }
                col.min = col.min.max(min);
                col.max = col.max.max(max);
            }
        }
        let spacing = spacing_total(g.columns, b.style.border_spacing.0);
        let grid = Intrinsic::new(
            columns.iter().map(|c| c.min).sum::<f32>() + spacing,
            columns.iter().map(|c| c.max).sum::<f32>() + spacing,
        );
        let mut intrinsic = grid;
        for cap in &g.captions {
            let o = outer(&cap.style, || self.content_intrinsic(cap));
            intrinsic = Intrinsic::new(intrinsic.min.max(o.min), intrinsic.max.max(o.max));
        }
        TableMetrics { columns, intrinsic }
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
        let metrics = self.table_metrics(b);
        let g = grid_of(boxes);
        let (sx, sy) = b.style.border_spacing;
        let columns = metrics.columns.len();
        let colw = distribute(
            &metrics.columns,
            non_negative(area.width - spacing_total(columns, sx)),
        );
        let mut out = TableOut {
            children: Vec::new(),
            height: 0.0,
            abs: Vec::new(),
            first_baseline: None,
        };
        let grid_top = self.table_captions(&g, area, &mut out);
        let grid_x = finite(area.x + sx);
        let laid = self.table_rows(
            &g,
            (grid_x, finite(grid_top + sy)),
            &colw,
            (sx, sy),
            &mut out,
        );
        let spacing = TableSpacing {
            x: grid_x,
            top: grid_top,
            sy,
            grid_w: if columns == 0 {
                0.0
            } else {
                finite(colw.iter().sum::<f32>() + sx * (columns as f32 - 1.0))
            },
        };
        self.table_assemble(&g, laid, area, &spacing, &mut out);
        out
    }

    /// Lays out the captions above the grid; returns the y where the grid starts.
    #[inline(never)]
    fn table_captions<'b>(&self, g: &Grid<'b>, area: TableArea, out: &mut TableOut<'b>) -> f32 {
        let cb = ContainingBlock {
            x: area.x,
            width: area.width,
            height: None,
        };
        let mut cursor = area.y;
        let mut pending = CollapsedMargin::default();
        for cap in &g.captions {
            let r = self.layout_block(cap, cb, cursor, pending, Flow::Normal);
            out.abs.extend(r.abs);
            let mut cap_box = r.layout;
            if !r.collapsed_through {
                let bb = cap_box.dimensions.border_box();
                cursor = finite(bb.y + bb.height);
            }
            pending = r.margin_out;
            apply_relative(&mut cap_box, cb);
            out.children.push(cap_box);
        }
        finite(cursor + pending.resolve())
    }

    /// Lays out every row top to bottom, the first row's top at `origin.1` (the grid's left edge
    /// is `origin.0`).
    #[inline(never)]
    fn table_rows<'b>(
        &self,
        g: &Grid<'b>,
        origin: (f32, f32),
        colw: &[f32],
        spacing: (f32, f32),
        out: &mut TableOut<'b>,
    ) -> Vec<Vec<RowOut<'b>>> {
        let (grid_x, mut y) = origin;
        let mut laid: Vec<Vec<RowOut<'b>>> = Vec::with_capacity(g.groups.len());
        for group in &g.groups {
            let mut outs = Vec::with_capacity(group.rows.len());
            for row in &group.rows {
                let r = self.layout_row(row, y, grid_x, colw, spacing.0);
                y = finite(y + r.height + spacing.1);
                out.first_baseline = out.first_baseline.or(r.baseline);
                outs.push(r);
            }
            laid.push(outs);
        }
        laid
    }

    /// Shares extra table height among the rows and builds the row and row group boxes. Nothing
    /// is laid out here, so it never recurses.
    #[inline(never)]
    fn table_assemble<'b>(
        &self,
        g: &Grid<'b>,
        laid: Vec<Vec<RowOut<'b>>>,
        area: TableArea,
        sp: &TableSpacing,
        out: &mut TableOut<'b>,
    ) {
        let (grid_x, grid_top, sy, grid_w) = (sp.x, sp.top, sp.sy, sp.grid_w);
        let nrows: usize = laid.iter().map(Vec::len).sum();
        let rows_h: f32 = laid.iter().flatten().map(|r| r.height).sum();
        let grid_h = if nrows == 0 {
            0.0
        } else {
            finite(rows_h + sy * (nrows as f32 + 1.0))
        };
        let used = finite(grid_top - area.y + grid_h);
        let extra = if nrows == 0 {
            0.0
        } else {
            non_negative(area.height.unwrap_or(0.0) - used)
        };
        let cb = ContainingBlock {
            x: grid_x,
            width: grid_w,
            height: None,
        };
        let mut shift = 0.0;
        let mut row_y = finite(grid_top + sy);
        for (group, outs) in g.groups.iter().zip(laid) {
            let mut rows_out = Vec::with_capacity(outs.len());
            for (row, mut r) in group.rows.iter().zip(outs) {
                let share = if extra == 0.0 {
                    0.0
                } else if rows_h > 0.0 {
                    extra * r.height / rows_h
                } else {
                    extra / nrows as f32
                };
                let top = finite(row_y + shift);
                let height = finite(r.height + share);
                for cell in &mut r.cells {
                    if shift != 0.0 {
                        translate(cell, 0.0, shift);
                    }
                    if share != 0.0 {
                        cell.dimensions.content.height =
                            finite(cell.dimensions.content.height + share);
                    }
                }
                for p in &mut r.abs {
                    p.shift(0.0, shift);
                }
                out.abs.extend(r.abs);
                rows_out.push(internal_box(
                    row.node, grid_x, top, grid_w, height, r.cells, cb,
                ));
                row_y = finite(row_y + r.height + sy);
                shift = finite(shift + share);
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
                out.abs.push(PendingAbs::new(&a.node, grid_x, first));
            }
            out.children.push(internal_box(
                group.node,
                grid_x,
                first,
                grid_w,
                finite(last - first),
                rows_out,
                cb,
            ));
        }
        out.height = finite(grid_top - area.y + grid_h + extra).max(area.height.unwrap_or(0.0));
    }

    /// Lays out the cells of one row with their tops at `y`; the cells are not stretched yet.
    #[inline(never)]
    fn layout_row<'b>(
        &self,
        row: &RowRef<'b>,
        y: f32,
        grid_x: f32,
        colw: &[f32],
        sx: f32,
    ) -> RowOut<'b> {
        let mut x = grid_x;
        let mut out = RowOut::new(row);
        for (cell, &w) in row.cells.iter().zip(colw) {
            self.layout_cell(cell, (x, w), y, &mut out);
            x = finite(x + w + sx);
        }
        out.finish_row(row, grid_x, y);
        out
    }

    /// Lays out one cell in the column at `column` (x, width) and adds it to `row`.
    #[inline(never)]
    fn layout_cell<'b>(&self, cell: &'b BoxNode, column: (f32, f32), y: f32, row: &mut RowOut<'b>) {
        let cb = ContainingBlock {
            x: column.0,
            width: column.1,
            height: None,
        };
        let r = self.layout_block(
            cell,
            cb,
            y,
            CollapsedMargin::default(),
            Flow::Cell { width: cb.width },
        );
        row.absorb(r, cell, cb);
    }
}

/// The grid's position and spacing, for [`BlockLayout::table_assemble`].
struct TableSpacing {
    x: f32,
    top: f32,
    sy: f32,
    grid_w: f32,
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
    };
    apply_relative(&mut b, cb);
    b
}
