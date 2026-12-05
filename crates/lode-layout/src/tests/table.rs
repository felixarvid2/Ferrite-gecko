//! Tables: anonymous objects, the automatic width algorithm, spacing, captions, caps.
//!
//! Fake metrics at 16px: 8px per character, a line is 19.2px tall.

use lode_css::{
    ComputedStyle, Display, Edges, LengthPercentage as LP, LengthPercentageAuto as LPA,
};

use super::*;

fn disp(display: Display) -> ComputedStyle {
    ComputedStyle {
        display,
        ..ComputedStyle::default()
    }
}

fn table_style(spacing: f32) -> ComputedStyle {
    ComputedStyle {
        border_spacing: (spacing, spacing),
        ..disp(Display::Table)
    }
}

fn with(mut s: ComputedStyle, f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    f(&mut s);
    s
}

/// A table of `rows` of cell texts directly under `parent` (no row groups).
fn grid(
    d: &mut Doc,
    parent: NodeId,
    style: ComputedStyle,
    rows: &[&[&str]],
) -> (NodeId, Vec<Vec<NodeId>>) {
    let table = d.el(parent, "table", style);
    let mut cells = Vec::new();
    for row in rows {
        let tr = d.el(table, "tr", disp(Display::TableRow));
        let mut r = Vec::new();
        for text in *row {
            let td = d.el(tr, "td", disp(Display::TableCell));
            d.text(td, text);
            r.push(td);
        }
        cells.push(r);
    }
    (table, cells)
}

fn content(t: &LayoutTree, n: NodeId) -> Rect {
    get(t, n).dimensions.content
}

use crate::Rect;

fn assert_close(a: f32, b: f32) {
    assert!(approx(a, b), "{a} != {b}");
}

#[test]
fn columns_take_the_widest_cell_and_the_table_shrinks_to_fit() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let (table, cells) = grid(
        &mut d,
        body,
        table_style(2.0),
        &[&["ab", "cdef"], &["abcdef", "x"]],
    );
    let t = d.layout();
    // Columns 48 and 32, spacing before, between and after: 2 + 48 + 2 + 32 + 2.
    let tb = content(&t, table);
    assert_close(tb.width, 86.0);
    assert_close(tb.height, 2.0 + 19.2 + 2.0 + 19.2 + 2.0);
    let c = |r: usize, c: usize| content(&t, cells[r][c]);
    assert_close(c(0, 0).x, 2.0);
    assert_close(c(0, 0).width, 48.0);
    assert_close(c(0, 1).x, 52.0);
    assert_close(c(0, 1).width, 32.0);
    assert_close(c(1, 0).x, 2.0);
    assert_close(c(1, 0).y, 2.0 + 19.2 + 2.0);
    assert_close(c(0, 0).y, 2.0);
    // The row boxes and cells are boxes of the tree.
    assert_eq!(get(&t, table).children.len(), 1, "one anonymous row group");
}

#[test]
fn border_spacing_separates_cells_and_zero_spacing_makes_them_adjacent() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = ComputedStyle {
        border_spacing: (3.0, 5.0),
        ..disp(Display::Table)
    };
    let (table, cells) = grid(&mut d, body, style, &[&["ab", "cd"], &["ef", "gh"]]);
    let (flat, flat_cells) = grid(&mut d, body, table_style(0.0), &[&["ab", "cd"]]);
    let t = d.layout();
    let tb = content(&t, table);
    assert_close(tb.width, 3.0 + 16.0 + 3.0 + 16.0 + 3.0);
    assert_close(tb.height, 5.0 + 19.2 + 5.0 + 19.2 + 5.0);
    assert_close(
        content(&t, cells[1][0]).y - content(&t, cells[0][0]).y,
        19.2 + 5.0,
    );
    let f = content(&t, flat);
    assert_close(f.width, 32.0);
    assert_close(content(&t, flat_cells[0][1]).x, f.x + 16.0);
}

#[test]
fn between_minimum_and_maximum_widths_share_in_proportion() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    // Column 0: min 32 max 72; column 1: min 16 max 40.
    let style = with(table_style(0.0), |s| s.width = LPA::Px(100.0));
    let (table, cells) = grid(&mut d, body, style, &[&["aaaa bbbb", "cc dd"]]);
    let t = d.layout();
    assert_close(content(&t, table).width, 100.0);
    let k = (100.0 - 48.0) / (112.0 - 48.0);
    assert_close(content(&t, cells[0][0]).width, 32.0 + 40.0 * k);
    assert_close(content(&t, cells[0][1]).width, 16.0 + 24.0 * k);
}

#[test]
fn extra_width_goes_to_auto_columns_in_proportion_to_their_maxima() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(0.0), |s| s.width = LPA::Px(300.0));
    let (_, cells) = grid(&mut d, body, style, &[&["aaaa bbbb", "cc dd"]]);
    let t = d.layout();
    let extra = 300.0 - 112.0;
    assert_close(content(&t, cells[0][0]).width, 72.0 + extra * 72.0 / 112.0);
    assert_close(content(&t, cells[0][1]).width, 40.0 + extra * 40.0 / 112.0);
}

#[test]
fn a_fixed_width_cell_keeps_its_width_and_auto_columns_get_the_rest() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(0.0), |s| s.width = LPA::Px(400.0));
    let (table, cells) = grid(&mut d, body, style, &[&["a", "ab"], &["a", "cd"]]);
    // The first column's cells ask for 100px.
    for row in &cells {
        d.styles.set(
            row[0],
            with(disp(Display::TableCell), |s| s.width = LPA::Px(100.0)),
        );
    }
    let t = d.layout();
    assert_close(content(&t, table).width, 400.0);
    assert_close(content(&t, cells[0][0]).width, 100.0);
    assert_close(content(&t, cells[0][1]).width, 300.0);
}

#[test]
fn a_table_never_gets_narrower_than_its_minimum_content_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(0.0), |s| s.width = LPA::Px(10.0));
    let (table, cells) = grid(&mut d, body, style, &[&["abcdefgh", "ijkl"]]);
    let t = d.layout();
    assert_close(content(&t, table).width, 96.0);
    assert_close(content(&t, cells[0][0]).width, 64.0);
    assert_close(content(&t, cells[0][1]).width, 32.0);
}

#[test]
fn auto_width_table_fills_at_most_the_available_width_and_wraps_cells() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let div = d.el(body, "div", with(block(), |s| s.width = LPA::Px(100.0)));
    let (table, cells) = grid(
        &mut d,
        div,
        table_style(0.0),
        &[&["aaaa bbbb cccc dddd", "ee ff"]],
    );
    let t = d.layout();
    // Max-content is 152 + 40, min-content 32 + 16: the table takes the 100px available.
    assert_close(content(&t, table).width, 100.0);
    let (w0, w1) = (
        content(&t, cells[0][0]).width,
        content(&t, cells[0][1]).width,
    );
    assert_close(w0 + w1, 100.0);
    assert!(get(&t, cells[0][0]).lines.len() > 1, "the long cell wraps");
}

#[test]
fn rows_are_as_tall_as_their_tallest_cell_and_cells_stretch() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let (table, cells) = grid(
        &mut d,
        body,
        table_style(0.0),
        &[&["aaaa bbbb", "x"], &["y", "z"]],
    );
    // A narrow table wraps the first cell onto two lines.
    d.styles
        .set(table, with(table_style(0.0), |s| s.width = LPA::Px(60.0)));
    let t = d.layout();
    let c0 = get(&t, cells[0][0]).dimensions;
    let c1 = get(&t, cells[0][1]).dimensions;
    assert!(c0.content.height > 30.0, "two lines: {}", c0.content.height);
    assert_close(c1.content.height, c0.content.height);
    assert_close(content(&t, cells[1][0]).y, c0.content.height);
}

#[test]
fn a_cell_height_is_a_minimum_for_its_row() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let (_, cells) = grid(&mut d, body, table_style(0.0), &[&["a", "b"], &["c", "d"]]);
    d.styles.set(
        cells[0][1],
        with(disp(Display::TableCell), |s| s.height = LPA::Px(50.0)),
    );
    let t = d.layout();
    assert_close(content(&t, cells[0][0]).height, 50.0);
    assert_close(content(&t, cells[1][0]).y, 50.0);
}

#[test]
fn table_height_is_shared_among_the_rows() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(0.0), |s| s.height = LPA::Px(100.0));
    let (table, cells) = grid(&mut d, body, style, &[&["a"], &["b"]]);
    let t = d.layout();
    assert_close(content(&t, table).height, 100.0);
    assert_close(content(&t, cells[0][0]).height, 50.0);
    assert_close(content(&t, cells[1][0]).y, 50.0);
    assert_close(content(&t, cells[1][0]).height, 50.0);
}

#[test]
fn header_group_comes_first_and_footer_group_last() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let group = |d: &mut Doc, display: Display, name: &str| {
        let g = d.el(table, name, disp(display));
        let tr = d.el(g, "tr", disp(Display::TableRow));
        let td = d.el(tr, "td", disp(Display::TableCell));
        d.text(td, name);
        td
    };
    let foot = group(&mut d, Display::TableFooterGroup, "tfoot");
    let body_cell = group(&mut d, Display::TableRowGroup, "tbody");
    let head = group(&mut d, Display::TableHeaderGroup, "thead");
    let t = d.layout();
    let (hy, by, fy) = (
        content(&t, head).y,
        content(&t, body_cell).y,
        content(&t, foot).y,
    );
    assert!(hy < by && by < fy, "{hy} {by} {fy}");
    assert_close(hy, 0.0);
    assert_close(fy, 2.0 * 19.2);
}

#[test]
fn a_caption_sits_above_the_grid_and_widens_the_table() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let cap = d.el(table, "caption", disp(Display::TableCaption));
    d.text(cap, "a long caption");
    let tr = d.el(table, "tr", disp(Display::TableRow));
    let td = d.el(tr, "td", disp(Display::TableCell));
    d.text(td, "x");
    let t = d.layout();
    let c = content(&t, cap);
    assert_close(c.y, 0.0);
    assert_close(c.width, 14.0 * 8.0);
    assert_close(content(&t, table).width, 14.0 * 8.0);
    assert_close(content(&t, td).y, 19.2);
    // The only column takes all the width.
    assert_close(content(&t, td).width, 14.0 * 8.0);
    assert_close(content(&t, table).height, 2.0 * 19.2);
}

#[test]
fn caption_after_the_rows_in_the_source_is_still_on_top() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let tr = d.el(table, "tr", disp(Display::TableRow));
    let td = d.el(tr, "td", disp(Display::TableCell));
    d.text(td, "x");
    let cap = d.el(table, "caption", disp(Display::TableCaption));
    d.text(cap, "c");
    let t = d.layout();
    assert!(content(&t, cap).y < content(&t, td).y);
}

#[test]
fn an_empty_table_has_only_its_border_and_padding() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(2.0), |s| {
        s.border_width = Edges::all(1.0);
        s.padding = Edges::all(LP::Px(3.0));
    });
    let table = d.el(body, "table", style);
    let t = d.layout();
    let dim = get(&t, table).dimensions;
    assert_eq!((dim.content.width, dim.content.height), (0.0, 0.0));
    assert_eq!(dim.border_box().width, 8.0);
    assert_eq!(dim.border_box().height, 8.0);
    // A row without cells is empty too.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(2.0));
    d.el(table, "tr", disp(Display::TableRow));
    let t = d.layout();
    assert_close(content(&t, table).width, 0.0);
}

#[test]
fn auto_margins_centre_a_table() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(0.0), |s| {
        s.width = LPA::Px(100.0);
        s.margin = Edges {
            top: LPA::Px(0.0),
            right: LPA::Auto,
            bottom: LPA::Px(0.0),
            left: LPA::Auto,
        };
    });
    let (table, _) = grid(&mut d, body, style, &[&["a"]]);
    let t = d.layout();
    assert_close(content(&t, table).x, 350.0);
    assert_close(content(&t, table).width, 100.0);
}

#[test]
fn border_box_sizing_includes_the_table_border() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(0.0), |s| {
        s.width = LPA::Px(100.0);
        s.border_width = Edges::all(5.0);
        s.box_sizing = lode_css::BoxSizing::BorderBox;
    });
    let (table, cells) = grid(&mut d, body, style, &[&["a"]]);
    let t = d.layout();
    let dim = get(&t, table).dimensions;
    assert_close(dim.border_box().width, 100.0);
    assert_close(dim.content.width, 90.0);
    assert_close(content(&t, cells[0][0]).x, dim.content.x);
}

#[test]
fn cell_padding_and_border_belong_to_the_cell() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let (_, cells) = grid(&mut d, body, table_style(0.0), &[&["abcd"]]);
    d.styles.set(
        cells[0][0],
        with(disp(Display::TableCell), |s| {
            s.padding = Edges::all(LP::Px(4.0));
            s.border_width = Edges::all(1.0);
            s.margin = Edges::all(LPA::Px(50.0));
        }),
    );
    let t = d.layout();
    let dim = get(&t, cells[0][0]).dimensions;
    // Margins do not apply to cells.
    assert_close(dim.border_box().x, 0.0);
    assert_close(dim.border_box().y, 0.0);
    assert_close(dim.content.width, 32.0);
    assert_close(dim.border_box().width, 42.0);
    assert_close(dim.border_box().height, 19.2 + 10.0);
}

// ------------------------------------------------------------ anonymous objects

fn kinds(b: &LayoutBox) -> Vec<(Option<NodeId>, Display)> {
    b.children
        .iter()
        .map(|c| (c.node, c.style.display))
        .collect()
}

#[test]
fn a_lone_cell_gets_an_anonymous_table_row_and_row_group() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let td = d.el(body, "td", disp(Display::TableCell));
    d.text(td, "abcd");
    let t = d.layout();
    let b = get(&t, body);
    assert_eq!(b.children.len(), 1);
    let anon_table = &b.children[0];
    assert_eq!(anon_table.node, None);
    assert_eq!(anon_table.style.display, Display::Table);
    let group = &anon_table.children[0];
    assert_eq!(group.style.display, Display::TableRowGroup);
    let row = &group.children[0];
    assert_eq!(row.style.display, Display::TableRow);
    assert_eq!(row.children[0].node, Some(td));
    // The anonymous table shrinks to its content.
    assert_close(anon_table.dimensions.content.width, 32.0);
    assert_close(content(&t, td).width, 32.0);
}

#[test]
fn consecutive_cells_share_one_anonymous_table() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(body, "span", disp(Display::TableCell));
    d.text(body, "  ");
    let b = d.el(body, "span", disp(Display::TableCell));
    d.text(a, "aa");
    d.text(b, "bb");
    let t = d.layout();
    assert_eq!(get(&t, body).children.len(), 1, "one anonymous table");
    assert_close(content(&t, a).width, 16.0);
    assert_close(content(&t, b).x, 16.0);
    assert_close(content(&t, b).y, content(&t, a).y);
}

#[test]
fn text_and_blocks_in_tables_and_rows_are_wrapped_in_anonymous_cells() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    d.text(table, "hello");
    let tr = d.el(table, "tr", disp(Display::TableRow));
    let div = d.el(tr, "div", block());
    d.text(div, "abcd");
    d.text(tr, "xy");
    let t = d.layout();
    let tb = get(&t, table);
    // One anonymous row group around the "hello" run (in an anonymous row and cell) and `tr`,
    // which a table cannot hold directly.
    assert_eq!(tb.children.len(), 1, "{:?}", kinds(tb));
    let group = &tb.children[0];
    assert_eq!(group.node, None);
    assert_eq!(group.children.len(), 2);
    let anon_row = &group.children[0];
    assert_eq!(anon_row.node, None);
    assert_eq!(anon_row.children[0].lines[0].fragments[0].text, "hello");
    let row = &group.children[1];
    assert_eq!(row.node, Some(tr));
    // The block and the text share one anonymous cell.
    assert_eq!(row.children.len(), 1);
    let cell = &row.children[0];
    assert_eq!(cell.node, None);
    assert_eq!(cell.children.len(), 2);
}

#[test]
fn rows_directly_in_a_table_get_an_anonymous_row_group() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let (table, cells) = grid(&mut d, body, table_style(0.0), &[&["a"], &["b"]]);
    let t = d.layout();
    let tb = get(&t, table);
    assert_eq!(tb.children.len(), 1);
    assert_eq!(tb.children[0].node, None);
    assert_eq!(tb.children[0].children.len(), 2);
    assert!(content(&t, cells[1][0]).y > content(&t, cells[0][0]).y);
}

#[test]
fn a_row_group_in_a_div_gets_an_anonymous_table() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let div = d.el(body, "div", block());
    let g = d.el(div, "div", disp(Display::TableRowGroup));
    let tr = d.el(g, "div", disp(Display::TableRow));
    let td = d.el(tr, "div", disp(Display::TableCell));
    d.text(td, "q");
    let t = d.layout();
    let anon = &get(&t, div).children[0];
    assert_eq!(anon.style.display, Display::Table);
    assert_eq!(anon.children[0].node, Some(g));
    assert_eq!(content(&t, td).width, 8.0);
}

#[test]
fn white_space_between_table_parts_generates_nothing() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    d.text(table, "\n  ");
    let tr = d.el(table, "tr", disp(Display::TableRow));
    d.text(tr, " ");
    let td = d.el(tr, "td", disp(Display::TableCell));
    d.text(td, "a");
    d.text(tr, "\n");
    d.text(table, "\n");
    let t = d.layout();
    let tb = get(&t, table);
    assert_eq!(tb.children.len(), 1);
    assert_eq!(tb.children[0].children.len(), 1);
    assert_close(content(&t, table).width, 8.0);
    assert_eq!(get(&t, tr).children.len(), 1);
}

#[test]
fn columns_and_column_groups_generate_no_boxes() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let cg = d.el(table, "colgroup", disp(Display::TableColumnGroup));
    d.el(cg, "col", disp(Display::TableColumn));
    let tr = d.el(table, "tr", disp(Display::TableRow));
    let td = d.el(tr, "td", disp(Display::TableCell));
    d.text(td, "a");
    let t = d.layout();
    assert_eq!(get(&t, table).children.len(), 1);
    assert!(find(t.root.as_ref().unwrap(), cg).is_none());
    // A stray `table-column` outside a table generates nothing either.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "col", disp(Display::TableColumn));
    let t = d.layout();
    assert!(get(&t, body).children.is_empty());
}

#[test]
fn generated_content_in_tables() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let (table, cells) = grid(&mut d, body, table_style(0.0), &[&["b"]]);
    let gen_style = |display: Display, text: &str| ComputedStyle {
        display,
        content: Some(std::sync::Arc::from([lode_css::ContentItem::Text(
            std::sync::Arc::from(text),
        )])),
        ..ComputedStyle::default()
    };
    d.styles.set_pseudo(
        cells[0][0],
        lode_css::PseudoElement::Before,
        gen_style(Display::Inline, "a"),
    );
    // A generated cell is a real cell of the row.
    d.styles.set_pseudo(
        table,
        lode_css::PseudoElement::After,
        gen_style(Display::TableCell, "zz"),
    );
    let t = d.layout();
    assert_eq!(line_texts(get(&t, cells[0][0])), ["ab"]);
    assert_close(content(&t, cells[0][0]).width, 16.0);
    // The generated cell is in an anonymous row below the real row.
    assert_eq!(get(&t, table).children.len(), 1);
    assert_eq!(get(&t, table).children[0].children.len(), 2);
    assert_close(content(&t, table).height, 2.0 * 19.2);
}

// ------------------------------------------------------------------ integration

#[test]
fn an_inline_table_is_atomic_and_shrinks_to_fit() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "x ");
    let it = d.el(
        p,
        "table",
        with(table_style(0.0), |s| s.display = Display::InlineTable),
    );
    let tr = d.el(it, "tr", disp(Display::TableRow));
    let td = d.el(tr, "td", disp(Display::TableCell));
    d.text(td, "abcd");
    d.text(p, " y");
    let t = d.layout();
    let pb = get(&t, p);
    assert_eq!(pb.lines.len(), 1);
    let atomic = &pb.lines[0].atomics[0].layout;
    assert_eq!(atomic.node, Some(it));
    assert_close(atomic.dimensions.content.width, 32.0);
    assert_close(atomic.dimensions.content.x, 16.0);
    assert_close(find_any(atomic, td).unwrap().dimensions.content.width, 32.0);
}

#[test]
fn an_inline_table_with_a_narrow_width_is_not_below_its_minimum() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    let style = with(table_style(0.0), |s| {
        s.display = Display::InlineTable;
        s.width = LPA::Px(5.0);
    });
    let it = d.el(p, "table", style);
    let tr = d.el(it, "tr", disp(Display::TableRow));
    let td = d.el(tr, "td", disp(Display::TableCell));
    d.text(td, "abcd");
    let t = d.layout();
    assert_close(get_any(&t, it).dimensions.content.width, 32.0);
}

#[test]
fn a_table_as_a_flex_item_and_in_an_inline_block_sizes_to_its_content() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let flex = d.el(body, "div", with(block(), |s| s.display = Display::Flex));
    let (table, cells) = grid(&mut d, flex, table_style(2.0), &[&["abcd", "ef"]]);
    let other = d.el(flex, "div", block());
    d.text(other, "zz");
    let ibl = d.el(body, "span", ib());
    let (inner, _) = grid(&mut d, ibl, table_style(0.0), &[&["abcdefgh"]]);
    let t = d.layout();
    assert_close(content(&t, table).width, 2.0 + 32.0 + 2.0 + 16.0 + 2.0);
    assert_close(content(&t, cells[0][0]).width, 32.0);
    assert_close(
        content(&t, other).x,
        content(&t, table).x + content(&t, table).width,
    );
    assert_close(get_any(&t, ibl).dimensions.content.width, 64.0);
    assert_close(get_any(&t, inner).dimensions.content.width, 64.0);
}

#[test]
fn nested_tables_measure_each_table_once() {
    // 30 nested one-cell tables: without the per-table cache the measuring would take 3^30 steps.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let mut parent = body;
    let mut innermost = body;
    for _ in 0..30 {
        let table = d.el(parent, "table", table_style(1.0));
        let tr = d.el(table, "tr", disp(Display::TableRow));
        let td = d.el(tr, "td", disp(Display::TableCell));
        parent = td;
        innermost = td;
    }
    d.text(innermost, "abcd");
    let t = d.layout();
    // 30 times 2px spacing on both sides around 32px of text.
    assert_close(content(&t, innermost).width, 32.0);
    let outer = content(&t, d.doc.children(body).next().unwrap());
    assert_close(outer.width, 32.0 + 30.0 * 2.0);
}

#[test]
fn nested_tables_beyond_the_depth_cap_do_not_overflow_the_stack() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let mut parent = body;
    for _ in 0..400 {
        let table = d.el(parent, "table", table_style(0.0));
        let tr = d.el(table, "tr", disp(Display::TableRow));
        parent = d.el(tr, "td", disp(Display::TableCell));
    }
    d.text(parent, "x");
    let t = d.layout();
    assert!(t.root.is_some());
}

#[test]
fn positioned_tables_cells_and_absolute_children() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(0.0), |s| {
        s.position = lode_css::Position::Relative;
        s.inset.left = LPA::Px(10.0);
    });
    let (table, cells) = grid(&mut d, body, style, &[&["abcd", "ef"]]);
    // An absolutely positioned child of a relative cell is placed against the cell.
    d.styles.set(
        cells[0][1],
        with(disp(Display::TableCell), |s| {
            s.position = lode_css::Position::Relative
        }),
    );
    let abs = d.el(
        cells[0][1],
        "div",
        with(block(), |s| {
            s.position = lode_css::Position::Absolute;
            s.inset.left = LPA::Px(3.0);
            s.inset.top = LPA::Px(4.0);
            s.width = LPA::Px(5.0);
            s.height = LPA::Px(6.0);
        }),
    );
    // And one of the table itself against the table.
    let abs_t = d.el(
        table,
        "div",
        with(block(), |s| {
            s.position = lode_css::Position::Absolute;
            s.inset.right = LPA::Px(0.0);
            s.inset.top = LPA::Px(0.0);
            s.width = LPA::Px(7.0);
            s.height = LPA::Px(7.0);
        }),
    );
    let t = d.layout();
    // `left: 10px` moved the whole table and its cells.
    assert_close(content(&t, table).x, 10.0);
    assert_close(content(&t, cells[0][0]).x, 10.0);
    let cell = get(&t, cells[0][1]).dimensions;
    let a = content(&t, abs);
    assert_close(a.x, cell.padding_box().x + 3.0);
    assert_close(a.y, cell.padding_box().y + 4.0);
    let at = content(&t, abs_t);
    assert_close(
        at.x + at.width,
        content(&t, table).x + content(&t, table).width,
    );
}

#[test]
fn rows_and_cells_keep_their_own_backgrounds_and_no_row_borders() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let tr = d.el(table, "tr", disp(Display::TableRow));
    for text in ["a", "b"] {
        let td = d.el(tr, "td", disp(Display::TableCell));
        d.text(td, text);
    }
    let mut s = disp(Display::TableRow);
    s.background_color = lode_css::Color::rgb(1, 2, 3);
    s.border_width = Edges::all(4.0);
    d.styles.set(tr, s);
    let t = d.layout();
    let row = get(&t, tr);
    assert_eq!(row.style.background_color, lode_css::Color::rgb(1, 2, 3));
    assert_eq!(row.dimensions.border, crate::EdgeSizes::default());
    assert_close(row.dimensions.content.width, 16.0);
    assert_close(row.dimensions.content.x, content(&t, table).x);
}

// ----------------------------------------------------------------------- caps

#[test]
fn cells_beyond_the_column_cap_generate_no_boxes() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let tr = d.el(table, "tr", disp(Display::TableRow));
    for _ in 0..(crate::table::MAX_TABLE_COLUMNS + 50) {
        let td = d.el(tr, "td", disp(Display::TableCell));
        d.text(td, "a");
    }
    let t = d.layout();
    let row = get(&t, tr);
    assert_eq!(row.children.len(), crate::table::MAX_TABLE_COLUMNS);
    assert_close(content(&t, table).width, 8.0 * 1000.0);
}

#[test]
fn rows_beyond_the_row_cap_generate_no_boxes() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let table = d.el(body, "table", table_style(0.0));
    let rows = crate::table::MAX_TABLE_ROWS + 10;
    for _ in 0..rows {
        let tr = d.el(table, "tr", disp(Display::TableRow));
        d.el(tr, "td", disp(Display::TableCell));
    }
    let t = d.layout();
    let group = &get(&t, table).children[0];
    assert_eq!(group.children.len(), crate::table::MAX_TABLE_ROWS);
}

#[test]
fn hostile_sizes_stay_finite() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let style = with(table_style(1e30), |s| s.width = LPA::Px(1e30));
    let (_, cells) = grid(&mut d, body, style, &[&["a", "b"], &["c"]]);
    d.styles.set(
        cells[0][0],
        with(disp(Display::TableCell), |s| {
            s.width = LPA::Px(f32::MAX);
            s.height = LPA::Px(f32::MAX);
            s.padding = Edges::all(LP::Px(1e30));
        }),
    );
    let t = d.layout();
    super::assert_finite_box(t.root.as_ref().unwrap());
}
