//! Grid layout (CSS Grid 1, parts 1 and 2): `display: grid | inline-grid`.
//!
//! Implemented: `grid-template-columns` / `grid-template-rows` (lengths, percentages, `fr`,
//! `auto`, `min-content`, `max-content`, `minmax()`, `repeat(<integer>, ...)`,
//! `repeat(auto-fill | auto-fit, <fixed sizes>)`, line names in `[...]`),
//! `grid-template-areas`, `grid-auto-columns` / `grid-auto-rows` (cycled over the implicit
//! tracks), `grid-auto-flow: row | column`, each sparse or `dense`, item placement by line
//! number (positive and negative), by name (`name`, `name N`, `span name`, the implicit
//! `<area>-start` / `<area>-end` lines and `grid-area: <area>`), `span <n>` and `auto`
//! (`grid-column`, `grid-row`, `grid-area` and the longhands), `row-gap` / `column-gap`,
//! `justify-content` / `align-content`, `justify-items` / `align-items` / `justify-self` /
//! `align-self`, auto margins on items, `order`, anonymous grid items for text, out-of-flow
//! children, and the §11 track sizing algorithm.
//!
//! The steps, as in the spec:
//! 0. The explicit grid ([`axis_template`]): an `auto-fill` / `auto-fit` repeat is expanded to
//!    the number of repetitions that fit the definite size (§7.2.3.2); the explicit grid has as
//!    many tracks as the template or the areas, and every named line (template names, the
//!    `<area>-start` / `<area>-end` lines of areas) is collected per axis ([`AxisLines`]).
//! 1. §8.5 placement ([`place_items`]): items are taken in order-modified document order; items
//!    with both axes definite are placed first, then items with a definite row (a per-row cursor
//!    keeps them in order), then the implicit columns are counted, and the remaining items are
//!    auto-placed with the sparse row-major cursor. The implicit grid grows as needed, also in
//!    front of the explicit grid (negative lines). `grid-auto-flow: column` runs the same
//!    algorithm with the two axes swapped; `dense` restarts the search at the first slot for
//!    every item. After placement the empty tracks of an `auto-fit` repeat are removed together
//!    with their gutters ([`collapse_tracks`]).
//! 2. §11 sizing of the columns, then each item is laid out at its used width, then the rows
//!    ([`size_tracks`]): tracks are initialized (§11.4); intrinsic sizes are resolved (§11.5)
//!    with items spanning one track first, then spanning items by growing span and the items
//!    crossing flexible tracks last; free space maximizes the tracks (§11.6), flexible tracks
//!    expand with the find-the-size-of-an-fr loop (§11.7), and `auto` tracks stretch (§11.8).
//! 3. `justify-content` / `align-content` distribute the free space of the container (Box
//!    Alignment 3 §5) between the tracks, on top of the gaps ([`distributed_offsets`]); `normal`
//!    and `stretch` stretch the `auto` tracks instead (§11.8). §6 alignment inside the grid
//!    area, then the item gets its final layout.
//!
//! `direction: rtl` (horizontal writing mode only): everything is laid out in logical order from
//! the inline-start edge, then each item's area is mirrored within the content box when it is
//! placed ([`BlockLayout::grid_place_pass`]). Column line 1 is the rightmost line, so explicit
//! placement, `grid-template-areas`, `grid-auto-flow` and the track list run right to left;
//! `justify-content` / `justify-items` / `justify-self` `start` / `end` and an item's start
//! margin mirror with it. Cost: one subtraction per item.
//!
//! Deviations (each deliberate and bounded):
//! - `justify-content` / `align-content`: `left` / `right` and the `safe` / `unsafe` keywords
//!   are invalid at parse time. `flex-start` / `flex-end` act as `start` / `end`. `center` and
//!   `end` overflow on the start side ("unsafe"); `space-between` with one track and every
//!   `space-*` value without positive free space behave as `start`.
//! - Baseline alignment: `align-items` / `align-self: baseline` (`first baseline`) forms one
//!   first-baseline sharing group per start row. Items spanning rows join the group of their
//!   start row; items with an auto block margin are not members. Each member is shifted down by
//!   (largest baseline offset in the group minus its own); an item without a baseline uses the
//!   bottom of its border box. The shift is added to the item's row contributions (all four), so
//!   the row grows by it, but the group's extra space is not modelled as a separate §11.5 pass.
//!   `last baseline` is invalid at parse time. `justify-items` / `justify-self` do not accept
//!   `baseline` (it would need vertical writing modes). `flex-start` / `flex-end` act as `start`
//!   / `end`. Overflowing items are aligned "unsafe" (they may overflow on the start side).
//! - `grid-template` / `grid` shorthands, `fit-content()`, subgrid and masonry are invalid at
//!   parse time, so they never reach layout. The tracks of an auto repeat (and every other
//!   track of the same list) must be fixed sizes, as in the grammar. In the intrinsic sizing of
//!   an `inline-grid` and without a definite container size an auto repeat counts once.
//! - `span <name>` with no definite opposite side counts plain tracks (`span <n>`). A name that
//!   no line has resolves to the first implicit line after the explicit grid (§8.3). The tracks
//!   that `grid-template-areas` adds beyond the template are sized by `grid-auto-*`.
//! - Spanning items distribute their extra space as §11.5.1 does (equally up to growth limits,
//!   then beyond), but the "infinitely growable" refinement of growth-limit increases is not
//!   modelled (growth limits are raised on every affected track), and §11.5's "limited
//!   min-content contribution" is not used.
//! - The minimum contribution of an item with `min-width: auto` / `min-height: auto` is its
//!   automatic minimum size (§6.6: the smaller of its definite size and its min-content size; 0
//!   when `overflow` is not `visible`), but only for items that span a track with an `auto`
//!   minimum and no flexible track (browser rule); every other item uses its `min-*` value.
//! - Percentage tracks of an indefinite size behave as `auto` while the tracks are sized; once
//!   the container's size is known (clamped by `min-height` / `max-height`) the tracks are sized
//!   again against it, so a percentage row resolves against the used height. In intrinsic sizing
//!   (`inline-grid`, grid items of a flex row) they stay `auto`.
//! - An item's percentage padding and margins resolve against its grid area's width (its
//!   contributions to the column sizing use the container's width, as the area is not known
//!   yet). Percentage heights of an item resolve against its area's height, but the track sizing
//!   measured the item with an `auto` height first; a percentage-height item is laid out a second
//!   time (counted like the re-layouts of stretched items).
//! - `inline-grid` is as wide as its columns' max-content (shrink-to-fit with min-content
//!   floor), measured by the same sizing code with a min-content / max-content constraint.
//! - Out-of-flow children (`position: absolute | fixed`) are not items: like in a flex
//!   container their static position is the start of the content box, and the grid area is not
//!   their containing block.
//! - A stretched item (auto size, `stretch`) whose final height differs from its measured one is
//!   laid out again; those re-layouts share the budget of [`crate::flex::MAX_FLEX_RELAYOUTS`] per
//!   layout pass, after which only the box's content height is set.
//! - The first baseline of a grid container is that of its first item in row-major order.
//!
//! Per layout pass, [`MAX_GRID_TRACK_BUDGET`] tracks may be created by all grids together
//! (afterwards [`FALLBACK_TRACKS`] per axis) and the stretch re-layouts may spend
//! [`MAX_GRID_RELAYOUT_WORK`] units of layout work (boxes plus text; afterwards only the height is
//! set), so that nested wide grids whose subtrees are laid out again and again stay bounded.
//!
//! Caps (docs/SECURITY_MODEL.md): [`MAX_GRID_TRACKS`] tracks per axis (explicit and implicit;
//! items past the last row or column are put into it and overlap), at most 1000 explicit tracks
//! per axis from the parser, line numbers clamped to ±10000 there, spans to 1000, at most
//! [`MAX_LEAD_TRACKS`] implicit tracks before the explicit grid, and [`MAX_GRID_WORK`] units of
//! work for occupancy checks and spanning-item distribution per container and layout (what is
//! left over is ignored: overlap checks pass and further spanning items add nothing). Dense
//! placement restarts its search for every item, so it is bounded by the same work budget. An
//! auto repeat gives at most `MAX_GRID_TEMPLATE_TRACKS` (1000) tracks in all (at least one
//! repetition), a template keeps at most 1000 line names (`MAX_GRID_LINE_NAMES`), the
//! expansion of the names of a repeat at most [`MAX_EXPANDED_LINE_NAMES`], and
//! `grid-template-areas` at most 1000 rows, columns and names each (`MAX_GRID_AREAS`).

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use lode_css::{
    AlignContent, AlignItems, ComputedStyle, GridAutoFlow, GridLine, GridPlacement,
    GridTemplateAreas, JustifyContent, LengthPercentage, LengthPercentageAuto, MAX_GRID_SPAN,
    MAX_GRID_TEMPLATE_TRACKS, TemplateExtra, TrackBreadth, TrackSize,
};

use crate::LayoutBox;
use crate::block::{
    BlockLayout, ContainingBlock, apply_relative, clamp_size, content_size, horizontal_edges,
    resolve_lp, resolve_margin, size_limits,
};
use crate::box_gen::BoxNode;
use crate::flex::{FlexArea, FlexOutput, Measured, gap_px, vertical_edges};
use crate::intrinsic::Intrinsic;
use crate::text_system::{TextSystem, finite, non_negative};
use crate::translate;

/// Most tracks per axis, explicit and implicit together. Items that would go past the last
/// row or column are put into it instead.
pub(crate) const MAX_GRID_TRACKS: usize = 10_000;
/// Most implicit tracks in front of the explicit grid (`grid-column: -5000 / 3`).
pub(crate) const MAX_LEAD_TRACKS: usize = 1000;
/// Work units (interval inserts and checks, track visits of spanning items) one container may
/// spend per layout; the rest of the work is skipped.
pub(crate) const MAX_GRID_WORK: usize = 4_000_000;
/// Tracks (both axes, every grid container, every layout of it) one layout pass may create
/// before grids fall back to [`FALLBACK_TRACKS`] per axis. Bounds hostile nesting of wide grids
/// whose subtrees are laid out again and again.
pub(crate) const MAX_GRID_TRACK_BUDGET: usize = 2_000_000;
/// Layout work (boxes laid out plus text, over the whole subtree) that the re-layouts of
/// stretched grid items may spend per layout pass, besides the flex budget of 1024 re-layouts.
/// The count alone does not bound the time: each re-layout lays out a whole subtree.
pub(crate) const MAX_GRID_RELAYOUT_WORK: usize = 20_000;
/// Tracks per axis of a grid once the pass's track budget is spent (items beyond overlap).
pub(crate) const FALLBACK_TRACKS: usize = 32;

// ------------------------------------------------------------------------------------ placement

/// A grid area in tracks of the implicit grid (0-based).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Area {
    pub col: usize,
    pub cols: usize,
    pub row: usize,
    pub rows: usize,
}

/// One axis of an item's placement: boundary indices count from the start of the explicit grid
/// (line 1 is boundary 0, so lines before it are negative).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Axis {
    Definite { start: i64, span: usize },
    Auto { span: usize },
}

/// The explicit lines of one axis: how many tracks the explicit grid has and the lines that
/// have names (template line names and the `<area>-start` / `<area>-end` lines of areas).
#[derive(Default, Debug)]
pub(crate) struct AxisLines {
    /// Tracks of the explicit grid.
    pub count: usize,
    /// Name to its lines, as boundaries (line 1 is boundary 0), ascending.
    names: HashMap<Arc<str>, Vec<i64>>,
}

impl AxisLines {
    pub(crate) fn new(count: usize) -> Self {
        AxisLines {
            count,
            names: HashMap::new(),
        }
    }

    fn add(&mut self, name: Arc<str>, line: usize) {
        let v = self.names.entry(name).or_default();
        let line = line as i64;
        if let Err(at) = v.binary_search(&line) {
            v.insert(at, line);
        }
    }

    fn lines(&self, name: &str) -> &[i64] {
        self.names.get(name).map_or(&[], |v| v.as_slice())
    }

    /// §8.3: the `n`th line named `name`; past the explicit grid every implicit line has the
    /// name.
    fn nth(&self, name: &str, n: i32) -> i64 {
        let v = self.lines(name);
        let len = v.len() as i64;
        let n = i64::from(n);
        if n > 0 {
            if n <= len {
                v[(n - 1) as usize]
            } else {
                self.count as i64 + (n - len)
            }
        } else {
            let m = -n;
            if m <= len {
                v[(len - m) as usize]
            } else {
                -(m - len)
            }
        }
    }

    /// The boundary `n` lines named `name` after `from` (`dir > 0`) or before it.
    fn span_to(&self, name: &str, n: u32, from: i64, forward: bool) -> i64 {
        let v = self.lines(name);
        let n = i64::from(n);
        if forward {
            let after: Vec<i64> = v.iter().copied().filter(|&l| l > from).collect();
            match after.get((n - 1) as usize) {
                Some(&l) => l,
                None => from.max(self.count as i64) + (n - after.len() as i64),
            }
        } else {
            let before: Vec<i64> = v.iter().copied().filter(|&l| l < from).collect();
            let k = before.len() as i64;
            if n <= k {
                before[(k - n) as usize]
            } else {
                from.min(0) - (n - k)
            }
        }
    }
}

/// One side of a placement resolved against the explicit grid.
enum Edge {
    Auto,
    /// A boundary (line 1 is boundary 0; lines before it are negative).
    At(i64),
    Span(usize),
    SpanNamed(Arc<str>, u32),
}

/// §8.3: resolves one side of `grid-column` / `grid-row`.
fn resolve_edge(l: &GridLine, start: bool, lines: &AxisLines) -> Edge {
    let explicit = lines.count;
    let boundary = |line: i32| -> i64 {
        if line > 0 {
            i64::from(line) - 1
        } else {
            explicit as i64 + 1 + i64::from(line)
        }
    };
    match l {
        GridLine::Auto => Edge::Auto,
        GridLine::Line(n) => Edge::At(boundary(*n)),
        GridLine::Span(n) => Edge::Span(*n as usize),
        GridLine::Ident(name) => {
            // The edge of a named area first, else the first line with that name.
            let key = format!("{name}-{}", if start { "start" } else { "end" });
            match lines.lines(&key).first() {
                Some(&b) => Edge::At(b),
                None => Edge::At(lines.nth(name, 1)),
            }
        }
        GridLine::Named { name, n } => Edge::At(lines.nth(name, *n)),
        GridLine::SpanNamed { name, n } => Edge::SpanNamed(name.clone(), *n),
    }
}

/// §8.3 / §8.1: the definite or automatic placement of one axis of `p`, for the explicit grid
/// `lines`.
fn resolve_axis(p: &GridPlacement, lines: &AxisLines) -> Axis {
    let (mut s, mut e) = (
        resolve_edge(&p.start, true, lines),
        resolve_edge(&p.end, false, lines),
    );
    // A span to a named line needs the other side; without one it counts plain lines.
    let span_cap = MAX_GRID_SPAN as usize;
    if let Edge::SpanNamed(name, n) = &s {
        s = match &e {
            Edge::At(b) => {
                Edge::Span(((b - lines.span_to(name, *n, *b, false)) as usize).min(span_cap))
            }
            _ => Edge::Span(*n as usize),
        };
    }
    if let Edge::SpanNamed(name, n) = &e {
        e = match &s {
            Edge::At(b) => {
                Edge::Span(((lines.span_to(name, *n, *b, true) - b) as usize).min(span_cap))
            }
            _ => Edge::Span(*n as usize),
        };
    }
    match (s, e) {
        (Edge::At(a), Edge::At(b)) => {
            let (s, e) = (a.min(b), a.max(b));
            Axis::Definite {
                start: s,
                span: ((e - s).max(1) as usize).min(span_cap),
            }
        }
        (Edge::At(a), Edge::Span(n)) => Axis::Definite {
            start: a,
            span: n.max(1),
        },
        (Edge::At(a), _) => Axis::Definite { start: a, span: 1 },
        (Edge::Span(n), Edge::At(b)) => Axis::Definite {
            start: b - n as i64,
            span: n.max(1),
        },
        (Edge::Auto, Edge::At(b)) => Axis::Definite {
            start: b - 1,
            span: 1,
        },
        // Two spans: the end one is dropped.
        (Edge::Span(n), _) | (Edge::Auto, Edge::Span(n)) => Axis::Auto { span: n.max(1) },
        _ => Axis::Auto { span: 1 },
    }
}

/// The occupied cells of the grid: per row a sorted list of disjoint column intervals.
#[derive(Default)]
struct Occupancy {
    rows: Vec<Vec<(u32, u32)>>,
    work: usize,
}

impl Occupancy {
    fn mark(&mut self, row: usize, rows: usize, col: usize, cols: usize) {
        for r in row..row + rows {
            self.work += 1;
            if self.work > MAX_GRID_WORK {
                return;
            }
            if self.rows.len() <= r {
                self.rows.resize_with(r + 1, Vec::new);
            }
            let v = &mut self.rows[r];
            let (s, e) = (col as u32, (col + cols) as u32);
            let i = v.partition_point(|&(_, ve)| ve < s);
            let (mut ns, mut ne, mut j) = (s, e, i);
            while j < v.len() && v[j].0 <= ne {
                ns = ns.min(v[j].0);
                ne = ne.max(v[j].1);
                j += 1;
            }
            v.splice(i..j, [(ns, ne)]);
        }
    }

    /// The first column past an occupied interval that overlaps the area, if one does.
    fn conflict(&mut self, row: usize, rows: usize, col: usize, cols: usize) -> Option<usize> {
        self.work += rows;
        if self.work > MAX_GRID_WORK {
            return None;
        }
        let end = col + cols;
        let mut next: Option<usize> = None;
        for r in row..row + rows {
            let Some(v) = self.rows.get(r) else { continue };
            let i = v.partition_point(|&(_, ve)| ve as usize <= col);
            if let Some(&(s, e)) = v.get(i)
                && (s as usize) < end
            {
                next = Some(next.map_or(e as usize, |n| n.max(e as usize)));
            }
        }
        next
    }
}

/// The grid being filled by [`place_items`].
struct Grid {
    occ: Occupancy,
    areas: Vec<Area>,
    col_count: usize,
    row_count: usize,
}

impl Grid {
    fn place(&mut self, i: usize, a: Area) {
        self.areas[i] = a;
        self.occ.mark(a.row, a.rows, a.col, a.cols);
        self.col_count = self.col_count.max(a.col + a.cols);
        self.row_count = self.row_count.max(a.row + a.rows);
    }
}

/// The result of placement.
#[derive(Debug)]
pub(crate) struct Placement {
    pub areas: Vec<Area>,
    pub columns: usize,
    pub rows: usize,
    /// Implicit tracks in front of the explicit grid.
    pub lead_columns: usize,
    pub lead_rows: usize,
}

/// An axis in tracks of the implicit grid.
#[derive(Copy, Clone)]
enum Resolved {
    Def(usize, usize),
    Auto(usize),
}

/// §8.5: places the items (in order-modified document order) into the implicit grid with
/// `grid-auto-flow: row` and no names (tests).
#[inline(never)]
#[cfg(test)]
pub(crate) fn place_items(
    styles: &[&ComputedStyle],
    explicit_cols: usize,
    explicit_rows: usize,
) -> Placement {
    place_items_capped(
        styles,
        &AxisLines::new(explicit_cols),
        &AxisLines::new(explicit_rows),
        GridAutoFlow::Row,
        MAX_GRID_TRACKS,
    )
}

/// [`place_items`] with the explicit lines of both axes, the flow and at most `cap` tracks per
/// axis.
#[inline(never)]
pub(crate) fn place_items_capped(
    styles: &[&ComputedStyle],
    col_lines: &AxisLines,
    row_lines: &AxisLines,
    flow: GridAutoFlow,
    cap: usize,
) -> Placement {
    let (explicit_cols, explicit_rows) = (col_lines.count, row_lines.count);
    let n = styles.len();
    let cols: Vec<Axis> = styles
        .iter()
        .map(|s| resolve_axis(&s.grid_column, col_lines))
        .collect();
    let rows: Vec<Axis> = styles
        .iter()
        .map(|s| resolve_axis(&s.grid_row, row_lines))
        .collect();
    let lead = |axes: &[Axis]| -> usize {
        let min = axes
            .iter()
            .filter_map(|a| match a {
                Axis::Definite { start, .. } => Some(*start),
                Axis::Auto { .. } => None,
            })
            .min()
            .unwrap_or(0)
            .min(0);
        (-min).min(MAX_LEAD_TRACKS.min(cap / 2) as i64) as usize
    };
    let (lead_c, lead_r) = (lead(&cols), lead(&rows));
    let absolute = |a: Axis, lead: usize| -> Resolved {
        match a {
            Axis::Definite { start, span } => {
                let s = ((start + lead as i64).max(0) as usize).min(cap - 1);
                Resolved::Def(s, span.min(cap - s).max(1))
            }
            Axis::Auto { span } => Resolved::Auto(span.clamp(1, cap)),
        }
    };
    let c: Vec<Resolved> = cols.iter().map(|&a| absolute(a, lead_c)).collect();
    let r: Vec<Resolved> = rows.iter().map(|&a| absolute(a, lead_r)).collect();
    let counts = (
        (lead_c + explicit_cols).min(cap),
        (lead_r + explicit_rows).min(cap),
    );

    // Column flow is row flow with the axes swapped.
    let (areas, (col_count, row_count)) = if flow.is_column() {
        let (areas, (a, b)) = place_rows(&r, &c, (counts.1, counts.0), flow.is_dense(), cap);
        let areas = areas
            .into_iter()
            .map(|a| Area {
                col: a.row,
                cols: a.rows,
                row: a.col,
                rows: a.cols,
            })
            .collect();
        (areas, (b, a))
    } else {
        place_rows(&c, &r, counts, flow.is_dense(), cap)
    };
    debug_assert_eq!(areas.len(), n);
    Placement {
        areas,
        columns: col_count.min(cap),
        rows: row_count.min(cap),
        lead_columns: lead_c,
        lead_rows: lead_r,
    }
}

/// §8.5 with rows as the major axis: `c` and `r` are the resolved columns and rows, `counts`
/// the initial (column, row) counts. Returns the areas and the final counts.
#[inline(never)]
fn place_rows(
    c: &[Resolved],
    r: &[Resolved],
    counts: (usize, usize),
    dense: bool,
    cap: usize,
) -> (Vec<Area>, (usize, usize)) {
    let n = c.len();
    let mut g = Grid {
        occ: Occupancy::default(),
        areas: vec![Area::default(); n],
        col_count: counts.0,
        row_count: counts.1,
    };

    // Step 1: both axes definite.
    for i in 0..n {
        if let (Resolved::Def(col, cn), Resolved::Def(row, rn)) = (c[i], r[i]) {
            g.place(
                i,
                Area {
                    col,
                    cols: cn,
                    row,
                    rows: rn,
                },
            );
        }
    }
    // Step 2: a definite row, an automatic column. A cursor per row keeps these items in order
    // (dense: every item searches from the first column).
    let mut row_cursor: HashMap<usize, usize> = HashMap::new();
    for i in 0..n {
        if let (Resolved::Auto(cn), Resolved::Def(row, rn)) = (c[i], r[i]) {
            let mut col = if dense {
                0
            } else {
                row_cursor.get(&row).copied().unwrap_or(0)
            };
            while col + cn <= cap {
                match g.occ.conflict(row, rn, col, cn) {
                    Some(next) => col = next,
                    None => break,
                }
            }
            let col = col.min(cap - cn);
            row_cursor.insert(row, col + cn);
            g.place(
                i,
                Area {
                    col,
                    cols: cn,
                    row,
                    rows: rn,
                },
            );
        }
    }
    // Step 3: the implicit grid has room for the widest item without a definite column.
    for ax in c {
        if let Resolved::Auto(cn) = ax {
            g.col_count = g.col_count.max(*cn);
        }
    }
    g.col_count = g.col_count.min(cap);
    // Step 4: the rest, with the auto-placement cursor (dense: reset for every item).
    let (mut cr, mut cc) = (0usize, 0usize);
    for i in 0..n {
        match (c[i], r[i]) {
            (Resolved::Def(col, cn), Resolved::Auto(rn)) => {
                if dense {
                    cr = 0;
                } else if col < cc {
                    cr += 1;
                }
                cc = col;
                while cr + rn <= cap && g.occ.conflict(cr, rn, col, cn).is_some() {
                    cr += 1;
                }
                cr = cr.min(cap - rn);
                g.place(
                    i,
                    Area {
                        col,
                        cols: cn,
                        row: cr,
                        rows: rn,
                    },
                );
            }
            (Resolved::Auto(cn), Resolved::Auto(rn)) => {
                if dense {
                    cr = 0;
                    cc = 0;
                }
                loop {
                    let mut col = cc;
                    let mut found = None;
                    while col + cn <= g.col_count {
                        match g.occ.conflict(cr, rn, col, cn) {
                            Some(next) => col = next,
                            None => {
                                found = Some(col);
                                break;
                            }
                        }
                    }
                    if let Some(col) = found {
                        cc = col;
                        g.place(
                            i,
                            Area {
                                col,
                                cols: cn,
                                row: cr,
                                rows: rn,
                            },
                        );
                        break;
                    }
                    cr += 1;
                    cc = 0;
                    if cr + rn > cap {
                        // The grid is full: the item goes to the last row (overlapping).
                        cr = cap - rn;
                        let cols = cn.min(g.col_count.max(1));
                        g.place(
                            i,
                            Area {
                                col: 0,
                                cols,
                                row: cr,
                                rows: rn,
                            },
                        );
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    (g.areas, (g.col_count, g.row_count))
}

/// The tracks of the implicit grid: `lead` implicit tracks, the explicit ones, then implicit
/// ones up to `total`. Implicit tracks cycle through `auto`; the cycle is anchored at the
/// explicit grid's edge on both sides (CSS Grid 1 §7.6).
fn track_list(
    explicit: &[TrackSize],
    auto: &[TrackSize],
    lead: usize,
    total: usize,
) -> Vec<TrackSize> {
    let auto_at = |i: usize| auto.get(i).copied().unwrap_or(TrackSize::AUTO);
    (0..total)
        .map(|i| {
            if i < lead {
                let k = lead - i;
                if auto.is_empty() {
                    TrackSize::AUTO
                } else {
                    auto_at((auto.len() - k % auto.len()) % auto.len())
                }
            } else if let Some(t) = explicit.get(i - lead) {
                *t
            } else if auto.is_empty() {
                TrackSize::AUTO
            } else {
                auto_at((i - lead - explicit.len()) % auto.len())
            }
        })
        .collect()
}

// ------------------------------------------------------------------------------- explicit grid

/// Most line names the explicit grid of one axis keeps after `repeat()` expansion.
pub(crate) const MAX_EXPANDED_LINE_NAMES: usize = 10_000;

/// The explicit grid of one axis: its tracks, its lines and the repeated tracks that collapse
/// when empty (`auto-fit`).
pub(crate) struct AxisTemplate {
    pub tracks: Vec<TrackSize>,
    pub lines: AxisLines,
    /// Track indices (in the explicit grid) of the `auto-fit` repetitions.
    pub fit: Option<Range<usize>>,
}

/// The size an auto repeat counts for (§7.2.3.2): the maximum if it is definite, else the
/// minimum; `avail` resolves percentages.
fn repeat_size(t: &TrackSize, avail: f32) -> f64 {
    let breadth = |b: TrackBreadth| match b {
        TrackBreadth::Length(lp) => Some(f64::from(resolve_lp(lp, avail))),
        _ => None,
    };
    breadth(t.max).or(breadth(t.min)).unwrap_or(0.0).max(0.0)
}

/// §7.2.3.2: the number of repetitions of an auto repeat that fit in `avail` (1 when the size
/// is indefinite or even one repetition overflows), at most what the track cap allows.
fn repeat_count(
    tracks: &[TrackSize],
    extra: &TemplateExtra,
    avail: Option<f32>,
    gap: f32,
) -> usize {
    let Some(rep) = &extra.repeat else { return 1 };
    let len = rep.tracks.len().max(1);
    let room = (MAX_GRID_TEMPLATE_TRACKS.saturating_sub(tracks.len()) / len).max(1);
    let Some(avail) = avail.filter(|a| a.is_finite()) else {
        return 1;
    };
    let gap = f64::from(gap);
    let fixed: f64 = tracks.iter().map(|t| repeat_size(t, avail)).sum();
    let each: f64 = rep.tracks.iter().map(|t| repeat_size(t, avail)).sum();
    let outer = tracks.len() as f64;
    let num = f64::from(avail) - fixed - (outer - 1.0) * gap;
    let den = each + len as f64 * gap;
    if den <= 1e-6 {
        return room;
    }
    let k = (num / den).floor();
    if k.is_nan() || k < 1.0 {
        1
    } else {
        (k.min(room as f64) as usize).max(1)
    }
}

/// Builds the explicit grid of one axis from the template (`tracks` and `extra`), the areas
/// (`area_tracks` tracks, and the lines of the named areas) and the size the repeat fills.
#[inline(never)]
pub(crate) fn axis_template(
    template: &[TrackSize],
    extra: Option<&TemplateExtra>,
    areas: Option<(&GridTemplateAreas, bool)>,
    avail: Option<f32>,
    gap: f32,
) -> AxisTemplate {
    let mut names: Vec<(usize, Arc<str>)> = Vec::new();
    let (tracks, fit) = match extra {
        Some(extra) => {
            let k = repeat_count(template, extra, avail, gap);
            let (at, len) = extra
                .repeat
                .as_ref()
                .map_or((0, 0), |r| (r.at, r.tracks.len()));
            let added = len * k;
            for (line, name, after) in &extra.names {
                if names.len() >= MAX_EXPANDED_LINE_NAMES {
                    break;
                }
                let moved = extra.repeat.is_some() && (*line > at || (*line == at && *after));
                names.push((if moved { line + added } else { *line }, name.clone()));
            }
            let mut tracks = Vec::with_capacity(template.len() + added);
            tracks.extend_from_slice(&template[..at.min(template.len())]);
            let mut fit = None;
            if let Some(rep) = &extra.repeat {
                for j in 0..k {
                    tracks.extend_from_slice(&rep.tracks);
                    for (line, name) in &rep.names {
                        if names.len() < MAX_EXPANDED_LINE_NAMES {
                            names.push((at + j * len + line, name.clone()));
                        }
                    }
                }
                if rep.fit {
                    fit = Some(at..at + added);
                }
            }
            tracks.extend_from_slice(&template[at.min(template.len())..]);
            (tracks, fit)
        }
        None => (template.to_vec(), None),
    };
    let area_tracks = areas.map_or(0, |(a, columns)| if columns { a.cols } else { a.rows });
    let mut lines = AxisLines::new(tracks.len().max(area_tracks));
    for (line, name) in names {
        lines.add(name, line);
    }
    if let Some((a, columns)) = areas {
        for area in &a.areas {
            let (s, e) = if columns {
                (area.col_start, area.col_end)
            } else {
                (area.row_start, area.row_end)
            };
            lines.add(Arc::from(format!("{}-start", area.name)), s);
            lines.add(Arc::from(format!("{}-end", area.name)), e);
        }
    }
    AxisTemplate { tracks, lines, fit }
}

/// §7.2.3.2: removes the tracks of `fit` (explicit indices) that no item occupies, and moves
/// the items behind them up. Their gutters go with them.
#[inline(never)]
fn collapse_tracks(
    areas: &mut [Area],
    defs: &mut Vec<TrackSize>,
    total: &mut usize,
    lead: usize,
    fit: &Range<usize>,
    columns: bool,
) {
    let (start, end) = ((lead + fit.start).min(*total), (lead + fit.end).min(*total));
    if start >= end {
        return;
    }
    // Difference array of the occupied tracks of the range.
    let mut diff = vec![0i32; end - start + 1];
    for a in areas.iter() {
        let (s, n) = if columns {
            (a.col, a.cols)
        } else {
            (a.row, a.rows)
        };
        let (s, e) = (s.max(start), (s + n).min(end));
        if s < e {
            diff[s - start] += 1;
            diff[e - start] -= 1;
        }
    }
    let mut at = 0;
    let mut collapsed_before = vec![0usize; end - start + 1];
    for i in 0..end - start {
        at += diff[i];
        collapsed_before[i + 1] = collapsed_before[i] + usize::from(at == 0);
    }
    let removed = collapsed_before[end - start];
    if removed == 0 {
        return;
    }
    let shift = |i: usize| -> usize {
        if i <= start {
            0
        } else {
            collapsed_before[(i - start).min(end - start)]
        }
    };
    for a in areas.iter_mut() {
        let field = if columns { &mut a.col } else { &mut a.row };
        *field -= shift(*field);
    }
    let mut keep = Vec::with_capacity(defs.len() - removed);
    for (i, d) in defs.iter().enumerate() {
        let gone =
            i >= start && i < end && collapsed_before[i - start + 1] > collapsed_before[i - start];
        if !gone {
            keep.push(*d);
        }
    }
    *defs = keep;
    *total -= removed;
}

/// Box Alignment 3 §5.2: how free space is distributed between the tracks.
#[derive(Copy, Clone, PartialEq)]
enum Distribute {
    Start,
    End,
    Center,
    Between,
    Around,
    Evenly,
}

fn distribute_of_justify(j: JustifyContent) -> Distribute {
    match j {
        JustifyContent::Normal
        | JustifyContent::Stretch
        | JustifyContent::FlexStart
        | JustifyContent::Start => Distribute::Start,
        JustifyContent::FlexEnd | JustifyContent::End => Distribute::End,
        JustifyContent::Center => Distribute::Center,
        JustifyContent::SpaceBetween => Distribute::Between,
        JustifyContent::SpaceAround => Distribute::Around,
        JustifyContent::SpaceEvenly => Distribute::Evenly,
    }
}

fn distribute_of_align(a: AlignContent) -> Distribute {
    match a {
        AlignContent::Stretch | AlignContent::FlexStart | AlignContent::Start => Distribute::Start,
        AlignContent::FlexEnd | AlignContent::End => Distribute::End,
        AlignContent::Center => Distribute::Center,
        AlignContent::SpaceBetween => Distribute::Between,
        AlignContent::SpaceAround => Distribute::Around,
        AlignContent::SpaceEvenly => Distribute::Evenly,
    }
}

/// The offset of the first track and the space added to every gap for `free` px of free space
/// over `n` tracks. The `space-*` values fall back to `start` when the space is not positive
/// (`space-between` with one track), `center` and `end` overflow on the start side.
fn distribute_free(d: Distribute, free: f32, n: usize) -> (f32, f32) {
    if n == 0 || !free.is_finite() {
        return (0.0, 0.0);
    }
    let nf = n as f32;
    match d {
        Distribute::Start => (0.0, 0.0),
        Distribute::End => (free, 0.0),
        Distribute::Center => (free / 2.0, 0.0),
        Distribute::Between if free > 0.0 && n > 1 => (0.0, free / (nf - 1.0)),
        Distribute::Around if free > 0.0 => (free / nf / 2.0, free / nf),
        Distribute::Evenly if free > 0.0 => (free / (nf + 1.0), free / (nf + 1.0)),
        _ => (0.0, 0.0),
    }
}

/// The offsets of the tracks with `justify-content` / `align-content` applied: `free` is the
/// container's size minus the tracks and gaps.
fn distributed_offsets(sizes: &[f32], gap: f32, d: Distribute, container: f32) -> Vec<f32> {
    let (_, total) = offsets(sizes, gap);
    let (lead, between) = distribute_free(d, container - total, sizes.len());
    let (mut pos, _) = offsets(sizes, gap + between);
    for p in &mut pos {
        *p = finite(*p + lead);
    }
    pos
}

// ---------------------------------------------------------------------------------- track sizing

/// A track sizing function (§7.2).
#[derive(Copy, Clone, Debug, PartialEq)]
enum Fun {
    Fixed(f32),
    Auto,
    MinContent,
    MaxContent,
    Flex(f32),
}

impl Fun {
    fn intrinsic(self) -> bool {
        matches!(self, Fun::Auto | Fun::MinContent | Fun::MaxContent)
    }
}

/// A track while it is sized: its sizing functions, base size and growth limit (infinite until
/// decided).
#[derive(Copy, Clone, Debug)]
struct Trk {
    min: Fun,
    max: Fun,
    base: f32,
    limit: f32,
}

impl Trk {
    fn flexible(&self) -> Option<f32> {
        match self.max {
            Fun::Flex(f) => Some(f),
            _ => None,
        }
    }
}

/// An item's contributions along one axis (margin box sizes, px).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub(crate) struct Contrib {
    pub min_content: f32,
    pub max_content: f32,
    /// The minimum contribution when the automatic minimum size applies.
    pub minimum_auto: f32,
    /// The minimum contribution otherwise (`min-*` value, or 0 content for a clipping item).
    pub minimum_other: f32,
    /// `min-*` is `auto` and the item does not clip: the automatic minimum size may apply.
    pub auto_min: bool,
}

/// An item as the sizing sees it: the tracks it spans and its contributions.
#[derive(Copy, Clone, Debug)]
pub(crate) struct SItem {
    pub start: usize,
    pub span: usize,
    pub c: Contrib,
}

/// What the tracks are sized to (§11.1).
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Space {
    Definite(f32),
    MinContent,
    MaxContent,
}

fn fun_of(b: TrackBreadth, avail: Option<f32>, percent_auto: &mut bool, min: bool) -> Fun {
    match b {
        TrackBreadth::Length(LengthPercentage::Px(p)) => Fun::Fixed(non_negative(p)),
        TrackBreadth::Length(lp) => match avail {
            Some(a) => Fun::Fixed(resolve_lp(lp, a)),
            None => {
                *percent_auto = true;
                Fun::Auto
            }
        },
        TrackBreadth::Fr(f) if !min => Fun::Flex(non_negative(f)),
        TrackBreadth::Fr(_) | TrackBreadth::Auto => Fun::Auto,
        TrackBreadth::MinContent => Fun::MinContent,
        TrackBreadth::MaxContent => Fun::MaxContent,
    }
}

/// §11.4: the initial base sizes and growth limits. The flag says whether a percentage met an
/// indefinite size and was treated as `auto`.
fn init_tracks(defs: &[TrackSize], avail: Option<f32>) -> (Vec<Trk>, bool) {
    let mut percent_auto = false;
    let tracks = defs
        .iter()
        .map(|d| {
            let min = fun_of(d.min, avail, &mut percent_auto, true);
            let max = fun_of(d.max, avail, &mut percent_auto, false);
            let base = if let Fun::Fixed(v) = min { v } else { 0.0 };
            let limit = if let Fun::Fixed(v) = max {
                v.max(base)
            } else {
                f32::INFINITY
            };
            Trk {
                min,
                max,
                base,
                limit,
            }
        })
        .collect();
    (tracks, percent_auto)
}

/// The minimum contribution of `it` (§6.6): the automatic minimum size only for an item that
/// spans an `auto`-minimum track and, when it spans several tracks, no flexible one.
fn minimum(tracks: &[Trk], it: &SItem) -> f32 {
    let sp = &tracks[it.start..it.start + it.span];
    let applies = it.c.auto_min
        && sp.iter().any(|t| t.min == Fun::Auto)
        && (it.span == 1 || !sp.iter().any(|t| t.flexible().is_some()));
    if applies {
        it.c.minimum_auto
    } else {
        it.c.minimum_other
    }
}

/// Splits `space` equally over the `eligible` tracks, none getting more than its cap (the
/// water-filling of §11.5.1 "distribute space up to limits").
fn distribute_equal(caps: &[f32], eligible: &[bool], space: f32) -> Vec<f32> {
    let mut out = vec![0.0f32; caps.len()];
    let mut idx: Vec<usize> = (0..caps.len()).filter(|&i| eligible[i]).collect();
    idx.sort_by(|&a, &b| caps[a].total_cmp(&caps[b]));
    let mut remaining = space;
    for (pos, &i) in idx.iter().enumerate() {
        let share = remaining / (idx.len() - pos) as f32;
        if caps[i] <= share {
            out[i] = caps[i];
            remaining -= caps[i];
        } else {
            for &j in &idx[pos..] {
                out[j] = share;
            }
            break;
        }
    }
    out
}

#[derive(Copy, Clone, PartialEq)]
enum Target {
    Base,
    Limit,
}

#[derive(Copy, Clone, PartialEq)]
enum Which {
    Minimum,
    MinContent,
    MaxContent,
}

/// One distribution step of §11.5 for the items `group` (all of one span): which tracks are
/// affected, what they distribute to and which contribution counts.
#[derive(Copy, Clone)]
struct Phase {
    target: Target,
    which: Which,
    affected: fn(&Trk) -> bool,
    /// Spanning flexible tracks: only these tracks are affected, in proportion to their factors.
    weighted: bool,
}

/// The tracks that take space beyond the growth limits (§11.5.1 step 3).
fn secondary(t: &Trk, which: Which) -> bool {
    match which {
        Which::Minimum => t.max.intrinsic(),
        Which::MinContent => t.max == Fun::MinContent,
        Which::MaxContent => t.max == Fun::MaxContent,
    }
}

#[inline(never)]
fn run_phase(
    tracks: &mut [Trk],
    items: &[SItem],
    group: &[usize],
    gap: f32,
    ph: Phase,
    planned: &mut [f32],
    work: &mut usize,
) {
    for &i in group {
        let it = &items[i];
        if *work > MAX_GRID_WORK {
            break;
        }
        *work += it.span;
        let range = it.start..it.start + it.span;
        let sp = &tracks[range.clone()];
        let contribution = match ph.which {
            Which::Minimum => minimum(tracks, it),
            Which::MinContent => it.c.min_content,
            Which::MaxContent => it.c.max_content,
        };
        let size_of = |t: &Trk| match ph.target {
            Target::Base => t.base,
            Target::Limit if t.limit.is_finite() => t.limit,
            Target::Limit => t.base,
        };
        let sum: f32 = sp.iter().map(size_of).sum::<f32>() + gap * (it.span - 1) as f32;
        let extra = contribution - sum;
        if extra.is_nan() || extra <= 0.0 || !extra.is_finite() {
            continue;
        }
        let eligible: Vec<bool> = sp.iter().map(|t| (ph.affected)(t)).collect();
        let count = eligible.iter().filter(|e| **e).count();
        if count == 0 {
            continue;
        }
        let inc: Vec<f32> = if ph.weighted {
            let total: f32 = sp
                .iter()
                .zip(&eligible)
                .filter(|(_, e)| **e)
                .map(|(t, _)| t.flexible().unwrap_or(0.0))
                .sum();
            sp.iter()
                .zip(&eligible)
                .map(|(t, e)| match (e, total > 0.0) {
                    (true, true) => extra * t.flexible().unwrap_or(0.0) / total,
                    (true, false) => extra / count as f32,
                    _ => 0.0,
                })
                .collect()
        } else {
            let caps: Vec<f32> = sp
                .iter()
                .map(|t| match ph.target {
                    Target::Base => (t.limit - t.base).max(0.0),
                    Target::Limit => f32::INFINITY,
                })
                .collect();
            let mut inc = distribute_equal(&caps, &eligible, extra);
            let rest = extra - inc.iter().sum::<f32>();
            if rest > 1e-4 {
                // Space beyond the limits: to the tracks with a matching intrinsic maximum, or
                // else to every affected track.
                let pick: Vec<bool> = sp
                    .iter()
                    .zip(&eligible)
                    .map(|(t, e)| *e && secondary(t, ph.which))
                    .collect();
                let pick = if pick.iter().any(|p| *p) {
                    pick
                } else {
                    eligible.clone()
                };
                let k = pick.iter().filter(|p| **p).count() as f32;
                for (v, p) in inc.iter_mut().zip(&pick) {
                    if *p {
                        *v += rest / k;
                    }
                }
            }
            inc
        };
        for (off, v) in inc.iter().enumerate() {
            let slot = &mut planned[it.start + off];
            *slot = slot.max(*v);
        }
    }
    for &i in group {
        let it = &items[i];
        for t in it.start..it.start + it.span {
            let p = std::mem::take(&mut planned[t]);
            if p > 0.0 {
                let tr = &mut tracks[t];
                match ph.target {
                    Target::Base => tr.base = finite(tr.base + p),
                    Target::Limit => {
                        let from = if tr.limit.is_finite() {
                            tr.limit
                        } else {
                            tr.base
                        };
                        tr.limit = finite(from + p);
                    }
                }
            }
        }
    }
}

/// §11.5: base sizes and growth limits from the items.
#[inline(never)]
fn resolve_intrinsic(
    tracks: &mut [Trk],
    items: &[SItem],
    gap: f32,
    space: Space,
    work: &mut usize,
) {
    let n = tracks.len();
    // Step 2: items that span one track.
    let mut min_acc = vec![0.0f32; n];
    let mut max_acc = vec![0.0f32; n];
    for it in items.iter().filter(|i| i.span == 1) {
        let t = &tracks[it.start];
        let m = match t.min {
            Fun::Auto => minimum(tracks, it),
            Fun::MinContent => it.c.min_content,
            Fun::MaxContent => it.c.max_content,
            _ => 0.0,
        };
        let x = match t.max {
            Fun::MinContent => it.c.min_content,
            Fun::Auto | Fun::MaxContent => it.c.max_content,
            _ => 0.0,
        };
        min_acc[it.start] = min_acc[it.start].max(m);
        max_acc[it.start] = max_acc[it.start].max(x);
    }
    for (i, t) in tracks.iter_mut().enumerate() {
        if t.min.intrinsic() {
            t.base = finite(t.base.max(min_acc[i]));
        }
        if matches!(t.max, Fun::Auto | Fun::MinContent | Fun::MaxContent) {
            t.limit = finite(max_acc[i]);
        }
        t.limit = t.limit.max(t.base);
    }
    // Step 3: items that span several tracks, by increasing span; those that cross a flexible
    // track last, all together.
    let mut planned = vec![0.0f32; n];
    let mut order: Vec<usize> = (0..items.len()).filter(|&i| items[i].span > 1).collect();
    order.sort_by_key(|&i| items[i].span);
    let crosses_flex = |it: &SItem| {
        tracks[it.start..it.start + it.span]
            .iter()
            .any(|t| t.flexible().is_some())
    };
    let (flex_items, plain): (Vec<usize>, Vec<usize>) =
        order.iter().partition(|&&i| crosses_flex(&items[i]));
    let max_content = space == Space::MaxContent;
    let mut at = 0;
    while at < plain.len() {
        let span = items[plain[at]].span;
        let end = at
            + plain[at..]
                .iter()
                .take_while(|&&i| items[i].span == span)
                .count();
        let group = &plain[at..end];
        at = end;
        let phases = [
            Phase {
                target: Target::Base,
                which: Which::Minimum,
                affected: |t| t.min.intrinsic(),
                weighted: false,
            },
            Phase {
                target: Target::Base,
                which: Which::MinContent,
                affected: |t| matches!(t.min, Fun::MinContent | Fun::MaxContent),
                weighted: false,
            },
            Phase {
                target: Target::Base,
                which: Which::MaxContent,
                affected: |t| matches!(t.min, Fun::Auto | Fun::MaxContent),
                weighted: false,
            },
            Phase {
                target: Target::Limit,
                which: Which::MinContent,
                affected: |t| t.max.intrinsic(),
                weighted: false,
            },
            Phase {
                target: Target::Limit,
                which: Which::MaxContent,
                affected: |t| matches!(t.max, Fun::Auto | Fun::MaxContent),
                weighted: false,
            },
        ];
        for (k, ph) in phases.iter().enumerate() {
            if k == 2 && !max_content {
                continue;
            }
            if k == 3 {
                // A growth limit below its base size follows the base size.
                for t in tracks.iter_mut() {
                    t.limit = t.limit.max(t.base);
                }
            }
            run_phase(tracks, items, group, gap, *ph, &mut planned, work);
        }
    }
    // Step 4: items that cross a flexible track raise the flexible tracks only.
    for ph in [
        Phase {
            target: Target::Base,
            which: Which::Minimum,
            affected: |t| t.flexible().is_some() && t.min.intrinsic(),
            weighted: true,
        },
        Phase {
            target: Target::Base,
            which: Which::MinContent,
            affected: |t| {
                t.flexible().is_some() && matches!(t.min, Fun::MinContent | Fun::MaxContent)
            },
            weighted: true,
        },
    ] {
        run_phase(tracks, items, &flex_items, gap, ph, &mut planned, work);
    }
    // Step 5: what is still unlimited stops at its base size.
    for t in tracks.iter_mut() {
        if !t.limit.is_finite() || t.limit < t.base {
            t.limit = t.base;
        }
    }
}

/// §11.7.1: the size of an `fr` that makes the flexible tracks of `range` fill `space`.
fn find_fr(tracks: &[Trk], range: Range<usize>, space: f32, work: &mut usize) -> f32 {
    let mut flexible: Vec<usize> = range
        .clone()
        .filter(|&i| tracks[i].flexible().is_some())
        .collect();
    let mut inflexible: f32 = range
        .filter(|&i| tracks[i].flexible().is_none())
        .map(|i| tracks[i].base)
        .sum();
    loop {
        if flexible.is_empty() {
            return 0.0;
        }
        *work += flexible.len();
        let sum: f32 = flexible
            .iter()
            .map(|&i| tracks[i].flexible().unwrap_or(0.0))
            .sum::<f32>()
            .max(1.0);
        let hypothetical = (space - inflexible) / sum;
        if *work > MAX_GRID_WORK {
            return non_negative(hypothetical);
        }
        let before = flexible.len();
        flexible.retain(|&i| {
            let t = &tracks[i];
            if hypothetical * t.flexible().unwrap_or(0.0) < t.base {
                inflexible += t.base;
                false
            } else {
                true
            }
        });
        if flexible.len() == before {
            return non_negative(hypothetical);
        }
    }
}

/// §11.6 to §11.8: maximizes, expands flexible tracks and stretches `auto` tracks.
#[inline(never)]
fn finish_tracks(
    tracks: &mut [Trk],
    items: &[SItem],
    gap: f32,
    space: Space,
    stretch: bool,
    work: &mut usize,
) {
    let gaps = gap * tracks.len().saturating_sub(1) as f32;
    let base_sum = |tracks: &[Trk]| -> f32 { tracks.iter().map(|t| t.base).sum() };
    // §11.6 Maximize tracks.
    match space {
        Space::Definite(a) => {
            let free = a - base_sum(tracks) - gaps;
            if free > 0.0 {
                let caps: Vec<f32> = tracks.iter().map(|t| (t.limit - t.base).max(0.0)).collect();
                let all = vec![true; tracks.len()];
                let inc = distribute_equal(&caps, &all, free);
                for (t, v) in tracks.iter_mut().zip(inc) {
                    t.base = finite(t.base + v);
                }
            }
        }
        Space::MaxContent => {
            for t in tracks.iter_mut() {
                t.base = t.base.max(t.limit);
            }
        }
        Space::MinContent => {}
    }
    // §11.7 Expand flexible tracks.
    if tracks.iter().any(|t| t.flexible().is_some()) {
        let fraction = match space {
            Space::MinContent => 0.0,
            Space::Definite(a) => find_fr(tracks, 0..tracks.len(), a - gaps, work),
            Space::MaxContent => {
                let mut f = 0.0f32;
                for t in tracks.iter() {
                    if let Some(factor) = t.flexible() {
                        f = f.max(if factor > 1.0 {
                            t.base / factor
                        } else {
                            t.base
                        });
                    }
                }
                for it in items {
                    let range = it.start..it.start + it.span;
                    if tracks[range.clone()].iter().any(|t| t.flexible().is_some()) {
                        let inner_gaps = gap * (it.span - 1) as f32;
                        f = f.max(find_fr(tracks, range, it.c.max_content - inner_gaps, work));
                    }
                }
                f
            }
        };
        for t in tracks.iter_mut() {
            if let Some(factor) = t.flexible() {
                t.base = finite(t.base.max(fraction * factor));
            }
        }
    }
    // §11.8 Stretch auto tracks.
    if let (true, Space::Definite(a)) = (stretch, space) {
        let free = a - base_sum(tracks) - gaps;
        let autos = tracks.iter().filter(|t| t.max == Fun::Auto).count();
        if free > 0.0 && autos > 0 {
            let share = free / autos as f32;
            for t in tracks.iter_mut().filter(|t| t.max == Fun::Auto) {
                t.base = finite(t.base + share);
            }
        }
    }
}

/// The sizes of the tracks `defs` for `items` (§11). The flag says whether a percentage was
/// treated as `auto` because `space` is not definite.
#[inline(never)]
pub(crate) fn size_tracks(
    defs: &[TrackSize],
    items: &[SItem],
    gap: f32,
    space: Space,
    stretch: bool,
    work: &mut usize,
) -> (Vec<f32>, bool) {
    let avail = match space {
        Space::Definite(a) => Some(a),
        _ => None,
    };
    let (mut tracks, percent_auto) = init_tracks(defs, avail);
    resolve_intrinsic(&mut tracks, items, gap, space, work);
    finish_tracks(&mut tracks, items, gap, space, stretch, work);
    (
        tracks.iter().map(|t| non_negative(t.base)).collect(),
        percent_auto,
    )
}

/// Offsets of the tracks from the start of the first one, and the total size.
fn offsets(sizes: &[f32], gap: f32) -> (Vec<f32>, f32) {
    let mut at = 0.0f32;
    let mut out = Vec::with_capacity(sizes.len());
    for s in sizes {
        out.push(finite(at));
        at = finite(at + s + gap);
    }
    let total = if sizes.is_empty() { 0.0 } else { at - gap };
    (out, non_negative(total))
}

/// The offset and size of the area covering tracks `start..start + span`.
fn extent(sizes: &[f32], pos: &[f32], start: usize, span: usize) -> (f32, f32) {
    let last = (start + span)
        .saturating_sub(1)
        .min(sizes.len().saturating_sub(1));
    let first = start.min(last);
    match (pos.get(first), pos.get(last), sizes.get(last)) {
        (Some(p), Some(q), Some(s)) => (*p, non_negative(q + s - p)),
        _ => (0.0, 0.0),
    }
}

// ----------------------------------------------------------------------------------------- items

/// The contributions of a box to the column sizing, from its content widths (`edges` and the
/// margins are added).
fn column_contribution(st: &ComputedStyle, intr: Intrinsic, ph: f32, margins: f32) -> Contrib {
    let edges = ph + margins;
    let definite = content_size(st.width, None, ph, st.box_sizing);
    let (lo, hi) = size_limits(st, st.min_width, st.max_width, None, ph);
    let clamp = |v: f32| clamp_size(v, (lo, hi));
    let min_auto = matches!(st.min_width, LengthPercentageAuto::Auto);
    let clips = st.overflow_x.clips() || st.overflow_y.clips();
    let minimum_other = finite(if min_auto { 0.0 } else { lo } + edges);
    let auto_min = min_auto && !clips;
    let automatic = definite.map_or(intr.min, |w| w.min(intr.min)).min(hi);
    Contrib {
        min_content: finite(clamp(definite.unwrap_or(intr.min)) + edges),
        max_content: finite(clamp(definite.unwrap_or(intr.max)) + edges),
        minimum_auto: if auto_min {
            finite(non_negative(automatic) + edges)
        } else {
            minimum_other
        },
        minimum_other,
        auto_min,
    }
}

/// The contributions of a laid-out box to the row sizing: its natural content height.
fn row_contribution(st: &ComputedStyle, natural: f32, pv: f32, margins: f32) -> Contrib {
    let edges = pv + margins;
    let outer = finite(non_negative(natural) + edges);
    let (lo, _) = size_limits(st, st.min_height, st.max_height, None, pv);
    let min_auto = matches!(st.min_height, LengthPercentageAuto::Auto);
    let clips = st.overflow_x.clips() || st.overflow_y.clips();
    let minimum_other = finite(if min_auto { 0.0 } else { lo } + edges);
    let auto_min = min_auto && !clips;
    Contrib {
        min_content: outer,
        max_content: outer,
        minimum_auto: if auto_min { outer } else { minimum_other },
        minimum_other,
        auto_min,
    }
}

/// A grid item while the container is laid out.
struct GItem<'b> {
    node: &'b BoxNode,
    area: Area,
    /// Margins (top, right, bottom, left); `None` is `auto`.
    margins: [Option<f32>; 4],
    ph: f32,
    pv: f32,
    intr: Intrinsic,
    col: Contrib,
    row: Contrib,
    justify: AlignItems,
    align: AlignItems,
    /// Used content width.
    width: f32,
    /// A percentage `height` / `min-height` / `max-height`: it needs its area's height.
    pct_height: bool,
    /// The baseline offset from the top of the margin box when the item takes part in its start
    /// row's first-baseline sharing group, and the shift (from the area's top) that lines it up.
    base: Option<f32>,
    shift: f32,
    /// Content height of the item's layout at its used width with an auto height.
    natural: f32,
    /// That layout, unless it was measured earlier in the pass (see
    /// [`BlockLayout::measure_auto`]).
    measured: Option<Box<Measured<'b>>>,
}

impl GItem<'_> {
    fn margin_sum(&self, a: usize, b: usize) -> f32 {
        self.margins[a].unwrap_or(0.0) + self.margins[b].unwrap_or(0.0)
    }
}

fn is_pct(v: LengthPercentageAuto) -> bool {
    matches!(
        v,
        LengthPercentageAuto::Percent(_) | LengthPercentageAuto::Calc(_)
    )
}

/// §6: where an item goes along one axis of its area: (offset of the margin box, start margin,
/// end margin) for `free` px left in the area. Auto margins take the free space (none when it
/// is negative); alignment is then ignored.
fn align_axis(a: AlignItems, free: f32, start: Option<f32>, end: Option<f32>) -> (f32, f32, f32) {
    let autos = usize::from(start.is_none()) + usize::from(end.is_none());
    if autos > 0 {
        let share = if free > 0.0 { free / autos as f32 } else { 0.0 };
        (0.0, start.unwrap_or(share), end.unwrap_or(share))
    } else {
        let offset = match a {
            AlignItems::Center => free / 2.0,
            AlignItems::End | AlignItems::FlexEnd => free,
            _ => 0.0,
        };
        (finite(offset), start.unwrap_or(0.0), end.unwrap_or(0.0))
    }
}

/// The used content width of an item in an area `area_w` wide (§6.2, CSS Box Alignment).
fn used_width(it: &GItem, area_w: f32) -> f32 {
    let st = &it.node.style;
    let limits = size_limits(st, st.min_width, st.max_width, Some(area_w), it.ph);
    let w = match content_size(st.width, Some(area_w), it.ph, st.box_sizing) {
        Some(w) => w,
        None => {
            let avail = non_negative(area_w - it.ph - it.margin_sum(1, 3));
            let auto_margin = it.margins[1].is_none() || it.margins[3].is_none();
            if it.justify == AlignItems::Stretch && !auto_margin {
                avail
            } else {
                it.intr.min.max(avail).min(it.intr.max)
            }
        }
    };
    clamp_size(w, limits)
}

/// The forced content height of a stretched item in an area `area_h` tall, if it is stretched.
fn stretched_height(it: &GItem, area_h: f32) -> Option<f32> {
    let st = &it.node.style;
    let stretched = it.align == AlignItems::Stretch
        && matches!(st.height, LengthPercentageAuto::Auto)
        && it.margins[0].is_some()
        && it.margins[2].is_some();
    stretched.then(|| {
        let limits = size_limits(st, st.min_height, st.max_height, Some(area_h), it.pv);
        clamp_size(area_h - it.margin_sum(0, 2) - it.pv, limits)
    })
}

/// How the container's tracks stretch: `normal` and `stretch` stretch `auto` tracks.
fn stretches_columns(cs: &ComputedStyle) -> bool {
    matches!(
        cs.justify_content,
        JustifyContent::Normal | JustifyContent::Stretch
    )
}

fn stretches_rows(cs: &ComputedStyle) -> bool {
    cs.align_content == AlignContent::Stretch
}

/// The explicit grids of both axes of a grid container (`col_avail` / `row_avail` are the sizes
/// that auto repeats fill, when definite).
fn grid_templates(
    cs: &ComputedStyle,
    col_avail: Option<f32>,
    row_avail: Option<f32>,
    col_gap: f32,
    row_gap: f32,
) -> (AxisTemplate, AxisTemplate) {
    let areas = cs.grid_template_areas.as_deref();
    (
        axis_template(
            &cs.grid_template_columns,
            cs.grid_columns_extra.as_deref(),
            areas.map(|a| (a, true)),
            col_avail,
            col_gap,
        ),
        axis_template(
            &cs.grid_template_rows,
            cs.grid_rows_extra.as_deref(),
            areas.map(|a| (a, false)),
            row_avail,
            row_gap,
        ),
    )
}

fn sizing_items(items: impl Iterator<Item = (Area, Contrib)>, columns: bool) -> Vec<SItem> {
    items
        .map(|(a, c)| SItem {
            start: if columns { a.col } else { a.row },
            span: if columns { a.cols } else { a.rows }.max(1),
            c,
        })
        .collect()
}

impl<T: TextSystem> BlockLayout<'_, T> {
    /// Lays out the grid items `boxes` of `container` in `area` (see the module documentation).
    ///
    /// Kept small on purpose, like [`Self::layout_flex`]: only this frame, the measuring and
    /// final passes and the block layout stay on the stack while an item is laid out; the work
    /// between layouts is done by leaf functions.
    #[inline(never)]
    pub(crate) fn layout_grid<'b>(
        &self,
        container: &'b BoxNode,
        boxes: &'b [BoxNode],
        area: FlexArea,
    ) -> FlexOutput<'b> {
        let cs = &container.style;
        let cbw = area.width;
        let mut ordered: Vec<&'b BoxNode> = boxes.iter().collect();
        ordered.sort_by_key(|b| b.style.order);
        let col_gap = gap_px(cs.column_gap, Some(cbw));
        let row_gap = gap_px(cs.row_gap, area.height);
        // The size an auto repeat of the rows fills: the height, else the max height (floored
        // by the min height), else a definite min height.
        let row_avail = area
            .height
            .map(non_negative)
            .or(area
                .max_height
                .map(|m| non_negative(m).max(area.min_height)))
            .or((area.min_height > 0.0).then_some(area.min_height));
        let (col_t, row_t) = grid_templates(cs, Some(cbw), row_avail, col_gap, row_gap);
        let (plan, col_defs, row_defs) = {
            let styles: Vec<&ComputedStyle> = ordered.iter().map(|b| &*b.style).collect();
            self.grid_plan(cs, &styles, &col_t, &row_t)
        };
        let mut work = 0usize;

        let mut items = self.grid_prepare_items(&ordered, &plan, cs, cbw);
        let col_items = sizing_items(items.iter().map(|i| (i.area, i.col)), true);
        let (col_sizes, _) = size_tracks(
            &col_defs,
            &col_items,
            col_gap,
            Space::Definite(cbw),
            stretches_columns(cs),
            &mut work,
        );
        let col_pos = distributed_offsets(
            &col_sizes,
            col_gap,
            distribute_of_justify(cs.justify_content),
            cbw,
        );
        self.grid_measure_items(&mut items, &col_sizes, &col_pos);

        let row_items = sizing_items(items.iter().map(|i| (i.area, i.row)), false);
        let stretch_rows = stretches_rows(cs);
        let (row_sizes, height) = match area.height {
            Some(h) => {
                let h = non_negative(h);
                let (s, _) = size_tracks(
                    &row_defs,
                    &row_items,
                    row_gap,
                    Space::Definite(h),
                    stretch_rows,
                    &mut work,
                );
                (s, h)
            }
            None => {
                let (s, percent) = size_tracks(
                    &row_defs,
                    &row_items,
                    row_gap,
                    Space::MaxContent,
                    stretch_rows,
                    &mut work,
                );
                let (_, total) = offsets(&s, row_gap);
                let max = area.max_height.unwrap_or(f32::INFINITY);
                let h = total.min(max).max(area.min_height);
                if percent || h != total {
                    let (s, _) = size_tracks(
                        &row_defs,
                        &row_items,
                        row_gap,
                        Space::Definite(h),
                        stretch_rows,
                        &mut work,
                    );
                    (s, h)
                } else {
                    (s, h)
                }
            }
        };
        let row_pos = distributed_offsets(
            &row_sizes,
            row_gap,
            distribute_of_align(cs.align_content),
            height,
        );

        let child_cb = ContainingBlock {
            x: area.x,
            width: cbw,
            height: area.height,
        };
        let mut out = FlexOutput {
            children: Vec::with_capacity(items.len()),
            height: non_negative(height),
            first_baseline: None,
            abs: Vec::new(),
        };
        self.grid_place_pass(
            &mut items,
            &mut out,
            (&col_sizes, &col_pos),
            (&row_sizes, &row_pos),
            area,
            (child_cb, cs.direction == lode_css::Direction::Rtl),
        );
        out
    }

    /// Places the items, charging the tracks to the pass's budget ([`MAX_GRID_TRACK_BUDGET`]),
    /// and returns the placement with the track sizes of both axes (empty `auto-fit` repeats
    /// collapsed).
    #[inline(never)]
    fn grid_plan(
        &self,
        cs: &ComputedStyle,
        styles: &[&ComputedStyle],
        col_t: &AxisTemplate,
        row_t: &AxisTemplate,
    ) -> (Placement, Vec<TrackSize>, Vec<TrackSize>) {
        let budget = self.grid_track_budget.get();
        let cap = if budget == 0 {
            FALLBACK_TRACKS
        } else {
            MAX_GRID_TRACKS
        };
        let mut plan =
            place_items_capped(styles, &col_t.lines, &row_t.lines, cs.grid_auto_flow, cap);
        self.grid_track_budget
            .set(budget.saturating_sub(plan.columns + plan.rows));
        let mut col_defs = track_list(
            &col_t.tracks,
            &cs.grid_auto_columns,
            plan.lead_columns,
            plan.columns,
        );
        let mut row_defs = track_list(&row_t.tracks, &cs.grid_auto_rows, plan.lead_rows, plan.rows);
        if let Some(f) = &col_t.fit {
            collapse_tracks(
                &mut plan.areas,
                &mut col_defs,
                &mut plan.columns,
                plan.lead_columns,
                f,
                true,
            );
        }
        if let Some(f) = &row_t.fit {
            collapse_tracks(
                &mut plan.areas,
                &mut row_defs,
                &mut plan.rows,
                plan.lead_rows,
                f,
                false,
            );
        }
        (plan, col_defs, row_defs)
    }

    /// Resolves every item's margins, edges and column contributions. No layout.
    #[inline(never)]
    fn grid_prepare_items<'b>(
        &self,
        ordered: &[&'b BoxNode],
        plan: &Placement,
        cs: &ComputedStyle,
        cbw: f32,
    ) -> Vec<GItem<'b>> {
        ordered
            .iter()
            .zip(&plan.areas)
            .map(|(&node, &area)| self.grid_prepare_item(node, area, cs, cbw))
            .collect()
    }

    #[inline(never)]
    fn grid_prepare_item<'b>(
        &self,
        node: &'b BoxNode,
        area: Area,
        cs: &ComputedStyle,
        cbw: f32,
    ) -> GItem<'b> {
        let st = &node.style;
        let margins = [
            resolve_margin(st.margin.top, cbw),
            resolve_margin(st.margin.right, cbw),
            resolve_margin(st.margin.bottom, cbw),
            resolve_margin(st.margin.left, cbw),
        ];
        let ph = horizontal_edges(st, cbw);
        let pv = vertical_edges(st, cbw);
        let intr = self.content_intrinsic(node);
        let m = margins[1].unwrap_or(0.0) + margins[3].unwrap_or(0.0);
        GItem {
            node,
            area,
            margins,
            ph,
            pv,
            intr,
            col: column_contribution(st, intr, ph, m),
            row: Contrib::default(),
            justify: st.justify_self.unwrap_or(cs.justify_items),
            align: st.align_self.unwrap_or(cs.align_items),
            width: 0.0,
            pct_height: is_pct(st.height) || is_pct(st.min_height) || is_pct(st.max_height),
            base: None,
            shift: 0.0,
            natural: 0.0,
            measured: None,
        }
    }

    /// Lays every item out at its used width (auto height) and records its row contributions.
    #[inline(never)]
    fn grid_measure_items(&self, items: &mut [GItem<'_>], col_sizes: &[f32], col_pos: &[f32]) {
        for it in items.iter_mut() {
            let (_, area_w) = extent(col_sizes, col_pos, it.area.col, it.area.cols);
            it.width = used_width(it, area_w);
            let (size, m) = self.measure_auto(it.node, it.width, area_w, None);
            let natural = non_negative(size.height);
            it.natural = natural;
            it.row = row_contribution(&it.node.style, natural, it.pv, it.margin_sum(0, 2));
            // First-baseline sharing (Box Alignment 3 §9.3): an item with `align-self: baseline`
            // and no auto block margins joins the group of its start row. Without a baseline of
            // its own it uses the bottom of its border box (as flex items do).
            if it.align == AlignItems::Baseline
                && it.margins[0].is_some()
                && it.margins[2].is_some()
            {
                it.base = Some(
                    size.baseline
                        .map_or_else(|| finite(size.border_bottom), finite),
                );
            }
            it.measured = m;
        }
        // The largest baseline offset per start row; every member is shifted down to it, and its
        // row contribution grows by that shift so the row is tall enough (§11.5 "baseline-shared").
        let rows = items.iter().map(|i| i.area.row + 1).max().unwrap_or(0);
        let mut group = vec![0.0f32; rows];
        for it in items.iter() {
            if let Some(b) = it.base {
                group[it.area.row] = group[it.area.row].max(b);
            }
        }
        for it in items.iter_mut() {
            if let Some(b) = it.base {
                it.shift = non_negative(group[it.area.row] - b);
                it.row.min_content = finite(it.row.min_content + it.shift);
                it.row.max_content = finite(it.row.max_content + it.shift);
                it.row.minimum_auto = finite(it.row.minimum_auto + it.shift);
                it.row.minimum_other = finite(it.row.minimum_other + it.shift);
            }
        }
    }

    /// §6: aligns every item in its area, lays it out a final time and appends it.
    #[inline(never)]
    fn grid_place_pass<'b>(
        &self,
        items: &mut [GItem<'b>],
        out: &mut FlexOutput<'b>,
        (col_sizes, col_pos): (&[f32], &[f32]),
        (row_sizes, row_pos): (&[f32], &[f32]),
        area: FlexArea,
        (child_cb, rtl): (ContainingBlock, bool),
    ) {
        let mut first: Option<((usize, usize), f32)> = None;
        for it in items.iter_mut() {
            let (cx, aw) = extent(col_sizes, col_pos, it.area.col, it.area.cols);
            let (ry, ah) = extent(row_sizes, row_pos, it.area.row, it.area.rows);
            // Columns are laid out from the inline-start edge; in an `rtl` grid that is the
            // right one, so the item's start margin is its right margin and its place is
            // mirrored below.
            let (m_start, m_end) = if rtl {
                (it.margins[1], it.margins[3])
            } else {
                (it.margins[3], it.margins[1])
            };
            let (ox, ms, me) = align_axis(
                it.justify,
                aw - (it.width + it.ph + it.margin_sum(1, 3)),
                m_start,
                m_end,
            );
            let (ml, mr) = if rtl { (me, ms) } else { (ms, me) };
            let forced = stretched_height(it, ah);
            let content_h = forced.unwrap_or(it.natural);
            let (mut oy, mt, mb) = align_axis(
                it.align,
                ah - (content_h + it.pv + it.margin_sum(0, 2)),
                it.margins[0],
                it.margins[2],
            );
            if it.base.is_some() {
                oy = it.shift;
            }
            let mut m = self.grid_final_item(it, forced, aw, ah);
            let margin = crate::EdgeSizes {
                top: mt,
                right: mr,
                bottom: mb,
                left: ml,
            };
            let x = if rtl {
                let outer = it.width + it.ph + ml + mr;
                finite(area.x + area.width - (cx + ox + outer))
            } else {
                finite(area.x + cx + ox)
            };
            let y = finite(area.y + ry + oy);
            let old = m.layout.dimensions.margin;
            let (dx, dy) = (x + margin.left - old.left, y + margin.top - old.top);
            translate(&mut m.layout, dx, dy);
            for a in &mut m.abs {
                a.shift(dx, dy);
            }
            m.layout.dimensions.margin = margin;
            let key = (it.area.row, it.area.col);
            if first.is_none_or(|(k, _)| key < k) {
                let baseline = match m.baseline {
                    Some(b) => finite(b + dy),
                    None => {
                        let bb = m.layout.dimensions.border_box();
                        finite(bb.y + bb.height)
                    }
                };
                first = Some((key, baseline));
            }
            out.abs.append(&mut m.abs);
            let mut layout: LayoutBox = m.layout;
            apply_relative(&mut layout, child_cb);
            out.children.push(layout);
        }
        out.first_baseline = first.map(|(_, b)| b);
    }

    /// The item's final layout: the measured one unless its height is forced to something else
    /// or it needs its area's height for percentages (see [`crate::flex::MAX_FLEX_RELAYOUTS`]).
    /// The decision uses the measured height, so an item whose measured layout was not kept
    /// (see [`BlockLayout::measure_auto`]) is laid out once, not first at an auto height again.
    #[inline(never)]
    fn grid_final_item<'b>(
        &self,
        it: &mut GItem<'b>,
        forced: Option<f32>,
        area_w: f32,
        area_h: f32,
    ) -> Box<Measured<'b>> {
        let height_differs = forced.is_some_and(|h| (it.natural - h).abs() > 0.01);
        if height_differs || it.pct_height {
            let budget = self.flex_budget.get();
            let work = self.grid_relayout_work.get();
            if budget > 0 && work > 0 {
                self.flex_budget.set(budget - 1);
                let cb_height = it.pct_height.then_some(area_h);
                let before = self.block_layouts.get();
                let m = self.measure_item(it.node, it.width, forced, area_w, cb_height);
                let spent = self.block_layouts.get().saturating_sub(before);
                self.grid_relayout_work.set(work.saturating_sub(spent));
                return m;
            }
        }
        let mut m = match it.measured.take() {
            Some(m) => m,
            None => self.measure_item(it.node, it.width, None, area_w, None),
        };
        if let (true, Some(h)) = (height_differs, forced) {
            m.layout.dimensions.content.height = non_negative(h);
        }
        m
    }

    /// Min-/max-content widths of the content box of a grid container: its columns sized under
    /// a min-content and a max-content constraint (§11.1 with an indefinite container).
    #[inline(never)]
    pub(crate) fn grid_intrinsic(&self, b: &BoxNode, children: &[BoxNode]) -> Intrinsic {
        let cs = &b.style;
        let mut ordered: Vec<&BoxNode> = children.iter().collect();
        ordered.sort_by_key(|c| c.style.order);
        let styles: Vec<&ComputedStyle> = ordered.iter().map(|c| &*c.style).collect();
        // A percentage column gap cannot be resolved here and counts 0; auto repeats count 1.
        let gap = gap_px(cs.column_gap, Some(0.0));
        let (col_t, row_t) = grid_templates(cs, None, None, gap, 0.0);
        let (plan, defs, _) = self.grid_plan(cs, &styles, &col_t, &row_t);
        let items: Vec<SItem> = ordered
            .iter()
            .zip(&plan.areas)
            .map(|(c, a)| {
                let st = &c.style;
                let ph = horizontal_edges(st, 0.0);
                let m = resolve_margin(st.margin.left, 0.0).unwrap_or(0.0)
                    + resolve_margin(st.margin.right, 0.0).unwrap_or(0.0);
                let intr = self.content_intrinsic(c);
                SItem {
                    start: a.col,
                    span: a.cols.max(1),
                    c: column_contribution(st, intr, ph, m),
                }
            })
            .collect();
        let mut work = 0usize;
        let mut total = |space| {
            let (sizes, _) = size_tracks(&defs, &items, gap, space, false, &mut work);
            offsets(&sizes, gap).1
        };
        let min = total(Space::MinContent);
        let max = total(Space::MaxContent);
        Intrinsic {
            min: non_negative(min),
            max: non_negative(max).max(non_negative(min)),
        }
    }
}
