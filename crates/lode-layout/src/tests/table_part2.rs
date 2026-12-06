//! Tables, part 2: `colspan` / `rowspan`, collapsed borders, `caption-side`, `vertical-align` in
//! cells and `empty-cells`.
//!
//! Fake metrics at 16px: 8px per character, a line is 19.2px tall.

use lode_css::{
    BorderCollapse, BorderStyle, CaptionSide, Color, ComputedStyle, Display, Edges, EmptyCells,
    LengthPercentage as LP, LengthPercentageAuto as LPA, VerticalAlign,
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

fn disp(display: Display) -> ComputedStyle {
    ComputedStyle {
        display,
        ..ComputedStyle::default()
    }
}

fn with(mut s: ComputedStyle, f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    f(&mut s);
    s
}

fn table_style(spacing: f32) -> ComputedStyle {
    ComputedStyle {
        border_spacing: (spacing, spacing),
        ..disp(Display::Table)
    }
}

fn collapsed() -> ComputedStyle {
    with(disp(Display::Table), |s| {
        s.border_collapse = BorderCollapse::Collapse;
        // Ignored in this model.
        s.border_spacing = (7.0, 7.0);
    })
}

fn cell_style() -> ComputedStyle {
    disp(Display::TableCell)
}

fn bordered(mut s: ComputedStyle, w: f32, style: BorderStyle, color: Color) -> ComputedStyle {
    s.border_width = Edges::all(w);
    s.border_style = Edges::all(style);
    s.border_color = Edges::all(color);
    s
}

fn tr(d: &mut Doc, parent: NodeId) -> NodeId {
    d.el(parent, "tr", disp(Display::TableRow))
}

fn group(d: &mut Doc, parent: NodeId) -> NodeId {
    d.el(parent, "tbody", disp(Display::TableRowGroup))
}

/// A `td` with `attrs`, `text` (if any) and `style`.
fn td(
    d: &mut Doc,
    row: NodeId,
    attrs: &[(&str, &str)],
    text: &str,
    style: ComputedStyle,
) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = d.doc.create_element("td", a);
    d.doc.append_child(row, n).unwrap();
    d.styles.set(n, style);
    if !text.is_empty() {
        d.text(n, text);
    }
    n
}

fn content(t: &LayoutTree, n: NodeId) -> Rect {
    get(t, n).dimensions.content
}

fn border_box(t: &LayoutTree, n: NodeId) -> Rect {
    get(t, n).dimensions.border_box()
}

fn assert_close(a: f32, b: f32) {
    assert!(approx(a, b), "{a} != {b}");
}

/// The line segment boxes of a collapsed table: (border-box rect, width, style, colour), vertical
/// ones (border on the left) first, then horizontal ones (border on top).
type Seg = (Rect, f32, BorderStyle, Color);

fn segments(t: &LayoutTree, table: NodeId) -> (Vec<Seg>, Vec<Seg>) {
    let (mut v, mut h) = (Vec::new(), Vec::new());
    for b in get(t, table).children.iter().filter(|b| b.node.is_none()) {
        let r = b.dimensions.border_box();
        let bw = b.dimensions.border;
        if bw.left > 0.0 {
            v.push((
                r,
                bw.left,
                b.style.border_style.left,
                b.style.border_color.left,
            ));
        } else if bw.top > 0.0 {
            h.push((
                r,
                bw.top,
                b.style.border_style.top,
                b.style.border_color.top,
            ));
        }
    }
    (v, h)
}

/// The segment on the vertical line through `x` (its border box contains `x` and starts within
/// `1` of ... any px of the line).
fn vline_at(v: &[Seg], x: f32) -> Option<&Seg> {
    v.iter()
        .find(|(r, w, _, _)| x >= r.x - 0.01 && x <= r.x + w + 0.01)
}

// ----------------------------------------------------------------------- colspan

#[test]
fn a_colspan_cell_widens_the_columns_it_spans() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[("colspan", "2")], "abcdefghij", cell_style());
    let r1 = tr(&mut d, table);
    let b = td(&mut d, r1, &[], "ab", cell_style());
    let c = td(&mut d, r1, &[], "cd", cell_style());
    let t = d.layout();
    // The cell needs 80px: both columns (16px each) grow in proportion to their maxima.
    assert_close(content(&t, table).width, 80.0);
    assert_close(content(&t, a).width, 80.0);
    assert_close(content(&t, b).width, 40.0);
    assert_close(content(&t, c).x, 40.0);
    assert_close(content(&t, c).width, 40.0);
}

#[test]
fn the_spacing_between_spanned_columns_is_part_of_the_cell() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(2.0));
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[("colspan", "2")], "abcdefghij", cell_style());
    let r1 = tr(&mut d, table);
    let b = td(&mut d, r1, &[], "ab", cell_style());
    let c = td(&mut d, r1, &[], "cd", cell_style());
    let t = d.layout();
    // 78px of columns plus the 2px between them make the 80px the cell needs.
    assert_close(content(&t, table).width, 84.0);
    assert_close(content(&t, a).x, 2.0);
    assert_close(content(&t, a).width, 80.0);
    assert_close(content(&t, b).width, 39.0);
    assert_close(content(&t, c).x, 43.0);
}

#[test]
fn a_colspan_cell_that_already_fits_changes_nothing() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[("colspan", "2")], "ab", cell_style());
    let r1 = tr(&mut d, table);
    let b = td(&mut d, r1, &[], "abcdef", cell_style());
    td(&mut d, r1, &[], "abcdef", cell_style());
    let t = d.layout();
    assert_close(content(&t, a).width, 96.0);
    assert_close(content(&t, b).width, 48.0);
}

#[test]
fn a_spanning_cell_widens_only_the_auto_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    td(&mut d, r0, &[("colspan", "2")], "abcdefghij", cell_style());
    let r1 = tr(&mut d, table);
    let fixed = td(
        &mut d,
        r1,
        &[],
        "a",
        with(cell_style(), |s| s.width = LPA::Px(20.0)),
    );
    let auto = td(&mut d, r1, &[], "b", cell_style());
    let t = d.layout();
    assert_close(content(&t, fixed).width, 20.0);
    assert_close(content(&t, auto).width, 72.0);
}

#[test]
fn colspan_cells_are_placed_after_each_other_in_their_row() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[("colspan", "3")], "a", cell_style());
    let b = td(&mut d, r0, &[], "b", cell_style());
    let r1 = tr(&mut d, table);
    let cs: Vec<NodeId> = (0..4)
        .map(|_| td(&mut d, r1, &[], "abcd", cell_style()))
        .collect();
    let t = d.layout();
    assert_close(content(&t, a).width, 96.0);
    assert_close(content(&t, b).x, 96.0);
    assert_close(content(&t, cs[3]).x, 96.0);
}

#[test]
fn invalid_span_attributes_count_as_one() {
    // `colspan` 0, junk, negative and empty are 1; digits followed by junk are the number.
    for (value, spans) in [
        ("0", 1),
        ("abc", 1),
        ("-1", 1),
        ("", 1),
        ("1.9", 1),
        (" 2", 2),
        ("+2", 2),
        ("2x", 2),
    ] {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let table = d.el(body, "table", table_style(0.0));
        let r0 = tr(&mut d, table);
        let a = td(
            &mut d,
            r0,
            &[("colspan", value)],
            "abcdefghij",
            cell_style(),
        );
        let r1 = tr(&mut d, table);
        td(&mut d, r1, &[], "ab", cell_style());
        let c = td(&mut d, r1, &[], "cd", cell_style());
        let t = d.layout();
        assert_close(content(&t, a).width, 80.0);
        let want = if spans == 1 { 80.0 } else { 40.0 };
        assert_close(content(&t, c).x, want);
    }
}

#[test]
fn colspan_is_capped_at_a_thousand_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(1.0));
    let r0 = tr(&mut d, table);
    let a = td(
        &mut d,
        r0,
        &[("colspan", "99999999999999999999999")],
        "x",
        cell_style(),
    );
    let t = d.layout();
    // 1000 empty columns and 1001 spacings; the cell covers all of them.
    assert_close(content(&t, table).width, 1001.0);
    assert_close(content(&t, a).width, 999.0);
}

// ----------------------------------------------------------------------- rowspan

#[test]
fn a_rowspan_cell_shares_its_height_over_its_rows() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    let a = td(
        &mut d,
        r0,
        &[("rowspan", "2")],
        "a",
        with(cell_style(), |s| s.height = LPA::Px(50.0)),
    );
    let b = td(&mut d, r0, &[], "b", cell_style());
    let r1 = tr(&mut d, table);
    let c = td(&mut d, r1, &[], "c", cell_style());
    let t = d.layout();
    assert_close(content(&t, a).height, 50.0);
    assert_close(content(&t, b).height, 25.0);
    assert_close(content(&t, c).y, 25.0);
    assert_close(content(&t, c).x, 8.0);
    assert_close(content(&t, table).height, 50.0);
    // The cell is a child of the last row it spans.
    assert!(get(&t, r1).children.iter().any(|b| b.node == Some(a)));
    assert!(!get(&t, r0).children.iter().any(|b| b.node == Some(a)));
}

#[test]
fn the_spacing_between_spanned_rows_is_part_of_the_cell() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(2.0));
    let r0 = tr(&mut d, table);
    let a = td(
        &mut d,
        r0,
        &[("rowspan", "2")],
        "a",
        with(cell_style(), |s| s.height = LPA::Px(50.0)),
    );
    td(&mut d, r0, &[], "b", cell_style());
    let r1 = tr(&mut d, table);
    let c = td(&mut d, r1, &[], "c", cell_style());
    let t = d.layout();
    assert_close(content(&t, a).height, 50.0);
    assert_close(content(&t, a).y, 2.0);
    // Rows of 24 and 24px with 2px between them.
    assert_close(content(&t, c).y, 2.0 + 24.0 + 2.0);
    assert_close(content(&t, c).height, 24.0);
}

#[test]
fn a_short_rowspan_cell_does_not_change_the_rows() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    td(&mut d, r0, &[("rowspan", "2")], "a", cell_style());
    td(&mut d, r0, &[], "b", cell_style());
    let r1 = tr(&mut d, table);
    let c = td(&mut d, r1, &[], "c", cell_style());
    let t = d.layout();
    assert_close(content(&t, c).y, 19.2);
    assert_close(content(&t, table).height, 38.4);
}

#[test]
fn overlapping_spans_place_later_cells_in_free_slots() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    td(&mut d, r0, &[("rowspan", "2")], "aa", cell_style());
    let b = td(&mut d, r0, &[], "bb", cell_style());
    let r1 = tr(&mut d, table);
    let c = td(&mut d, r1, &[], "cc", cell_style());
    let dd = td(&mut d, r1, &[], "dd", cell_style());
    let t = d.layout();
    // Row 1 starts in the second column: the first is taken by the rowspan cell.
    assert_close(content(&t, c).x, content(&t, b).x);
    assert_close(content(&t, dd).x, content(&t, b).x + content(&t, b).width);
    assert_close(content(&t, table).width, 48.0);
}

#[test]
fn a_cell_overlapping_a_rowspan_cell_is_still_laid_out() {
    // `colspan` runs over the slot a rowspan cell holds: an authoring error, but both are laid out
    // (as in HTML) and nothing panics.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    td(&mut d, r0, &[], "a", cell_style());
    td(&mut d, r0, &[("rowspan", "2")], "b", cell_style());
    let r1 = tr(&mut d, table);
    let c = td(&mut d, r1, &[("colspan", "3")], "c", cell_style());
    let t = d.layout();
    assert_close(content(&t, c).x, 0.0);
    assert!(content(&t, c).width >= 16.0);
    super::assert_finite_box(t.root.as_ref().unwrap());
}

#[test]
fn rowspan_zero_spans_to_the_end_of_the_row_group() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let g0 = group(&mut d, table);
    let r0 = tr(&mut d, g0);
    let a = td(&mut d, r0, &[("rowspan", "0")], "a", cell_style());
    td(&mut d, r0, &[], "b", cell_style());
    for _ in 0..2 {
        let r = tr(&mut d, g0);
        td(&mut d, r, &[], "c", cell_style());
    }
    let g1 = group(&mut d, table);
    let r3 = tr(&mut d, g1);
    let e = td(&mut d, r3, &[], "e", cell_style());
    let t = d.layout();
    // Three rows tall, and not into the next group, whose cell is in the first column.
    assert_close(content(&t, a).height, 3.0 * 19.2);
    assert_close(content(&t, e).y, 3.0 * 19.2);
    assert_close(content(&t, e).x, 0.0);
}

#[test]
fn rowspan_never_leaves_the_row_group() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let g0 = group(&mut d, table);
    let r0 = tr(&mut d, g0);
    let a = td(&mut d, r0, &[("rowspan", "99999")], "a", cell_style());
    td(&mut d, r0, &[], "x", cell_style());
    let r1 = tr(&mut d, g0);
    td(&mut d, r1, &[], "b", cell_style());
    let g1 = group(&mut d, table);
    let r2 = tr(&mut d, g1);
    let c = td(&mut d, r2, &[], "c", cell_style());
    let t = d.layout();
    assert_close(content(&t, a).height, 2.0 * 19.2);
    assert_close(content(&t, c).x, 0.0);
    assert_close(content(&t, c).y, 2.0 * 19.2);
}

#[test]
fn invalid_rowspan_values_count_as_one() {
    for value in ["abc", "-1", "", "x2"] {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let table = d.el(body, "table", table_style(0.0));
        let r0 = tr(&mut d, table);
        let a = td(&mut d, r0, &[("rowspan", value)], "a", cell_style());
        let r1 = tr(&mut d, table);
        let b = td(&mut d, r1, &[], "b", cell_style());
        let t = d.layout();
        assert_close(content(&t, a).height, 19.2);
        assert_close(content(&t, b).x, 0.0);
    }
}

#[test]
fn span_attributes_only_apply_to_td_and_th() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = d.el(table, "tr", disp(Display::TableRow));
    let a = d
        .doc
        .create_element("div", vec![Attribute::new("colspan", "2")]);
    d.doc.append_child(r0, a).unwrap();
    d.styles.set(a, cell_style());
    d.text(a, "abcdefghij");
    let r1 = tr(&mut d, table);
    td(&mut d, r1, &[], "ab", cell_style());
    let c = td(&mut d, r1, &[], "cd", cell_style());
    let t = d.layout();
    assert_close(content(&t, a).width, 80.0);
    assert_close(content(&t, c).x, 80.0);
}

#[test]
fn th_cells_span_too_and_anonymous_cells_do_not() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    let th = d
        .doc
        .create_element("th", vec![Attribute::new("colspan", "2")]);
    d.doc.append_child(r0, th).unwrap();
    d.styles.set(th, cell_style());
    d.text(th, "abcdefghij");
    let r1 = tr(&mut d, table);
    td(&mut d, r1, &[], "ab", cell_style());
    // Text directly in a row gets an anonymous cell.
    d.text(r1, "cd");
    let t = d.layout();
    assert_close(content(&t, th).width, 80.0);
    assert_close(get(&t, r1).children[1].dimensions.content.x, 40.0);
}

#[test]
fn spans_and_the_area_cap_are_bounded() {
    // 300 columns in the first row and 999 rows below it: 300 000 slots are over the cap, so the
    // rows beyond `MAX_TABLE_SLOTS / 300` generate no box.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let g0 = group(&mut d, table);
    let r0 = tr(&mut d, g0);
    for _ in 0..300 {
        td(&mut d, r0, &[], "", cell_style());
    }
    for _ in 0..999 {
        let r = tr(&mut d, g0);
        td(&mut d, r, &[], "", cell_style());
    }
    let t = d.layout();
    assert_eq!(
        get(&t, g0).children.len(),
        crate::table_grid::MAX_TABLE_SLOTS / 300
    );
}

#[test]
fn cells_whose_area_exceeds_the_slot_budget_generate_no_box() {
    // Each cell covers 1000 slots; only MAX_TABLE_SLOTS / 1000 of them fit.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let g0 = group(&mut d, table);
    let mut rows = Vec::new();
    for _ in 0..300 {
        let r = tr(&mut d, g0);
        td(&mut d, r, &[("colspan", "1000")], "", cell_style());
        rows.push(r);
    }
    let t = d.layout();
    let with_cell = rows
        .iter()
        .filter(|&&r| find(t.root.as_ref().unwrap(), r).is_some_and(|b| !b.children.is_empty()))
        .count();
    assert_eq!(with_cell, crate::table_grid::MAX_TABLE_SLOTS / 1000);
}

#[test]
fn hostile_spans_stay_finite_and_fast() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(1e30));
    let g0 = group(&mut d, table);
    for i in 0..50 {
        let r = tr(&mut d, g0);
        td(
            &mut d,
            r,
            &[
                ("colspan", "1000"),
                ("rowspan", if i % 2 == 0 { "0" } else { "65534" }),
            ],
            "a b c",
            with(cell_style(), |s| {
                s.width = LPA::Px(f32::MAX);
                s.height = LPA::Px(f32::MAX);
                s.padding = Edges::all(LP::Px(1e30));
            }),
        );
        td(&mut d, r, &[("rowspan", "3")], "x", cell_style());
    }
    let t = d.layout();
    super::assert_finite_box(t.root.as_ref().unwrap());
}

// ------------------------------------------------------------- collapsed borders

/// A one-row collapsed table of two cells with the given cell styles.
fn two_cells(a: ComputedStyle, b: ComputedStyle) -> (Doc, NodeId, NodeId, NodeId) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", collapsed());
    let r0 = tr(&mut d, table);
    let ca = td(&mut d, r0, &[], "ab", a);
    let cb = td(&mut d, r0, &[], "cd", b);
    (d, table, ca, cb)
}

#[test]
fn collapsed_borders_ignore_spacing_and_share_the_line() {
    let a = bordered(cell_style(), 2.0, BorderStyle::Solid, RED);
    let b = bordered(cell_style(), 2.0, BorderStyle::Solid, RED);
    let (d, table, ca, cb) = two_cells(a, b);
    let t = d.layout();
    // Each cell holds half of each line: 1px on every side, and no 7px spacing.
    let ba = get(&t, ca).dimensions.border;
    assert_close(ba.left, 1.0);
    assert_close(ba.right, 1.0);
    assert_close(ba.top, 1.0);
    assert_close(ba.bottom, 1.0);
    assert_close(border_box(&t, ca).x, 0.0);
    assert_close(border_box(&t, ca).width, 18.0);
    assert_close(border_box(&t, cb).x, 18.0);
    assert_close(content(&t, table).width, 36.0);
    assert_close(content(&t, table).height, 19.2 + 2.0);
    let (v, h) = segments(&t, table);
    assert_eq!(v.len(), 3, "left, middle and right lines");
    assert_eq!(h.len(), 2, "top and bottom lines");
    // The middle line is centred on the shared edge.
    let mid = vline_at(&v, 18.0).unwrap();
    assert_close(mid.0.x, 17.0);
    assert_close(mid.1, 2.0);
    // The table itself has no border or padding of its own any more.
    assert_close(get(&t, table).dimensions.border.left, 0.0);
}

#[test]
fn the_wider_border_wins() {
    let a = with(cell_style(), |s| {
        s.border_width.right = 4.0;
        s.border_style.right = BorderStyle::Solid;
        s.border_color.right = RED;
    });
    let b = with(cell_style(), |s| {
        s.border_width.left = 2.0;
        s.border_style.left = BorderStyle::Double;
        s.border_color.left = BLUE;
    });
    let (d, table, ca, cb) = two_cells(a, b);
    let t = d.layout();
    let (v, _) = segments(&t, table);
    let line = v.iter().find(|s| s.3 == RED).expect("the red line");
    assert_close(line.1, 4.0);
    assert!(v.iter().all(|s| s.3 != BLUE));
    assert_close(get(&t, ca).dimensions.border.right, 2.0);
    assert_close(get(&t, cb).dimensions.border.left, 2.0);
}

#[test]
fn hidden_removes_the_border_whatever_its_width() {
    let a = with(cell_style(), |s| {
        s.border_width.right = 6.0;
        s.border_style.right = BorderStyle::Solid;
        s.border_color.right = RED;
    });
    let b = with(cell_style(), |s| s.border_style.left = BorderStyle::Hidden);
    let (d, table, ca, cb) = two_cells(a, b);
    let t = d.layout();
    let (v, _) = segments(&t, table);
    assert!(v.is_empty(), "no line at all: {v:?}");
    assert_close(get(&t, ca).dimensions.border.right, 0.0);
    assert_close(get(&t, cb).dimensions.border.left, 0.0);
    assert_close(border_box(&t, cb).x, border_box(&t, ca).width);
}

#[test]
fn hidden_beats_the_table_border() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = bordered(collapsed(), 5.0, BorderStyle::Solid, RED);
    let table = d.el(body, "table", style);
    let r0 = tr(&mut d, table);
    td(
        &mut d,
        r0,
        &[],
        "ab",
        with(cell_style(), |s| s.border_style.top = BorderStyle::Hidden),
    );
    td(&mut d, r0, &[], "cd", cell_style());
    let t = d.layout();
    let (v, h) = segments(&t, table);
    // The top line is gone over the first column only; the second keeps the table's border.
    assert_eq!(h.iter().filter(|s| s.1 == 5.0).count(), 2, "{h:?}");
    let top: Vec<_> = h.iter().filter(|s| s.0.y < 5.0).collect();
    assert_eq!(top.len(), 1);
    assert!(top[0].0.x >= 18.0 - 3.0, "starts at the second column");
    assert_eq!(v.len(), 2, "the outer left and right lines");
}

#[test]
fn equal_width_borders_are_ranked_by_style() {
    // double > solid > dashed > dotted > ridge > outset > groove > inset
    let order = [
        BorderStyle::Double,
        BorderStyle::Solid,
        BorderStyle::Dashed,
        BorderStyle::Dotted,
        BorderStyle::Ridge,
        BorderStyle::Outset,
        BorderStyle::Groove,
        BorderStyle::Inset,
    ];
    for (i, &stronger) in order.iter().enumerate() {
        for &weaker in &order[i + 1..] {
            for swap in [false, true] {
                let left = |s: BorderStyle, c: Color| {
                    with(cell_style(), |x| {
                        x.border_width.right = 4.0;
                        x.border_style.right = s;
                        x.border_color.right = c;
                    })
                };
                let right = |s: BorderStyle, c: Color| {
                    with(cell_style(), |x| {
                        x.border_width.left = 4.0;
                        x.border_style.left = s;
                        x.border_color.left = c;
                    })
                };
                let (a, b) = if swap {
                    (left(weaker, BLUE), right(stronger, RED))
                } else {
                    (left(stronger, RED), right(weaker, BLUE))
                };
                let (d, table, _, _) = two_cells(a, b);
                let t = d.layout();
                let (v, _) = segments(&t, table);
                assert_eq!(v.len(), 1, "{stronger:?} vs {weaker:?}");
                assert_eq!(v[0].2, stronger, "{stronger:?} vs {weaker:?} (swap {swap})");
                assert_eq!(v[0].3, RED);
            }
        }
    }
}

#[test]
fn a_tie_goes_to_the_cell_then_row_then_group_then_table_and_to_the_left() {
    // Two cells: the left one wins.
    let a = bordered(cell_style(), 3.0, BorderStyle::Solid, RED);
    let b = bordered(cell_style(), 3.0, BorderStyle::Solid, BLUE);
    let (d, table, _, _) = two_cells(a, b);
    let t = d.layout();
    let (v, _) = segments(&t, table);
    let mid: Vec<_> = v.iter().filter(|s| s.0.x > 5.0 && s.0.x < 30.0).collect();
    assert_eq!(mid.len(), 1);
    assert_eq!(mid[0].3, RED, "the left cell wins");

    // Left outer edge: cell over row over group over table.
    let build =
        |cell: Option<Color>, row: Option<Color>, grp: Option<Color>, tab: Option<Color>| {
            let edge = |c: Option<Color>| {
                move |s: &mut ComputedStyle| {
                    if let Some(c) = c {
                        s.border_width.left = 3.0;
                        s.border_style.left = BorderStyle::Solid;
                        s.border_color.left = c;
                    }
                }
            };
            let mut d = Doc::new();
            let (_, body) = d.html_body();
            let table = d.el(body, "table", with(collapsed(), edge(tab)));
            let g = d.el(
                table,
                "tbody",
                with(disp(Display::TableRowGroup), edge(grp)),
            );
            let r = d.el(g, "tr", with(disp(Display::TableRow), edge(row)));
            td(&mut d, r, &[], "ab", with(cell_style(), edge(cell)));
            let t = d.layout();
            let (v, _) = segments(&t, table);
            v.iter().find(|s| s.0.x < 4.0).map(|s| s.3)
        };
    assert_eq!(
        build(Some(RED), Some(GREEN), Some(BLUE), Some(BLUE)),
        Some(RED)
    );
    assert_eq!(build(None, Some(GREEN), Some(BLUE), Some(RED)), Some(GREEN));
    assert_eq!(build(None, None, Some(BLUE), Some(RED)), Some(BLUE));
    assert_eq!(build(None, None, None, Some(RED)), Some(RED));
    assert_eq!(build(None, None, None, None), None);
}

#[test]
fn a_wider_row_border_beats_a_cell_border() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", collapsed());
    let r = d.el(
        table,
        "tr",
        with(disp(Display::TableRow), |s| {
            s.border_width.left = 6.0;
            s.border_style.left = BorderStyle::Solid;
            s.border_color.left = GREEN;
        }),
    );
    let c = td(
        &mut d,
        r,
        &[],
        "ab",
        bordered(cell_style(), 2.0, BorderStyle::Solid, RED),
    );
    let t = d.layout();
    let (v, _) = segments(&t, table);
    let left: Vec<_> = v.iter().filter(|s| s.0.x < 8.0).collect();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].3, GREEN);
    assert_close(left[0].1, 6.0);
    // The cell holds the inner half (3px) of the left line and 1px of the right one.
    assert_close(get(&t, c).dimensions.border.left, 3.0);
    assert_close(get(&t, c).dimensions.border.right, 1.0);
}

#[test]
fn the_table_border_is_half_inside_and_half_outside() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(bordered(collapsed(), 6.0, BorderStyle::Solid, RED), |s| {
        s.padding = Edges::all(LP::Px(10.0));
    });
    let table = d.el(body, "table", style);
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[], "ab", cell_style());
    let t = d.layout();
    // Table padding does not apply; the border box is the cell's, which has the inner halves
    // (3px on every side) as its border.
    assert_close(content(&t, table).width, 16.0 + 6.0);
    assert_close(border_box(&t, a).x, 0.0);
    assert_close(get(&t, a).dimensions.border.left, 3.0);
    let (v, h) = segments(&t, table);
    let left = vline_at(&v, 1.0).unwrap();
    assert_close(left.0.x, -3.0);
    assert_close(left.1, 6.0);
    assert_close(h.iter().map(|s| s.0.y).fold(f32::MAX, f32::min), -3.0);
}

#[test]
fn spanning_cells_have_no_lines_inside() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", collapsed());
    let r0 = tr(&mut d, table);
    let top = td(
        &mut d,
        r0,
        &[("colspan", "2")],
        "abcd",
        bordered(cell_style(), 2.0, BorderStyle::Solid, RED),
    );
    let r1 = tr(&mut d, table);
    for _ in 0..2 {
        td(
            &mut d,
            r1,
            &[],
            "ab",
            bordered(cell_style(), 2.0, BorderStyle::Solid, RED),
        );
    }
    let t = d.layout();
    let (v, _) = segments(&t, table);
    // The middle line exists only beside the second row.
    let mid: Vec<_> = v.iter().filter(|s| s.0.x > 5.0 && s.0.x < 30.0).collect();
    assert_eq!(mid.len(), 1, "{v:?}");
    assert!(mid[0].0.y >= border_box(&t, top).y + border_box(&t, top).height - 1.1);
}

#[test]
fn equal_segments_merge_into_one_box_per_line() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", collapsed());
    for _ in 0..3 {
        let r = tr(&mut d, table);
        td(
            &mut d,
            r,
            &[],
            "ab",
            bordered(cell_style(), 2.0, BorderStyle::Solid, RED),
        );
    }
    let t = d.layout();
    let (v, h) = segments(&t, table);
    assert_eq!(v.len(), 2);
    assert_eq!(h.len(), 4);
}

#[test]
fn collapsed_tables_size_by_their_borders_and_honour_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(collapsed(), |s| s.width = LPA::Px(100.0));
    let table = d.el(body, "table", style);
    let r0 = tr(&mut d, table);
    td(
        &mut d,
        r0,
        &[],
        "ab",
        bordered(cell_style(), 4.0, BorderStyle::Solid, RED),
    );
    td(
        &mut d,
        r0,
        &[],
        "ab",
        bordered(cell_style(), 4.0, BorderStyle::Solid, RED),
    );
    let t = d.layout();
    assert_close(content(&t, table).width, 100.0);
    let (v, _) = segments(&t, table);
    assert_eq!(v.len(), 3);
}

// ------------------------------------------------------------------ captions

fn caption(d: &mut Doc, table: NodeId, text: &str, side: CaptionSide) -> NodeId {
    let c = d.el(
        table,
        "caption",
        with(disp(Display::TableCaption), |s| s.caption_side = side),
    );
    d.text(c, text);
    c
}

#[test]
fn a_bottom_caption_sits_below_the_grid() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(2.0));
    // Before the rows in the source, and still below them.
    let cap = caption(&mut d, table, "cap", CaptionSide::Bottom);
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[], "a", cell_style());
    let t = d.layout();
    assert_close(content(&t, a).y, 2.0);
    assert_close(content(&t, cap).y, 2.0 + 19.2 + 2.0);
    assert_close(content(&t, table).height, 2.0 + 19.2 + 2.0 + 19.2);
    // The caption still widens the table.
    assert_close(content(&t, table).width, 24.0);
    // Boxes in the table: the grid first, then the caption.
    assert_eq!(get(&t, table).children.last().unwrap().node, Some(cap));
}

#[test]
fn top_and_bottom_captions_sit_on_both_sides() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let top = caption(&mut d, table, "top", CaptionSide::Top);
    let bottom = caption(&mut d, table, "bottom", CaptionSide::Bottom);
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[], "a", cell_style());
    let t = d.layout();
    assert_close(content(&t, top).y, 0.0);
    assert_close(content(&t, a).y, 19.2);
    assert_close(content(&t, bottom).y, 38.4);
    assert_close(content(&t, table).height, 57.6);
    assert_close(content(&t, bottom).width, 48.0);
}

#[test]
fn a_table_height_puts_the_bottom_caption_at_the_bottom() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(0.0), |s| s.height = LPA::Px(100.0));
    let table = d.el(body, "table", style);
    let cap = caption(&mut d, table, "cap", CaptionSide::Bottom);
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[], "a", cell_style());
    let t = d.layout();
    assert_close(content(&t, table).height, 100.0);
    assert_close(content(&t, cap).y, 100.0 - 19.2);
    assert_close(content(&t, a).height, 100.0 - 19.2);
}

// ------------------------------------------------------------ vertical-align

/// A row with a 60px tall cell and a `text` cell aligned by `align`; returns the line top of the
/// second cell's text and its box.
fn aligned(align: VerticalAlign) -> (f32, f32) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    td(
        &mut d,
        r0,
        &[],
        "",
        with(cell_style(), |s| s.height = LPA::Px(60.0)),
    );
    let b = td(
        &mut d,
        r0,
        &[],
        "x",
        with(cell_style(), |s| s.vertical_align = align),
    );
    let t = d.layout();
    let b = get(&t, b);
    (b.lines[0].rect.y, b.dimensions.content.height)
}

#[test]
fn cells_align_their_content_at_the_top_middle_or_bottom() {
    let (top, h) = aligned(VerticalAlign::Top);
    assert_close(top, 0.0);
    assert_close(h, 60.0);
    let (mid, h) = aligned(VerticalAlign::Middle);
    assert_close(mid, (60.0 - 19.2) / 2.0);
    assert_close(h, 60.0);
    let (bottom, h) = aligned(VerticalAlign::Bottom);
    assert_close(bottom, 60.0 - 19.2);
    assert_close(h, 60.0);
}

/// Cells with `padding-top` 10, 0 and 0 and the alignments `aligns`; returns the baselines of
/// their first lines and the row height.
fn baselines(aligns: [VerticalAlign; 3]) -> ([f32; 3], f32) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    let pads = [10.0, 0.0, 0.0];
    let cells: Vec<NodeId> = (0..3)
        .map(|i| {
            td(
                &mut d,
                r0,
                &[],
                "x",
                with(cell_style(), |s| {
                    s.vertical_align = aligns[i];
                    s.padding.top = LP::Px(pads[i]);
                }),
            )
        })
        .collect();
    let t = d.layout();
    let bl = |n| get(&t, n).lines[0].baseline;
    (
        [bl(cells[0]), bl(cells[1]), bl(cells[2])],
        get(&t, r0).dimensions.content.height,
    )
}

#[test]
fn baseline_cells_share_a_baseline() {
    use VerticalAlign::*;
    let (b, h) = baselines([Baseline, Baseline, Top]);
    assert_close(b[0], b[1]);
    // The top aligned cell is not moved.
    assert!(b[2] < b[1]);
    assert_close(h, 10.0 + 19.2);
    // The same without any padding: everything on the same line.
    let (b, h) = baselines([Top, Baseline, Baseline]);
    assert_close(b[1], b[2]);
    assert_close(h, 10.0 + 19.2);
}

#[test]
fn values_other_than_top_middle_bottom_act_as_baseline() {
    use VerticalAlign::*;
    for other in [Sub, Super, TextTop, TextBottom, Length(LP::Px(3.0))] {
        let (b, h) = baselines([other, Baseline, other]);
        assert_close(b[0], b[1]);
        assert_close(b[2], b[1]);
        assert_close(h, 10.0 + 19.2);
    }
}

#[test]
fn a_rowspan_cell_is_aligned_in_its_rows() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    let a = td(
        &mut d,
        r0,
        &[("rowspan", "2")],
        "x",
        with(cell_style(), |s| s.vertical_align = VerticalAlign::Middle),
    );
    td(&mut d, r0, &[], "y", cell_style());
    let r1 = tr(&mut d, table);
    td(&mut d, r1, &[], "z", cell_style());
    let t = d.layout();
    assert_close(get(&t, a).lines[0].rect.y, 9.6);
    // A baseline-aligned cell that spans rows is aligned to the top.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    let a = td(&mut d, r0, &[("rowspan", "2")], "x", cell_style());
    td(&mut d, r0, &[], "y", cell_style());
    let r1 = tr(&mut d, table);
    td(&mut d, r1, &[], "z", cell_style());
    let t = d.layout();
    assert_close(get(&t, a).lines[0].rect.y, 0.0);
}

#[test]
fn content_moves_with_its_nested_boxes_and_positioned_children() {
    // A block child of a bottom aligned cell, and an absolutely positioned child, move along.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let r0 = tr(&mut d, table);
    td(
        &mut d,
        r0,
        &[],
        "",
        with(cell_style(), |s| s.height = LPA::Px(60.0)),
    );
    let b = td(
        &mut d,
        r0,
        &[],
        "",
        with(cell_style(), |s| {
            s.vertical_align = VerticalAlign::Bottom;
            s.position = lode_css::Position::Relative;
        }),
    );
    let inner = d.el(b, "div", block());
    d.text(inner, "x");
    let abs = d.el(
        b,
        "div",
        with(block(), |s| {
            s.position = lode_css::Position::Absolute;
            s.height = LPA::Px(5.0);
            s.width = LPA::Px(5.0);
        }),
    );
    let t = d.layout();
    assert_close(content(&t, inner).y, 60.0 - 19.2);
    assert_close(content(&t, abs).y, 60.0 - 19.2 + 19.2);
}

// ---------------------------------------------------------------- empty-cells

#[test]
fn empty_cells_hide_removes_background_and_borders_of_empty_cells() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(2.0));
    let r0 = tr(&mut d, table);
    let style = with(bordered(cell_style(), 1.0, BorderStyle::Solid, RED), |s| {
        s.background_color = BLUE;
        s.empty_cells = EmptyCells::Hide;
    });
    let empty = td(&mut d, r0, &[], "", style.clone());
    let blank = td(&mut d, r0, &[], "  ", style.clone());
    let full = td(&mut d, r0, &[], "x", style.clone());
    let shown = td(
        &mut d,
        r0,
        &[],
        "",
        with(style, |s| s.empty_cells = EmptyCells::Show),
    );
    let t = d.layout();
    for n in [empty, blank] {
        let b = get(&t, n);
        assert_eq!(b.style.background_color, Color::TRANSPARENT);
        assert!(!b.style.border_style.top.paints());
        // The layout is the same.
        assert_close(b.dimensions.border.top, 1.0);
    }
    for n in [full, shown] {
        let b = get(&t, n);
        assert_eq!(b.style.background_color, BLUE);
        assert!(b.style.border_style.top.paints());
    }
}

#[test]
fn empty_cells_does_not_apply_in_the_collapsing_model() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", collapsed());
    let r0 = tr(&mut d, table);
    let c = td(
        &mut d,
        r0,
        &[],
        "",
        with(bordered(cell_style(), 2.0, BorderStyle::Solid, RED), |s| {
            s.background_color = BLUE;
            s.empty_cells = EmptyCells::Hide;
        }),
    );
    let t = d.layout();
    assert_eq!(get(&t, c).style.background_color, BLUE);
    let (v, _) = segments(&t, table);
    assert_eq!(v.len(), 2);
}
