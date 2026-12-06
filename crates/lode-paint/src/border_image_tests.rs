//! Tests for the border image layout: [`geometry`] (§6.3, §6.4) and [`pieces`] (§6.5).

use crate::border_image::{Geometry, MAX_BORDER_IMAGE_TILES, Piece, geometry, pieces};
use lode_css::BorderImageRepeat::{Repeat, Round, Space, Stretch};
use lode_css::{
    BorderImage, BorderImageOutset, BorderImageRepeat, BorderImageSlice, BorderImageWidth,
    LengthPercentage,
};
use lode_layout::{EdgeSizes, Rect};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn geom(
    w: f32,
    h: f32,
    slice: [f32; 4],
    widths: [f32; 4],
    repeat: [BorderImageRepeat; 2],
) -> Geometry {
    Geometry {
        area: rect(10.0, 20.0, w, h),
        slice,
        widths,
        fill: false,
        repeat,
    }
}

/// The pieces drawn from the source rectangle `src`.
fn of(ps: &[Piece], src: Rect) -> Vec<Piece> {
    ps.iter().copied().filter(|p| p.src == src).collect()
}

#[test]
fn corners_and_stretched_edges_are_one_piece_each() {
    let g = geom(100.0, 60.0, [10.0; 4], [20.0; 4], [Stretch; 2]);
    let ps = pieces(&g);
    // Four corners and four edges; no middle without `fill`.
    assert_eq!(ps.len(), 8);
    let tl = of(&ps, rect(0.0, 0.0, 10.0, 10.0));
    assert_eq!(tl.len(), 1);
    assert_eq!(tl[0].dst, rect(10.0, 20.0, 20.0, 20.0));
    let top = of(&ps, rect(10.0, 0.0, 80.0, 10.0));
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].dst, rect(30.0, 20.0, 60.0, 20.0));
    assert_eq!(top[0].clip, top[0].dst);
    let left = of(&ps, rect(0.0, 10.0, 10.0, 40.0));
    assert_eq!(left[0].dst, rect(10.0, 40.0, 20.0, 20.0));
}

#[test]
fn fill_adds_the_middle() {
    let mut g = geom(100.0, 60.0, [10.0; 4], [20.0; 4], [Stretch; 2]);
    g.fill = true;
    let ps = pieces(&g);
    assert_eq!(ps.len(), 9);
    let mid = of(&ps, rect(10.0, 10.0, 80.0, 40.0));
    assert_eq!(mid[0].dst, rect(30.0, 40.0, 60.0, 20.0));
}

#[test]
fn overlapping_slices_leave_no_edges() {
    // Left and right slices cover the whole image width: no top, bottom or middle part.
    let mut g = geom(
        100.0,
        60.0,
        [10.0, 60.0, 10.0, 40.0],
        [20.0; 4],
        [Stretch; 2],
    );
    g.fill = true;
    let ps = pieces(&g);
    // Four corners and the left and right edges (image y 10..50).
    assert_eq!(ps.len(), 4 + 2);
    assert!(ps.iter().all(|p| p.src.width > 0.0 && p.src.height > 0.0));
    assert!(of(&ps, rect(40.0, 0.0, 0.0, 10.0)).is_empty());
}

#[test]
fn repeat_counts_tiles_centred() {
    // Top edge source 80 px wide, 10 px high, scaled by 2: one 160 px tile in a 60 px region,
    // centred on the region's centre (10 + 20 + 30) and clipped to it.
    let g = geom(100.0, 60.0, [10.0; 4], [20.0; 4], [Repeat, Stretch]);
    let top = of(&pieces(&g), rect(10.0, 0.0, 80.0, 10.0));
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].dst.x + top[0].dst.width / 2.0, 60.0);
    assert_eq!(top[0].dst.width, 160.0);
    assert_eq!(top[0].clip, rect(30.0, 20.0, 60.0, 20.0));
    // Tiles of 25 px (50 px source): one centred (47.5..72.5 -> centre 60) and the ends clipped.
    let g = geom(
        100.0,
        60.0,
        [10.0, 25.0, 10.0, 25.0],
        [10.0; 4],
        [Repeat, Stretch],
    );
    let top = of(&pieces(&g), rect(25.0, 0.0, 50.0, 10.0));
    assert_eq!(top.len(), 3);
    assert_eq!(top[1].dst.x + top[1].dst.width / 2.0, 60.0);
    assert_eq!(top[0].clip.x, 20.0);
    // 8 px source scaled by 2: 16 px tiles, 60 / 16 = 3.75, centred: 5 tiles.
    let g = geom(
        100.0,
        60.0,
        [10.0, 46.0, 10.0, 46.0],
        [20.0; 4],
        [Repeat, Stretch],
    );
    let top = of(&pieces(&g), rect(46.0, 0.0, 8.0, 10.0));
    assert_eq!(top.len(), 5);
    assert!(top.iter().all(|p| p.dst.width == 16.0));
}

#[test]
fn round_counts_whole_tiles() {
    // 8 px source, scale 2: 16 px tiles in 60 px: round(3.75) = 4 tiles of 15 px.
    let g = geom(
        100.0,
        60.0,
        [10.0, 46.0, 10.0, 46.0],
        [20.0; 4],
        [Round, Stretch],
    );
    let top = of(&pieces(&g), rect(46.0, 0.0, 8.0, 10.0));
    assert_eq!(top.len(), 4);
    assert!(top.iter().all(|p| p.dst.width == 15.0 && p.clip == p.dst));
    assert_eq!(top[0].dst.x, 30.0);
    assert_eq!(top[3].dst.x + 15.0, 90.0);
    // A tile bigger than the region still makes one tile, squeezed to fit.
    let g = geom(100.0, 60.0, [10.0; 4], [20.0; 4], [Round, Stretch]);
    let top = of(&pieces(&g), rect(10.0, 0.0, 80.0, 10.0));
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].dst.width, 60.0);
}

#[test]
fn space_counts_whole_tiles_and_shares_the_gaps() {
    // 16 px tiles in 60 px: three fit, 12 px left over in four gaps of 3.
    let g = geom(
        100.0,
        60.0,
        [10.0, 46.0, 10.0, 46.0],
        [20.0; 4],
        [Space, Stretch],
    );
    let top = of(&pieces(&g), rect(46.0, 0.0, 8.0, 10.0));
    assert_eq!(top.len(), 3);
    assert_eq!(top[0].dst.x, 33.0);
    assert_eq!(top[1].dst.x, 52.0);
    assert_eq!(top[2].dst.x, 71.0);
    // None fits: nothing for that edge.
    let g = geom(100.0, 60.0, [10.0; 4], [20.0; 4], [Space, Stretch]);
    assert!(of(&pieces(&g), rect(10.0, 0.0, 80.0, 10.0)).is_empty());
}

#[test]
fn vertical_modes_use_the_vertical_axis() {
    // Left edge: source 4 px wide, 140 px high; width 2 -> scale 0.5: tiles 70 px high in a
    // 120 px region: one centred and two clipped neighbours.
    let g = geom(
        100.0,
        160.0,
        [10.0, 10.0, 10.0, 4.0],
        [20.0, 20.0, 20.0, 2.0],
        [Stretch, Repeat],
    );
    let ps = pieces(&g);
    let left = of(&ps, rect(0.0, 10.0, 4.0, 140.0));
    assert_eq!(left.len(), 3);
    assert!(left.iter().all(|p| p.dst.height == 70.0));
    assert_eq!(left[1].dst.y + 35.0, 20.0 + 20.0 + 60.0);
    // The top edge is still stretched.
    assert_eq!(of(&ps, rect(4.0, 0.0, 86.0, 10.0)).len(), 1);
}

#[test]
fn too_many_tiles_fall_back_to_stretch() {
    // 1 px source scaled by 20: 20 px tiles on a 100000 px wide edge would be 5000 tiles.
    let g = geom(
        100_000.0,
        60.0,
        [1.0, 49_999.0, 1.0, 49_999.0],
        [20.0; 4],
        [Repeat; 2],
    );
    let ps = pieces(&g);
    let top = of(&ps, rect(49_999.0, 0.0, 2.0, 1.0));
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].dst.width, 100_000.0 - 40.0);
    assert!(ps.len() <= 8 * MAX_BORDER_IMAGE_TILES);
}

#[test]
fn the_tile_cap_is_inclusive() {
    // Tiles of 1 px in a region exactly MAX_BORDER_IMAGE_TILES wide repeat; one more px of
    // scale... round: n = 64 tiles still repeat, 65 do not.
    let at_cap = MAX_BORDER_IMAGE_TILES as f32;
    let region = |n: f32| {
        // Width such that the top region is `n` px: 2 corners of 20.
        let g = geom(
            n + 40.0,
            60.0,
            [10.0, 45.0, 10.0, 45.0],
            [20.0, 20.0, 20.0, 20.0],
            [Round, Stretch],
        );
        // Source width = image width - 90 would be negative; use an explicit narrow source.
        let mut g = g;
        g.slice = [10.0, (n + 40.0) / 2.0 - 0.5, 10.0, (n + 40.0) / 2.0 - 0.5];
        pieces(&g)
            .into_iter()
            .filter(|p| p.src.width == 1.0 && p.src.height == 10.0)
            .count()
    };
    // Source 1 px wide scaled by 2: 2 px tiles, so a region of 2 * n px takes n tiles.
    // (the top and the bottom edge each).
    assert_eq!(region(2.0 * at_cap), 2 * MAX_BORDER_IMAGE_TILES);
    assert_eq!(region(2.0 * at_cap + 2.0), 2);
}

#[test]
fn middle_tiles_are_bounded_in_total() {
    let mut g = geom(
        100_000.0,
        100_000.0,
        [1.0, 49_999.0, 1.0, 49_999.0],
        [1.0; 4],
        [Repeat; 2],
    );
    g.fill = true;
    assert!(pieces(&g).len() <= 8 + MAX_BORDER_IMAGE_TILES * 5);
}

#[test]
fn degenerate_geometry_has_no_pieces() {
    for g in [
        geom(100.0, 60.0, [0.0; 4], [0.0; 4], [Repeat; 2]),
        geom(100.0, 60.0, [0.0; 4], [20.0; 4], [Round; 2]),
        geom(100.0, 60.0, [0.0; 4], [20.0; 4], [Space; 2]),
        geom(100.0, 60.0, [10.0; 4], [0.0; 4], [Stretch; 2]),
    ] {
        assert!(pieces(&g).is_empty(), "{g:?}");
    }
}

fn edges(v: f32) -> EdgeSizes {
    EdgeSizes {
        top: v,
        right: v,
        bottom: v,
        left: v,
    }
}

#[test]
fn geometry_defaults_to_the_border_box() {
    let g = geometry(
        &BorderImage::default(),
        rect(0.0, 0.0, 100.0, 60.0),
        edges(5.0),
    )
    .unwrap();
    assert_eq!(g.area, rect(0.0, 0.0, 100.0, 60.0));
    // 100% slices, widths of 1 x border-width.
    assert_eq!(g.slice, [60.0, 100.0, 60.0, 100.0]);
    assert_eq!(g.widths, [5.0; 4]);
    assert!(!g.fill);
}

#[test]
fn geometry_outset_widths_and_slices() {
    let s = BorderImage {
        outset: [
            BorderImageOutset::Px(3.0),
            BorderImageOutset::Number(2.0),
            BorderImageOutset::Px(0.0),
            BorderImageOutset::Number(0.5),
        ],
        slice: [
            BorderImageSlice::Number(7.0),
            BorderImageSlice::Percent(10.0),
            BorderImageSlice::Number(1e9),
            BorderImageSlice::Percent(500.0),
        ],
        width: [
            BorderImageWidth::Number(2.0),
            BorderImageWidth::Length(LengthPercentage::Percent(10.0)),
            BorderImageWidth::Auto,
            BorderImageWidth::Length(LengthPercentage::Px(4.0)),
        ],
        ..BorderImage::default()
    };
    let g = geometry(&s, rect(50.0, 50.0, 100.0, 60.0), edges(10.0)).unwrap();
    // Outsets: top 3, right 20, bottom 0, left 5.
    assert_eq!(g.area, rect(45.0, 47.0, 125.0, 63.0));
    // Slices are clamped to the image (125 x 63).
    assert_eq!(g.slice, [7.0, 12.5, 63.0, 125.0]);
    // Widths: 2 x 10; 10% of the width; auto = the border width; 4.
    assert_eq!(g.widths, [20.0, 12.5, 10.0, 4.0]);
}

#[test]
fn geometry_scales_oversized_widths_together() {
    let mut s = BorderImage {
        width: [BorderImageWidth::Length(LengthPercentage::Px(80.0)); 4],
        ..BorderImage::default()
    };
    let g = geometry(&s, rect(0.0, 0.0, 100.0, 60.0), edges(1.0)).unwrap();
    // 160 > 100 and 160 > 60: f = 60 / 160.
    assert_eq!(g.widths, [30.0; 4]);
    // One axis too big scales all four sides.
    s.width = [
        BorderImageWidth::Length(LengthPercentage::Px(10.0)),
        BorderImageWidth::Length(LengthPercentage::Px(100.0)),
        BorderImageWidth::Length(LengthPercentage::Px(10.0)),
        BorderImageWidth::Length(LengthPercentage::Px(100.0)),
    ];
    let g = geometry(&s, rect(0.0, 0.0, 100.0, 60.0), edges(1.0)).unwrap();
    assert_eq!(g.widths, [5.0, 50.0, 5.0, 50.0]);
}

#[test]
fn geometry_rejects_empty_and_non_finite_areas() {
    let s = BorderImage::default();
    assert!(geometry(&s, rect(0.0, 0.0, 0.0, 10.0), edges(0.0)).is_none());
    assert!(geometry(&s, rect(0.0, 0.0, f32::NAN, 10.0), edges(0.0)).is_none());
    assert!(geometry(&s, rect(0.0, 0.0, f32::INFINITY, 10.0), edges(0.0)).is_none());
}
