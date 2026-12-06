//! Tables, part 3: `table-layout: fixed`, percentage columns, `<col>` / `<colgroup>`, the
//! background layers of a table and borders / padding on rows and row groups.
//!
//! Fake metrics at 16px: 8px per character, a line is 19.2px tall.

use lode_css::{
    BorderCollapse, BorderStyle, Color, ComputedStyle, Display, Edges, LengthPercentage as LP,
    LengthPercentageAuto as LPA, TableLayout,
};
use lode_dom::Attribute;

use super::*;
use crate::Rect;

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const BLUE: Color = Color {
    r: 0,
    g: 0,
    b: 255,
    a: 255,
};
const GREEN: Color = Color {
    r: 0,
    g: 128,
    b: 0,
    a: 255,
};

pub(super) fn disp(display: Display) -> ComputedStyle {
    ComputedStyle {
        display,
        ..ComputedStyle::default()
    }
}

pub(super) fn with(mut s: ComputedStyle, f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    f(&mut s);
    s
}

/// A table with no spacing and `width` (`auto` when `None`).
pub(super) fn table(width: Option<LPA>, fixed: bool) -> ComputedStyle {
    with(disp(Display::Table), |s| {
        s.border_spacing = (0.0, 0.0);
        s.width = width.unwrap_or(LPA::Auto);
        if fixed {
            s.table_layout = TableLayout::Fixed;
        }
    })
}

pub(super) fn px_table(width: f32, fixed: bool) -> ComputedStyle {
    table(Some(LPA::Px(width)), fixed)
}

/// A viewport wide enough for a thousand columns.
const WIDE: Size = Size {
    width: 5000.0,
    height: 600.0,
};

pub(super) fn width_of(w: LPA) -> ComputedStyle {
    with(disp(Display::TableCell), |s| s.width = w)
}

fn bg(color: Color) -> ComputedStyle {
    with(disp(Display::TableCell), |s| s.background_color = color)
}

pub(super) fn el_attrs(
    d: &mut Doc,
    parent: NodeId,
    name: &str,
    attrs: &[(&str, &str)],
    style: ComputedStyle,
) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = d.doc.create_element(name, a);
    d.doc.append_child(parent, n).unwrap();
    d.styles.set(n, style);
    n
}

pub(super) fn tr(d: &mut Doc, parent: NodeId) -> NodeId {
    d.el(parent, "tr", disp(Display::TableRow))
}

pub(super) fn td(d: &mut Doc, row: NodeId, text: &str, style: ComputedStyle) -> NodeId {
    let n = d.el(row, "td", style);
    if !text.is_empty() {
        d.text(n, text);
    }
    n
}

pub(super) fn col(
    d: &mut Doc,
    parent: NodeId,
    attrs: &[(&str, &str)],
    style: ComputedStyle,
) -> NodeId {
    el_attrs(
        d,
        parent,
        "col",
        attrs,
        with(style, |s| s.display = Display::TableColumn),
    )
}

pub(super) fn colgroup(
    d: &mut Doc,
    parent: NodeId,
    attrs: &[(&str, &str)],
    style: ComputedStyle,
) -> NodeId {
    el_attrs(
        d,
        parent,
        "colgroup",
        attrs,
        with(style, |s| s.display = Display::TableColumnGroup),
    )
}

pub(super) fn col_style(w: LPA) -> ComputedStyle {
    with(disp(Display::TableColumn), |s| s.width = w)
}

fn col_bg(color: Color) -> ComputedStyle {
    with(disp(Display::TableColumn), |s| s.background_color = color)
}

pub(super) fn content(t: &LayoutTree, n: NodeId) -> Rect {
    get(t, n).dimensions.content
}

pub(super) fn assert_close(a: f32, b: f32) {
    assert!(approx(a, b), "{a} != {b}");
}

/// A one-row table of `texts` in `style`, directly under the body.
pub(super) fn one_row(
    d: &mut Doc,
    style: ComputedStyle,
    texts: &[&str],
) -> (NodeId, NodeId, Vec<NodeId>) {
    let (_, body) = d.html_body();
    let t = d.el(body, "table", style);
    let r = tr(d, t);
    let cells = texts
        .iter()
        .map(|s| td(d, r, s, disp(Display::TableCell)))
        .collect();
    (t, r, cells)
}

/// The widths of the cells.
pub(super) fn widths(t: &LayoutTree, cells: &[NodeId]) -> Vec<f32> {
    cells.iter().map(|c| content(t, *c).width).collect()
}

pub(super) fn assert_widths(t: &LayoutTree, cells: &[NodeId], want: &[f32]) {
    let got = widths(t, cells);
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(want) {
        assert_close(*g, *w);
    }
}

// ------------------------------------------------------------- table-layout: fixed

#[test]
fn fixed_layout_ignores_the_content_of_later_rows() {
    let mut d = Doc::new();
    let (t, _, c0) = one_row(&mut d, px_table(200.0, true), &["a", "b"]);
    let r1 = tr(&mut d, t);
    let long = "a very long sentence that would widen the first column";
    let c1 = td(&mut d, r1, long, disp(Display::TableCell));
    let c2 = td(&mut d, r1, "x", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[c0[0], c0[1]], &[100.0, 100.0]);
    assert_widths(&tree, &[c1, c2], &[100.0, 100.0]);
    assert_close(content(&tree, t).width, 200.0);
}

#[test]
fn automatic_layout_does_use_the_content_of_later_rows() {
    // The same table without `table-layout: fixed`.
    let mut d = Doc::new();
    let (t, _, c0) = one_row(&mut d, px_table(200.0, false), &["a", "b"]);
    let r1 = tr(&mut d, t);
    let c1 = td(
        &mut d,
        r1,
        "abcdefghijklmnopqrstu",
        disp(Display::TableCell),
    );
    td(&mut d, r1, "x", disp(Display::TableCell));
    let tree = d.layout();
    assert!(content(&tree, c1).width > 150.0);
    assert!(content(&tree, c0[0]).width > 150.0);
}

#[test]
fn fixed_layout_needs_a_table_width() {
    // `width: auto`: the automatic algorithm runs, the content decides.
    let mut d = Doc::new();
    let (_, _, cells) = one_row(&mut d, table(None, true), &["abcdefgh", "ab"]);
    let tree = d.layout();
    assert_widths(&tree, &cells, &[64.0, 16.0]);
}

#[test]
fn fixed_layout_takes_widths_from_the_first_row_and_shares_the_rest() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(300.0, true));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "", width_of(LPA::Px(50.0)));
    let b = td(&mut d, r0, "", disp(Display::TableCell));
    let c = td(&mut d, r0, "", disp(Display::TableCell));
    let r1 = tr(&mut d, t);
    // Later rows' widths do not count.
    let d1 = td(&mut d, r1, "", width_of(LPA::Px(250.0)));
    let tree = d.layout();
    assert_widths(&tree, &[a, b, c], &[50.0, 125.0, 125.0]);
    assert_close(content(&tree, d1).width, 50.0);
}

#[test]
fn fixed_layout_cell_width_includes_padding_and_border() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, true));
    let r0 = tr(&mut d, t);
    let padded = with(width_of(LPA::Px(40.0)), |s| {
        s.padding = Edges::all(LP::Px(5.0));
        s.border_width = Edges::all(2.0);
        s.border_style = Edges::all(BorderStyle::Solid);
    });
    let a = td(&mut d, r0, "", padded);
    let b = td(&mut d, r0, "", disp(Display::TableCell));
    let tree = d.layout();
    // 40 + 2 * 5 + 2 * 2 = 54 for the column.
    assert_close(get(&tree, a).dimensions.border_box().width, 54.0);
    assert_close(get(&tree, b).dimensions.border_box().width, 146.0);
}

#[test]
fn fixed_layout_shares_a_spanning_cells_width_equally() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(300.0, true));
    let r0 = tr(&mut d, t);
    let a = el_attrs(
        &mut d,
        r0,
        "td",
        &[("colspan", "2")],
        width_of(LPA::Px(100.0)),
    );
    let b = td(&mut d, r0, "", disp(Display::TableCell));
    let r1 = tr(&mut d, t);
    let c = td(&mut d, r1, "", disp(Display::TableCell));
    let e = td(&mut d, r1, "", disp(Display::TableCell));
    let f = td(&mut d, r1, "", disp(Display::TableCell));
    let tree = d.layout();
    assert_close(content(&tree, a).width, 100.0);
    assert_widths(&tree, &[c, e, f], &[50.0, 50.0, 200.0]);
    assert_close(content(&tree, b).width, 200.0);
}

#[test]
fn fixed_layout_uses_col_widths_before_cells() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, true));
    col(&mut d, t, &[], col_style(LPA::Px(30.0)));
    col(&mut d, t, &[], col_style(LPA::Px(70.0)));
    let r0 = tr(&mut d, t);
    // The cell's width loses against the `col`'s.
    let a = td(&mut d, r0, "", width_of(LPA::Px(90.0)));
    let b = td(&mut d, r0, "wide wide wide wide", disp(Display::TableCell));
    let c = td(&mut d, r0, "", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b, c], &[30.0, 70.0, 100.0]);
}

#[test]
fn fixed_layout_spreads_extra_width_over_columns_that_all_have_one() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(300.0, true));
    col(&mut d, t, &[], col_style(LPA::Px(50.0)));
    col(&mut d, t, &[], col_style(LPA::Px(100.0)));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "", disp(Display::TableCell));
    let b = td(&mut d, r0, "", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[100.0, 200.0]);
}

#[test]
fn a_fixed_table_is_at_least_as_wide_as_its_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(100.0, true));
    col(&mut d, t, &[], col_style(LPA::Px(80.0)));
    col(&mut d, t, &[], col_style(LPA::Px(80.0)));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "", disp(Display::TableCell));
    let b = td(&mut d, r0, "", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[80.0, 80.0]);
    assert_close(content(&tree, t).width, 160.0);
}

#[test]
fn fixed_layout_with_a_percentage_table_width_and_percentage_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(Some(LPA::Percent(50.0)), true));
    col(&mut d, t, &[], col_style(LPA::Percent(25.0)));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "", disp(Display::TableCell));
    let b = td(&mut d, r0, "", disp(Display::TableCell));
    let tree = d.layout();
    // The viewport is 800 wide: the table is 400, the first column 100.
    assert_close(content(&tree, t).width, 400.0);
    assert_widths(&tree, &[a, b], &[100.0, 300.0]);
}

#[test]
fn fixed_layout_does_not_measure_the_content() {
    // Content that would be expensive or wide does not matter: a nested table in a fixed table's
    // second row is not measured for the columns.
    let mut d = Doc::new();
    let (t, _, cells) = one_row(&mut d, px_table(100.0, true), &["", ""]);
    let r1 = tr(&mut d, t);
    let big = td(&mut d, r1, "", disp(Display::TableCell));
    let inner = d.el(big, "table", table(None, false));
    let ir = tr(&mut d, inner);
    td(
        &mut d,
        ir,
        "an unbreakable-word-that-is-long",
        disp(Display::TableCell),
    );
    let tree = d.layout();
    assert_widths(&tree, &cells, &[50.0, 50.0]);
    assert_close(content(&tree, t).width, 100.0);
}

// -------------------------------------------------------------- percentage columns

#[test]
fn a_percentage_cell_makes_its_column_at_least_that_wide() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, false));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "a", width_of(LPA::Percent(50.0)));
    let b = td(&mut d, r0, "abcdefghij", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[100.0, 100.0]);
}

#[test]
fn a_percentage_column_never_gets_less_than_its_minimum() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, false));
    let r0 = tr(&mut d, t);
    // 10% is 20px, but the word is 80px wide.
    let a = td(&mut d, r0, "abcdefghij", width_of(LPA::Percent(10.0)));
    let b = td(&mut d, r0, "ab", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[80.0, 120.0]);
}

#[test]
fn a_shrink_to_fit_table_is_wide_enough_for_its_percentages() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "abcd", width_of(LPA::Percent(50.0)));
    let b = td(&mut d, r0, "xy", disp(Display::TableCell));
    let tree = d.layout();
    // `abcd` is 32px and must be 50%: the table is 64px wide.
    assert_close(content(&tree, t).width, 64.0);
    assert_widths(&tree, &[a, b], &[32.0, 32.0]);
}

#[test]
fn percentages_over_a_hundred_are_cut_in_column_order() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, false));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "a", width_of(LPA::Percent(80.0)));
    let b = td(&mut d, r0, "b", width_of(LPA::Percent(80.0)));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[160.0, 40.0]);
}

#[test]
fn percentage_columns_alone_fill_the_table() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, false));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "a", width_of(LPA::Percent(10.0)));
    let b = td(&mut d, r0, "b", width_of(LPA::Percent(30.0)));
    let tree = d.layout();
    // 20 and 60 are scaled to fill the 200px.
    assert_widths(&tree, &[a, b], &[50.0, 150.0]);
}

#[test]
fn a_col_percentage_is_a_column_percentage() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, false));
    col(&mut d, t, &[], col_style(LPA::Percent(25.0)));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "a", disp(Display::TableCell));
    let b = td(&mut d, r0, "b", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[50.0, 150.0]);
}

#[test]
fn a_percentage_on_a_spanning_cell_acts_as_auto() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, false));
    let r0 = tr(&mut d, t);
    let a = el_attrs(
        &mut d,
        r0,
        "td",
        &[("colspan", "2")],
        width_of(LPA::Percent(90.0)),
    );
    let r1 = tr(&mut d, t);
    let b = td(&mut d, r1, "ab", disp(Display::TableCell));
    let c = td(&mut d, r1, "ab", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[b, c], &[100.0, 100.0]);
    assert_close(content(&tree, a).width, 200.0);
}

#[test]
fn hostile_widths_stay_finite() {
    for fixed in [false, true] {
        for w in [
            LPA::Percent(-50.0),
            LPA::Percent(1e30),
            LPA::Percent(f32::NAN),
            LPA::Percent(1e-30),
            LPA::Px(1e30),
            LPA::Px(-5.0),
            LPA::Px(f32::INFINITY),
        ] {
            let mut d = Doc::new();
            let (_, body) = d.html_body();
            let t = d.el(body, "table", px_table(300.0, fixed));
            let cg = colgroup(&mut d, t, &[], disp(Display::TableColumnGroup));
            col(&mut d, cg, &[], col_style(w));
            col(&mut d, t, &[("span", "3")], col_style(w));
            let r0 = tr(&mut d, t);
            td(&mut d, r0, "a b c", width_of(w));
            td(&mut d, r0, "d", width_of(w));
            td(&mut d, r0, "e", disp(Display::TableCell));
            let tree = d.layout();
            assert_finite_box(tree.root.as_ref().unwrap());
            // And in a shrink-to-fit table.
            let mut d = Doc::new();
            let (_, body) = d.html_body();
            let t = d.el(body, "table", table(None, fixed));
            col(&mut d, t, &[], col_style(w));
            let r0 = tr(&mut d, t);
            td(&mut d, r0, "a b c", width_of(w));
            td(&mut d, r0, "d", width_of(w));
            assert_finite_box(d.layout().root.as_ref().unwrap());
        }
    }
}

// ------------------------------------------------------------ <col> and <colgroup>

#[test]
fn col_widths_set_the_column_widths() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(300.0, false));
    col(&mut d, t, &[], col_style(LPA::Px(100.0)));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "a", disp(Display::TableCell));
    let b = td(&mut d, r0, "b", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[100.0, 200.0]);
}

#[test]
fn a_col_width_beats_the_content_but_not_the_minimum() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    col(&mut d, t, &[], col_style(LPA::Px(100.0)));
    col(&mut d, t, &[], col_style(LPA::Px(10.0)));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "a", disp(Display::TableCell));
    let b = td(&mut d, r0, "abcdefghij", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[100.0, 80.0]);
}

#[test]
fn col_span_covers_several_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(300.0, false));
    col(&mut d, t, &[("span", "2")], col_style(LPA::Px(40.0)));
    let r0 = tr(&mut d, t);
    let cells: Vec<NodeId> = (0..3)
        .map(|_| td(&mut d, r0, "a", disp(Display::TableCell)))
        .collect();
    let tree = d.layout();
    assert_widths(&tree, &cells, &[40.0, 40.0, 220.0]);
}

#[test]
fn colgroup_span_and_width_apply_to_columns_without_col_children() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(300.0, false));
    colgroup(
        &mut d,
        t,
        &[("span", "2")],
        with(disp(Display::TableColumnGroup), |s| s.width = LPA::Px(40.0)),
    );
    let r0 = tr(&mut d, t);
    let cells: Vec<NodeId> = (0..3)
        .map(|_| td(&mut d, r0, "a", disp(Display::TableCell)))
        .collect();
    let tree = d.layout();
    assert_widths(&tree, &cells, &[40.0, 40.0, 220.0]);
}

#[test]
fn a_colgroup_with_col_children_ignores_its_span() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(300.0, false));
    let cg = colgroup(
        &mut d,
        t,
        &[("span", "5")],
        with(disp(Display::TableColumnGroup), |s| s.width = LPA::Px(99.0)),
    );
    col(&mut d, cg, &[], col_style(LPA::Px(40.0)));
    let r0 = tr(&mut d, t);
    let cells: Vec<NodeId> = (0..2)
        .map(|_| td(&mut d, r0, "a", disp(Display::TableCell)))
        .collect();
    let tree = d.layout();
    assert_widths(&tree, &cells, &[40.0, 260.0]);
}

#[test]
fn invalid_and_huge_spans() {
    // Invalid or 0 is 1; larger than 1000 is 1000.
    for (span, columns) in [
        ("0", 1),
        ("abc", 1),
        ("-3", 1),
        ("", 1),
        ("2", 2),
        ("1000", 1000),
        ("1001", 1000),
        ("99999999999999999999999", 1000),
    ] {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let t = d.el(body, "table", table(None, false));
        col(&mut d, t, &[("span", span)], col_style(LPA::Px(1.0)));
        let r0 = tr(&mut d, t);
        td(&mut d, r0, "", disp(Display::TableCell));
        let tree = d.layout_at(WIDE);
        // One cell, but the columns exist (and are 1px each).
        assert_close(content(&tree, t).width, columns as f32);
    }
}

#[test]
fn columns_together_are_capped_at_a_thousand() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    for _ in 0..50 {
        col(&mut d, t, &[("span", "100")], col_style(LPA::Px(1.0)));
    }
    let r0 = tr(&mut d, t);
    td(&mut d, r0, "", disp(Display::TableCell));
    let tree = d.layout_at(WIDE);
    assert_close(content(&tree, t).width, 1000.0);
}

#[test]
fn columns_beyond_the_cells_make_empty_columns_only_with_rows() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    col(&mut d, t, &[], col_style(LPA::Px(10.0)));
    col(&mut d, t, &[], col_style(LPA::Px(20.0)));
    col(&mut d, t, &[], col_style(LPA::Px(30.0)));
    let r0 = tr(&mut d, t);
    td(&mut d, r0, "", disp(Display::TableCell));
    assert_close(content(&d.layout(), t).width, 60.0);
    // No rows: no grid.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    col(&mut d, t, &[], col_style(LPA::Px(10.0)));
    let tree = d.layout();
    assert_close(content(&tree, t).width, 0.0);
    assert_close(content(&tree, t).height, 0.0);
}

#[test]
fn columns_in_rows_and_outside_tables_generate_nothing() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r0 = tr(&mut d, t);
    col(&mut d, r0, &[], col_style(LPA::Px(50.0)));
    let a = td(&mut d, r0, "a", disp(Display::TableCell));
    col(&mut d, body, &[], col_style(LPA::Px(50.0)));
    colgroup(&mut d, body, &[], disp(Display::TableColumnGroup));
    let tree = d.layout();
    assert_eq!(get(&tree, r0).children.len(), 1);
    assert_close(content(&tree, a).width, 8.0);
    assert_eq!(get(&tree, body).children.len(), 1);
}

#[test]
fn only_col_children_make_columns_of_a_colgroup() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let cg = colgroup(&mut d, t, &[], disp(Display::TableColumnGroup));
    d.el(cg, "div", disp(Display::Block));
    d.text(cg, "text");
    col(&mut d, cg, &[], col_style(LPA::Px(30.0)));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "a", disp(Display::TableCell));
    let tree = d.layout();
    assert_close(content(&tree, a).width, 30.0);
}

// ------------------------------------------------------------------ background layers

/// The background boxes of columns in the table `t`: (rect, colour), in paint order.
fn column_boxes(tree: &LayoutTree, t: NodeId) -> Vec<(Rect, Color)> {
    get(tree, t)
        .children
        .iter()
        .filter(|b| b.node.is_none() && !b.style.background_color.is_transparent())
        .map(|b| (b.dimensions.content, b.style.background_color))
        .collect()
}

#[test]
fn column_backgrounds_cover_the_cells_of_the_column() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(
        body,
        "table",
        with(px_table(100.0, false), |s| s.border_spacing = (0.0, 0.0)),
    );
    col(&mut d, t, &[], col_bg(RED));
    col(&mut d, t, &[], col_bg(BLUE));
    let r0 = tr(&mut d, t);
    td(&mut d, r0, "a", disp(Display::TableCell));
    td(&mut d, r0, "b", disp(Display::TableCell));
    let r1 = tr(&mut d, t);
    td(&mut d, r1, "a", disp(Display::TableCell));
    td(&mut d, r1, "b", disp(Display::TableCell));
    let tree = d.layout();
    let boxes = column_boxes(&tree, t);
    // No spacing: one box per column over both rows.
    assert_eq!(boxes.len(), 2);
    assert_eq!(boxes[0].1, RED);
    assert_close(boxes[0].0.x, 0.0);
    assert_close(boxes[0].0.width, 50.0);
    assert_close(boxes[0].0.height, 2.0 * 19.2);
    assert_eq!(boxes[1].1, BLUE);
    assert_close(boxes[1].0.x, 50.0);
}

#[test]
fn column_backgrounds_leave_the_spacing_and_empty_slots_alone() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(
        body,
        "table",
        with(px_table(100.0, false), |s| s.border_spacing = (4.0, 4.0)),
    );
    col(&mut d, t, &[], disp(Display::TableColumn));
    col(&mut d, t, &[], col_bg(RED));
    let r0 = tr(&mut d, t);
    td(&mut d, r0, "a", disp(Display::TableCell));
    td(&mut d, r0, "b", disp(Display::TableCell));
    // Row 1 has no cell in the second column.
    let r1 = tr(&mut d, t);
    td(&mut d, r1, "c", disp(Display::TableCell));
    let r2 = tr(&mut d, t);
    td(&mut d, r2, "d", disp(Display::TableCell));
    td(&mut d, r2, "e", disp(Display::TableCell));
    let tree = d.layout();
    let boxes = column_boxes(&tree, t);
    // Rows 0 and 2 only: the empty slot and the spacing between the rows are not painted.
    assert_eq!(boxes.len(), 2);
    for (r, _) in &boxes {
        assert_close(r.height, 19.2);
    }
    assert_close(boxes[1].0.y - boxes[0].0.y, 2.0 * (19.2 + 4.0));
}

#[test]
fn a_rowspan_cell_keeps_the_column_background_through_the_spacing() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(
        body,
        "table",
        with(px_table(100.0, false), |s| s.border_spacing = (4.0, 4.0)),
    );
    col(&mut d, t, &[], col_bg(RED));
    let r0 = tr(&mut d, t);
    el_attrs(
        &mut d,
        r0,
        "td",
        &[("rowspan", "2")],
        with(disp(Display::TableCell), |_| {}),
    );
    let r1 = tr(&mut d, t);
    td(&mut d, r1, "b", disp(Display::TableCell));
    let tree = d.layout();
    let boxes = column_boxes(&tree, t);
    assert_eq!(boxes.len(), 1);
    // Two rows and the spacing between them.
    assert_close(boxes[0].0.height, 4.0 + 19.2);
}

#[test]
fn colgroup_backgrounds_paint_below_column_backgrounds() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(100.0, false));
    let cg = colgroup(&mut d, t, &[], col_bg(GREEN));
    col(&mut d, cg, &[], col_bg(RED));
    col(&mut d, cg, &[], disp(Display::TableColumn));
    let r0 = tr(&mut d, t);
    td(&mut d, r0, "a", disp(Display::TableCell));
    td(&mut d, r0, "b", disp(Display::TableCell));
    let tree = d.layout();
    let boxes = column_boxes(&tree, t);
    let colors: Vec<Color> = boxes.iter().map(|b| b.1).collect();
    // Column 0: group, then its own; column 1: the group only.
    assert_eq!(colors, [GREEN, RED, GREEN]);
}

#[test]
fn column_boxes_come_before_row_groups_and_the_boxes_are_capped() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(
        body,
        "table",
        with(table(None, false), |s| s.border_spacing = (0.0, 1.0)),
    );
    col(&mut d, t, &[], col_bg(RED));
    let g = d.el(t, "tbody", disp(Display::TableRowGroup));
    for _ in 0..crate::table::MAX_COLUMN_BACKGROUND_BOXES + 500 {
        let r = tr(&mut d, g);
        td(&mut d, r, "", disp(Display::TableCell));
    }
    let tree = d.layout();
    let children = &get(&tree, t).children;
    let boxes = children
        .iter()
        .filter(|b| b.node.is_none() && !b.style.background_color.is_transparent())
        .count();
    assert_eq!(boxes, crate::table::MAX_COLUMN_BACKGROUND_BOXES);
    // They are first, the group is last.
    assert!(children[0].node.is_none());
    assert_eq!(children.last().unwrap().node, Some(g));
}

#[test]
fn row_and_row_group_backgrounds_paint_under_the_cells() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(100.0, false));
    let tg = d.el(
        t,
        "tbody",
        with(disp(Display::TableRowGroup), |s| s.background_color = GREEN),
    );
    let r = d.el(
        tg,
        "tr",
        with(disp(Display::TableRow), |s| s.background_color = BLUE),
    );
    let c = td(&mut d, r, "a", bg(RED));
    let tree = d.layout();
    let gb = get(&tree, tg);
    let rb = get(&tree, r);
    assert_eq!(gb.style.background_color, GREEN);
    assert_eq!(rb.style.background_color, BLUE);
    // The row is a child of the group, the cell a child of the row: painted in that order.
    assert_eq!(gb.children[0].node, Some(r));
    assert_eq!(rb.children[0].node, Some(c));
    assert_close(rb.dimensions.content.width, 100.0);
    assert_close(gb.dimensions.content.height, 19.2);
}

// ----------------------------------------------- borders and padding on rows and groups

fn bordered_internal(display: Display) -> ComputedStyle {
    with(disp(display), |s| {
        s.border_width = Edges::all(5.0);
        s.border_style = Edges::all(BorderStyle::Solid);
        s.border_color = Edges::all(RED);
        s.padding = Edges::all(LP::Px(10.0));
    })
}

#[test]
fn rows_and_row_groups_ignore_borders_and_padding_when_separated() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(
        body,
        "table",
        with(table(None, false), |s| s.border_spacing = (2.0, 2.0)),
    );
    let g = d.el(t, "tbody", bordered_internal(Display::TableRowGroup));
    let r = d.el(g, "tr", bordered_internal(Display::TableRow));
    let a = td(&mut d, r, "ab", disp(Display::TableCell));
    let tree = d.layout();
    // The cell sits at the spacing, nothing is added around it.
    let cb = content(&tree, a);
    assert_close(cb.x, 2.0);
    assert_close(cb.width, 16.0);
    assert_close(content(&tree, t).width, 2.0 + 16.0 + 2.0);
    assert_close(content(&tree, t).height, 2.0 + 19.2 + 2.0);
    for n in [g, r] {
        let b = get(&tree, n);
        let dm = &b.dimensions;
        assert_eq!(dm.border, crate::EdgeSizes::default(), "border of {n:?}");
        assert_eq!(dm.padding, crate::EdgeSizes::default(), "padding of {n:?}");
        assert_eq!(b.style.border_width, Edges::all(0.0));
    }
}

#[test]
fn row_and_row_group_borders_take_part_in_the_collapsing_model() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table(None, false), |s| {
        s.border_collapse = BorderCollapse::Collapse
    });
    let t = d.el(body, "table", style);
    let g = d.el(
        t,
        "tbody",
        with(disp(Display::TableRowGroup), |s| {
            s.border_width = Edges::all(8.0);
            s.border_style = Edges::all(BorderStyle::Solid);
            s.border_color = Edges::all(GREEN);
        }),
    );
    let r = d.el(
        g,
        "tr",
        with(disp(Display::TableRow), |s| {
            s.border_width = Edges::all(4.0);
            s.border_style = Edges::all(BorderStyle::Solid);
            s.border_color = Edges::all(BLUE);
            s.padding = Edges::all(LP::Px(10.0));
        }),
    );
    let a = td(&mut d, r, "ab", disp(Display::TableCell));
    let tree = d.layout();
    // The wider group border wins the table's outer edges: half of 8px inside the cell.
    let cell = get(&tree, a).dimensions;
    assert_close(cell.border.left, 4.0);
    assert_close(cell.border.top, 4.0);
    let colors: Vec<Color> = get(&tree, t)
        .children
        .iter()
        .filter(|b| b.node.is_none())
        .map(|b| b.style.border_color.left)
        .filter(|c| !c.is_transparent())
        .collect();
    assert!(colors.contains(&GREEN) && !colors.contains(&BLUE));
    // The row's padding still does not apply.
    assert_eq!(
        get(&tree, r).dimensions.padding,
        crate::EdgeSizes::default()
    );
}

fn col_border(w: f32, color: Color) -> ComputedStyle {
    with(disp(Display::TableColumn), |s| {
        s.border_width = Edges::all(w);
        s.border_style = Edges::all(BorderStyle::Solid);
        s.border_color = Edges::all(color);
    })
}

/// The colour of the vertical line segment at the left edge of the table.
fn left_edge_color(tree: &LayoutTree, t: NodeId) -> Option<Color> {
    get(tree, t)
        .children
        .iter()
        .filter(|b| b.node.is_none() && b.dimensions.border.left > 0.0)
        .find(|b| approx(b.dimensions.content.x, 0.0) || b.dimensions.border_box().x <= 0.0)
        .map(|b| b.style.border_color.left)
}

#[test]
fn column_borders_take_part_in_the_collapsing_model() {
    // Column beats column group (equal widths); a wider column group beats a narrower column;
    // a cell beats both at equal width.
    let cases: [(f32, f32, f32, Color); 3] = [
        (4.0, 4.0, 0.0, RED),   // col red 4, group blue 4, no cell border: the column
        (2.0, 6.0, 0.0, BLUE),  // the wider group
        (4.0, 4.0, 4.0, GREEN), // the cell
    ];
    for (col_w, group_w, cell_w, want) in cases {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let style = with(table(None, false), |s| {
            s.border_collapse = BorderCollapse::Collapse
        });
        let t = d.el(body, "table", style);
        let cg = colgroup(&mut d, t, &[], col_border(group_w, BLUE));
        col(&mut d, cg, &[], col_border(col_w, RED));
        let r = tr(&mut d, t);
        let cell = if cell_w > 0.0 {
            with(disp(Display::TableCell), |s| {
                s.border_width = Edges::all(cell_w);
                s.border_style = Edges::all(BorderStyle::Solid);
                s.border_color = Edges::all(GREEN);
            })
        } else {
            disp(Display::TableCell)
        };
        td(&mut d, r, "a", cell);
        let tree = d.layout();
        let colour = get(&tree, t)
            .children
            .iter()
            .find(|b| b.node.is_none() && b.dimensions.border.left > 0.0)
            .map(|b| b.style.border_color.left);
        assert_eq!(colour, Some(want), "{col_w} {group_w} {cell_w}");
    }
}

#[test]
fn a_spanned_col_border_is_drawn_at_its_own_edges_only() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table(None, false), |s| {
        s.border_collapse = BorderCollapse::Collapse
    });
    let t = d.el(body, "table", style);
    col(&mut d, t, &[("span", "2")], col_border(2.0, RED));
    let r = tr(&mut d, t);
    td(&mut d, r, "a", disp(Display::TableCell));
    td(&mut d, r, "b", disp(Display::TableCell));
    td(&mut d, r, "c", disp(Display::TableCell));
    let tree = d.layout();
    let vertical = get(&tree, t)
        .children
        .iter()
        .filter(|b| b.node.is_none() && b.dimensions.border.left > 0.0)
        .count();
    // Left of the first and right of the second column; nothing in between or beyond.
    assert_eq!(vertical, 2);
    assert!(left_edge_color(&tree, t).is_some());
}

// ------------------------------------------------------------------------- the stack

#[test]
fn nested_fixed_tables_fit_in_a_two_mib_stack() {
    let result = std::thread::Builder::new()
        .stack_size(2048 * 1024)
        .spawn(|| {
            let mut d = Doc::new();
            let (_, body) = d.html_body();
            let mut parent = body;
            for _ in 0..crate::MAX_DEPTH + 1 {
                let t = d.el(parent, "table", px_table(500.0, true));
                col(&mut d, t, &[], col_style(LPA::Percent(50.0)));
                let r = tr(&mut d, t);
                parent = td(&mut d, r, "a b ", width_of(LPA::Percent(30.0)));
            }
            d.text(parent, "bottom");
            assert_finite_box(d.layout().root.as_ref().unwrap());
        })
        .expect("spawn")
        .join();
    assert!(result.is_ok(), "nested fixed tables overflowed 2 MiB");
}
