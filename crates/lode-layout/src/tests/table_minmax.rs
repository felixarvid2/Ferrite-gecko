//! Tables: `min-width` / `max-width` on cells and on `<col>` / `<colgroup>` in the automatic and
//! the fixed algorithm (CSS 2.1 §17.5.2, CSS Tables 3). The minimum wins over the maximum;
//! percentages in `min-` / `max-width` are treated as `auto`.
//!
//! Fake metrics at 16px: 8px per character.

use lode_css::{ComputedStyle, Display, LengthPercentageAuto as LPA};

use super::table_part3::{
    assert_close, assert_widths, col, colgroup, content, disp, el_attrs, px_table, table, td, tr,
    width_of, with,
};
use super::*;

fn cell(min: Option<LPA>, max: Option<LPA>) -> ComputedStyle {
    with(disp(Display::TableCell), |s| {
        if let Some(m) = min {
            s.min_width = m;
        }
        if let Some(m) = max {
            s.max_width = m;
        }
    })
}

fn col_limits(min: Option<LPA>, max: Option<LPA>) -> ComputedStyle {
    with(cell(min, max), |s| s.display = Display::TableColumn)
}

/// Four two-letter words: 88px on one line, 16px at the narrowest.
const WORDS: &str = "aa bb cc dd";

#[test]
fn auto_cell_min_width_raises_the_column() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r = tr(&mut d, t);
    let a = td(&mut d, r, "a", cell(Some(LPA::Px(50.0)), None));
    let b = td(&mut d, r, "b", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[50.0, 8.0]);
}

#[test]
fn auto_cell_max_width_caps_the_maximum_contribution() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r = tr(&mut d, t);
    let a = td(&mut d, r, WORDS, cell(None, Some(LPA::Px(40.0))));
    let b = td(&mut d, r, "b", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[40.0, 8.0]);
}

#[test]
fn auto_cell_max_width_never_goes_below_the_minimum_content() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r = tr(&mut d, t);
    // The longest word is 80px: max-width 30 cannot squeeze the column below it.
    let a = td(&mut d, r, "abcdefghij", cell(None, Some(LPA::Px(30.0))));
    let tree = d.layout();
    assert_widths(&tree, &[a], &[80.0]);
}

#[test]
fn auto_cell_min_width_beats_max_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r = tr(&mut d, t);
    let a = td(
        &mut d,
        r,
        "a",
        cell(Some(LPA::Px(60.0)), Some(LPA::Px(30.0))),
    );
    let tree = d.layout();
    assert_widths(&tree, &[a], &[60.0]);
}

#[test]
fn auto_cell_max_width_caps_a_definite_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r = tr(&mut d, t);
    let a = td(
        &mut d,
        r,
        "a",
        with(cell(None, Some(LPA::Px(30.0))), |s| s.width = LPA::Px(90.0)),
    );
    let tree = d.layout();
    assert_widths(&tree, &[a], &[30.0]);
}

#[test]
fn auto_cell_limits_are_border_box_aware() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r = tr(&mut d, t);
    let style = with(cell(Some(LPA::Px(50.0)), None), |s| {
        s.padding = lode_css::Edges::all(lode_css::LengthPercentage::Px(5.0));
    });
    let a = td(&mut d, r, "a", style);
    let tree = d.layout();
    // content-box: the 50px minimum is the content width.
    assert_widths(&tree, &[a], &[50.0]);
}

#[test]
fn auto_col_min_and_max_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    col(&mut d, t, &[], col_limits(Some(LPA::Px(50.0)), None));
    col(&mut d, t, &[], col_limits(None, Some(LPA::Px(40.0))));
    col(
        &mut d,
        t,
        &[],
        col_limits(Some(LPA::Px(60.0)), Some(LPA::Px(30.0))),
    );
    let r = tr(&mut d, t);
    let a = td(&mut d, r, "a", disp(Display::TableCell));
    let b = td(&mut d, r, WORDS, disp(Display::TableCell));
    let c = td(&mut d, r, "c", disp(Display::TableCell));
    let tree = d.layout();
    // Raised to 50; capped at 40; the minimum wins over the maximum.
    assert_widths(&tree, &[a, b, c], &[50.0, 40.0, 60.0]);
}

#[test]
fn auto_colgroup_limits_apply_to_its_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    colgroup(
        &mut d,
        t,
        &[("span", "2")],
        with(cell(Some(LPA::Px(45.0)), None), |s| {
            s.display = Display::TableColumnGroup
        }),
    );
    let r = tr(&mut d, t);
    let a = td(&mut d, r, "a", disp(Display::TableCell));
    let b = td(&mut d, r, "b", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[45.0, 45.0]);
}

#[test]
fn percentage_min_and_max_width_are_ignored() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    col(&mut d, t, &[], col_limits(Some(LPA::Percent(50.0)), None));
    let r = tr(&mut d, t);
    let a = td(&mut d, r, "a", cell(Some(LPA::Percent(90.0)), None));
    let b = td(&mut d, r, WORDS, cell(None, Some(LPA::Percent(10.0))));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[8.0, 88.0]);
}

#[test]
fn percentage_width_still_works_with_min_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, false));
    let r = tr(&mut d, t);
    let a = td(&mut d, r, "a", width_of(LPA::Percent(25.0)));
    let b = td(
        &mut d,
        r,
        "b",
        with(width_of(LPA::Percent(25.0)), |s| {
            s.min_width = LPA::Px(120.0)
        }),
    );
    let c = td(&mut d, r, "c", disp(Display::TableCell));
    let tree = d.layout();
    // 25% of 200 = 50 for `a`; `b` is raised to 120; `c` gets the rest.
    assert_widths(&tree, &[a, b, c], &[50.0, 120.0, 30.0]);
}

#[test]
fn spanning_cell_with_min_width_widens_its_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r0 = tr(&mut d, t);
    let s = el_attrs(
        &mut d,
        r0,
        "td",
        &[("colspan", "2")],
        cell(Some(LPA::Px(100.0)), None),
    );
    let r1 = tr(&mut d, t);
    let a = td(&mut d, r1, "a", disp(Display::TableCell));
    let b = td(&mut d, r1, "b", disp(Display::TableCell));
    let tree = d.layout();
    assert_close(content(&tree, s).width, 100.0);
    assert_widths(&tree, &[a, b], &[50.0, 50.0]);
}

#[test]
fn spanning_cell_max_width_caps_its_contribution() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", table(None, false));
    let r0 = tr(&mut d, t);
    let s = el_attrs(
        &mut d,
        r0,
        "td",
        &[("colspan", "2")],
        cell(None, Some(LPA::Px(60.0))),
    );
    d.text(s, WORDS);
    let r1 = tr(&mut d, t);
    let a = td(&mut d, r1, "a", disp(Display::TableCell));
    let b = td(&mut d, r1, "b", disp(Display::TableCell));
    let tree = d.layout();
    assert_close(content(&tree, s).width, 60.0);
    assert_widths(&tree, &[a, b], &[30.0, 30.0]);
}

#[test]
fn fixed_cell_limits_clamp_the_first_row_widths() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(230.0, true));
    let r = tr(&mut d, t);
    let w = |width, min, max| with(cell(min, max), |s| s.width = LPA::Px(width));
    let a = td(&mut d, r, "", w(100.0, None, Some(LPA::Px(60.0))));
    let b = td(&mut d, r, "", w(30.0, Some(LPA::Px(80.0)), None));
    let c = td(
        &mut d,
        r,
        "",
        w(50.0, Some(LPA::Px(90.0)), Some(LPA::Px(20.0))),
    );
    let tree = d.layout();
    assert_widths(&tree, &[a, b, c], &[60.0, 80.0, 90.0]);
}

#[test]
fn fixed_cell_limits_apply_to_the_first_row_only() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, true));
    let r0 = tr(&mut d, t);
    let a = td(&mut d, r0, "", width_of(LPA::Px(100.0)));
    td(&mut d, r0, "", disp(Display::TableCell));
    let r1 = tr(&mut d, t);
    let b = td(
        &mut d,
        r1,
        "",
        with(width_of(LPA::Px(100.0)), |s| s.max_width = LPA::Px(20.0)),
    );
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[100.0, 100.0]);
}

#[test]
fn fixed_col_limits_clamp_the_col_widths() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(300.0, true));
    col(
        &mut d,
        t,
        &[],
        with(col_limits(None, Some(LPA::Px(40.0))), |s| {
            s.width = LPA::Px(100.0)
        }),
    );
    col(
        &mut d,
        t,
        &[],
        with(col_limits(Some(LPA::Px(70.0)), None), |s| {
            s.width = LPA::Px(20.0)
        }),
    );
    let r = tr(&mut d, t);
    let a = td(&mut d, r, "", disp(Display::TableCell));
    let b = td(&mut d, r, "", disp(Display::TableCell));
    let c = td(&mut d, r, "", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b, c], &[40.0, 70.0, 190.0]);
}

#[test]
fn fixed_percentage_width_and_percentage_limits_are_unchanged() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let t = d.el(body, "table", px_table(200.0, true));
    let r = tr(&mut d, t);
    let a = td(
        &mut d,
        r,
        "",
        with(width_of(LPA::Percent(25.0)), |s| {
            s.min_width = LPA::Percent(90.0);
            s.max_width = LPA::Percent(1.0);
        }),
    );
    let b = td(&mut d, r, "", disp(Display::TableCell));
    let tree = d.layout();
    assert_widths(&tree, &[a, b], &[50.0, 150.0]);
}
