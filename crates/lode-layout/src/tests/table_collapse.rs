//! `visibility: collapse` on table rows, row groups, columns and column groups (CSS 2.1 §17.5.5):
//! the collapsed track takes no size and no `border-spacing` but still counts when the other
//! tracks are sized; cells that span into it are clipped to the tracks that remain.
//!
//! Fake metrics at 16px: 8px per character. Cells here are `50 x 20` px boxes.

use lode_css::{ComputedStyle, Display, LengthPercentageAuto as LPA, Overflow, Visibility};

use super::table_part3::{
    assert_close, col, colgroup, content, disp, el_attrs, px_table, table, td, tr, with,
};
use super::*;

fn collapsed(display: Display) -> ComputedStyle {
    with(disp(display), |s| s.visibility = Visibility::Collapse)
}

fn cell() -> ComputedStyle {
    with(disp(Display::TableCell), |s| {
        s.width = LPA::Px(50.0);
        s.height = LPA::Px(20.0);
    })
}

fn spaced(sp: f32) -> ComputedStyle {
    with(table(None, false), |s| s.border_spacing = (sp, sp))
}

fn shown(tree: &LayoutTree, n: NodeId) -> bool {
    find(tree.root.as_ref().expect("root box"), n).is_some()
}

/// A table with one cell per row in column 0, `n` rows; `collapse` lists the collapsed rows.
fn rows(style: ComputedStyle, n: usize, collapse: &[usize]) -> (Doc, NodeId, Vec<NodeId>) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", style);
    let mut cells = Vec::new();
    for i in 0..n {
        let r = if collapse.contains(&i) {
            d.el(t, "tr", collapsed(Display::TableRow))
        } else {
            tr(&mut d, t)
        };
        cells.push(td(&mut d, r, "", cell()));
    }
    (d, t, cells)
}

/// A `td` with one attribute (`rowspan` / `colspan`).
fn td_attr(d: &mut Doc, row: NodeId, attr: (&str, &str), style: ComputedStyle) -> NodeId {
    el_attrs(d, row, "td", &[attr], style)
}

#[test]
fn a_collapsed_row_takes_no_height_and_its_cells_are_not_shown() {
    let (d, t, c) = rows(table(None, false), 3, &[1]);
    let tree = d.layout();
    assert!(!shown(&tree, c[1]));
    let (y0, y2) = (content(&tree, c[0]).y, content(&tree, c[2]).y);
    assert_close(y2 - y0, 20.0);
    assert_close(content(&tree, t).height, 40.0);
}

#[test]
fn spacing_next_to_a_collapsed_row_is_removed_too() {
    // Uncollapsed: 4 spacings + 3 rows = 20 + 60. Collapsed: 3 spacings + 2 rows = 15 + 40.
    let (d, t, _) = rows(spaced(5.0), 3, &[]);
    assert_close(content(&d.layout(), t).height, 5.0 * 4.0 + 60.0);
    let (d, t, c) = rows(spaced(5.0), 3, &[1]);
    let tree = d.layout();
    assert_close(content(&tree, t).height, 5.0 * 3.0 + 40.0);
    assert_close(content(&tree, c[2]).y - content(&tree, c[0]).y, 25.0);
}

#[test]
fn a_collapsed_row_group_collapses_all_its_rows_even_visible_ones() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let g0 = d.el(t, "tbody", disp(Display::TableRowGroup));
    let r0 = tr(&mut d, g0);
    let a = td(&mut d, r0, "", cell());
    let g1 = d.el(t, "tbody", collapsed(Display::TableRowGroup));
    let visible_row = with(disp(Display::TableRow), |s| {
        s.visibility = Visibility::Visible
    });
    let mut gone = Vec::new();
    for _ in 0..2 {
        let r = d.el(g1, "tr", visible_row.clone());
        let visible_cell = with(cell(), |s| s.visibility = Visibility::Visible);
        gone.push(td(&mut d, r, "", visible_cell));
    }
    let g2 = d.el(t, "tbody", disp(Display::TableRowGroup));
    let r2 = tr(&mut d, g2);
    let b = td(&mut d, r2, "", cell());
    let tree = d.layout();
    assert!(gone.iter().all(|c| !shown(&tree, *c)));
    assert_close(content(&tree, b).y - content(&tree, a).y, 20.0);
    assert_close(content(&tree, t).height, 40.0);
    assert_close(get(&tree, g1).dimensions.content.height, 0.0);
}

#[test]
fn a_collapsed_row_still_counts_for_the_rows_it_shares_with_spanning_cells() {
    // A rowspan=3 cell 100px tall grows the three 0px rows to a third each; collapsing the
    // middle one leaves two thirds and the cell is clipped to them.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let tall = with(disp(Display::TableCell), |s| {
        s.width = LPA::Px(50.0);
        s.height = LPA::Px(100.0);
    });
    let r0 = tr(&mut d, t);
    let a = td_attr(&mut d, r0, ("rowspan", "3"), tall);
    let b0 = td(&mut d, r0, "", disp(Display::TableCell));
    let r1 = d.el(t, "tr", collapsed(Display::TableRow));
    td(&mut d, r1, "", disp(Display::TableCell));
    let r2 = tr(&mut d, t);
    let b2 = td(&mut d, r2, "", disp(Display::TableCell));
    let tree = d.layout();
    let third = 100.0 / 3.0;
    assert_close(content(&tree, a).height, 2.0 * third);
    assert_close(content(&tree, b2).y - content(&tree, b0).y, third);
    assert_close(content(&tree, t).height, 2.0 * third);
    assert_eq!(get(&tree, a).style.overflow_y, Overflow::Hidden);
    assert_eq!(get(&tree, a).style.overflow_x, Overflow::Visible);
}

#[test]
fn a_cell_that_starts_in_a_collapsed_row_and_spans_on_is_clipped() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r0 = d.el(t, "tr", collapsed(Display::TableRow));
    let a = td_attr(&mut d, r0, ("rowspan", "2"), cell());
    let r1 = tr(&mut d, t);
    let b = td(&mut d, r1, "", disp(Display::TableCell));
    let tree = d.layout();
    // The rows are 10px each (a 20px cell over two rows); only the second remains.
    assert_close(content(&tree, a).height, 10.0);
    assert_close(content(&tree, a).y, content(&tree, b).y);
    assert_close(content(&tree, t).height, 10.0);
}

/// One row of `n` cells (50 wide), `collapse` lists the collapsed `<col>`s.
fn cols(style: ComputedStyle, n: usize, collapse: &[usize]) -> (Doc, NodeId, Vec<NodeId>) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", style);
    for i in 0..n {
        let s = if collapse.contains(&i) {
            collapsed(Display::TableColumn)
        } else {
            disp(Display::TableColumn)
        };
        col(&mut d, t, &[], s);
    }
    let r = tr(&mut d, t);
    let cells = (0..n).map(|_| td(&mut d, r, "", cell())).collect();
    (d, t, cells)
}

#[test]
fn a_collapsed_column_takes_no_width_and_the_others_keep_theirs() {
    let (d, t, c) = cols(table(None, false), 3, &[1]);
    let tree = d.layout();
    assert!(!shown(&tree, c[1]));
    let (x0, x2) = (content(&tree, c[0]).x, content(&tree, c[2]).x);
    assert_close(x2 - x0, 50.0);
    assert_close(content(&tree, c[2]).width, 50.0);
    assert_close(content(&tree, t).width, 100.0);
}

#[test]
fn collapsed_columns_keep_their_share_of_a_wider_table() {
    // 300px over three columns is 100 each; the table loses the middle one.
    let (d, t, c) = cols(px_table(300.0, false), 3, &[1]);
    let tree = d.layout();
    assert_close(content(&tree, c[0]).width, 100.0);
    assert_close(content(&tree, c[2]).width, 100.0);
    assert_close(content(&tree, c[2]).x - content(&tree, c[0]).x, 100.0);
    assert_close(content(&tree, t).width, 200.0);
}

#[test]
fn spacing_next_to_a_collapsed_column_is_removed_too() {
    let (d, t, c) = cols(spaced(4.0), 3, &[1]);
    let tree = d.layout();
    // 4 + 50 + 4 + 50 + 4.
    assert_close(content(&tree, t).width, 112.0);
    assert_close(content(&tree, c[2]).x - content(&tree, c[0]).x, 54.0);
}

#[test]
fn a_collapsed_column_group_collapses_its_columns_even_visible_ones() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    col(&mut d, t, &[], disp(Display::TableColumn));
    let g = colgroup(&mut d, t, &[], collapsed(Display::TableColumnGroup));
    let visible = with(disp(Display::TableColumn), |s| {
        s.visibility = Visibility::Visible
    });
    col(&mut d, g, &[], visible);
    col(&mut d, g, &[], collapsed(Display::TableColumn));
    col(&mut d, t, &[], disp(Display::TableColumn));
    let r = tr(&mut d, t);
    let c: Vec<NodeId> = (0..4).map(|_| td(&mut d, r, "", cell())).collect();
    let tree = d.layout();
    assert!(!shown(&tree, c[1]) && !shown(&tree, c[2]));
    assert_close(content(&tree, c[3]).x - content(&tree, c[0]).x, 50.0);
    assert_close(content(&tree, t).width, 100.0);
}

#[test]
fn a_colspan_cell_over_a_collapsed_column_is_clipped_to_the_others() {
    // Row 0: one cell over all three columns; row 1: three cells (which size the columns).
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    for i in 0..3 {
        let s = if i == 1 {
            collapsed(Display::TableColumn)
        } else {
            disp(Display::TableColumn)
        };
        col(&mut d, t, &[], s);
    }
    let r0 = tr(&mut d, t);
    let wide = td_attr(&mut d, r0, ("colspan", "3"), disp(Display::TableCell));
    d.text(wide, "x");
    let r1 = tr(&mut d, t);
    let c: Vec<NodeId> = (0..3).map(|_| td(&mut d, r1, "", cell())).collect();
    let tree = d.layout();
    let w = content(&tree, wide);
    assert_close(w.x, content(&tree, c[0]).x);
    assert_close(w.width, 100.0);
    assert_eq!(get(&tree, wide).style.overflow_x, Overflow::Hidden);
    assert_close(content(&tree, t).width, 100.0);
}

#[test]
fn a_colspan_cell_starting_in_a_collapsed_column_starts_at_the_next_column() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    col(&mut d, t, &[], collapsed(Display::TableColumn));
    col(&mut d, t, &[], disp(Display::TableColumn));
    let r0 = tr(&mut d, t);
    let wide = td_attr(&mut d, r0, ("colspan", "2"), disp(Display::TableCell));
    let r1 = tr(&mut d, t);
    let a = td(&mut d, r1, "", cell());
    let b = td(&mut d, r1, "", cell());
    let tree = d.layout();
    assert!(!shown(&tree, a));
    assert_close(content(&tree, wide).x, content(&tree, b).x);
    assert_close(content(&tree, wide).width, 50.0);
}

#[test]
fn every_row_or_every_column_collapsed_leaves_an_empty_table() {
    let (d, t, c) = rows(spaced(5.0), 2, &[0, 1]);
    let tree = d.layout();
    assert!(c.iter().all(|n| !shown(&tree, *n)));
    assert_close(content(&tree, t).height, 0.0);
    let (d, t, _) = cols(spaced(5.0), 2, &[0, 1]);
    assert_close(content(&d.layout(), t).width, 0.0);
}

#[test]
fn a_table_height_is_shared_among_the_rows_that_remain() {
    let style = with(table(None, false), |s| s.height = LPA::Px(100.0));
    let (d, t, c) = rows(style, 3, &[1]);
    let tree = d.layout();
    assert_close(content(&tree, t).height, 100.0);
    assert_close(content(&tree, c[0]).height, 50.0);
    assert_close(content(&tree, c[2]).height, 50.0);
}

#[test]
fn a_table_that_computes_to_collapse_collapses_nothing() {
    // `visibility: collapse` inherited from an ancestor makes rows compute to `collapse` too;
    // the table is then only hidden, it keeps its size.
    let style = with(table(None, false), |s| s.visibility = Visibility::Collapse);
    let (d, t, c) = rows(style, 3, &[0, 1, 2]);
    let tree = d.layout();
    assert!(c.iter().all(|n| shown(&tree, *n)));
    assert_close(content(&tree, t).height, 60.0);
}

#[test]
fn collapse_outside_tables_changes_no_layout() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(
        body,
        "div",
        with(block(), |s| s.visibility = Visibility::Collapse),
    );
    d.text(p, "abc");
    let q = d.el(body, "div", block());
    d.text(q, "abc");
    let tree = d.layout();
    assert_close(content(&tree, p).height, content(&tree, q).height);
    assert!(content(&tree, p).height > 0.0);
}
