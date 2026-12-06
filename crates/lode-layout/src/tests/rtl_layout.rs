//! `direction: rtl` in flex, grid and table layout, and the ellipsis of an rtl block. Most tests
//! lay the same tree out with `ltr` and `rtl` and check where the boxes are.
//!
//! Fake metrics at 16px: 8px per character. The viewport is 800 px wide.

use lode_css::{
    AlignContent, AlignItems, BorderCollapse, BorderStyle, Direction, FlexDirection, FlexWrap, Gap,
    JustifyContent, LengthPercentage, LengthPercentageAuto as LPA, TextOverflow, WhiteSpace,
};

use super::grid_tests::{gd, grid_of, it, item, line as gline, place, px, span};
use super::table_part3::{assert_close, el_attrs, px_table, td, tr, with};
use super::*;
use crate::Rect;

fn bb(t: &LayoutTree, n: NodeId) -> Rect {
    get_any(t, n).dimensions.border_box()
}

fn xs(t: &LayoutTree, ns: &[NodeId]) -> Vec<f32> {
    ns.iter().map(|&n| bb(t, n).x).collect()
}

fn near_all(got: &[f32], want: &[f32]) {
    assert_eq!(got.len(), want.len(), "{got:?} vs {want:?}");
    for (g, w) in got.iter().zip(want) {
        assert!(approx(*g, *w), "{got:?} vs {want:?}");
    }
}

// ------------------------------------------------------------------------------------- flex

fn flex(d: Direction, f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    let mut s = ComputedStyle {
        display: Display::Flex,
        direction: d,
        ..ComputedStyle::default()
    };
    f(&mut s);
    s
}

/// A flex container (800 px wide) with 100 x 20, 50 x 20 and 30 x 20 items; returns their x.
fn flex_xs(d: Direction, f: impl FnOnce(&mut ComputedStyle)) -> Vec<f32> {
    let (doc, _, n) = grid_of(
        flex(d, f),
        vec![item(100.0, 20.0), item(50.0, 20.0), item(30.0, 20.0)],
    );
    let t = doc.layout();
    xs(&t, &n)
}

#[test]
fn a_flex_row_runs_right_to_left_in_an_rtl_container() {
    near_all(&flex_xs(Direction::Ltr, |_| {}), &[0.0, 100.0, 150.0]);
    near_all(&flex_xs(Direction::Rtl, |_| {}), &[700.0, 650.0, 620.0]);
}

#[test]
fn row_reverse_in_an_rtl_container_runs_left_to_right() {
    let rr = |s: &mut ComputedStyle| s.flex_direction = FlexDirection::RowReverse;
    near_all(&flex_xs(Direction::Ltr, rr), &[700.0, 650.0, 620.0]);
    near_all(&flex_xs(Direction::Rtl, rr), &[0.0, 100.0, 150.0]);
}

#[test]
fn justify_content_start_and_flex_start_pack_at_the_right_in_rtl() {
    for j in [JustifyContent::FlexStart, JustifyContent::Start] {
        let got = flex_xs(Direction::Rtl, |s| s.justify_content = j);
        near_all(&got, &[700.0, 650.0, 620.0]);
    }
    for j in [JustifyContent::FlexEnd, JustifyContent::End] {
        let got = flex_xs(Direction::Rtl, |s| s.justify_content = j);
        near_all(&got, &[80.0, 30.0, 0.0]);
    }
    let got = flex_xs(Direction::Rtl, |s| {
        s.justify_content = JustifyContent::Center
    });
    near_all(&got, &[390.0, 340.0, 310.0]);
    // `start` is the right side whatever the flex direction; row-reverse in rtl runs left to
    // right, so `flex-start` is the left side there.
    let got = flex_xs(Direction::Rtl, |s| {
        s.flex_direction = FlexDirection::RowReverse;
        s.justify_content = JustifyContent::Start;
    });
    near_all(&got, &[620.0, 720.0, 770.0]);
    let got = flex_xs(Direction::Rtl, |s| {
        s.flex_direction = FlexDirection::RowReverse;
        s.justify_content = JustifyContent::FlexStart;
    });
    near_all(&got, &[0.0, 100.0, 150.0]);
}

#[test]
fn space_between_and_gap_mirror_in_rtl() {
    let got = flex_xs(Direction::Rtl, |s| {
        s.justify_content = JustifyContent::SpaceBetween;
    });
    // 620 px free over two gaps.
    near_all(&got, &[700.0, 340.0, 0.0]);
    let got = flex_xs(Direction::Rtl, |s| {
        s.column_gap = Gap::Size(LengthPercentage::Px(10.0));
    });
    near_all(&got, &[700.0, 640.0, 600.0]);
}

#[test]
fn auto_margins_of_a_flex_item_mirror_in_rtl() {
    let run = |left_auto: bool| {
        let (doc, _, n) = grid_of(
            flex(Direction::Rtl, |_| {}),
            vec![
                it(|s| {
                    s.width = LPA::Px(100.0);
                    s.height = LPA::Px(20.0);
                    if left_auto {
                        s.margin.left = LPA::Auto;
                    } else {
                        s.margin.right = LPA::Auto;
                    }
                }),
                item(50.0, 20.0),
            ],
        );
        let t = doc.layout();
        xs(&t, &n)
    };
    // The left margin is the first item's main-end margin: it fills the space between the items.
    near_all(&run(true), &[700.0, 0.0]);
    // The right margin is its main-start margin: the free space is between it and the edge.
    near_all(&run(false), &[50.0, 0.0]);
}

#[test]
fn a_column_flex_container_starts_its_cross_axis_at_the_right_in_rtl() {
    let col = |d: Direction, align: AlignItems| {
        let (doc, _, n) = grid_of(
            flex(d, |s| {
                s.flex_direction = FlexDirection::Column;
                s.align_items = align;
            }),
            vec![item(100.0, 20.0), item(60.0, 20.0)],
        );
        let t = doc.layout();
        xs(&t, &n)
    };
    near_all(&col(Direction::Ltr, AlignItems::FlexStart), &[0.0, 0.0]);
    for a in [AlignItems::FlexStart, AlignItems::Start] {
        near_all(&col(Direction::Rtl, a), &[700.0, 740.0]);
    }
    for a in [AlignItems::FlexEnd, AlignItems::End] {
        near_all(&col(Direction::Rtl, a), &[0.0, 0.0]);
    }
    near_all(&col(Direction::Rtl, AlignItems::Center), &[350.0, 370.0]);
    // A stretched item fills the width either way.
    let (doc, _, n) = grid_of(
        flex(Direction::Rtl, |s| s.flex_direction = FlexDirection::Column),
        vec![it(|s| s.height = LPA::Px(20.0))],
    );
    let t = doc.layout();
    assert_eq!((bb(&t, n[0]).x, bb(&t, n[0]).width), (0.0, 800.0));
}

#[test]
fn column_margins_and_wrapped_lines_mirror_in_rtl() {
    // `margin-left: auto` pushes a column item to the right in both directions; an item with a
    // right margin in rtl starts that far from the right edge.
    let (doc, _, n) = grid_of(
        flex(Direction::Rtl, |s| {
            s.flex_direction = FlexDirection::Column;
            s.align_items = AlignItems::FlexStart;
        }),
        vec![
            it(|s| {
                s.width = LPA::Px(100.0);
                s.height = LPA::Px(20.0);
                s.margin.right = LPA::Px(30.0);
            }),
            it(|s| {
                s.width = LPA::Px(100.0);
                s.height = LPA::Px(20.0);
                s.margin.left = LPA::Auto;
            }),
        ],
    );
    let t = doc.layout();
    near_all(&xs(&t, &n), &[670.0, 700.0]);
    // A wrapping column stacks its lines from the right.
    let wrapped = |d: Direction| {
        let (doc, _, n) = grid_of(
            flex(d, |s| {
                s.flex_direction = FlexDirection::Column;
                s.flex_wrap = FlexWrap::Wrap;
                s.height = LPA::Px(50.0);
                s.align_items = AlignItems::FlexStart;
                s.align_content = AlignContent::FlexStart;
            }),
            vec![item(100.0, 30.0), item(100.0, 30.0), item(100.0, 30.0)],
        );
        let t = doc.layout();
        xs(&t, &n)
    };
    near_all(&wrapped(Direction::Ltr), &[0.0, 100.0, 200.0]);
    near_all(&wrapped(Direction::Rtl), &[700.0, 600.0, 500.0]);
}

#[test]
fn a_percentage_width_of_a_flex_item_is_the_same_in_rtl() {
    let w = |d: Direction| {
        let (doc, _, n) = grid_of(
            flex(d, |_| {}),
            vec![it(|s| {
                s.width = LPA::Percent(25.0);
                s.height = LPA::Px(10.0);
            })],
        );
        let t = doc.layout();
        bb(&t, n[0]).width
    };
    assert_eq!(w(Direction::Ltr), 200.0);
    assert_eq!(w(Direction::Rtl), 200.0);
}

// -------------------------------------------------------------------------------------- grid

fn grid_rect(
    d: Direction,
    c: impl FnOnce(&mut ComputedStyle),
    items: Vec<ComputedStyle>,
) -> Vec<(f32, f32)> {
    let (doc, _, n) = grid_of(
        gd(|s| {
            s.direction = d;
            c(s);
        }),
        items,
    );
    let t = doc.layout();
    n.iter().map(|&i| (bb(&t, i).x, bb(&t, i).width)).collect()
}

fn near_pairs(got: &[(f32, f32)], want: &[(f32, f32)]) {
    let flat = |v: &[(f32, f32)]| v.iter().flat_map(|p| [p.0, p.1]).collect::<Vec<_>>();
    near_all(&flat(got), &flat(want));
}

#[test]
fn grid_column_one_is_the_rightmost_track_in_rtl() {
    let cols = |s: &mut ComputedStyle| s.grid_template_columns = vec![px(100.0), px(200.0)];
    let items = || vec![it(|_| {}), it(|_| {})];
    near_pairs(
        &grid_rect(Direction::Ltr, cols, items()),
        &[(0.0, 100.0), (100.0, 200.0)],
    );
    near_pairs(
        &grid_rect(Direction::Rtl, cols, items()),
        &[(700.0, 100.0), (500.0, 200.0)],
    );
}

#[test]
fn explicit_grid_placement_counts_lines_from_the_right_in_rtl() {
    let cols = |s: &mut ComputedStyle| {
        s.grid_template_columns = vec![px(100.0), px(200.0), px(50.0)];
    };
    let items = || {
        vec![
            it(place((gline(2), gline(3)), (gline(1), gline(2)))),
            it(place((gline(1), span(2)), (gline(2), gline(3)))),
            it(place((gline(-2), gline(-1)), (gline(3), gline(4)))),
        ]
    };
    // Ltr: tracks at 0..100, 100..300, 300..350. Rtl: 700..800, 500..700, 450..500.
    near_pairs(
        &grid_rect(Direction::Ltr, cols, items()),
        &[(100.0, 200.0), (0.0, 300.0), (300.0, 50.0)],
    );
    near_pairs(
        &grid_rect(Direction::Rtl, cols, items()),
        &[(500.0, 200.0), (500.0, 300.0), (450.0, 50.0)],
    );
}

#[test]
fn justify_self_and_item_margins_mirror_in_rtl() {
    let cols = |s: &mut ComputedStyle| s.grid_template_columns = vec![px(100.0)];
    let small = |a: AlignItems| {
        vec![it(|s| {
            s.width = LPA::Px(40.0);
            s.height = LPA::Px(10.0);
            s.justify_self = Some(a);
        })]
    };
    let at = |d: Direction, a: AlignItems| grid_rect(d, cols, small(a));
    near_pairs(&at(Direction::Ltr, AlignItems::Start), &[(0.0, 40.0)]);
    near_pairs(&at(Direction::Rtl, AlignItems::Start), &[(760.0, 40.0)]);
    near_pairs(&at(Direction::Ltr, AlignItems::End), &[(60.0, 40.0)]);
    near_pairs(&at(Direction::Rtl, AlignItems::End), &[(700.0, 40.0)]);
    near_pairs(&at(Direction::Rtl, AlignItems::Center), &[(730.0, 40.0)]);
    // The start margin is the right one.
    let margin = vec![it(|s| {
        s.width = LPA::Px(40.0);
        s.height = LPA::Px(10.0);
        s.justify_self = Some(AlignItems::Start);
        s.margin.right = LPA::Px(10.0);
    })];
    near_pairs(&grid_rect(Direction::Rtl, cols, margin), &[(750.0, 40.0)]);
    // An auto margin takes the free space on its own side.
    let auto = vec![it(|s| {
        s.width = LPA::Px(40.0);
        s.height = LPA::Px(10.0);
        s.margin.left = LPA::Auto;
    })];
    near_pairs(&grid_rect(Direction::Rtl, cols, auto), &[(760.0, 40.0)]);
}

#[test]
fn justify_content_end_packs_the_tracks_at_the_left_in_rtl() {
    let cols = |s: &mut ComputedStyle| {
        s.grid_template_columns = vec![px(100.0), px(200.0)];
        s.justify_content = JustifyContent::End;
    };
    let items = || vec![it(|_| {}), it(|_| {})];
    near_pairs(
        &grid_rect(Direction::Ltr, cols, items()),
        &[(500.0, 100.0), (600.0, 200.0)],
    );
    near_pairs(
        &grid_rect(Direction::Rtl, cols, items()),
        &[(200.0, 100.0), (0.0, 200.0)],
    );
}

// ------------------------------------------------------------------------------------ tables

fn disp_cell() -> ComputedStyle {
    super::table_part3::disp(Display::TableCell)
}

/// A fixed 300 px wide table, cells 100 px wide, in `direction`. The first row has a cell with
/// `colspan` 2 and one more, the second row three cells.
fn colspan_table(d: Direction) -> (Doc, Vec<NodeId>, Vec<NodeId>) {
    let mut doc = Doc::new();
    let (_, body) = doc.html_body();
    let t = doc.el(
        body,
        "table",
        with(px_table(300.0, true), |s| s.direction = d),
    );
    let cell = |w: f32| with(disp_cell(), |s| s.width = LPA::Px(w));
    let r1 = tr(&mut doc, t);
    let a = el_attrs(&mut doc, r1, "td", &[("colspan", "2")], cell(200.0));
    let b = td(&mut doc, r1, "", cell(100.0));
    let r2 = tr(&mut doc, t);
    let row2 = (0..3).map(|_| td(&mut doc, r2, "", cell(100.0))).collect();
    (doc, vec![a, b], row2)
}

#[test]
fn the_first_cell_of_an_rtl_table_is_rightmost_and_colspans_still_work() {
    let (doc, row1, row2) = colspan_table(Direction::Ltr);
    let t = doc.layout();
    near_all(&xs(&t, &row1), &[0.0, 200.0]);
    near_all(&xs(&t, &row2), &[0.0, 100.0, 200.0]);
    let (doc, row1, row2) = colspan_table(Direction::Rtl);
    let t = doc.layout();
    near_all(&xs(&t, &row1), &[100.0, 0.0]);
    near_all(&xs(&t, &row2), &[200.0, 100.0, 0.0]);
    assert_close(bb(&t, row1[0]).width, 200.0);
    assert_close(bb(&t, row1[1]).width, 100.0);
}

/// Border widths (left, right) and x of the cells of a collapsed two-cell table whose first cell
/// has `border-left: 6px solid`.
fn collapsed_borders(d: Direction) -> (Vec<(f32, f32)>, Vec<f32>) {
    let mut doc = Doc::new();
    let (_, body) = doc.html_body();
    let t = doc.el(
        body,
        "table",
        with(px_table(200.0, true), |s| {
            s.direction = d;
            s.border_collapse = BorderCollapse::Collapse;
        }),
    );
    let r = tr(&mut doc, t);
    let a = td(
        &mut doc,
        r,
        "",
        with(disp_cell(), |s| {
            s.border_width.left = 6.0;
            s.border_style.left = BorderStyle::Solid;
        }),
    );
    let b = td(&mut doc, r, "", disp_cell());
    let tree = doc.layout();
    let borders = [a, b]
        .iter()
        .map(|&n| {
            let e = get_any(&tree, n).dimensions.border;
            (e.left, e.right)
        })
        .collect();
    (borders, xs(&tree, &[a, b]))
}

#[test]
fn collapsed_borders_follow_the_physical_sides_in_an_rtl_table() {
    // Ltr: the line is the table's outer left edge, half of it belongs to the first cell.
    let (b, x) = collapsed_borders(Direction::Ltr);
    assert_eq!(b[0], (3.0, 0.0));
    assert!(x[0] < x[1]);
    // Rtl: the first cell is on the right, so its left border is the line between the cells,
    // shared with the second cell (which gets the half that lies before the line).
    let (b, x) = collapsed_borders(Direction::Rtl);
    assert_eq!(b[0], (3.0, 0.0));
    assert_eq!(b[1], (0.0, 3.0));
    assert!(x[0] > x[1]);
}

// ------------------------------------------------------------------------------- ellipsis

fn ellipsis_block(width: f32, d: Direction) -> ComputedStyle {
    text_block(width, |s| {
        s.direction = d;
        s.overflow_x = Overflow::Hidden;
        s.overflow_y = Overflow::Hidden;
        s.white_space_collapse = WhiteSpace::Nowrap.collapse();
        s.text_overflow = TextOverflow::Ellipsis;
    })
}

fn laid_line(style: ComputedStyle, text: &str) -> crate::LineBox {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", style);
    d.text(p, text);
    let t = d.layout();
    get(&t, p).lines[0].clone()
}

const LONG: &str = "abcdefghijklmnopqrstuvwxyz";

#[test]
fn an_rtl_block_ends_its_overflowing_line_with_the_ellipsis_at_the_left() {
    // 80 px: the right 9 characters stay (72 px at 8..80) and the 8 px ellipsis is at 0..8.
    let l = laid_line(ellipsis_block(80.0, Direction::Rtl), LONG);
    let text: String = l.fragments.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(text, "rstuvwxyz\u{2026}");
    let (kept, ellipsis) = (&l.fragments[0], &l.fragments[1]);
    assert_close(kept.origin.x, 8.0);
    assert_close(kept.width, 72.0);
    assert_close(ellipsis.origin.x, 0.0);
    assert_close(ellipsis.width, 8.0);
    // The same line in an ltr block keeps its start instead.
    let l = laid_line(ellipsis_block(80.0, Direction::Ltr), LONG);
    let text: String = l.fragments.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(text, "abcdefghi\u{2026}");
}

#[test]
fn an_rtl_line_that_fits_or_is_too_narrow_for_the_ellipsis() {
    let l = laid_line(ellipsis_block(80.0, Direction::Rtl), "abc");
    assert_eq!(l.fragments.len(), 1);
    assert_eq!(l.fragments[0].text, "abc");
    // Not even the ellipsis fits in 4 px: it is the whole line, anchored at the right edge and
    // clipped by the block.
    let l = laid_line(ellipsis_block(4.0, Direction::Rtl), LONG);
    assert_eq!(l.fragments.len(), 1);
    assert_eq!(l.fragments[0].text, "\u{2026}");
    assert_close(l.fragments[0].origin.x, -4.0);
}
