//! End to end: `visibility: collapse` on table rows, row groups, columns and column groups,
//! through parse, the UA style sheet, layout and paint. A collapsed track paints exactly like a
//! table in which it does not exist, except that it still counts when the others are sized.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn view(html: &str, w: u32, h: u32) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

/// Cells 40 x 20 with no padding, no spacing.
const BASE: &str = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
    table{border-spacing:0}td{width:40px;height:20px;padding:0}</style>";

fn render(body: &str) -> Frame {
    view(&format!("{BASE}{body}"), 300, 120).render()
}

fn assert_same(a: &Frame, b: &Frame) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    assert!(a.rgba == b.rgba, "the frames differ");
}

#[test]
fn a_collapsed_row_paints_like_a_table_without_it() {
    let collapsed = render(
        "<table><tr style='background:red'><td></td></tr>\
         <tr style='visibility:collapse;background:green'><td style='background:blue'></td></tr>\
         <tr style='background:blue'><td></td></tr></table>",
    );
    let removed = render(
        "<table><tr style='background:red'><td></td></tr>\
         <tr style='background:blue'><td></td></tr></table>",
    );
    assert_same(&collapsed, &removed);
    assert_eq!(px(&collapsed, 10, 10), RED);
    assert_eq!(px(&collapsed, 10, 30), BLUE, "the third row moved up");
    assert_eq!(px(&collapsed, 10, 50), WHITE, "the table is 40px tall");
}

#[test]
fn a_visible_cell_in_a_collapsed_row_is_not_painted() {
    let f = render(
        "<table><tr style='visibility:collapse'>\
         <td style='visibility:visible;background:red'>text</td></tr>\
         <tr><td style='background:green'></td></tr></table>",
    );
    assert_eq!(px(&f, 10, 10), GREEN);
    assert_eq!(px(&f, 10, 30), WHITE);
}

#[test]
fn a_collapsed_row_group_removes_its_rows_and_the_spacing_around_them() {
    let collapsed = render(
        "<table style='border-spacing:4px'><tbody><tr><td style='background:red'></td></tr></tbody>\
         <tbody style='visibility:collapse'><tr><td style='background:green'></td></tr>\
         <tr style='visibility:visible'><td style='background:green'></td></tr></tbody>\
         <tbody><tr><td style='background:blue'></td></tr></tbody></table>",
    );
    let removed = render(
        "<table style='border-spacing:4px'><tbody><tr><td style='background:red'></td></tr></tbody>\
         <tbody><tr><td style='background:blue'></td></tr></tbody></table>",
    );
    assert_same(&collapsed, &removed);
    assert_eq!(px(&collapsed, 10, 10), RED, "cells start 4px in");
    assert_eq!(
        px(&collapsed, 10, 26),
        WHITE,
        "one spacing between the rows"
    );
    assert_eq!(px(&collapsed, 10, 35), BLUE);
}

#[test]
fn a_collapsed_column_paints_like_a_table_without_it() {
    let collapsed = render(
        "<table><col style='background:red'><col style='visibility:collapse;background:green'>\
         <col style='background:blue'>\
         <tr><td></td><td style='background:green'></td><td></td></tr>\
         <tr><td></td><td></td><td></td></tr></table>",
    );
    let removed = render(
        "<table><col style='background:red'><col style='background:blue'>\
         <tr><td></td><td></td></tr><tr><td></td><td></td></tr></table>",
    );
    assert_same(&collapsed, &removed);
    assert_eq!(px(&collapsed, 10, 10), RED);
    assert_eq!(px(&collapsed, 50, 10), BLUE, "the third column moved left");
    assert_eq!(px(&collapsed, 90, 10), WHITE, "the table is 80px wide");
}

#[test]
fn a_collapsed_column_group_removes_all_its_columns() {
    let collapsed = render(
        "<table><colgroup style='visibility:collapse'><col style='visibility:visible'><col>\
         </colgroup><col style='background:red'>\
         <tr><td style='background:green'></td><td style='background:green'></td><td></td></tr>\
         </table>",
    );
    let removed = render("<table><col style='background:red'><tr><td></td></tr></table>");
    assert_same(&collapsed, &removed);
    assert_eq!(px(&collapsed, 10, 10), RED);
    assert_eq!(px(&collapsed, 50, 10), WHITE);
}

#[test]
fn the_other_columns_keep_the_widths_the_collapsed_one_gave_them() {
    // The table is 240px wide; with the middle column collapsed it is 160px and the other
    // columns are still 80px each (not 120).
    let f = render(
        "<table style='width:240px;table-layout:fixed'><col style='visibility:collapse'>\
         <tr><td style='width:auto;background:green'></td><td style='width:auto;background:red'></td>\
         <td style='width:auto;background:blue'></td></tr></table>",
    );
    assert_eq!(px(&f, 10, 10), RED, "the first column is collapsed");
    assert_eq!(px(&f, 79, 10), RED);
    assert_eq!(px(&f, 81, 10), BLUE);
    assert_eq!(px(&f, 159, 10), BLUE);
    assert_eq!(px(&f, 161, 10), WHITE);
}

#[test]
fn a_colspan_cell_over_a_collapsed_column_is_clipped() {
    let f = render(
        "<table><col><col style='visibility:collapse'><col>\
         <tr><td colspan=3 style='width:auto;background:red;white-space:nowrap'>\
         <div style='width:120px;height:20px;background:blue'></div></td></tr>\
         <tr><td></td><td></td><td></td></tr></table>",
    );
    // Visible: columns 0 and 2, 80px. The 120px child is laid out at full size and clipped.
    assert_eq!(px(&f, 10, 10), BLUE);
    assert_eq!(px(&f, 79, 10), BLUE);
    assert_eq!(px(&f, 81, 10), WHITE, "clipped to the remaining columns");
}

#[test]
fn a_rowspan_cell_across_a_collapsed_row_is_clipped() {
    let f = render(
        "<table><tr><td rowspan=3 style='height:auto'>\
         <div style='width:40px;height:90px;background:red'></div></td>\
         <td style='background:green'></td></tr>\
         <tr style='visibility:collapse'><td></td></tr>\
         <tr><td style='background:blue'></td></tr></table>",
    );
    // The rows are 30px each; two remain, so the table is 60px tall and the cell is clipped.
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 10, 59), RED);
    assert_eq!(px(&f, 10, 61), WHITE, "clipped to the remaining rows");
    assert_eq!(px(&f, 50, 10), GREEN);
    assert_eq!(px(&f, 50, 40), BLUE);
}

#[test]
fn collapse_outside_a_table_acts_as_hidden() {
    let f = render(
        "<div style='visibility:collapse;background:red;height:20px'>\
         <span style='background:green'>text</span>\
         <span style='visibility:visible;background:blue;display:inline-block;width:20px;height:20px'>\
         </span></div><div style='background:green;height:20px'></div>",
    );
    assert_eq!(px(&f, 100, 10), WHITE, "the box itself is not painted");
    assert_eq!(px(&f, 5, 30), GREEN, "but it keeps its 20px of height");
    // A visible descendant of a collapsed (hidden) element paints.
    let blue = (0..300u32).any(|x| px(&f, x, 10) == BLUE);
    assert!(blue);
}

#[test]
fn a_table_inside_a_collapsed_box_keeps_its_size() {
    let f = render(
        "<div style='visibility:collapse'><table><tr><td style='background:red'></td></tr>\
         <tr><td style='background:red'></td></tr></table></div>\
         <div style='background:green;height:20px'></div>",
    );
    assert_eq!(px(&f, 10, 10), WHITE);
    assert_eq!(px(&f, 10, 50), GREEN, "the table still takes its 40px");
}

#[test]
fn collapsed_borders_of_a_collapsed_row_are_not_painted() {
    let f = render(
        "<style>table{border-collapse:collapse}td{border:2px solid black}</style>\
         <table><tr><td></td></tr><tr style='visibility:collapse'><td></td></tr>\
         <tr><td></td></tr></table>",
    );
    // Rows are 20px content + 2px border each; the collapsed row keeps no height. The left
    // border runs down the two remaining rows.
    assert_eq!(px(&f, 0, 10), BLACK, "left border of the first row");
    assert_eq!(
        px(&f, 0, 30),
        BLACK,
        "left border of the third row, right below"
    );
    assert_eq!(px(&f, 20, 10), WHITE, "inside a cell");
    assert_eq!(px(&f, 0, 70), WHITE, "below the table");
}

#[test]
fn hostile_collapsed_tables_do_not_hang_or_panic() {
    for body in [
        "<table style='border-spacing:1e30px'><col style='visibility:collapse' span=1000>\
         <tr style='visibility:collapse'><td colspan=1000 rowspan=65000></td></tr></table>",
        "<table style='width:1e30px;height:1e30px;border-collapse:collapse'>\
         <colgroup style='visibility:collapse'><col span=99999></colgroup>\
         <tbody style='visibility:collapse'><tr><td rowspan=0>x</td></tr></tbody>\
         <tr><td colspan=3 style='border:1e9px solid red'></td></tr></table>",
        "<table><caption>c</caption><col style='visibility:collapse'><tr><td></td></tr></table>",
    ] {
        let _ = render(body);
    }
}
