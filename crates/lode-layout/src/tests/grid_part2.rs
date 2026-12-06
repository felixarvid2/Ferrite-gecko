//! Grid layout tests, part 2: `grid-auto-flow: column | dense`, `justify-content` /
//! `align-content`, `repeat(auto-fill | auto-fit)`, `grid-template-areas` and named lines.

use super::grid_tests::*;
use super::*;
use crate::grid::{AxisLines, axis_template, place_items_capped};
use lode_css::{
    AlignContent, AutoRepeat, Gap, GridAutoFlow, GridLine, GridPlacement, GridTemplateAreas,
    JustifyContent, NamedArea, TemplateExtra, TrackBreadth, TrackSize,
};
use std::sync::Arc;

fn ident(n: &str) -> GridLine {
    GridLine::Ident(Arc::from(n))
}

fn repeat(fit: bool, at: usize, tracks: Vec<TrackSize>) -> Option<Arc<TemplateExtra>> {
    Some(Arc::new(TemplateExtra {
        names: Vec::new(),
        repeat: Some(AutoRepeat {
            fit,
            at,
            tracks,
            names: Vec::new(),
        }),
    }))
}

fn area(name: &str, rows: (usize, usize), cols: (usize, usize)) -> NamedArea {
    NamedArea {
        name: Arc::from(name),
        row_start: rows.0,
        row_end: rows.1,
        col_start: cols.0,
        col_end: cols.1,
    }
}

fn in_area(name: &str) -> impl FnOnce(&mut ComputedStyle) {
    let n = name.to_string();
    move |s| {
        s.grid_column = GridPlacement {
            start: ident(&n),
            end: ident(&n),
        };
        s.grid_row = s.grid_column.clone();
    }
}

// ------------------------------------------------------------------------------- auto flow

#[test]
fn column_flow_fills_columns_first() {
    // Two rows: items go down the first column, then the second.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_rows = vec![px(20.0), px(20.0)];
            s.grid_auto_columns = vec![px(50.0)];
            s.grid_auto_flow = GridAutoFlow::Column;
            s.justify_content = JustifyContent::Start;
        }),
        vec![it(|_| {}), it(|_| {}), it(|_| {}), it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 50.0, 20.0));
    near(rect(&t, n[1]), (0.0, 20.0, 50.0, 20.0));
    near(rect(&t, n[2]), (50.0, 0.0, 50.0, 20.0));
    near(rect(&t, n[3]), (50.0, 20.0, 50.0, 20.0));
    near(rect(&t, n[4]), (100.0, 0.0, 50.0, 20.0));
}

#[test]
fn column_flow_places_definite_column_items_first_and_spans_rows() {
    // Rows: 2 explicit. Item 3 has a definite column, so (as in row flow with a definite row) it
    // is placed before the auto items; item 0 spans both rows and moves to the next column.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_rows = vec![px(10.0), px(10.0)];
            s.grid_auto_columns = vec![px(30.0)];
            s.grid_auto_flow = GridAutoFlow::Column;
            s.justify_content = JustifyContent::Start;
        }),
        vec![
            it(place(
                (GridLine::Auto, GridLine::Auto),
                (GridLine::Auto, span(2)),
            )),
            it(|_| {}),
            it(|_| {}),
            it(place(
                (line(1), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
        ],
    );
    let t = d.layout();
    near(rect(&t, n[3]), (0.0, 0.0, 30.0, 10.0));
    near(rect(&t, n[0]), (30.0, 0.0, 30.0, 20.0));
    near(rect(&t, n[1]), (60.0, 0.0, 30.0, 10.0));
    near(rect(&t, n[2]), (60.0, 10.0, 30.0, 10.0));
}

fn spans(cols: &[u32]) -> Vec<ComputedStyle> {
    cols.iter()
        .map(|&c| {
            it(place(
                (span(c), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            ))
        })
        .collect()
}

fn placed(
    styles: &[ComputedStyle],
    cols: usize,
    rows: usize,
    f: GridAutoFlow,
) -> Vec<(usize, usize)> {
    let refs: Vec<&ComputedStyle> = styles.iter().collect();
    place_items_capped(
        &refs,
        &AxisLines::new(cols),
        &AxisLines::new(rows),
        f,
        10_000,
    )
    .areas
    .iter()
    .map(|a| (a.col, a.row))
    .collect()
}

#[test]
fn sparse_flow_never_goes_back_dense_flow_does() {
    // Three columns: span 2, span 2, span 1. Sparse: the third item follows the second.
    let styles = spans(&[2, 2, 1]);
    assert_eq!(
        placed(&styles, 3, 0, GridAutoFlow::Row),
        vec![(0, 0), (0, 1), (2, 1)]
    );
    // Dense: the third item fills the hole in the first row.
    assert_eq!(
        placed(&styles, 3, 0, GridAutoFlow::RowDense),
        vec![(0, 0), (0, 1), (2, 0)]
    );
}

#[test]
fn dense_column_flow_mirrors_dense_row_flow() {
    // Three rows: items spanning 2, 2 and 1 rows.
    let styles: Vec<ComputedStyle> = [2u32, 2, 1]
        .iter()
        .map(|&r| {
            it(place(
                (GridLine::Auto, GridLine::Auto),
                (span(r), GridLine::Auto),
            ))
        })
        .collect();
    assert_eq!(
        placed(&styles, 0, 3, GridAutoFlow::Column),
        vec![(0, 0), (1, 0), (1, 2)]
    );
    assert_eq!(
        placed(&styles, 0, 3, GridAutoFlow::ColumnDense),
        vec![(0, 0), (1, 0), (0, 2)]
    );
}

#[test]
fn dense_flow_places_definite_items_from_the_start() {
    // A definite row (row 2) with auto columns: sparse keeps a cursor per row, dense starts at
    // column 0 for every item; both skip occupied cells. A fixed item sits at row 2 / column 1.
    let mut styles = vec![it(place(
        (line(1), GridLine::Auto),
        (line(2), GridLine::Auto),
    ))];
    styles.push(it(place(
        (GridLine::Auto, GridLine::Auto),
        (line(2), GridLine::Auto),
    )));
    styles.push(it(place(
        (GridLine::Auto, GridLine::Auto),
        (line(2), GridLine::Auto),
    )));
    for f in [GridAutoFlow::Row, GridAutoFlow::RowDense] {
        assert_eq!(placed(&styles, 3, 2, f), vec![(0, 1), (1, 1), (2, 1)]);
    }
    // A definite column with auto rows goes to the first free row; dense restarts at row 0 even
    // after the cursor moved on.
    let styles = vec![
        it(place(
            (line(1), GridLine::Auto),
            (GridLine::Auto, GridLine::Auto),
        )),
        it(place(
            (line(1), GridLine::Auto),
            (GridLine::Auto, GridLine::Auto),
        )),
        it(place(
            (line(2), GridLine::Auto),
            (GridLine::Auto, GridLine::Auto),
        )),
    ];
    assert_eq!(
        placed(&styles, 2, 0, GridAutoFlow::Row),
        vec![(0, 0), (0, 1), (1, 1)]
    );
    assert_eq!(
        placed(&styles, 2, 0, GridAutoFlow::RowDense),
        vec![(0, 0), (0, 1), (1, 0)]
    );
}

#[test]
fn dense_placement_of_many_items_is_bounded() {
    // 3000 items of alternating spans in a 50 column grid, dense in both directions.
    let styles: Vec<ComputedStyle> = (0..3000)
        .map(|i| {
            it(place(
                (span(1 + (i % 7) as u32 * 7), GridLine::Auto),
                (span(1 + (i % 3) as u32), GridLine::Auto),
            ))
        })
        .collect();
    for f in [GridAutoFlow::RowDense, GridAutoFlow::ColumnDense] {
        let start = std::time::Instant::now();
        let p = placed(&styles, 50, 0, f);
        assert_eq!(p.len(), 3000);
        assert!(start.elapsed().as_secs() < 5, "{f:?}");
    }
}

// ------------------------------------------------------------------- justify / align content

fn two_cols(j: JustifyContent, gap: f32) -> Vec<f32> {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(100.0)];
            s.justify_content = j;
            s.column_gap = Gap::Size(LP::Px(gap));
        }),
        vec![it(|_| {}), it(|_| {})],
    );
    let t = d.layout();
    n.iter().map(|&i| bb(&t, i).x).collect()
}

fn near_all(got: &[f32], want: &[f32]) {
    assert!(
        got.len() == want.len() && got.iter().zip(want).all(|(a, b)| approx(*a, *b)),
        "{got:?} vs {want:?}"
    );
}

#[test]
fn justify_content_distributes_the_free_space_between_columns() {
    use JustifyContent::*;
    near_all(&two_cols(Start, 0.0), &[0.0, 100.0]);
    near_all(&two_cols(FlexStart, 0.0), &[0.0, 100.0]);
    near_all(&two_cols(End, 0.0), &[600.0, 700.0]);
    near_all(&two_cols(Center, 0.0), &[300.0, 400.0]);
    // Free space 600: between 600, around 300 per track (150 before the first), evenly 200.
    near_all(&two_cols(SpaceBetween, 0.0), &[0.0, 700.0]);
    near_all(&two_cols(SpaceAround, 0.0), &[150.0, 550.0]);
    near_all(&two_cols(SpaceEvenly, 0.0), &[200.0, 500.0]);
    // Gaps stay; the distribution works on what is left (free 580).
    near_all(&two_cols(SpaceBetween, 20.0), &[0.0, 700.0]);
    near_all(&two_cols(Center, 20.0), &[290.0, 410.0]);
    // `normal` and `stretch` leave fixed tracks alone.
    near_all(&two_cols(Normal, 0.0), &[0.0, 100.0]);
    near_all(&two_cols(Stretch, 0.0), &[0.0, 100.0]);
}

#[test]
fn space_values_fall_back_without_free_space() {
    // One track: `space-between` is `start`, `space-around` / `space-evenly` center it.
    let one = |j: JustifyContent| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.grid_template_columns = vec![px(100.0)];
                s.justify_content = j;
            }),
            vec![it(|_| {})],
        );
        bb(&d.layout(), n[0]).x
    };
    assert!(approx(one(JustifyContent::SpaceBetween), 0.0));
    assert!(approx(one(JustifyContent::SpaceAround), 350.0));
    assert!(approx(one(JustifyContent::SpaceEvenly), 350.0));
    // Overflowing tracks: `center` overflows on both sides, the `space-*` values start.
    let wide = |j: JustifyContent| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.grid_template_columns = vec![px(600.0), px(600.0)];
                s.justify_content = j;
            }),
            vec![it(|_| {}), it(|_| {})],
        );
        bb(&d.layout(), n[0]).x
    };
    assert!(approx(wide(JustifyContent::Center), -200.0));
    assert!(approx(wide(JustifyContent::SpaceBetween), 0.0));
    assert!(approx(wide(JustifyContent::SpaceEvenly), 0.0));
}

#[test]
fn normal_and_stretch_stretch_auto_columns_but_start_does_not() {
    let widths = |j: JustifyContent| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.grid_template_columns = vec![px(100.0), auto(), auto()];
                s.justify_content = j;
            }),
            vec![it(|_| {}), it(|_| {}), it(|_| {})],
        );
        let t = d.layout();
        n.iter().map(|&i| bb(&t, i).width).collect::<Vec<_>>()
    };
    near_all(&widths(JustifyContent::Normal), &[100.0, 350.0, 350.0]);
    near_all(&widths(JustifyContent::Stretch), &[100.0, 350.0, 350.0]);
    near_all(&widths(JustifyContent::FlexStart), &[100.0, 0.0, 0.0]);
    near_all(&widths(JustifyContent::Start), &[100.0, 0.0, 0.0]);
}

#[test]
fn align_content_distributes_the_free_space_between_rows() {
    let ys = |a: AlignContent, gap: f32| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.grid_template_rows = vec![px(20.0), px(20.0)];
                s.height = LPA::Px(200.0);
                s.align_content = a;
                s.row_gap = Gap::Size(LP::Px(gap));
            }),
            vec![it(|_| {}), it(|_| {})],
        );
        let t = d.layout();
        n.iter().map(|&i| bb(&t, i).y).collect::<Vec<_>>()
    };
    use AlignContent::*;
    near_all(&ys(Start, 0.0), &[0.0, 20.0]);
    near_all(&ys(End, 0.0), &[160.0, 180.0]);
    near_all(&ys(Center, 0.0), &[80.0, 100.0]);
    near_all(&ys(SpaceBetween, 0.0), &[0.0, 180.0]);
    near_all(&ys(SpaceAround, 0.0), &[40.0, 140.0]);
    near_all(&ys(SpaceEvenly, 0.0), &[53.333, 126.667]);
    near_all(&ys(SpaceBetween, 10.0), &[0.0, 180.0]);
    near_all(&ys(Center, 10.0), &[75.0, 105.0]);
    // Auto rows stretch with `stretch` (and `normal`), not with `start`.
    let h = |a: AlignContent| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.height = LPA::Px(100.0);
                s.align_content = a;
            }),
            vec![it(|_| {})],
        );
        bb(&d.layout(), n[0]).height
    };
    assert!(approx(h(Stretch), 100.0));
    assert!(approx(h(Start), 0.0));
}

#[test]
fn spanning_items_cover_the_space_between_tracks() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(100.0)];
            s.justify_content = JustifyContent::SpaceBetween;
        }),
        vec![it(place(
            (line(1), span(2)),
            (GridLine::Auto, GridLine::Auto),
        ))],
    );
    near(rect(&d.layout(), n[0]), (0.0, 0.0, 800.0, 0.0));
}

// ------------------------------------------------------------------------ auto-fill / fit

#[test]
fn auto_fill_repeats_as_often_as_the_width_allows() {
    let xs = |gap: f32, outer: Vec<TrackSize>, at: usize| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.grid_template_columns = outer;
                s.grid_columns_extra = repeat(false, at, vec![px(100.0)]);
                s.column_gap = Gap::Size(LP::Px(gap));
                s.justify_content = JustifyContent::Start;
            }),
            (0..9).map(|_| it(|_| {})).collect(),
        );
        let t = d.layout();
        n.iter()
            .map(|&i| (bb(&t, i).x, bb(&t, i).y))
            .collect::<Vec<_>>()
    };
    // 800 / 100 = 8 columns: the ninth item wraps.
    let v = xs(0.0, vec![], 0);
    assert!(approx(v[7].0, 700.0) && approx(v[7].1, 0.0));
    assert!(approx(v[8].0, 0.0));
    // With 10px gaps: (800 + 10) / 110 = 7 columns.
    let v = xs(10.0, vec![], 0);
    assert!(approx(v[6].0, 660.0), "{v:?}");
    assert!(approx(v[7].0, 0.0), "{v:?}");
    // A fixed track in front: (800 - 50) / 100 = 7 repeats; the repeat comes after it.
    let v = xs(0.0, vec![px(50.0)], 1);
    assert!(approx(v[0].0, 0.0) && approx(v[1].0, 50.0), "{v:?}");
    assert!(approx(v[7].0, 650.0) && approx(v[8].0, 0.0), "{v:?}");
}

#[test]
fn auto_fill_without_a_definite_size_repeats_once_and_rows_use_the_height() {
    // Rows: auto height and no max height: one repetition.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_rows = vec![];
            s.grid_rows_extra = repeat(false, 0, vec![px(30.0)]);
        }),
        (0..3).map(|_| it(|_| {})).collect(),
    );
    let t = d.layout();
    // One row of 30px, further items in implicit auto rows (0 tall).
    assert!(approx(bb(&t, n[0]).height, 30.0));
    assert!(approx(bb(&t, n[1]).y, 30.0));
    // A definite height of 100: three rows of 30 fit.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.height = LPA::Px(100.0);
            s.grid_rows_extra = repeat(false, 0, vec![px(30.0)]);
        }),
        (0..4).map(|_| it(|_| {})).collect(),
    );
    let t = d.layout();
    near(rect(&t, n[2]), (0.0, 60.0, 800.0, 30.0));
    assert!(approx(bb(&t, n[3]).y, 90.0));
    // `max-height` counts as the size too.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.max_height = LPA::Px(65.0);
            s.grid_rows_extra = repeat(false, 0, vec![px(30.0)]);
        }),
        (0..3).map(|_| it(|_| {})).collect(),
    );
    assert!(approx(bb(&d.layout(), n[2]).y, 60.0));
}

#[test]
fn auto_fit_collapses_empty_repetitions() {
    let widths = |fit: bool, items: usize| {
        let (d, _, n) = grid_of(
            gd(|s| {
                s.grid_columns_extra = repeat(
                    fit,
                    0,
                    vec![TrackSize {
                        min: len(100.0),
                        max: TrackBreadth::Fr(1.0),
                    }],
                );
                s.justify_content = JustifyContent::Start;
            }),
            (0..items).map(|_| it(|_| {})).collect(),
        );
        let t = d.layout();
        n.iter().map(|&i| bb(&t, i).width).collect::<Vec<_>>()
    };
    // Eight repetitions; three items. auto-fill keeps all eight tracks (100 wide each); auto-fit
    // collapses the empty five and the three items share the width.
    near_all(&widths(false, 3), &[100.0, 100.0, 100.0]);
    near_all(&widths(true, 3), &[266.667, 266.667, 266.667]);
    // A full grid collapses nothing.
    near_all(&widths(true, 8), &[100.0; 8]);
    // No items: everything collapses, nothing to measure, no panic.
    assert!(widths(true, 0).is_empty());
}

#[test]
fn auto_fit_collapse_keeps_items_that_span_repetitions_and_the_gaps_collapse() {
    // Four repetitions of 100px (400 wide), 10px gaps, and an item in column 3 only: the
    // collapsed tracks take their gaps along, so the item moves to the start.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.width = LPA::Px(430.0);
            s.grid_columns_extra = repeat(true, 0, vec![px(100.0)]);
            s.column_gap = Gap::Size(LP::Px(10.0));
            s.justify_content = JustifyContent::Start;
        }),
        vec![
            it(place(
                (line(3), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
            it(place((line(3), GridLine::Auto), (line(2), GridLine::Auto))),
        ],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 100.0, 0.0));
    assert!(approx(bb(&t, n[1]).x, 0.0));
}

#[test]
fn auto_repeat_counts_are_capped() {
    // A huge definite size and a 1px repetition: at most 1000 tracks.
    let extra = TemplateExtra {
        names: Vec::new(),
        repeat: Some(AutoRepeat {
            fit: false,
            at: 0,
            tracks: vec![px(1.0)],
            names: Vec::new(),
        }),
    };
    let t = axis_template(&[], Some(&extra), None, Some(1e9), 0.0);
    assert_eq!(t.tracks.len(), lode_css::MAX_GRID_TEMPLATE_TRACKS);
    // Zero-size repetitions do not loop forever either.
    let extra = TemplateExtra {
        names: Vec::new(),
        repeat: Some(AutoRepeat {
            fit: false,
            at: 0,
            tracks: vec![px(0.0)],
            names: Vec::new(),
        }),
    };
    let t = axis_template(&[], Some(&extra), None, Some(500.0), 0.0);
    assert_eq!(t.tracks.len(), lode_css::MAX_GRID_TEMPLATE_TRACKS);
    // An indefinite size or a repetition wider than the container: one repetition.
    let t = axis_template(&[], Some(&extra), None, None, 0.0);
    assert_eq!(t.tracks.len(), 1);
    let wide = TemplateExtra {
        names: Vec::new(),
        repeat: Some(AutoRepeat {
            fit: false,
            at: 0,
            tracks: vec![px(900.0)],
            names: Vec::new(),
        }),
    };
    assert_eq!(
        axis_template(&[], Some(&wide), None, Some(800.0), 0.0)
            .tracks
            .len(),
        1
    );
    // NaN-ish sizes stay at one.
    assert_eq!(
        axis_template(&[], Some(&wide), None, Some(f32::NAN), 0.0)
            .tracks
            .len(),
        1
    );
}

// ------------------------------------------------------------------------------------ areas

fn page_areas() -> GridTemplateAreas {
    // "h h" / "s m" / "f f"
    GridTemplateAreas {
        rows: 3,
        cols: 2,
        areas: vec![
            area("h", (0, 1), (0, 2)),
            area("s", (1, 2), (0, 1)),
            area("m", (1, 2), (1, 2)),
            area("f", (2, 3), (0, 2)),
        ],
    }
}

#[test]
fn named_areas_place_items() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), fr(1.0)];
            s.grid_template_rows = vec![px(20.0), px(50.0), px(30.0)];
            s.grid_template_areas = Some(Arc::new(page_areas()));
        }),
        // Document order differs from the layout.
        vec![
            it(in_area("f")),
            it(in_area("m")),
            it(in_area("h")),
            it(in_area("s")),
        ],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 70.0, 800.0, 30.0));
    near(rect(&t, n[1]), (100.0, 20.0, 700.0, 50.0));
    near(rect(&t, n[2]), (0.0, 0.0, 800.0, 20.0));
    near(rect(&t, n[3]), (0.0, 20.0, 100.0, 50.0));
}

#[test]
fn areas_make_the_explicit_grid_bigger_than_the_template() {
    // The template has one column; the areas have two: the second is an auto track.
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0)];
            s.grid_auto_columns = vec![px(40.0)];
            s.grid_template_areas = Some(Arc::new(GridTemplateAreas {
                rows: 1,
                cols: 2,
                areas: vec![area("a", (0, 1), (0, 1)), area("b", (0, 1), (1, 2))],
            }));
        }),
        vec![it(in_area("b")), it(in_area("a"))],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (100.0, 0.0, 40.0, 0.0));
    near(rect(&t, n[1]), (0.0, 0.0, 100.0, 0.0));
}

#[test]
fn area_lines_and_unknown_names() {
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_template_columns = vec![px(100.0), px(100.0)];
            s.grid_template_areas = Some(Arc::new(GridTemplateAreas {
                rows: 1,
                cols: 2,
                areas: vec![area("a", (0, 1), (0, 1)), area("b", (0, 1), (1, 2))],
            }));
            s.justify_content = JustifyContent::Start;
        }),
        vec![
            // `grid-column: a-start / b-end` spans both columns.
            it(|s| {
                s.grid_column = GridPlacement {
                    start: ident("a-start"),
                    end: ident("b-end"),
                };
            }),
            // `grid-column: b-start` is column 2.
            it(|s| {
                s.grid_column = GridPlacement {
                    start: ident("b-start"),
                    end: GridLine::Auto,
                };
                s.grid_row = GridPlacement {
                    start: line(2),
                    end: GridLine::Auto,
                };
            }),
            // A name that does not exist: the first implicit line after the explicit grid.
            it(|s| {
                s.grid_column = GridPlacement {
                    start: ident("nope"),
                    end: GridLine::Auto,
                };
                s.grid_row = GridPlacement {
                    start: line(3),
                    end: GridLine::Auto,
                };
            }),
        ],
    );
    let t = d.layout();
    near(rect(&t, n[0]), (0.0, 0.0, 200.0, 0.0));
    assert!(approx(bb(&t, n[1]).x, 100.0));
    assert!(approx(bb(&t, n[2]).x, 200.0), "implicit third column");
}

// ------------------------------------------------------------------------------ named lines

fn named(lines: &[(usize, &str)]) -> Option<Arc<TemplateExtra>> {
    Some(Arc::new(TemplateExtra {
        names: lines
            .iter()
            .map(|&(l, n)| (l, Arc::from(n), false))
            .collect(),
        repeat: None,
    }))
}

#[test]
fn named_lines_resolve_for_names_numbers_and_spans() {
    // Lines: 1 [a] | 2 [b] | 3 [a] | 4 [b]  (three 100px columns, names at lines 1..=4)
    let tmpl = |s: &mut ComputedStyle| {
        s.grid_template_columns = vec![px(100.0), px(100.0), px(100.0)];
        s.grid_columns_extra = named(&[(0, "a"), (1, "b"), (2, "a"), (3, "b")]);
        s.justify_content = JustifyContent::Start;
    };
    let col = |start: GridLine, end: GridLine| {
        it(move |s| {
            s.grid_column = GridPlacement { start, end };
        })
    };
    let nm = |n: &str, k: i32| GridLine::Named {
        name: Arc::from(n),
        n: k,
    };
    let sp = |n: &str, k: u32| GridLine::SpanNamed {
        name: Arc::from(n),
        n: k,
    };
    let (d, _, n) = grid_of(
        gd(tmpl),
        vec![
            // `b` is line 2: from there to the end of the same name.
            col(ident("b"), GridLine::Auto),
            // 2nd `a` is line 3.
            col(nm("a", 2), GridLine::Auto),
            // Last `b` (-1) is line 4: the item ends there, starting at `a` 2.
            col(nm("a", 2), nm("b", -1)),
            // From line 1 spanning to the second `b` (line 4): three columns.
            col(line(1), sp("b", 2)),
            // Spanning two `a` lines back from line 4 ends on line 1.
            col(sp("a", 2), line(4)),
            // `span b` with no definite side counts plain tracks.
            col(sp("b", 2), GridLine::Auto),
        ],
    );
    let t = d.layout();
    let r = |i: usize| {
        let b = bb(&t, n[i]);
        (b.x, b.width)
    };
    assert_eq!(r(0), (100.0, 100.0));
    assert_eq!(r(1), (200.0, 100.0));
    assert_eq!(r(2), (200.0, 100.0));
    assert_eq!(r(3), (0.0, 300.0));
    assert_eq!(r(4), (0.0, 300.0));
    assert_eq!(r(5).1, 200.0);
}

#[test]
fn named_lines_past_the_explicit_grid_use_implicit_lines() {
    let tmpl = |s: &mut ComputedStyle| {
        s.grid_template_columns = vec![px(100.0)];
        s.grid_auto_columns = vec![px(50.0)];
        s.grid_columns_extra = named(&[(0, "a")]);
        s.justify_content = JustifyContent::Start;
    };
    let at = |n: i32| {
        it(move |s| {
            s.grid_column = GridPlacement {
                start: GridLine::Named {
                    name: Arc::from("a"),
                    n,
                },
                end: GridLine::Auto,
            };
        })
    };
    // The third line named `a`: the explicit grid has one (line 1); every implicit line after
    // the explicit end has the name, so it is line 4: x = 100 + 50 + 50.
    let (d, _, n) = grid_of(gd(tmpl), vec![at(3)]);
    assert!(approx(bb(&d.layout(), n[0]).x, 200.0));
    // The second `a` counted from the end (-2) is an implicit line before the explicit grid:
    // one implicit column of 50px comes first.
    let (d, _, n) = grid_of(
        gd(tmpl),
        vec![
            at(-2),
            it(place(
                (line(1), GridLine::Auto),
                (GridLine::Auto, GridLine::Auto),
            )),
        ],
    );
    let t = d.layout();
    assert!(approx(bb(&t, n[0]).x, 0.0));
    assert!(approx(bb(&t, n[1]).x, 50.0));
}

#[test]
fn named_lines_of_an_auto_repeat_repeat() {
    // repeat(auto-fill, [x] 100px): lines named x at every repetition start.
    let extra = Some(Arc::new(TemplateExtra {
        names: Vec::new(),
        repeat: Some(AutoRepeat {
            fit: false,
            at: 0,
            tracks: vec![px(100.0)],
            names: vec![(0, Arc::from("x"))],
        }),
    }));
    let (d, _, n) = grid_of(
        gd(|s| {
            s.grid_columns_extra = extra;
            s.justify_content = JustifyContent::Start;
        }),
        vec![it(|s| {
            s.grid_column = GridPlacement {
                start: GridLine::Named {
                    name: Arc::from("x"),
                    n: 4,
                },
                end: GridLine::Auto,
            };
        })],
    );
    assert!(approx(bb(&d.layout(), n[0]).x, 300.0));
}
