//! End to end: tables through parse (with the HTML table insertion modes), the UA style sheet,
//! layout, paint and hit testing.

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

const BASE: &str = "<!DOCTYPE html><style>body{margin:0;background:#fff}\
    td{width:50px;height:20px;padding:0}</style>";

#[test]
fn cells_paint_side_by_side_with_the_default_spacing() {
    // The UA style sheet gives `table` a 2px `border-spacing`.
    let mut v = view(
        &format!(
            "{BASE}<table><tr><td style='background:red'></td>\
             <td style='background:blue'></td></tr></table>"
        ),
        200,
        100,
    );
    let f = v.render();
    assert_eq!(px(&f, 1, 10), WHITE, "spacing before the first cell");
    assert_eq!(px(&f, 2, 2), RED);
    assert_eq!(px(&f, 51, 21), RED);
    assert_eq!(px(&f, 52, 10), WHITE, "spacing between the cells");
    assert_eq!(px(&f, 54, 10), BLUE);
    assert_eq!(px(&f, 103, 10), BLUE);
    assert_eq!(px(&f, 104, 10), WHITE);
    assert_eq!(px(&f, 10, 22), WHITE, "below the cell");
}

#[test]
fn header_group_paints_above_the_body_and_footer_below_whatever_the_source_order() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}</style><table>\
             <tfoot><tr><td style='background:green'></td></tr></tfoot>\
             <tbody><tr><td style='background:red'></td></tr></tbody>\
             <thead><tr><td style='background:blue'></td></tr></thead></table>"
        ),
        200,
        100,
    );
    let f = v.render();
    assert_eq!(px(&f, 10, 10), BLUE);
    assert_eq!(px(&f, 10, 30), RED);
    assert_eq!(px(&f, 10, 50), GREEN);
}

#[test]
fn display_values_build_a_table_from_divs_and_a_stray_cell_works() {
    let mut v = view(
        &format!(
            "{BASE}<style>.t{{display:table}}.r{{display:table-row}}\
             .c{{display:table-cell}}</style>\
             <div class=t style='border-spacing:0'><div class=r>\
             <div class=c style='background:red;width:50px;height:20px'></div>\
             <div class=c style='background:blue;width:50px;height:20px'></div></div></div>\
             <div class=c style='background:green;margin-top:40px;width:50px;height:20px'></div>"
        ),
        200,
        100,
    );
    let f = v.render();
    assert_eq!(px(&f, 25, 10), RED);
    assert_eq!(px(&f, 75, 10), BLUE);
    assert_eq!(px(&f, 125, 10), WHITE);
    // The stray cell sits in an anonymous table below (cells ignore their margin).
    assert_eq!(px(&f, 25, 30), GREEN);
}

#[test]
fn th_is_centred_and_a_caption_is_above() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0;background:#fff;font:16px monospace}\
         table{border-spacing:0;width:200px}th,td{padding:0}caption{background:red}</style>\
         <table><caption>cap</caption><tr><th style='background:blue'>x</th></tr></table>",
        200,
        100,
    );
    let f = v.render();
    // The caption fills the top line, the header cell the line below.
    assert_eq!(px(&f, 190, 2), RED);
    assert_eq!(px(&f, 190, 25), BLUE);
    // Centred text: the left part of the cell shows only the background.
    assert_eq!(px(&f, 5, 25), BLUE);
}

#[test]
fn hit_testing_finds_cells_rows_and_the_table() {
    let v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:4px}}</style><table id=t>\
             <tr id=r><td id=a></td><td id=b></td></tr></table>"
        ),
        200,
        100,
    );
    let hit = |x: f32, y: f32| v.hit_test(x, y).map(|r| r.id.unwrap_or(r.tag));
    assert_eq!(hit(10.0, 10.0).as_deref(), Some("a"));
    assert_eq!(hit(70.0, 10.0).as_deref(), Some("b"));
    // In the spacing the row is not hit (it spans the cells), the table is.
    assert_eq!(hit(2.0, 10.0).as_deref(), Some("t"));
    assert_eq!(hit(56.0, 10.0).as_deref(), Some("r"));
}

#[test]
fn tables_in_inline_blocks_flex_items_and_overflow_clips() {
    let mut v = view(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         table{border-spacing:0}td{padding:0;width:30px;height:10px;background:red}\
         .f{display:flex}.ib{display:inline-block;overflow:hidden;height:5px;background:blue;vertical-align:top}\
         </style>\
         <div class=f><table><tr><td></td><td></td></tr></table><div style='width:10px;\
         height:10px;background:green'></div></div>\
         <span class=ib><table><tr><td></td></tr></table></span>",
        200,
        100,
    );
    let f = v.render();
    // The flex item table is 60px wide; the next item starts right after it.
    assert_eq!(px(&f, 59, 5), RED);
    assert_eq!(px(&f, 61, 5), GREEN);
    // The inline-block is 30px wide, 5px tall and clips its table.
    assert_eq!(px(&f, 10, 12), RED);
    assert_eq!(px(&f, 10, 16), WHITE);
}

#[test]
fn a_positioned_cell_with_z_index_paints_over_the_next_row() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}</style><table>\
             <tr><td style='background:red;position:relative;top:10px;z-index:1'></td></tr>\
             <tr><td style='background:blue'></td></tr></table>"
        ),
        200,
        100,
    );
    let f = v.render();
    // The red cell (y 10..30 after its offset) covers the top of the blue one (y 20..40).
    assert_eq!(px(&f, 10, 25), RED);
    assert_eq!(px(&f, 10, 35), BLUE);
    assert_eq!(px(&f, 10, 5), WHITE);
}

#[test]
fn hostile_tables_do_not_hang_or_panic() {
    // Thousands of cells and deeply nested tables render without panicking.
    let mut html = String::from("<!DOCTYPE html><table>");
    for _ in 0..300 {
        html.push_str("<tr>");
        for _ in 0..30 {
            html.push_str("<td>a</td>");
        }
        html.push_str("</tr>");
    }
    html.push_str("</table>");
    let mut v = view(&html, 200, 100);
    let _ = v.render();
    let mut nested = String::from("<!DOCTYPE html>");
    for _ in 0..60 {
        nested.push_str("<table><tr><td>");
    }
    nested.push('x');
    let mut v = view(&nested, 200, 100);
    let _ = v.render();
}

// ------------------------------------------------------------------------ part 2

#[test]
fn colspan_and_rowspan_cells_paint_over_the_slots_they_span() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}</style><table>\
             <tr><td colspan=2 style='background:red'></td><td rowspan=2 style='background:green'></td></tr>\
             <tr><td style='background:blue'></td><td></td></tr></table>"
        ),
        300,
        100,
    );
    let f = v.render();
    // The first cell is as wide as the two columns under it, the last as tall as both rows.
    assert_eq!(px(&f, 5, 10), RED);
    assert_eq!(px(&f, 95, 10), RED);
    assert_eq!(px(&f, 5, 30), BLUE);
    assert_eq!(px(&f, 55, 30), WHITE);
    assert_eq!(px(&f, 105, 10), GREEN);
    assert_eq!(px(&f, 105, 35), GREEN);
    assert_eq!(px(&f, 105, 41), WHITE);
}

#[test]
fn a_rowspan_cell_paints_over_the_background_of_the_next_row() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}</style><table>\
             <tr><td rowspan=2 style='background:red'></td><td style='background:blue'></td></tr>\
             <tr style='background:green'><td></td></tr></table>"
        ),
        300,
        100,
    );
    let f = v.render();
    assert_eq!(px(&f, 10, 30), RED, "the cell, not the row background");
    assert_eq!(px(&f, 60, 30), GREEN, "the row behind the next cell");
    assert_eq!(px(&f, 60, 10), BLUE);
}

#[test]
fn invalid_and_huge_span_attributes_render() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}</style><table>\
             <tr><td colspan=0 style='background:red'></td>\
             <td colspan=abc rowspan=-3 style='background:blue'></td>\
             <td colspan=99999999999999999999 rowspan=99999999999 style='background:green'></td></tr>\
             <tr><td></td></tr></table>"
        ),
        300,
        100,
    );
    let f = v.render();
    assert_eq!(px(&f, 25, 10), RED);
    assert_eq!(px(&f, 75, 10), BLUE);
    assert_eq!(px(&f, 125, 10), GREEN);
    // The huge rowspan stops at the end of the row group.
    assert_eq!(px(&f, 125, 35), GREEN);
    assert_eq!(px(&f, 125, 41), WHITE);
}

const COLLAPSED: &str = "<style>table{border-collapse:collapse;border-spacing:9px}\
    td{border:2px solid red}</style>";

#[test]
fn collapsed_borders_are_painted_on_the_grid_lines() {
    let mut v = view(
        &format!("{BASE}{COLLAPSED}<table><tr><td></td><td></td></tr></table>"),
        300,
        100,
    );
    let f = v.render();
    // Cells are 50px wide plus half of the 2px lines on each side; the spacing is ignored.
    // The middle line is x 51..53, the left one x -1..1, the right one x 103..105.
    assert_eq!(px(&f, 0, 10), RED);
    assert_eq!(px(&f, 1, 10), WHITE);
    assert_eq!(px(&f, 50, 10), WHITE);
    assert_eq!(px(&f, 51, 10), RED);
    assert_eq!(px(&f, 52, 10), RED);
    assert_eq!(px(&f, 53, 10), WHITE);
    assert_eq!(px(&f, 103, 10), RED);
    assert_eq!(px(&f, 104, 10), RED);
    assert_eq!(px(&f, 105, 10), WHITE);
    // The top line is y -1..1, the bottom one y 21..23 (a cell is 20px tall plus 1px each side).
    assert_eq!(px(&f, 20, 0), RED);
    assert_eq!(px(&f, 20, 2), WHITE);
    assert_eq!(px(&f, 20, 21), RED);
    assert_eq!(px(&f, 20, 22), RED);
    assert_eq!(px(&f, 20, 23), WHITE);
    // The corner is filled.
    assert_eq!(px(&f, 52, 22), RED);
}

#[test]
fn the_wider_collapsed_border_wins_and_hidden_removes_it() {
    let mut v = view(
        &format!(
            "{BASE}{COLLAPSED}<table><tr>\
             <td style='border-right:6px solid blue'></td><td></td></tr></table>\
             <table style='margin-top:40px'><tr>\
             <td style='border-right:hidden'></td><td></td></tr></table>"
        ),
        300,
        100,
    );
    let f = v.render();
    // Table 1: the 6px blue line beats the 2px red one, centred on x 54 (the first cell is
    // 1px + 50px + 3px wide): x 51..57.
    assert_eq!(px(&f, 50, 10), WHITE);
    assert_eq!(px(&f, 51, 10), BLUE);
    assert_eq!(px(&f, 56, 10), BLUE);
    assert_eq!(px(&f, 57, 10), WHITE);
    assert_eq!(px(&f, 0, 10), RED, "the outer lines stay red");
    // Table 2 starts below the first (22px tall + 40px margin): no line between its cells.
    assert_eq!(px(&f, 0, 70), RED);
    assert_eq!(px(&f, 51, 70), WHITE);
    assert_eq!(px(&f, 52, 70), WHITE);
}

#[test]
fn the_collapsed_table_border_is_half_outside_the_table() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-collapse:collapse;margin:10px;border:4px solid blue}}\
             </style><table><tr><td></td></tr></table>"
        ),
        300,
        100,
    );
    let f = v.render();
    // The cell starts at x 10; the 4px line is centred on it: x 8..12.
    assert_eq!(px(&f, 7, 20), WHITE);
    assert_eq!(px(&f, 8, 20), BLUE);
    assert_eq!(px(&f, 11, 20), BLUE);
    assert_eq!(px(&f, 12, 20), WHITE);
    assert_eq!(px(&f, 20, 9), BLUE);
    assert_eq!(px(&f, 20, 7), WHITE);
}

#[test]
fn caption_side_bottom_puts_the_caption_below_the_grid() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}caption{{caption-side:bottom;height:20px;background:red}}\
             </style><table><caption></caption><tr><td style='background:blue'></td></tr></table>"
        ),
        300,
        100,
    );
    let f = v.render();
    assert_eq!(px(&f, 10, 10), BLUE);
    assert_eq!(px(&f, 10, 30), RED);
    assert_eq!(px(&f, 10, 41), WHITE);
}

#[test]
fn cells_align_their_content_with_vertical_align() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}\
             td div{{height:10px;background:green}}</style><table><tr>\
             <td style='height:60px'></td>\
             <td><div></div></td>\
             <td style='vertical-align:top'><div></div></td>\
             <td style='vertical-align:bottom'><div></div></td></tr></table>"
        ),
        300,
        100,
    );
    let f = v.render();
    // The UA style sheet centres the cells of a row by default.
    assert_eq!(px(&f, 75, 24), WHITE);
    assert_eq!(px(&f, 75, 26), GREEN);
    assert_eq!(px(&f, 75, 34), GREEN);
    assert_eq!(px(&f, 75, 36), WHITE);
    assert_eq!(px(&f, 125, 2), GREEN);
    assert_eq!(px(&f, 125, 12), WHITE);
    assert_eq!(px(&f, 175, 48), WHITE);
    assert_eq!(px(&f, 175, 52), GREEN);
    assert_eq!(px(&f, 175, 58), GREEN);
}

#[test]
fn empty_cells_hide_skips_the_background_of_empty_cells() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0;empty-cells:hide}}</style><table><tr>\
             <td style='background:red'></td><td style='background:red'>&nbsp;</td>\
             <td style='background:red;empty-cells:show'></td></tr></table>"
        ),
        300,
        100,
    );
    let f = v.render();
    assert_eq!(px(&f, 25, 10), WHITE, "empty: not painted");
    assert_eq!(px(&f, 75, 10), RED, "a no-break space is content");
    assert_eq!(px(&f, 125, 10), RED);
}

#[test]
fn hit_testing_follows_spans_and_collapsed_borders() {
    let v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}</style><table id=t>\
             <tr id=r1><td id=a rowspan=2></td><td id=b></td></tr>\
             <tr id=r2><td id=c></td></tr>\
             <tr id=r3><td id=w colspan=2></td></tr></table>"
        ),
        300,
        100,
    );
    let hit = |x: f32, y: f32| v.hit_test(x, y).map(|r| r.id.unwrap_or(r.tag));
    assert_eq!(hit(10.0, 10.0).as_deref(), Some("a"));
    assert_eq!(
        hit(10.0, 30.0).as_deref(),
        Some("a"),
        "second row of the span"
    );
    assert_eq!(hit(60.0, 10.0).as_deref(), Some("b"));
    assert_eq!(hit(60.0, 30.0).as_deref(), Some("c"));
    assert_eq!(hit(90.0, 50.0).as_deref(), Some("w"));
    let v = view(
        &format!("{BASE}{COLLAPSED}<table id=t><tr><td id=a></td><td id=b></td></tr></table>"),
        300,
        100,
    );
    let hit = |x: f32, y: f32| v.hit_test(x, y).map(|r| r.id.unwrap_or(r.tag));
    // The border lines are not boxes of their own: a point on one hits the cell it is in.
    assert_eq!(hit(51.0, 10.0).as_deref(), Some("a"));
    assert_eq!(hit(52.0, 10.0).as_deref(), Some("b"));
    assert_eq!(hit(60.0, 10.0).as_deref(), Some("b"));
}

#[test]
fn a_positioned_spanning_cell_with_z_index_and_hostile_spans_render() {
    let mut v = view(
        &format!(
            "{BASE}<style>table{{border-spacing:0}}</style><table>\
             <tr><td rowspan=2 style='background:red;position:relative;top:10px;z-index:1'></td>\
             <td style='background:blue'></td></tr>\
             <tr><td style='background:green'></td></tr></table>"
        ),
        200,
        100,
    );
    let f = v.render();
    // The red cell (40px tall, moved down by 10px) covers y 10..50.
    assert_eq!(px(&f, 10, 5), WHITE);
    assert_eq!(px(&f, 10, 45), RED);
    assert_eq!(px(&f, 60, 10), BLUE);
    assert_eq!(px(&f, 60, 30), GREEN);
    // A table of rows with spans and collapsed borders, up to the caps, renders.
    let mut html = String::from(
        "<!DOCTYPE html><style>table{border-collapse:collapse}td{border:1px solid red}</style><table>",
    );
    for _ in 0..200 {
        html.push_str(
            "<tr><td rowspan=0 colspan=1000>a</td><td rowspan=3>b</td><td colspan=2>c</td></tr>",
        );
    }
    html.push_str("</table>");
    let mut v = view(&html, 200, 100);
    let _ = v.render();
}
