//! The table grid and collapsed borders.
//!
//! [`grid_of`] places the cells of a table's box in a grid of slots like the HTML table
//! processing model (WHATWG HTML §4.9.12.1 and §4.9.12.2): rows are processed top to bottom,
//! each cell goes to the first free slot of its row (slots covered by earlier `rowspan` cells are
//! skipped) and covers `colspan` x `rowspan` slots. A `rowspan` never leaves its row group, and
//! `rowspan="0"` spans to the end of the group. Cells may overlap (an authoring error); the
//! later one is placed regardless, as in HTML.
//!
//! [`collapse_table`] runs at box generation for `border-collapse: collapse` tables (CSS 2.1
//! §17.6.2): it resolves the border at every grid line segment with the conflict rules of
//! §17.6.2.1 and rewrites the styles so that the rest of layout needs no special cases: a cell
//! gets half of each resolved border as its own border width (its border style is cleared, the
//! table paints the lines), and the table, its row groups and rows get no border and the table no
//! padding. Which half a cell gets: of a line `w` px wide, the cell after the line (right of /
//! below it) gets `ceil(w / 2)` and the cell before it `floor(w / 2)`, so whole-pixel widths stay
//! whole pixels; at the table's outer edges the part that would lie outside the table box spills
//! into the margin (it is painted but takes no space).
//!
//! `<col>` and `<colgroup>` (`display: table-column(-group)`) are modelled by [`ColDef`]: one
//! entry per grid column, naming the column element and the column group that cover it. A `col`'s
//! `span` attribute (HTML: 1..=1000, invalid or 0 is 1) makes it cover several columns; a
//! `colgroup` with `col` children is covered by them (its own `span` is ignored), one without
//! stands for `span` columns itself. Columns the cells do not reach still make columns of the
//! grid when the table has rows.
//!
//! Caps (docs/SECURITY_MODEL.md): [`MAX_TABLE_COLUMNS`] columns (cells, column elements and the
//! sum of their `span`s), [`MAX_TABLE_ROWS`] rows and [`MAX_TABLE_SLOTS`] slots (rows x columns,
//! and the summed area of the cells) per table.

use lode_css::{
    BorderStyle, Color, ComputedStyle, Display, Edges, LengthPercentage, LengthPercentageAuto,
};
use lode_dom::Document;

use crate::box_gen::{BoxContent, BoxExtra, BoxNode};

/// Most columns of a table (also the most cells laid out in one row); further cells generate no
/// box, and a `colspan` is cut to fit.
pub(crate) const MAX_TABLE_COLUMNS: usize = 1000;
/// Most rows laid out in one table; further rows generate no box.
pub(crate) const MAX_TABLE_ROWS: usize = 65_534;
/// Most slots (columns x rows) in a table's grid, and most slots covered by its cells together.
/// Rows beyond `MAX_TABLE_SLOTS / columns` generate no box; a cell whose area would exceed the
/// total generates no box.
pub(crate) const MAX_TABLE_SLOTS: usize = 1 << 18;

/// A placed cell.
#[derive(Debug)]
pub(crate) struct CellRef<'b> {
    pub node: &'b BoxNode,
    /// Row and first column of the cell in the grid.
    pub row: usize,
    pub col: usize,
    pub colspan: usize,
    pub rowspan: usize,
    /// Indices of the cell in the table's boxes, its group's rows and its row's boxes.
    path: (usize, usize, usize),
}

#[derive(Debug)]
pub(crate) struct RowRef<'b> {
    pub node: &'b BoxNode,
    /// The row's index in the grid.
    pub index: usize,
    /// The cells that start in this row, in source order.
    pub cells: Vec<CellRef<'b>>,
}

#[derive(Debug)]
pub(crate) struct GroupRef<'b> {
    pub node: &'b BoxNode,
    pub rows: Vec<RowRef<'b>>,
}

/// The column elements that cover one grid column: the `col` and the `colgroup`, each with an
/// id that is the same for all the columns the element covers (so that a `span` of 3 is one
/// element, not three).
#[derive(Copy, Clone, Debug)]
pub(crate) struct ColDef<'b> {
    pub col: Option<(&'b BoxNode, usize)>,
    pub group: Option<(&'b BoxNode, usize)>,
}

/// A `width` as a column sees it.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum SizeSpec {
    Auto,
    /// px, never negative or NaN.
    Px(f32),
    /// Percent of the table's column space, never negative or NaN (may exceed 100).
    Pct(f32),
}

impl SizeSpec {
    /// A `calc()` mixing px and a percentage cannot be resolved without the table's width: it is
    /// treated as `auto`.
    pub(crate) fn of(v: LengthPercentageAuto) -> SizeSpec {
        let pos = |x: f32| if x.is_finite() && x > 0.0 { x } else { 0.0 };
        match v {
            LengthPercentageAuto::Auto => SizeSpec::Auto,
            LengthPercentageAuto::Px(px) => SizeSpec::Px(pos(px)),
            LengthPercentageAuto::Percent(p) => SizeSpec::Pct(pos(p)),
            LengthPercentageAuto::Calc(c) => {
                if c.resolve(0.0) == c.resolve(100.0) {
                    SizeSpec::Px(pos(c.resolve(0.0)))
                } else {
                    SizeSpec::Auto
                }
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct Grid<'b> {
    pub captions: Vec<&'b BoxNode>,
    /// One per column of the grid (columns beyond the column elements have none).
    pub col_defs: Vec<ColDef<'b>>,
    pub groups: Vec<GroupRef<'b>>,
    pub rows: usize,
    pub columns: usize,
}

/// `colspan` and `rowspan` of the `td` / `th` cell `cell` (1 and 1 for other boxes). A `colspan`
/// is 1..=1000 (invalid or 0 is 1), a `rowspan` 0..=65 534 (invalid is 1; 0 spans to the end of
/// the row group).
fn spans_of(cell: &BoxNode, doc: &Document) -> (usize, usize) {
    let Some(el) = cell.node.and_then(|n| doc.element(n)) else {
        return (1, 1);
    };
    if el.name != "td" && el.name != "th" {
        return (1, 1);
    }
    let cs = match el.attr("colspan").and_then(parse_uint) {
        Some(n) if n > 0 => n.min(MAX_TABLE_COLUMNS),
        _ => 1,
    };
    let rs = el
        .attr("rowspan")
        .and_then(parse_uint)
        .map_or(1, |n| n.min(MAX_TABLE_ROWS));
    (cs, rs)
}

/// `span` of the `col` / `colgroup` box `b`: 1..=[`MAX_TABLE_COLUMNS`] (HTML §4.9.4: invalid or 0
/// is 1, larger values are clamped).
fn column_span(b: &BoxNode, doc: &Document) -> usize {
    let Some(el) = b.node.and_then(|n| doc.element(n)) else {
        return 1;
    };
    if el.name != "col" && el.name != "colgroup" {
        return 1;
    }
    match el.attr("span").and_then(parse_uint) {
        Some(n) if n > 0 => n.min(MAX_TABLE_COLUMNS),
        _ => 1,
    }
}

/// The column elements among a table's children, one [`ColDef`] per column they cover, at most
/// [`MAX_TABLE_COLUMNS`] in total.
fn col_defs_of<'b>(boxes: &'b [BoxNode], doc: &Document) -> Vec<ColDef<'b>> {
    let mut defs: Vec<ColDef<'b>> = Vec::new();
    let mut id = 0usize;
    let push = |defs: &mut Vec<ColDef<'b>>, def: ColDef<'b>, n: usize| {
        let room = MAX_TABLE_COLUMNS - defs.len();
        defs.extend(std::iter::repeat_n(def, n.min(room)));
    };
    for b in boxes {
        if defs.len() >= MAX_TABLE_COLUMNS {
            break;
        }
        match b.style.display {
            Display::TableColumn => {
                id += 1;
                let def = ColDef {
                    col: Some((b, id)),
                    group: None,
                };
                push(&mut defs, def, column_span(b, doc));
            }
            Display::TableColumnGroup => {
                id += 1;
                let group = Some((b, id));
                let cols: &[BoxNode] = match &b.content {
                    BoxContent::Blocks(c) => c,
                    _ => &[],
                };
                if cols.is_empty() {
                    push(&mut defs, ColDef { col: None, group }, column_span(b, doc));
                }
                for c in cols {
                    id += 1;
                    let def = ColDef {
                        col: Some((c, id)),
                        group,
                    };
                    push(&mut defs, def, column_span(c, doc));
                }
            }
            _ => {}
        }
    }
    defs
}

/// HTML "rules for parsing non-negative integers": leading white space, an optional `+`, then
/// digits (anything after them is ignored). Huge values saturate.
fn parse_uint(s: &str) -> Option<usize> {
    let s = s.trim_start_matches([' ', '\t', '\n', '\x0c', '\r']);
    let s = s.strip_prefix('+').unwrap_or(s);
    let digits = s.bytes().take_while(u8::is_ascii_digit);
    let mut n: usize = 0;
    let mut any = false;
    for d in digits {
        any = true;
        n = n
            .saturating_mul(10)
            .saturating_add(usize::from(d - b'0'))
            .min(1 << 24);
    }
    any.then_some(n)
}

/// The captions, groups, rows and cells of a table's box (`boxes`), placed in the grid and within
/// the caps.
pub(crate) fn grid_of<'b>(boxes: &'b [BoxNode], doc: &Document) -> Grid<'b> {
    let mut g = Grid {
        captions: Vec::new(),
        col_defs: Vec::new(),
        groups: Vec::new(),
        rows: 0,
        columns: 0,
    };
    let mut area = 0usize;
    for (gi, child) in boxes.iter().enumerate() {
        match child.style.display {
            Display::TableCaption => g.captions.push(child),
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup => {
                let BoxContent::Blocks(group_rows) = &child.content else {
                    continue;
                };
                let first = g.rows;
                let rows: Vec<(usize, &BoxNode)> = group_rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| matches!(r.content, BoxContent::Blocks(_)))
                    .take(MAX_TABLE_ROWS - first)
                    .collect();
                let end = first + rows.len();
                // For each column, the first row (grid index) it is free again.
                let mut busy: Vec<usize> = Vec::new();
                let mut group = GroupRef {
                    node: child,
                    rows: Vec::with_capacity(rows.len()),
                };
                for (k, (ri, row)) in rows.into_iter().enumerate() {
                    let BoxContent::Blocks(cells) = &row.content else {
                        continue;
                    };
                    let y = first + k;
                    let mut x = 0;
                    let mut placed = Vec::new();
                    let proper = cells
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| c.style.display == Display::TableCell);
                    for (ci, cell) in proper.take(MAX_TABLE_COLUMNS) {
                        while x < busy.len() && busy[x] > y {
                            x += 1;
                        }
                        if x >= MAX_TABLE_COLUMNS {
                            break;
                        }
                        let (cs, rs) = spans_of(cell, doc);
                        let cs = cs.min(MAX_TABLE_COLUMNS - x);
                        let rs = if rs == 0 { end - y } else { rs.min(end - y) };
                        if area + cs * rs > MAX_TABLE_SLOTS {
                            continue;
                        }
                        area += cs * rs;
                        if busy.len() < x + cs {
                            busy.resize(x + cs, 0);
                        }
                        for b in &mut busy[x..x + cs] {
                            *b = (*b).max(y + rs);
                        }
                        placed.push(CellRef {
                            node: cell,
                            row: y,
                            col: x,
                            colspan: cs,
                            rowspan: rs,
                            path: (gi, ri, ci),
                        });
                        x += cs;
                    }
                    group.rows.push(RowRef {
                        node: row,
                        index: y,
                        cells: placed,
                    });
                }
                g.rows = end;
                g.columns = g.columns.max(busy.len());
                g.groups.push(group);
            }
            _ => {}
        }
    }
    g.col_defs = col_defs_of(boxes, doc);
    if g.rows > 0 {
        g.columns = g.columns.max(g.col_defs.len());
    }
    if g.rows * g.columns > MAX_TABLE_SLOTS {
        let rows = MAX_TABLE_SLOTS / g.columns;
        cut_rows(&mut g, rows);
    }
    g
}

/// Keeps the first `rows` rows of `g`; spans are cut at the new bottom.
#[inline(never)]
fn cut_rows(g: &mut Grid<'_>, rows: usize) {
    g.rows = rows;
    for group in &mut g.groups {
        group.rows.retain(|r| r.index < rows);
        for cell in group.rows.iter_mut().flat_map(|r| &mut r.cells) {
            cell.rowspan = cell.rowspan.min(rows - cell.row);
        }
    }
}

/// One resolved border line segment: `width` 0 is no border.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub width: f32,
    pub style: BorderStyle,
    pub color: Color,
}

impl Line {
    pub(crate) const NONE: Line = Line {
        width: 0.0,
        style: BorderStyle::None,
        color: Color::TRANSPARENT,
    };
}

/// The resolved borders of a collapsed table (CSS 2.1 §17.6.2.1) for a grid of `rows` x `cols`
/// slots. `vertical[i * rows + r]` is the segment of vertical line `i` (0 left of the first
/// column, `cols` right of the last) beside row `r`; `horizontal[j * cols + c]` the segment of
/// horizontal line `j` (0 above the first row) above column `c`. Segments inside a spanning cell
/// are [`Line::NONE`]. Columns count from the left: in an `rtl` table (`rtl`) column `c` here is
/// the grid's column `cols - 1 - c`.
#[derive(Debug)]
pub(crate) struct CollapsedBorders {
    pub rows: usize,
    pub cols: usize,
    pub vertical: Vec<Line>,
    pub horizontal: Vec<Line>,
    pub rtl: bool,
}

const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

fn side<T: Copy>(e: &Edges<T>, side: usize) -> T {
    match side {
        TOP => e.top,
        RIGHT => e.right,
        BOTTOM => e.bottom,
        _ => e.left,
    }
}

/// Where a border candidate comes from, weakest first (CSS 2.1 §17.6.2.1: cell, row, row group,
/// column, column group, table).
#[derive(Copy, Clone, PartialEq, PartialOrd)]
enum Origin {
    Table,
    ColumnGroup,
    Column,
    Group,
    Row,
    Cell,
}

/// Strength of a style among equally wide borders: `double` beats `solid` beats `dashed` beats
/// `dotted` beats `ridge` beats `outset` beats `groove` beats `inset`.
fn style_rank(s: BorderStyle) -> u8 {
    match s {
        BorderStyle::Double => 7,
        BorderStyle::Solid => 6,
        BorderStyle::Dashed => 5,
        BorderStyle::Dotted => 4,
        BorderStyle::Ridge => 3,
        BorderStyle::Outset => 2,
        BorderStyle::Groove => 1,
        _ => 0,
    }
}

/// The best border candidate of a line segment so far.
struct Pick {
    best: Option<(Line, Origin, u8)>,
    hidden: bool,
}

impl Pick {
    fn new() -> Self {
        Pick {
            best: None,
            hidden: false,
        }
    }

    /// Adds `style`'s border on `side`; `order` is 0 for the candidate to the left / above and 1
    /// for the one to the right / below (the left / upper one wins a complete tie).
    fn add(&mut self, style: &ComputedStyle, at: usize, origin: Origin, order: u8) {
        let bs = side(&style.border_style, at);
        if bs == BorderStyle::Hidden {
            self.hidden = true;
            return;
        }
        let width = side(&style.border_width, at);
        if !bs.paints() || width <= 0.0 || !width.is_finite() {
            return;
        }
        let cand = Line {
            width,
            style: bs,
            color: side(&style.border_color, at),
        };
        let better = match &self.best {
            None => true,
            Some((l, o, ord)) => {
                if cand.width != l.width {
                    cand.width > l.width
                } else if style_rank(cand.style) != style_rank(l.style) {
                    style_rank(cand.style) > style_rank(l.style)
                } else if origin != *o {
                    origin > *o
                } else {
                    order < *ord
                }
            }
        };
        if better {
            self.best = Some((cand, origin, order));
        }
    }

    fn finish(self) -> Line {
        match self.best {
            Some((l, _, _)) if !self.hidden => l,
            _ => Line::NONE,
        }
    }
}

/// Adds the borders of the column elements on the two sides of a vertical grid line: `before` is
/// the column to its left, `after` the one to its right. An element's border counts once, at
/// its own edges (a `col` with `span` 2 has a left border only left of its first column and a
/// right border only right of its last).
fn column_edges(p: &mut Pick, before: Option<&ColDef<'_>>, after: Option<&ColDef<'_>>) {
    let id = |d: Option<&ColDef<'_>>, group: bool| {
        d.and_then(|d| if group { d.group } else { d.col })
            .map(|(_, i)| i)
    };
    if let Some(d) = before {
        if let Some((col, i)) = d.col
            && id(after, false) != Some(i)
        {
            p.add(&col.style, RIGHT, Origin::Column, 0);
        }
        if let Some((group, i)) = d.group
            && id(after, true) != Some(i)
        {
            p.add(&group.style, RIGHT, Origin::ColumnGroup, 0);
        }
    }
    if let Some(d) = after {
        if let Some((col, i)) = d.col
            && id(before, false) != Some(i)
        {
            p.add(&col.style, LEFT, Origin::Column, 1);
        }
        if let Some((group, i)) = d.group
            && id(before, true) != Some(i)
        {
            p.add(&group.style, LEFT, Origin::ColumnGroup, 1);
        }
    }
}

/// The half of a line `w` wide that lies in the cell before it, and in the cell after it.
pub(crate) fn half_before(w: f32) -> f32 {
    (w * 0.5).floor()
}
pub(crate) fn half_after(w: f32) -> f32 {
    w - half_before(w)
}

/// Resolves the borders of the collapsed table `b` and rewrites the styles (see the module
/// documentation). Called once the table's children are final.
#[inline(never)]
pub(crate) fn collapse_table(b: &mut BoxNode, doc: &Document) {
    let BoxContent::Blocks(boxes) = &b.content else {
        return;
    };
    let g = grid_of(boxes, doc);
    let (rows, cols) = (g.rows, g.columns);
    if rows == 0 || cols == 0 {
        return;
    }
    // The cell at each slot (index into `cells`), the row and group of each row.
    let cells: Vec<&CellRef> = g
        .groups
        .iter()
        .flat_map(|gr| &gr.rows)
        .flat_map(|r| &r.cells)
        .collect();
    let mut slot = vec![u32::MAX; rows * cols];
    for (k, c) in cells.iter().enumerate() {
        for r in c.row..c.row + c.rowspan {
            slot[r * cols + c.col..r * cols + c.col + c.colspan].fill(k as u32);
        }
    }
    let mut row_node: Vec<Option<(&BoxNode, usize)>> = vec![None; rows];
    for (gi, gr) in g.groups.iter().enumerate() {
        for r in &gr.rows {
            row_node[r.index] = Some((r.node, gi));
        }
    }
    // First and last row of each group.
    let span: Vec<(usize, usize)> = g
        .groups
        .iter()
        .map(|gr| {
            let a = gr.rows.first().map_or(0, |r| r.index);
            (a, gr.rows.last().map_or(a, |r| r.index))
        })
        .collect();
    let at = |r: usize, c: usize| {
        let k = slot[r * cols + c];
        (k != u32::MAX).then_some(k as usize)
    };
    let table = &*b.style;
    // The lines are numbered from the left: in an `rtl` table the grid's column 0 is the
    // rightmost, so the physical column `p` is the grid's column `cols - 1 - p`.
    let rtl = table.direction == lode_css::Direction::Rtl;
    let lc = |p: usize| if rtl { cols - 1 - p } else { p };

    let mut vertical = vec![Line::NONE; (cols + 1) * rows];
    for r in 0..rows {
        for i in 0..=cols {
            let left = (i > 0).then(|| at(r, lc(i - 1))).flatten();
            let right = (i < cols).then(|| at(r, lc(i))).flatten();
            if left.is_some() && left == right {
                continue;
            }
            let mut p = Pick::new();
            if let Some(k) = left {
                p.add(&cells[k].node.style, RIGHT, Origin::Cell, 0);
            }
            if let Some(k) = right {
                p.add(&cells[k].node.style, LEFT, Origin::Cell, 1);
            }
            if left.is_some() || right.is_some() {
                let before = (i > 0).then(|| g.col_defs.get(lc(i - 1))).flatten();
                let after = (i < cols).then(|| g.col_defs.get(lc(i))).flatten();
                column_edges(&mut p, before, after);
            }
            if i == 0 || i == cols {
                let edge = if i == 0 { LEFT } else { RIGHT };
                if let Some((row, gi)) = row_node[r] {
                    p.add(&row.style, edge, Origin::Row, 0);
                    p.add(&g.groups[gi].node.style, edge, Origin::Group, 0);
                }
                p.add(table, edge, Origin::Table, 0);
            }
            vertical[i * rows + r] = p.finish();
        }
    }
    let mut horizontal = vec![Line::NONE; (rows + 1) * cols];
    for j in 0..=rows {
        for c in 0..cols {
            let above = (j > 0).then(|| at(j - 1, lc(c))).flatten();
            let below = (j < rows).then(|| at(j, lc(c))).flatten();
            if above.is_some() && above == below {
                continue;
            }
            let mut p = Pick::new();
            if let Some(k) = above {
                p.add(&cells[k].node.style, BOTTOM, Origin::Cell, 0);
            }
            if let Some(k) = below {
                p.add(&cells[k].node.style, TOP, Origin::Cell, 1);
            }
            if (j == 0 && below.is_some()) || (j == rows && above.is_some()) {
                let edge = if j == 0 { TOP } else { BOTTOM };
                if let Some(def) = g.col_defs.get(lc(c)) {
                    if let Some((col, _)) = def.col {
                        p.add(&col.style, edge, Origin::Column, 0);
                    }
                    if let Some((group, _)) = def.group {
                        p.add(&group.style, edge, Origin::ColumnGroup, 0);
                    }
                }
            }
            if j > 0
                && let Some((row, gi)) = row_node[j - 1]
            {
                p.add(&row.style, BOTTOM, Origin::Row, 0);
                if span[gi].1 == j - 1 {
                    p.add(&g.groups[gi].node.style, BOTTOM, Origin::Group, 0);
                }
            }
            if j < rows
                && let Some((row, gi)) = row_node[j]
            {
                p.add(&row.style, TOP, Origin::Row, 1);
                if span[gi].0 == j {
                    p.add(&g.groups[gi].node.style, TOP, Origin::Group, 1);
                }
            }
            if j == 0 {
                p.add(table, TOP, Origin::Table, 0);
            }
            if j == rows {
                p.add(table, BOTTOM, Origin::Table, 0);
            }
            horizontal[j * cols + c] = p.finish();
        }
    }

    // The border width each cell keeps: the largest half over the segments along its sides.
    let mut widths: std::collections::HashMap<(usize, usize, usize), Edges<f32>> =
        std::collections::HashMap::with_capacity(cells.len());
    for c in &cells {
        let rr = c.row..c.row + c.rowspan;
        // The cell's columns from the left.
        let first = if rtl {
            cols - (c.col + c.colspan)
        } else {
            c.col
        };
        let cc = first..first + c.colspan;
        let max = |it: &mut dyn Iterator<Item = f32>| it.fold(0.0f32, f32::max);
        let left = max(&mut rr
            .clone()
            .map(|r| half_after(vertical[first * rows + r].width)));
        let right =
            max(&mut rr.map(|r| half_before(vertical[(first + c.colspan) * rows + r].width)));
        let top = max(&mut cc
            .clone()
            .map(|x| half_after(horizontal[c.row * cols + x].width)));
        let bottom =
            max(&mut cc.map(|x| half_before(horizontal[(c.row + c.rowspan) * cols + x].width)));
        widths.insert(
            c.path,
            Edges {
                top,
                right,
                bottom,
                left,
            },
        );
    }
    drop(cells);
    drop(row_node);
    drop(g);

    let BoxContent::Blocks(boxes) = &mut b.content else {
        return;
    };
    for (gi, group) in boxes.iter_mut().enumerate() {
        if !matches!(
            group.style.display,
            Display::TableRowGroup | Display::TableHeaderGroup | Display::TableFooterGroup
        ) {
            continue;
        }
        clear_border(&mut group.style);
        let BoxContent::Blocks(group_rows) = &mut group.content else {
            continue;
        };
        for (ri, row) in group_rows.iter_mut().enumerate() {
            clear_border(&mut row.style);
            let BoxContent::Blocks(row_cells) = &mut row.content else {
                continue;
            };
            for (ci, cell) in row_cells.iter_mut().enumerate() {
                if let Some(w) = widths.get(&(gi, ri, ci)) {
                    cell.style.border_width = *w;
                    cell.style.border_style = Edges::all(BorderStyle::None);
                }
            }
        }
    }
    clear_border(&mut b.style);
    b.style.padding = Edges::all(LengthPercentage::Px(0.0));
    b.extra = Some(Box::new(BoxExtra::Collapsed(CollapsedBorders {
        rows,
        cols,
        vertical,
        horizontal,
        rtl,
    })));
}

fn clear_border(style: &mut ComputedStyle) {
    style.border_width = Edges::all(0.0);
    style.border_style = Edges::all(BorderStyle::None);
}
