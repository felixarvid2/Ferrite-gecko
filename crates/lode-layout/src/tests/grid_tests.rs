//! Grid layout tests (CSS Grid 1, part 1) on hand-built DOMs and computed styles. The fake text
//! system advances every character by `0.5 * size` (8 px at the default 16 px).

use super::*;
use crate::Rect;
use crate::grid::{Area, Contrib, SItem, Space, place_items, size_tracks};
use lode_css::{
    AlignContent, AlignItems, GridLine, GridPlacement, JustifyContent, LengthPercentage,
    TrackBreadth, TrackSize,
};

pub(super) fn gd(f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    let mut s = ComputedStyle {
        display: Display::Grid,
        ..ComputedStyle::default()
    };
    f(&mut s);
    s
}

pub(super) fn it(f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    let mut s = block();
    f(&mut s);
    s
}

/// A block of `w` x `h` px.
pub(super) fn item(w: f32, h: f32) -> ComputedStyle {
    it(|s| {
        s.width = LPA::Px(w);
        s.height = LPA::Px(h);
    })
}

pub(super) fn len(v: f32) -> TrackBreadth {
    TrackBreadth::Length(LengthPercentage::Px(v))
}

pub(super) fn px(v: f32) -> TrackSize {
    TrackSize {
        min: len(v),
        max: len(v),
    }
}

pub(super) fn pct(v: f32) -> TrackSize {
    let b = TrackBreadth::Length(LengthPercentage::Percent(v));
    TrackSize { min: b, max: b }
}

pub(super) fn fr(v: f32) -> TrackSize {
    TrackSize {
        min: TrackBreadth::Auto,
        max: TrackBreadth::Fr(v),
    }
}

pub(super) fn auto() -> TrackSize {
    TrackSize::AUTO
}

pub(super) fn min_content() -> TrackSize {
    TrackSize {
        min: TrackBreadth::MinContent,
        max: TrackBreadth::MinContent,
    }
}

pub(super) fn max_content() -> TrackSize {
    TrackSize {
        min: TrackBreadth::MaxContent,
        max: TrackBreadth::MaxContent,
    }
}

pub(super) fn minmax(min: TrackBreadth, max: TrackBreadth) -> TrackSize {
    TrackSize { min, max }
}

pub(super) fn line(n: i32) -> GridLine {
    GridLine::Line(n)
}

pub(super) fn span(n: u32) -> GridLine {
    GridLine::Span(n)
}

pub(super) fn place(
    col: (GridLine, GridLine),
    row: (GridLine, GridLine),
) -> impl FnOnce(&mut ComputedStyle) {
    move |s| {
        s.grid_column = GridPlacement {
            start: col.0,
            end: col.1,
        };
        s.grid_row = GridPlacement {
            start: row.0,
            end: row.1,
        };
    }
}

pub(super) fn bb(t: &LayoutTree, n: NodeId) -> Rect {
    get_any(t, n).dimensions.border_box()
}

pub(super) fn rect(t: &LayoutTree, n: NodeId) -> (f32, f32, f32, f32) {
    let r = bb(t, n);
    (r.x, r.y, r.width, r.height)
}

pub(super) fn near(got: (f32, f32, f32, f32), want: (f32, f32, f32, f32)) {
    assert!(
        approx(got.0, want.0)
            && approx(got.1, want.1)
            && approx(got.2, want.2)
            && approx(got.3, want.3),
        "{got:?} vs {want:?}"
    );
}

/// A grid container in the body with items styled by `styles`.
pub(super) fn grid_of(
    container: ComputedStyle,
    styles: Vec<ComputedStyle>,
) -> (Doc, NodeId, Vec<NodeId>) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(body, "div", container);
    let items = styles.into_iter().map(|s| d.el(c, "div", s)).collect();
    (d, c, items)
}

pub(super) fn tracks(v: Vec<TrackSize>) -> impl FnOnce(&mut ComputedStyle) {
    move |s| s.grid_template_columns = v
}

// ----------------------------------------------------------------------------- fixed tracks

#[test]
fn fixed_tracks_place_items_in_row_major_order() {
    let (d, c, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(50.0)];
            s.grid_template_rows = vec![px(20.0), px(30.0)];
        }),
        vec![it(|_| {}), it(|_| {}), it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 100.0, 20.0));
    near(rect(&t, n[1]), (100.0, 0.0, 50.0, 20.0));
    near(rect(&t, n[2]), (0.0, 20.0, 100.0, 30.0));
    near(rect(&t, n[3]), (100.0, 20.0, 50.0, 30.0));
    // The container is block level: full width; its height is the rows'.
    near(rect(&t, c), (0.0, 0.0, 800.0, 50.0));
}

#[test]
fn a_grid_without_templates_has_one_auto_column_stacking_items() {
    let (d, c, n) = grid_of(gd(|_| {}), vec![item(100.0, 10.0), item(50.0, 20.0)]);
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 100.0, 10.0));
    near(rect(&t, n[1]), (0.0, 10.0, 50.0, 20.0));
    assert!(approx(bb(&t, c).height, 30.0));
}

#[test]
fn padding_border_and_margins_of_items_stay_inside_their_cells() {
    let styled = it(|s| {
        s.margin = Edges::all(LPA::Px(5.0));
        s.padding = Edges::all(LP::Px(3.0));
        s.border_width = Edges::all(2.0);
    });
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0)];
            s.grid_template_rows = vec![px(60.0)];
        }),
        vec![styled],
    );
    let t = d.layout();
    // The margin box fills the cell: 100 - 10 wide, 60 - 10 tall border box.
    near(rect(&t, n[0]), (5.0, 5.0, 90.0, 50.0));
}

// ------------------------------------------------------------------------------------ fr tracks

#[test]
fn fr_tracks_share_the_free_space_by_factor() {
    let (d, _, n) = grid_of(
        gd(tracks(vec![fr(1.0), fr(2.0)])),
        vec![it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    let (a, b) = (bb(&t, n[0]), bb(&t, n[1]));
    assert!(approx(a.width, 800.0 / 3.0) && approx(b.width, 1600.0 / 3.0));
    assert!(approx(b.x, 800.0 / 3.0));
}

#[test]
fn fixed_and_fr_tracks_mix() {
    let (d, _, n) = grid_of(
        gd(tracks(vec![px(100.0), fr(1.0), fr(1.0)])),
        vec![it(|_| {}), it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    let w: Vec<f32> = n.iter().map(|&i| bb(&t, i).width).collect();
    assert!(
        approx(w[0], 100.0) && approx(w[1], 350.0) && approx(w[2], 350.0),
        "{w:?}"
    );
}

#[test]
fn fractions_below_one_do_not_fill_the_space() {
    // §11.7.1: a flex factor sum below 1 counts as 1.
    let (d, _, n) = grid_of(
        gd(tracks(vec![fr(0.25), fr(0.25)])),
        vec![it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).width, 200.0));
    assert!(approx(bb(&t, n[1]).x, 200.0));
}

#[test]
fn fr_tracks_do_not_shrink_below_their_content() {
    // Two 1fr columns in 100px; the first holds a 80px word (min-content 80).
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(
        body,
        "div",
        gd(|s| {
            s.width = LPA::Px(100.0);
            s.grid_template_columns = vec![fr(1.0), fr(1.0)];
        }),
    );
    let a = d.el(c, "div", it(|_| {}));
    d.text(a, "abcdefghij");
    let b = d.el(c, "div", it(|_| {}));
    let t = d.layout();
    assert!(approx(bb(&t, a).width, 80.0), "{:?}", bb(&t, a));
    assert!(approx(bb(&t, b).width, 20.0));
    assert!(approx(bb(&t, b).x, 80.0));
}

#[test]
fn minmax_zero_fr_lets_a_track_shrink_below_its_content() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let zero = minmax(len(0.0), TrackBreadth::Fr(1.0));
    let c = d.el(
        body,
        "div",
        gd(|s| {
            s.width = LPA::Px(100.0);
            s.grid_template_columns = vec![zero, zero];
        }),
    );
    let a = d.el(c, "div", it(|_| {}));
    d.text(a, "abcdefghij");
    let b = d.el(c, "div", it(|_| {}));
    let t = d.layout();
    assert!(approx(bb(&t, a).width, 50.0));
    assert!(approx(bb(&t, b).width, 50.0));
}

#[test]
fn minmax_with_fixed_minimum_and_fr_maximum() {
    let m = minmax(len(100.0), TrackBreadth::Fr(1.0));
    let build = |width: f32| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.width = LPA::Px(width);
                s.grid_template_columns = vec![m, fr(1.0)];
            }),
            vec![it(|_| {}), it(|_| {})],
        );
        let t = d.layout();
        (bb(&t, n[0]).width, bb(&t, n[1]).width)
    };
    let (a, b) = build(300.0);
    assert!(approx(a, 150.0) && approx(b, 150.0), "{a} {b}");
    // Too narrow for an equal split: the first keeps its 100px minimum.
    let (a, b) = build(150.0);
    assert!(approx(a, 100.0) && approx(b, 50.0), "{a} {b}");
}

#[test]
fn auto_tracks_take_their_content_and_fr_gets_the_rest() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(body, "div", gd(tracks(vec![auto(), fr(1.0)])));
    let a = d.el(c, "div", it(|_| {}));
    d.text(a, "abcd");
    let b = d.el(c, "div", it(|_| {}));
    let t = d.layout();
    assert!(approx(bb(&t, a).width, 32.0));
    assert!(approx(bb(&t, b).width, 768.0));
    assert!(approx(bb(&t, b).x, 32.0));
}

#[test]
fn auto_tracks_stretch_to_fill_the_container() {
    let (d, _, n) = grid_of(
        gd(tracks(vec![auto(), auto(), px(100.0)])),
        vec![item(100.0, 10.0), item(100.0, 10.0), it(|_| {})],
    );
    let t = d.layout();
    // 800 - 100 fixed - 2 * 100 content = 500 spread over the two auto tracks.
    assert!(approx(bb(&t, n[0]).x, 0.0));
    assert!(approx(bb(&t, n[1]).x, 350.0));
    assert!(approx(bb(&t, n[2]).x, 700.0));
}

#[test]
fn stretching_auto_tracks_is_off_for_other_content_distribution() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![auto(), auto()];
            s.justify_content = JustifyContent::Start;
        }),
        vec![item(100.0, 10.0), item(100.0, 10.0)],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[1]).x, 100.0));
}

#[test]
fn min_content_and_max_content_tracks() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(
        body,
        "div",
        gd(|s| {
            s.grid_template_columns = vec![min_content(), max_content(), fr(1.0)];
        }),
    );
    let a = d.el(c, "div", it(|_| {}));
    d.text(a, "ab cdef");
    let b = d.el(c, "div", it(|_| {}));
    d.text(b, "ab cdef");
    let e = d.el(c, "div", it(|_| {}));
    let t = d.layout();
    // min-content: the widest word; max-content: the whole text on one line.
    assert!(approx(bb(&t, a).width, 32.0), "{:?}", bb(&t, a));
    assert!(approx(bb(&t, b).width, 56.0), "{:?}", bb(&t, b));
    assert!(approx(bb(&t, e).width, 800.0 - 32.0 - 56.0));
}

#[test]
fn percentage_columns_resolve_against_the_container() {
    let (d, _, n) = grid_of(
        gd(tracks(vec![pct(25.0), pct(50.0)])),
        vec![it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).width, 200.0));
    assert!(approx(bb(&t, n[1]).width, 400.0));
    assert!(approx(bb(&t, n[1]).x, 200.0));
}

#[test]
fn percentage_rows_resolve_against_a_definite_height() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.height = LPA::Px(200.0);
            s.grid_template_rows = vec![pct(25.0), pct(75.0)];
        }),
        vec![it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 800.0, 50.0));
    near(rect(&t, n[1]), (0.0, 50.0, 800.0, 150.0));
}

#[test]
fn percentage_rows_of_an_indefinite_height_size_as_auto_then_resolve() {
    // The height is auto: percentages first behave as auto (the rows are as tall as their
    // items: 40 + 60 = 100), then resolve against that height.
    let (d, c, n) = grid_of(
        gd(|s| s.grid_template_rows = vec![pct(50.0), auto()]),
        vec![item(10.0, 40.0), item(10.0, 60.0)],
    );
    let t = d.layout();
    let h = bb(&t, c).height;
    assert!(approx(h, 100.0), "{h}");
    assert!(approx(bb(&t, n[0]).y, 0.0));
    // The second row starts after the first one, which is now 50% of 100.
    assert!(approx(bb(&t, n[1]).y, 50.0), "{:?}", bb(&t, n[1]));
}

#[test]
fn percentage_tracks_without_any_container_size_are_finite() {
    // An inline-grid has an indefinite width: its percentage columns behave as auto there.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let g = d.el(
        p,
        "span",
        gd(|s| {
            s.display = Display::InlineGrid;
            s.grid_template_columns = vec![pct(50.0), pct(50.0)];
        }),
    );
    d.el(g, "div", item(30.0, 10.0));
    d.el(g, "div", item(40.0, 10.0));
    let t = d.layout();
    assert_finite_box(t.root.as_ref().unwrap());
    // Both percentage columns act as auto while the width is found: 30 + 40.
    assert!(approx(bb(&t, g).width, 70.0), "{:?}", bb(&t, g));
}

// ------------------------------------------------------------------------------------ placement

#[test]
fn explicit_lines_place_items() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(100.0), px(100.0)];
            s.grid_template_rows = vec![px(10.0), px(20.0), px(30.0)];
        }),
        vec![
            it(place((line(2), GridLine::Auto), (line(3), GridLine::Auto))),
            it(place((line(1), line(3)), (line(1), line(2)))),
        ],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (100.0, 30.0, 100.0, 30.0));
    near(rect(&t, n[1]), (0.0, 0.0, 200.0, 10.0));
}

#[test]
fn negative_lines_count_from_the_end() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(100.0), px(100.0)];
            s.grid_template_rows = vec![px(10.0), px(10.0)];
        }),
        vec![
            it(place((line(-2), line(-1)), (line(-1), GridLine::Auto))),
            it(place((line(-4), line(-3)), (span(1), line(-2)))),
        ],
    );
    let t = d.layout();
    // -2 / -1 is the third column.
    let a = rect(&t, n[0]);
    assert!(approx(a.0, 200.0), "{a:?}");
    let b = rect(&t, n[1]);
    assert!(approx(b.0, 0.0) && approx(b.2, 100.0), "{b:?}");
    assert!(approx(b.1, 0.0), "{b:?}");
}

#[test]
fn span_covers_several_tracks() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(50.0), px(60.0), px(70.0)];
            s.grid_template_rows = vec![px(10.0), px(10.0)];
        }),
        vec![
            it(place(
                (span(2), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(place(
                (GridLine::Auto, span(2)),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(place((line(2), span(2)), (line(2), span(1)))),
            it(place((span(3), line(4)), (GridLine::Auto, GridLine::Auto))),
        ],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 110.0, 10.0));
    // The second needs two free tracks: only one is left in row 1, and row 2 is taken by the
    // explicit third item (columns 2 to 3), so it ends up in an implicit third row.
    near(rect(&t, n[1]), (0.0, 20.0, 110.0, 0.0));
    near(rect(&t, n[2]), (50.0, 10.0, 130.0, 10.0));
    // `span 3 / 4`: starts at line 1.
    let r = rect(&t, n[3]);
    assert!(approx(r.0, 0.0) && approx(r.2, 180.0), "{r:?}");
}

#[test]
fn span_with_the_same_line_twice_is_one_track() {
    let (d, _, n) = grid_of(
        gd(tracks(vec![px(10.0), px(20.0), px(30.0)])),
        vec![it(place(
            (line(2), line(2)),
            (GridLine::Auto, GridLine::Auto),
        ))],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).x, 10.0));
    assert!(approx(bb(&t, n[0]).width, 20.0));
    // A reversed range swaps its lines.
    let (d, _, n) = grid_of(
        gd(tracks(vec![px(10.0), px(20.0), px(30.0)])),
        vec![it(place(
            (line(3), line(1)),
            (GridLine::Auto, GridLine::Auto),
        ))],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).x, 0.0));
    assert!(approx(bb(&t, n[0]).width, 30.0));
}

#[test]
fn auto_placement_flows_around_explicitly_placed_items() {
    // Three columns. The item at (col 2, row 1) is explicit; the auto items fill around it.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(10.0), px(10.0), px(10.0)];
            s.grid_auto_rows = vec![px(5.0)];
        }),
        vec![
            it(|_| {}),
            it(place((line(2), GridLine::Auto), (line(1), GridLine::Auto))),
            it(|_| {}),
            it(|_| {}),
            it(|_| {}),
        ],
    );
    let t = d.layout();
    let pos: Vec<(f32, f32)> = n
        .iter()
        .map(|&i| {
            let r = bb(&t, i);
            (r.x, r.y)
        })
        .collect();
    // Items in order: auto -> (col 1, row 1) (the cursor starts at 1,1); explicit (2,1);
    // then auto items take (3,1), (1,2), (2,2).
    assert_eq!(
        pos,
        vec![
            (0.0, 0.0),
            (10.0, 0.0),
            (20.0, 0.0),
            (0.0, 5.0),
            (10.0, 5.0)
        ]
    );
}

#[test]
fn sparse_auto_placement_never_goes_back() {
    // Items 1 and 2 are auto, then a wide item that does not fit at the end of the first row
    // goes to the second; the following small item continues after it (sparse: no backfill).
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(10.0), px(10.0), px(10.0)];
            s.grid_auto_rows = vec![px(5.0)];
        }),
        vec![
            it(|_| {}),
            it(|_| {}),
            it(place(
                (span(2), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(|_| {}),
        ],
    );
    let t = d.layout();
    let y: Vec<f32> = n.iter().map(|&i| bb(&t, i).y).collect();
    let x: Vec<f32> = n.iter().map(|&i| bb(&t, i).x).collect();
    assert_eq!(y, vec![0.0, 0.0, 5.0, 5.0]);
    assert_eq!(x, vec![0.0, 10.0, 0.0, 20.0]);
}

#[test]
fn items_with_a_definite_row_go_to_the_first_free_column() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(10.0), px(10.0), px(10.0)];
            s.grid_template_rows = vec![px(5.0), px(5.0)];
        }),
        vec![
            it(place(
                (GridLine::Auto, GridLine::Auto),
                (line(2), GridLine::Auto),
            )),
            it(place((line(1), GridLine::Auto), (line(2), GridLine::Auto))),
            it(place(
                (GridLine::Auto, GridLine::Auto),
                (line(2), GridLine::Auto),
            )),
            it(|_| {}),
        ],
    );
    let t = d.layout();
    let p: Vec<(f32, f32)> = n.iter().map(|&i| (bb(&t, i).x, bb(&t, i).y)).collect();
    // Both explicit-column items are placed first: item 1 at (1,2). Then the row-locked ones in
    // order: item 0 takes the first free column of row 2 (2), item 2 the next (3); the auto item
    // starts at (1,1).
    assert_eq!(p, vec![(10.0, 5.0), (0.0, 5.0), (20.0, 5.0), (0.0, 0.0)]);
}

#[test]
fn items_with_a_definite_column_find_a_free_row() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(10.0), px(10.0)];
            s.grid_auto_rows = vec![px(5.0)];
        }),
        vec![
            it(place(
                (line(2), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(place(
                (line(2), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(place(
                (line(1), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
        ],
    );
    let t = d.layout();
    let p: Vec<(f32, f32)> = n.iter().map(|&i| (bb(&t, i).x, bb(&t, i).y)).collect();
    // (2, row 1); the second does not fit there, so row 2; the third has a smaller column than
    // the cursor, so the cursor's row increments: (1, row 3).
    assert_eq!(p, vec![(10.0, 0.0), (10.0, 5.0), (0.0, 10.0)]);
}

#[test]
fn spanning_items_make_the_implicit_grid_wide_enough() {
    // No explicit columns, an item spanning 3: three implicit columns.
    let (d, _, n) = grid_of(
        gd(|s| s.grid_auto_columns = vec![px(10.0)]),
        vec![
            it(place(
                (span(3), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(|_| {}),
        ],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 30.0, 0.0));
    near(rect(&t, n[1]), (0.0, 0.0, 10.0, 0.0));
}

#[test]
fn implicit_rows_follow_grid_auto_rows() {
    let (d, c, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(10.0), px(10.0)];
            s.grid_template_rows = vec![px(7.0)];
            s.grid_auto_rows = vec![px(20.0), px(30.0)];
        }),
        (0..8).map(|_| it(|_| {})).collect(),
    );
    let t = d.layout();
    let ys: Vec<f32> = (0..8).step_by(2).map(|i| bb(&t, n[i]).y).collect();
    // Rows: 7 (explicit), 20, 30, 20.
    assert_eq!(ys, vec![0.0, 7.0, 27.0, 57.0]);
    assert!(approx(bb(&t, c).height, 77.0));
    assert!(approx(bb(&t, n[2]).height, 20.0));
    assert!(approx(bb(&t, n[4]).height, 30.0));
}

#[test]
fn implicit_columns_follow_grid_auto_columns() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(5.0)];
            s.grid_auto_columns = vec![px(10.0), px(20.0)];
        }),
        vec![
            it(|_| {}),
            it(place((line(2), GridLine::Auto), (line(1), GridLine::Auto))),
            it(place((line(3), GridLine::Auto), (line(1), GridLine::Auto))),
            it(place((line(4), GridLine::Auto), (line(1), GridLine::Auto))),
        ],
    );
    let t = d.layout();
    let w: Vec<f32> = n.iter().map(|&i| bb(&t, i).width).collect();
    assert_eq!(w, vec![5.0, 10.0, 20.0, 10.0]);
    let x: Vec<f32> = n.iter().map(|&i| bb(&t, i).x).collect();
    assert_eq!(x, vec![0.0, 5.0, 15.0, 35.0]);
}

#[test]
fn lines_before_the_explicit_grid_create_leading_implicit_tracks() {
    // `grid-column: -4` in a two-column grid is line 0: one implicit column before the first.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(100.0)];
            s.grid_auto_columns = vec![px(30.0), px(40.0)];
        }),
        vec![
            it(place(
                (line(-4), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(place(
                (line(-5), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(place(
                (line(1), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
        ],
    );
    let t = d.layout();
    // Two leading tracks: [-5, -4); the one next to the explicit grid takes the last of the
    // auto sizes (40) and the one before it the first (30).
    let a = rect(&t, n[0]);
    let b = rect(&t, n[1]);
    let c = rect(&t, n[2]);
    assert!(approx(b.0, 0.0) && approx(b.2, 30.0), "{b:?}");
    assert!(approx(a.0, 30.0) && approx(a.2, 40.0), "{a:?}");
    assert!(approx(c.0, 70.0) && approx(c.2, 100.0), "{c:?}");
}

#[test]
fn order_changes_the_placement_and_the_layout_tree_order() {
    let (d, c, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(10.0), px(20.0)];
            s.grid_template_rows = vec![px(5.0)];
        }),
        vec![
            it(|s| s.order = 2),
            it(|s| s.order = 1),
            it(|s| s.order = -1),
        ],
    );
    let t = d.layout();
    // Order -1, 1, 2: the third item is first.
    assert!(approx(bb(&t, n[2]).x, 0.0) && approx(bb(&t, n[2]).y, 0.0));
    assert!(approx(bb(&t, n[1]).x, 10.0) && approx(bb(&t, n[1]).y, 0.0));
    assert!(approx(bb(&t, n[0]).x, 0.0) && approx(bb(&t, n[0]).y, 5.0));
    // The layout tree (paint and hit test order) follows `order` too.
    let kids: Vec<Option<NodeId>> = get_any(&t, c).children.iter().map(|b| b.node).collect();
    assert_eq!(kids, vec![Some(n[2]), Some(n[1]), Some(n[0])]);
}

#[test]
fn text_runs_and_generated_boxes_are_grid_items() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(
        body,
        "div",
        gd(|s| s.grid_template_columns = vec![px(100.0), px(100.0)]),
    );
    d.text(c, "hello");
    let b = d.el(c, "div", it(|_| {}));
    d.text(c, "tail");
    let t = d.layout();
    let boxes = &get_any(&t, c).children;
    assert_eq!(boxes.len(), 3);
    assert_eq!(boxes[0].kind, BoxKind::AnonymousBlock);
    assert!(approx(boxes[0].dimensions.border_box().x, 0.0));
    assert!(approx(bb(&t, b).x, 100.0));
    assert!(approx(
        boxes[2].dimensions.border_box().y,
        bb(&t, b).y + bb(&t, b).height
    ));
}

#[test]
fn out_of_flow_children_take_no_cell() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(100.0)];
            s.position = Position::Relative;
        }),
        vec![
            it(|s| {
                s.position = Position::Absolute;
                s.width = LPA::Px(5.0);
                s.height = LPA::Px(5.0);
            }),
            it(|_| {}),
        ],
    );
    let t = d.layout();
    // The second child is the first item.
    assert!(approx(bb(&t, n[1]).x, 0.0));
    assert!(approx(bb(&t, n[0]).width, 5.0));
}

// -------------------------------------------------------------------------------------- gaps

#[test]
fn gaps_separate_the_tracks() {
    let (d, c, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(50.0), px(50.0)];
            s.grid_template_rows = vec![px(10.0), px(10.0)];
            s.column_gap = lode_css::Gap::Size(LengthPercentage::Px(7.0));
            s.row_gap = lode_css::Gap::Size(LengthPercentage::Px(3.0));
        }),
        vec![it(|_| {}), it(|_| {}), it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    near(rect(&t, n[1]), (57.0, 0.0, 50.0, 10.0));
    near(rect(&t, n[2]), (0.0, 13.0, 50.0, 10.0));
    near(rect(&t, n[3]), (57.0, 13.0, 50.0, 10.0));
    assert!(approx(bb(&t, c).height, 23.0));
}

#[test]
fn gaps_count_in_fr_distribution_and_in_spans() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.width = LPA::Px(210.0);
            s.grid_template_columns = vec![fr(1.0), fr(1.0), fr(1.0)];
            s.column_gap = lode_css::Gap::Size(LengthPercentage::Px(15.0));
        }),
        vec![
            it(place(
                (span(2), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(|_| {}),
        ],
    );
    let t = d.layout();
    // (210 - 30) / 3 = 60 per track; the spanning item covers 60 + 15 + 60.
    near(rect(&t, n[0]), (0.0, 0.0, 135.0, 0.0));
    near(rect(&t, n[1]), (150.0, 0.0, 60.0, 0.0));
}

#[test]
fn percentage_gaps_resolve_against_the_content_box() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(100.0)];
            s.column_gap = lode_css::Gap::Size(LengthPercentage::Percent(10.0));
        }),
        vec![it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[1]).x, 180.0));
}

// ---------------------------------------------------------------------------------- alignment

#[test]
fn items_stretch_by_default_and_a_definite_size_wins() {
    let cell = |style: ComputedStyle| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.grid_template_columns = vec![px(200.0)];
                s.grid_template_rows = vec![px(100.0)];
            }),
            vec![style],
        );
        let t = d.layout();
        rect(&t, n[0])
    };
    near(cell(it(|_| {})), (0.0, 0.0, 200.0, 100.0));
    // Stretch with a definite size behaves as start.
    near(cell(item(50.0, 20.0)), (0.0, 0.0, 50.0, 20.0));
}

#[test]
fn justify_items_and_align_items_position_items() {
    let sized = |s: &mut ComputedStyle| {
        s.width = LPA::Px(50.0);
        s.height = LPA::Px(20.0);
    };
    let cases = [
        (AlignItems::Start, (0.0, 0.0)),
        (AlignItems::FlexStart, (0.0, 0.0)),
        (AlignItems::End, (150.0, 80.0)),
        (AlignItems::FlexEnd, (150.0, 80.0)),
        (AlignItems::Center, (75.0, 40.0)),
        (AlignItems::Stretch, (0.0, 0.0)),
        // Baseline alignment is not implemented: it behaves as start.
        (AlignItems::Baseline, (0.0, 0.0)),
    ];
    for (a, (x, y)) in cases {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.grid_template_columns = vec![px(200.0)];
                s.grid_template_rows = vec![px(100.0)];
                s.align_items = a;
                s.justify_items = if a == AlignItems::Baseline {
                    AlignItems::Start
                } else {
                    a
                };
            }),
            vec![it(sized)],
        );
        let t = d.layout();
        let r = bb(&t, n[0]);
        assert!(
            approx(r.x, x) && approx(r.y, y) && approx(r.width, 50.0) && approx(r.height, 20.0),
            "{a:?}: {r:?}"
        );
    }
}

#[test]
fn align_self_and_justify_self_override_the_container() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(200.0)];
            s.grid_template_rows = vec![px(100.0)];
            s.align_items = AlignItems::End;
            s.justify_items = AlignItems::End;
        }),
        vec![it(|s| {
            s.width = LPA::Px(50.0);
            s.height = LPA::Px(20.0);
            s.align_self = Some(AlignItems::Center);
            s.justify_self = Some(AlignItems::Start);
        })],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 40.0, 50.0, 20.0));
}

#[test]
fn auto_sized_items_shrink_to_fit_when_not_stretched() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(
        body,
        "div",
        gd(|s| {
            s.grid_template_columns = vec![px(200.0)];
            s.justify_items = AlignItems::Center;
            s.align_items = AlignItems::Start;
        }),
    );
    let a = d.el(c, "div", it(|_| {}));
    d.text(a, "abcd");
    let t = d.layout();
    // Fit-content: the 32px text, centred in 200.
    near(rect(&t, a), (84.0, 0.0, 32.0, 19.2));
}

#[test]
fn auto_margins_absorb_free_space_and_disable_alignment() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(200.0)];
            s.grid_template_rows = vec![px(100.0)];
            s.justify_items = AlignItems::End;
        }),
        vec![it(|s| {
            s.width = LPA::Px(50.0);
            s.height = LPA::Px(20.0);
            s.margin.left = LPA::Auto;
            s.margin.right = LPA::Auto;
            s.margin.top = LPA::Auto;
        })],
    );
    let t = d.layout();
    // Horizontally centred by the two auto margins, pushed to the bottom by the top margin.
    near(rect(&t, n[0]), (75.0, 80.0, 50.0, 20.0));
}

#[test]
fn an_overflowing_item_with_auto_margins_starts_at_the_start_edge() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(40.0)];
        }),
        vec![it(|s| {
            s.width = LPA::Px(100.0);
            s.height = LPA::Px(10.0);
            s.margin.left = LPA::Auto;
            s.margin.right = LPA::Auto;
        })],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).x, 0.0));
    assert!(approx(bb(&t, n[0]).width, 100.0));
}

#[test]
fn a_stretched_item_honours_min_and_max_sizes() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(200.0)];
            s.grid_template_rows = vec![px(100.0)];
        }),
        vec![it(|s| {
            s.max_width = LPA::Px(120.0);
            s.min_height = LPA::Px(30.0);
            s.max_height = LPA::Px(60.0);
        })],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 120.0, 60.0));
}

#[test]
fn rows_stretch_unless_align_content_says_otherwise() {
    let build = |a: AlignContent| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.height = LPA::Px(100.0);
                s.grid_template_rows = vec![auto(), auto()];
                s.align_content = a;
            }),
            vec![item(10.0, 10.0), item(10.0, 20.0)],
        );
        let t = d.layout();
        (bb(&t, n[0]).y, bb(&t, n[1]).y)
    };
    // 100 - 30 = 70 split evenly: rows of 45 and 55.
    let (a, b) = build(AlignContent::Stretch);
    assert!(approx(a, 0.0) && approx(b, 45.0), "{a} {b}");
    let (_, b) = build(AlignContent::Start);
    assert!(approx(b, 10.0), "{b}");
}

// ------------------------------------------------------------------------------ track sizing

#[test]
fn a_spanning_item_grows_auto_tracks_equally() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![auto(), auto()];
            s.justify_content = JustifyContent::Start;
        }),
        vec![
            it(|s| {
                place((line(1), line(3)), (line(1), GridLine::Auto))(s);
                s.width = LPA::Px(200.0);
                s.height = LPA::Px(10.0);
            }),
            it(|s| {
                place((line(1), GridLine::Auto), (line(2), GridLine::Auto))(s);
                s.width = LPA::Px(50.0);
                s.height = LPA::Px(10.0);
            }),
            it(|s| place((line(2), GridLine::Auto), (line(2), GridLine::Auto))(s)),
        ],
    );
    let t = d.layout();
    // Column 1 holds a 50px item; the 200px item spanning both needs 150 more, split equally:
    // 125 and 75.
    near(rect(&t, n[0]), (0.0, 0.0, 200.0, 10.0));
    near(rect(&t, n[2]), (125.0, 10.0, 75.0, 10.0));
}

#[test]
fn size_tracks_distributes_a_spanning_item_over_the_spanned_tracks() {
    let contrib = |v: f32| Contrib {
        min_content: v,
        max_content: v,
        minimum_auto: v,
        minimum_other: v,
        auto_min: true,
    };
    let item = |start, span, v| SItem {
        start,
        span,
        c: contrib(v),
    };
    let mut work = 0;
    // Column 0 has a 50 item; a 200 item spans both.
    let (s, _) = size_tracks(
        &[auto(), auto()],
        &[item(0, 1, 50.0), item(0, 2, 200.0)],
        0.0,
        Space::MinContent,
        false,
        &mut work,
    );
    assert!(approx(s[0], 125.0) && approx(s[1], 75.0), "{s:?}");
    // The gap between the tracks counts in the span.
    let (s, _) = size_tracks(
        &[auto(), auto()],
        &[item(0, 2, 200.0)],
        20.0,
        Space::MinContent,
        false,
        &mut work,
    );
    assert!(approx(s[0], 90.0) && approx(s[1], 90.0), "{s:?}");
    // Fixed tracks take nothing; the auto track takes it all.
    let (s, _) = size_tracks(
        &[px(40.0), auto()],
        &[item(0, 2, 100.0)],
        0.0,
        Space::MinContent,
        false,
        &mut work,
    );
    assert!(approx(s[0], 40.0) && approx(s[1], 60.0), "{s:?}");
    // An item spanning a flexible track raises only the flexible one.
    let (s, _) = size_tracks(
        &[auto(), fr(1.0)],
        &[item(0, 2, 100.0)],
        0.0,
        Space::MinContent,
        false,
        &mut work,
    );
    assert!(approx(s[0], 0.0) && approx(s[1], 100.0), "{s:?}");
}

#[test]
fn size_tracks_max_content_constraint_and_fractions() {
    let c = |min: f32, max: f32| Contrib {
        min_content: min,
        max_content: max,
        minimum_auto: min,
        minimum_other: min,
        auto_min: true,
    };
    let mut work = 0;
    let items = [
        SItem {
            start: 0,
            span: 1,
            c: c(10.0, 100.0),
        },
        SItem {
            start: 1,
            span: 1,
            c: c(10.0, 30.0),
        },
    ];
    let sum = |space| {
        let mut w = 0;
        let (s, _) = size_tracks(&[fr(1.0), fr(1.0)], &items, 0.0, space, false, &mut w);
        s
    };
    // Max-content: both fr tracks are as large as the biggest fraction needs (100 each).
    let s = sum(Space::MaxContent);
    assert!(approx(s[0], 100.0) && approx(s[1], 100.0), "{s:?}");
    // Min-content: the automatic minimum of each.
    let s = sum(Space::MinContent);
    assert!(approx(s[0], 10.0) && approx(s[1], 10.0), "{s:?}");
    // Definite: the space is shared, but never below a track's content-based minimum.
    let s = sum(Space::Definite(60.0));
    assert!(approx(s[0], 30.0) && approx(s[1], 30.0), "{s:?}");
    let s = sum(Space::Definite(12.0));
    assert!(approx(s[0], 10.0) && approx(s[1], 10.0), "{s:?}");
    let _ = &mut work;
}

#[test]
fn size_tracks_survive_hostile_numbers() {
    let nan = f32::NAN;
    let defs = [
        px(nan),
        px(f32::INFINITY),
        fr(f32::NAN),
        fr(f32::MAX),
        pct(f32::NAN),
        minmax(len(f32::MAX), len(f32::MIN)),
    ];
    let c = Contrib {
        min_content: nan,
        max_content: f32::INFINITY,
        minimum_auto: -5.0,
        minimum_other: f32::MAX,
        auto_min: true,
    };
    let items: Vec<SItem> = (0..6)
        .map(|i| SItem {
            start: i,
            span: 6 - i,
            c,
        })
        .collect();
    for space in [
        Space::MinContent,
        Space::MaxContent,
        Space::Definite(0.0),
        Space::Definite(nan),
        Space::Definite(1e30),
    ] {
        let mut work = 0;
        let (s, _) = size_tracks(&defs, &items, nan, space, true, &mut work);
        assert!(
            s.iter().all(|v| v.is_finite() && *v >= 0.0),
            "{space:?} {s:?}"
        );
    }
}

#[test]
fn rows_grow_with_content_at_the_used_column_width() {
    // Text wraps at the column's width; the auto row is as tall as the wrapped text.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(
        body,
        "div",
        gd(|s| s.grid_template_columns = vec![px(40.0), fr(1.0)]),
    );
    let a = d.el(c, "div", it(|_| {}));
    d.text(a, "aaaa bbbb cccc");
    let b = d.el(c, "div", it(|_| {}));
    let after = d.el(body, "div", item(10.0, 10.0));
    let t = d.layout();
    // 40px holds 5 characters: three lines of 19.2.
    assert!(approx(bb(&t, a).height, 57.6), "{:?}", bb(&t, a));
    assert!(approx(bb(&t, b).height, 57.6));
    assert!(approx(bb(&t, after).y, 57.6));
}

#[test]
fn an_auto_height_container_with_min_height_expands_fr_rows() {
    let (d, c, n) = grid_of(
        gd(|s| {
            s.min_height = LPA::Px(200.0);
            s.grid_template_rows = vec![auto(), fr(1.0), auto()];
        }),
        vec![item(10.0, 20.0), it(|_| {}), item(10.0, 30.0)],
    );
    let t = d.layout();
    assert!(approx(bb(&t, c).height, 200.0));
    near(rect(&t, n[1]), (0.0, 20.0, 800.0, 150.0));
    assert!(approx(bb(&t, n[2]).y, 170.0));
}

#[test]
fn max_height_clamps_an_auto_height_container() {
    let (d, c, n) = grid_of(
        gd(|s| {
            s.max_height = LPA::Px(50.0);
            s.grid_template_rows = vec![px(40.0), px(40.0)];
        }),
        vec![it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    assert!(approx(bb(&t, c).height, 50.0));
    // The rows are fixed: the second overflows the container.
    assert!(approx(bb(&t, n[1]).y, 40.0));
}

#[test]
fn clipping_items_have_no_automatic_minimum() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(
        body,
        "div",
        gd(|s| {
            s.width = LPA::Px(100.0);
            s.grid_template_columns = vec![fr(1.0), fr(1.0)];
        }),
    );
    let a = d.el(
        c,
        "div",
        it(|s| {
            s.overflow_x = Overflow::Hidden;
            s.overflow_y = Overflow::Hidden;
        }),
    );
    d.text(a, "abcdefghij");
    d.el(c, "div", it(|_| {}));
    let t = d.layout();
    assert!(approx(bb(&t, a).width, 50.0), "{:?}", bb(&t, a));
}

#[test]
fn an_item_with_a_definite_size_contributes_that_size() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![auto(), auto()];
            s.justify_content = JustifyContent::Start;
        }),
        vec![item(70.0, 5.0), item(30.0, 5.0)],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).width, 70.0));
    assert!(approx(bb(&t, n[1]).x, 70.0));
}

#[test]
fn a_percentage_height_item_resolves_against_its_area() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0)];
            s.grid_template_rows = vec![px(80.0)];
        }),
        vec![it(|s| s.height = LPA::Percent(50.0))],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).height, 40.0), "{:?}", bb(&t, n[0]));
}

// --------------------------------------------------------------------------------- containers

#[test]
fn inline_grid_is_atomic_and_shrinks_to_fit() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    d.text(p, "x ");
    let g = d.el(
        p,
        "span",
        gd(|s| {
            s.display = Display::InlineGrid;
            s.grid_template_columns = vec![auto(), px(30.0)];
            s.grid_template_rows = vec![px(12.0)];
        }),
    );
    d.el(g, "div", item(40.0, 5.0));
    d.el(g, "div", it(|_| {}));
    d.text(p, " y");
    let t = d.layout();
    let b = bb(&t, g);
    assert!(approx(b.width, 70.0), "{b:?}");
    assert!(approx(b.height, 12.0), "{b:?}");
    // On the same line as the text: after "x " (16px).
    assert!(approx(b.x, 16.0), "{b:?}");
}

#[test]
fn inline_grid_with_fr_columns_uses_the_max_content_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let g = d.el(
        p,
        "span",
        gd(|s| {
            s.display = Display::InlineGrid;
            s.grid_template_columns = vec![fr(1.0), fr(2.0)];
        }),
    );
    d.el(g, "div", item(40.0, 5.0));
    d.el(g, "div", item(20.0, 5.0));
    let t = d.layout();
    // Max-content: the fraction is the largest per-factor need: max(40, 20/2) = 40: 40 + 80.
    assert!(approx(bb(&t, g).width, 120.0), "{:?}", bb(&t, g));
}

#[test]
fn grid_in_a_shrink_wrapped_flex_item_has_an_intrinsic_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let f = d.el(
        body,
        "div",
        ComputedStyle {
            display: Display::Flex,
            ..ComputedStyle::default()
        },
    );
    let g = d.el(
        f,
        "div",
        gd(|s| {
            s.grid_template_columns = vec![px(50.0), auto()];
            s.column_gap = lode_css::Gap::Size(LengthPercentage::Px(10.0));
        }),
    );
    d.el(g, "div", item(20.0, 5.0));
    d.el(g, "div", item(30.0, 5.0));
    let t = d.layout();
    // The flex item is as wide as its content: 50 + 10 + 30.
    assert!(approx(bb(&t, g).width, 90.0), "{:?}", bb(&t, g));
}

#[test]
fn nested_grids_lay_out() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let outer = d.el(
        body,
        "div",
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), fr(1.0)];
            s.grid_template_rows = vec![px(60.0)];
        }),
    );
    d.el(outer, "div", it(|_| {}));
    let inner = d.el(
        outer,
        "div",
        gd(|s| {
            s.padding = Edges::all(LP::Px(10.0));
            s.grid_template_columns = vec![fr(1.0), fr(3.0)];
            s.grid_auto_rows = vec![fr(1.0)];
        }),
    );
    let a = d.el(inner, "div", it(|_| {}));
    let b = d.el(inner, "div", it(|_| {}));
    let t = d.layout();
    // The inner grid fills the second outer track (700 wide, 60 tall): content 680 x 40.
    near(rect(&t, inner), (100.0, 0.0, 700.0, 60.0));
    near(rect(&t, a), (110.0, 10.0, 170.0, 40.0));
    near(rect(&t, b), (280.0, 10.0, 510.0, 40.0));
}

#[test]
fn a_grid_container_does_not_collapse_margins_with_its_items() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(body, "div", gd(|_| {}));
    let a = d.el(
        c,
        "div",
        it(|s| {
            s.margin.top = LPA::Px(20.0);
            s.height = LPA::Px(10.0);
        }),
    );
    let t = d.layout();
    assert!(approx(bb(&t, c).y, 0.0));
    assert!(approx(bb(&t, a).y, 20.0));
    assert!(approx(bb(&t, c).height, 30.0));
}

#[test]
fn grid_with_padding_and_border_offsets_the_content_box() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.padding = Edges::all(LP::Px(5.0));
            s.border_width = Edges::all(2.0);
            s.grid_template_columns = vec![px(10.0)];
        }),
        vec![item(10.0, 10.0)],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).x, 7.0) && approx(bb(&t, n[0]).y, 7.0));
}

#[test]
fn relative_items_are_offset_after_layout() {
    let (d, _, n) = grid_of(
        gd(|s| s.grid_template_columns = vec![px(100.0)]),
        vec![it(|s| {
            s.position = Position::Relative;
            s.inset.left = LPA::Px(7.0);
            s.height = LPA::Px(10.0);
        })],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).x, 7.0));
}

// ------------------------------------------------------------------------------------- caps

#[test]
fn huge_line_numbers_are_bounded() {
    let (d, c, n) = grid_of(
        gd(|s| s.grid_template_columns = vec![px(10.0)]),
        vec![
            it(place(
                (line(10_000), GridLine::Auto),
                (line(10_000), GridLine::Auto),
            )),
            it(place(
                (line(-10_000), GridLine::Auto),
                (line(-10_000), GridLine::Auto),
            )),
            it(place(
                (span(1000), line(10_000)),
                (span(1000), GridLine::Auto),
            )),
            it(|_| {}),
        ],
    );
    let t = d.layout();
    assert_finite_box(t.root.as_ref().unwrap());
    for &i in &n {
        assert_finite_box(get_any(&t, i));
    }
    // The implicit rows are 0 tall: the grid stays small and quick.
    assert!(bb(&t, c).height < 1e6);
    // The column is as wide as the number of columns that exist allows; no more than the cap.
    assert!(bb(&t, n[0]).x <= 10.0 + 10_000.0 * 800.0);
}

#[test]
fn place_items_clamps_the_implicit_grid() {
    let styles: Vec<ComputedStyle> = [
        (line(10_000), line(10_000)),
        (line(-10_000), span(1000)),
        (span(1000), GridLine::Auto),
        (GridLine::Auto, GridLine::Auto),
    ]
    .iter()
    .map(|(a, b)| {
        it(|s| {
            s.grid_column = GridPlacement {
                start: a.clone(),
                end: b.clone(),
            };
            s.grid_row = GridPlacement {
                start: a.clone(),
                end: b.clone(),
            };
        })
    })
    .collect();
    let refs: Vec<&ComputedStyle> = styles.iter().collect();
    let p = place_items(&refs, 1000, 1000);
    assert!(p.columns <= crate::grid::MAX_GRID_TRACKS);
    assert!(p.rows <= crate::grid::MAX_GRID_TRACKS);
    assert!(p.lead_columns <= crate::grid::MAX_LEAD_TRACKS);
    for a in &p.areas {
        assert!(
            a.col + a.cols <= p.columns && a.row + a.rows <= p.rows,
            "{a:?}"
        );
        assert!(a.cols >= 1 && a.rows >= 1);
    }
}

#[test]
fn many_items_in_one_column_stay_within_the_row_cap() {
    // More items than rows are allowed: the rest overlap in the last row. Quick and bounded.
    let styles: Vec<ComputedStyle> = (0..12_000).map(|_| item(1.0, 1.0)).collect();
    let refs: Vec<&ComputedStyle> = styles.iter().collect();
    let start = std::time::Instant::now();
    let p = place_items(&refs, 1, 0);
    assert!(p.rows <= crate::grid::MAX_GRID_TRACKS);
    assert_eq!(p.areas.len(), 12_000);
    assert_eq!(p.areas[11_999].row, crate::grid::MAX_GRID_TRACKS - 1);
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
}

#[test]
fn many_spanning_items_stay_bounded() {
    // 4000 items, each spanning 1000 of 1000 columns and 1000 rows: the work budgets cut in.
    let styles: Vec<ComputedStyle> = (0..4000)
        .map(|_| {
            it(place(
                (GridLine::Auto, span(1000)),
                (GridLine::Auto, span(1000)),
            ))
        })
        .collect();
    let refs: Vec<&ComputedStyle> = styles.iter().collect();
    let start = std::time::Instant::now();
    let p = place_items(&refs, 1000, 1000);
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
    assert_eq!(p.areas.len(), 4000);
    let defs = vec![auto(); 1000];
    let items: Vec<SItem> = p
        .areas
        .iter()
        .map(|a| SItem {
            start: a.col,
            span: a.cols,
            c: Contrib {
                min_content: 5.0,
                max_content: 5.0,
                minimum_auto: 5.0,
                minimum_other: 5.0,
                auto_min: true,
            },
        })
        .collect();
    let mut work = 0;
    let (s, _) = size_tracks(&defs, &items, 0.0, Space::MaxContent, false, &mut work);
    assert!(s.iter().all(|v| v.is_finite()));
    assert!(start.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn a_thousand_tracks_and_ten_thousand_items_lay_out() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = d.el(
        body,
        "div",
        gd(|s| {
            s.grid_template_columns = vec![fr(1.0); 1000];
            s.grid_auto_rows = vec![auto()];
        }),
    );
    for _ in 0..5000 {
        d.el(c, "div", item(1.0, 1.0));
    }
    let start = std::time::Instant::now();
    let t = d.layout();
    assert_finite_box(t.root.as_ref().unwrap());
    assert!(
        start.elapsed() < std::time::Duration::from_secs(30),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn hostile_values_stay_finite() {
    let big = f32::MAX;
    let hostile = [
        gd(|s| s.grid_template_columns = vec![px(big), px(big), fr(big)]),
        gd(|s| s.grid_template_columns = vec![px(f32::NAN), fr(f32::NAN), pct(f32::NAN)]),
        gd(|s| {
            s.grid_template_columns = vec![pct(1e30), pct(-5.0)];
            s.grid_template_rows = vec![pct(f32::INFINITY)];
        }),
        gd(|s| {
            s.column_gap = lode_css::Gap::Size(LengthPercentage::Px(f32::NAN));
            s.row_gap = lode_css::Gap::Size(LengthPercentage::Px(big));
            s.grid_template_columns = vec![fr(1.0); 4];
        }),
        gd(|s| {
            s.width = LPA::Px(f32::NAN);
            s.height = LPA::Px(big);
            s.grid_template_rows = vec![fr(1.0), auto()];
        }),
        gd(|s| {
            s.grid_template_columns = vec![minmax(len(f32::NAN), TrackBreadth::Fr(f32::NAN))];
            s.grid_auto_rows = vec![minmax(TrackBreadth::MinContent, len(big))];
        }),
    ];
    for container in hostile {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let c = d.el(body, "div", container);
        for k in 0..6 {
            let a = d.el(
                c,
                "div",
                it(|s| {
                    s.width = LPA::Px(if k % 2 == 0 { big } else { f32::NAN });
                    s.margin.left = LPA::Px(big);
                    s.margin.top = LPA::Px(f32::NAN);
                    s.min_height = LPA::Px(big);
                    s.grid_column = GridPlacement {
                        start: line(if k == 3 { -9999 } else { k + 1 }),
                        end: span(7),
                    };
                }),
            );
            d.text(a, "some text here");
        }
        let t = d.layout();
        assert_finite_box(t.root.as_ref().unwrap());
        fn walk(b: &LayoutBox) {
            assert_finite_box(b);
            b.children.iter().for_each(walk);
        }
        walk(t.root.as_ref().unwrap());
    }
}

#[test]
fn grid_properties_on_non_grid_boxes_do_nothing() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(
        body,
        "div",
        it(|s| {
            s.grid_template_columns = vec![px(10.0), px(10.0)];
            s.justify_items = AlignItems::Center;
            s.height = LPA::Px(10.0);
        }),
    );
    let b = d.el(
        a,
        "div",
        it(|s| {
            s.grid_column = GridPlacement {
                start: line(2),
                end: GridLine::Auto,
            }
        }),
    );
    let t = d.layout();
    assert!(approx(bb(&t, b).width, 800.0));
    assert!(approx(bb(&t, a).width, 800.0));
}

#[test]
fn area_default_is_empty() {
    assert_eq!(
        Area::default(),
        Area {
            col: 0,
            cols: 0,
            row: 0,
            rows: 0
        }
    );
}

/// Runs `build` on a 2 MiB stack (nesting must not overflow) and returns the time it took.
fn on_small_stack(build: impl FnOnce() -> Doc + Send + 'static) -> std::time::Duration {
    let handle = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let d = build();
            let start = std::time::Instant::now();
            let t = d.layout();
            assert_finite_box(t.root.as_ref().unwrap());
            start.elapsed()
        })
        .expect("spawn");
    handle.join().expect("no stack overflow")
}

#[test]
fn deeply_nested_grid_containers_are_bounded() {
    let elapsed = on_small_stack(|| {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let mut parent = body;
        for k in 0..10_000 {
            parent = d.el(
                parent,
                "div",
                gd(|s| {
                    s.grid_template_columns = vec![fr(1.0), auto()];
                    if k % 2 == 0 {
                        s.display = Display::InlineGrid;
                    }
                }),
            );
            d.text(parent, "ab");
        }
        d
    });
    assert!(elapsed < std::time::Duration::from_secs(20), "{elapsed:?}");
}

#[test]
fn nested_stretching_grids_are_bounded() {
    // Every level stretches its item to a row sized by a sibling, so each level lays the
    // subtree out again; the shared budget keeps this from going exponential.
    let elapsed = on_small_stack(|| {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let mut parent = body;
        for _ in 0..60 {
            parent = d.el(
                parent,
                "div",
                gd(|s| {
                    s.grid_template_columns = vec![fr(1.0)];
                    s.grid_template_rows = vec![auto(), auto()];
                    s.min_height = LPA::Px(100.0);
                }),
            );
            d.el(parent, "div", item(10.0, 40.0));
        }
        d.text(parent, "x");
        d
    });
    assert!(elapsed < std::time::Duration::from_secs(20), "{elapsed:?}");
}
