//! Tests for placing and tiling background images: `place` and `DisplayItem::Gradient` with
//! a `Tiling`.

use super::*;
use crate::background::place;
use lode_css::{
    BackgroundRepeat, BackgroundRepeatStyle as R, BackgroundSize, BackgroundSizeDim as D,
    GradientPoint,
};
use lode_text::FontContext;

fn area(w: f32, h: f32) -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        width: w,
        height: h,
    }
}

fn pos(x_percent: f32, x_px: f32, y_percent: f32, y_px: f32) -> GradientPoint {
    GradientPoint {
        x_percent,
        x_px,
        y_percent,
        y_px,
    }
}

const TOP_LEFT: GradientPoint = GradientPoint {
    x_percent: 0.0,
    x_px: 0.0,
    y_percent: 0.0,
    y_px: 0.0,
};

fn rep(x: R, y: R) -> BackgroundRepeat {
    BackgroundRepeat { x, y }
}

fn px_size(w: f32, h: f32) -> BackgroundSize {
    BackgroundSize::Dims(D::Px(w), D::Px(h))
}

#[test]
fn auto_cover_and_contain_are_the_area() {
    for size in [
        BackgroundSize::Dims(D::Auto, D::Auto),
        BackgroundSize::Cover,
        BackgroundSize::Contain,
        BackgroundSize::Dims(D::Percent(100.0), D::Auto),
    ] {
        let p = place(size, TOP_LEFT, rep(R::Repeat, R::Repeat), area(100.0, 40.0)).unwrap();
        assert_eq!(p.tile, area(100.0, 40.0));
    }
}

#[test]
fn size_in_px_and_percent_and_position() {
    let p = place(
        BackgroundSize::Dims(D::Percent(50.0), D::Px(10.0)),
        pos(100.0, -5.0, 50.0, 0.0),
        rep(R::NoRepeat, R::NoRepeat),
        area(100.0, 40.0),
    )
    .unwrap();
    // x: (100 - 50) * 100% - 5 = 45; y: (40 - 10) * 50% = 15.
    assert_eq!(
        p.tile,
        Rect {
            x: 45.0,
            y: 15.0,
            width: 50.0,
            height: 10.0
        }
    );
    assert!(!p.tiling.repeat_x && !p.tiling.repeat_y);
}

#[test]
fn space_and_round_geometry() {
    let p = place(
        px_size(30.0, 30.0),
        TOP_LEFT,
        rep(R::Space, R::Round),
        area(100.0, 40.0),
    )
    .unwrap();
    // Three images in 100: gap (100 - 90) / 2 = 5.
    assert_eq!((p.tile.x, p.tile.width, p.tiling.step_x), (0.0, 30.0, 35.0));
    assert!(p.tiling.repeat_x);
    // 40 / 30 rounds to 1 image of 40.
    assert_eq!((p.tile.height, p.tiling.step_y), (40.0, 40.0));
    // Round: 100 / 30 = 3.33 -> 3 images of 33.33.
    let p = place(
        px_size(30.0, 30.0),
        TOP_LEFT,
        rep(R::Round, R::Round),
        area(100.0, 100.0),
    )
    .unwrap();
    assert!((p.tile.width - 100.0 / 3.0).abs() < 1e-3);
    assert!((p.tile.height - 100.0 / 3.0).abs() < 1e-3);
    // Space with fewer than two images: one image at the position, not repeated.
    let p = place(
        px_size(60.0, 10.0),
        pos(100.0, 0.0, 0.0, 0.0),
        rep(R::Space, R::NoRepeat),
        area(100.0, 40.0),
    )
    .unwrap();
    assert_eq!(p.tile.x, 40.0);
    assert!(!p.tiling.repeat_x);
}

#[test]
fn degenerate_sizes_have_no_image() {
    let r = rep(R::Repeat, R::Repeat);
    assert!(place(px_size(0.0, 10.0), TOP_LEFT, r, area(10.0, 10.0)).is_none());
    assert!(place(px_size(10.0, 0.0), TOP_LEFT, r, area(10.0, 10.0)).is_none());
    assert!(place(px_size(f32::NAN, 5.0), TOP_LEFT, r, area(10.0, 10.0)).is_none());
    assert!(place(px_size(5.0, 5.0), TOP_LEFT, r, area(0.0, 10.0)).is_none());
    // Round and space with a vanishing image stay finite.
    for style in [R::Round, R::Space] {
        let p = place(
            px_size(1e-30, 1e-30),
            TOP_LEFT,
            rep(style, style),
            area(100.0, 100.0),
        );
        if let Some(p) = p {
            assert!(p.tile.width.is_finite() && p.tiling.step_x.is_finite());
        }
    }
    // Huge sizes are capped; huge offsets do not produce a non-finite tile.
    let p = place(
        px_size(1e30, 1e30),
        pos(0.0, 1e30, 0.0, 1e30),
        r,
        area(10.0, 10.0),
    )
    .unwrap();
    assert!(p.tile.width <= crate::MAX_TILE_SIZE);
    assert!(
        place(
            px_size(5.0, 5.0),
            pos(1e38, 0.0, 0.0, 0.0),
            r,
            area(1e38, 1.0)
        )
        .is_none()
    );
}

fn tiled(rect_: Rect, tile: Rect, tiling: Tiling) -> DisplayItem {
    DisplayItem::Gradient {
        rect: rect_,
        tile,
        tiling,
        radii: CornerRadii::ZERO,
        shape: GradientShape::Linear {
            start: Point {
                x: tile.x,
                y: tile.y,
            },
            end: Point {
                x: tile.x + tile.width,
                y: tile.y,
            },
        },
        repeat: false,
        stops: vec![
            ColorStop {
                offset: 0.0,
                color: Color::rgb(255, 0, 0),
            },
            ColorStop {
                offset: 0.5,
                color: Color::rgb(255, 0, 0),
            },
            ColorStop {
                offset: 0.5,
                color: Color::rgb(0, 0, 255),
            },
            ColorStop {
                offset: 1.0,
                color: Color::rgb(0, 0, 255),
            },
        ],
    }
}

fn render(item: DisplayItem, w: u32, h: u32) -> Image {
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![item],
    };
    rasterize(&l, &FontContext::with_bundled_fonts(), w, h, 1.0)
}

/// Number of red-to-blue edges along row `y` (one per drawn tile).
fn tiles_in_row(img: &Image, y: u32) -> usize {
    let mut n = 0;
    let mut prev_red = false;
    for x in 0..img.width {
        let p = img.pixel(x, y);
        let red = p[0] > 200 && p[2] < 60;
        if red && !prev_red {
            n += 1;
        }
        prev_red = red;
    }
    n
}

#[test]
fn space_draws_whole_tiles_with_gaps() {
    let a = area(100.0, 10.0);
    let p = place(px_size(30.0, 10.0), TOP_LEFT, rep(R::Space, R::NoRepeat), a).unwrap();
    let img = render(tiled(a, p.tile, p.tiling), 100, 10);
    assert_eq!(tiles_in_row(&img, 5), 3);
    // Tiles at 0..30, 35..65, 70..100: the gaps are white.
    assert_eq!(img.pixel(2, 5)[0], 255);
    assert_eq!(img.pixel(32, 5), [255, 255, 255, 255]);
    assert_eq!(img.pixel(67, 5), [255, 255, 255, 255]);
    assert!(img.pixel(99, 5)[2] > 200);
}

#[test]
fn round_draws_a_whole_number_of_stretched_tiles() {
    let a = area(100.0, 10.0);
    let p = place(px_size(30.0, 10.0), TOP_LEFT, rep(R::Round, R::NoRepeat), a).unwrap();
    let img = render(tiled(a, p.tile, p.tiling), 100, 10);
    assert_eq!(tiles_in_row(&img, 5), 3);
    // No gaps and the last tile ends at the edge.
    assert!(img.pixel(99, 5)[2] > 200);
    assert!((0..100).all(|x| img.pixel(x, 5) != [255, 255, 255, 255]));
    // 50 / 30 rounds to 2 images, 40 / 30 to 1 (a tile can only shrink or grow by a factor
    // of two or less).
    let a = area(40.0, 10.0);
    let p = place(px_size(30.0, 10.0), TOP_LEFT, rep(R::Round, R::NoRepeat), a).unwrap();
    assert_eq!(p.tile.width, 40.0);
}

#[test]
fn no_repeat_and_single_axis_repeat() {
    let a = area(100.0, 30.0);
    let p = place(
        px_size(20.0, 10.0),
        pos(0.0, 10.0, 0.0, 5.0),
        rep(R::Repeat, R::NoRepeat),
        a,
    )
    .unwrap();
    let img = render(tiled(a, p.tile, p.tiling), 100, 30);
    // Repeated along x only, starting at 10 and extending to the left (10 - 20 = -10).
    assert_eq!(tiles_in_row(&img, 8), 5);
    assert_eq!(img.pixel(50, 4), [255, 255, 255, 255]);
    assert_eq!(img.pixel(50, 16), [255, 255, 255, 255]);
    assert_ne!(img.pixel(50, 8), [255, 255, 255, 255]);
}

#[test]
fn tile_count_is_capped() {
    // A 1 px tile in a 400 x 400 area would be 160 000 tiles: only the first one paints.
    let a = area(400.0, 400.0);
    let tile = area(1.0, 1.0);
    let img = render(tiled(a, tile, Tiling::both(tile)), 400, 400);
    assert_ne!(img.pixel(0, 0), [255, 255, 255, 255]);
    assert_eq!(img.pixel(1, 0), [255, 255, 255, 255]);
    assert_eq!(img.pixel(200, 200), [255, 255, 255, 255]);
    // Exactly at the cap everything still tiles: 8 x 8 tiles.
    let a = area(80.0, 80.0);
    let tile = area(10.0, 10.0);
    let img = render(tiled(a, tile, Tiling::both(tile)), 80, 80);
    assert_ne!(img.pixel(75, 75), [255, 255, 255, 255]);
    assert_ne!(img.pixel(5, 75), [255, 255, 255, 255]);
    // 9 x 9 tiles is over the cap.
    let a = area(90.0, 90.0);
    let img = render(tiled(a, tile, Tiling::both(tile)), 90, 90);
    assert_eq!(img.pixel(85, 85), [255, 255, 255, 255]);
}

#[test]
fn hostile_tilings_do_not_panic() {
    let a = area(100.0, 100.0);
    for (tile, tiling) in [
        (area(1e-30, 1e-30), Tiling::both(area(1e-30, 1e-30))),
        (
            area(10.0, 10.0),
            Tiling {
                step_x: 1e-30,
                step_y: 1e-30,
                repeat_x: true,
                repeat_y: true,
            },
        ),
        (
            area(10.0, 10.0),
            Tiling {
                step_x: f32::NAN,
                step_y: 0.0,
                repeat_x: true,
                repeat_y: true,
            },
        ),
        (area(1e30, 1e30), Tiling::both(area(1e30, 1e30))),
        (
            Rect {
                x: -1e30,
                y: 1e30,
                width: 5.0,
                height: 5.0,
            },
            Tiling::both(area(5.0, 5.0)),
        ),
    ] {
        let _ = render(tiled(a, tile, tiling), 100, 100);
    }
}

mod image_sizes {
    use super::*;
    use crate::background::place_image;

    fn tile_size(size: BackgroundSize, intrinsic: (f32, f32)) -> Option<(f32, f32)> {
        let p = place_image(
            size,
            TOP_LEFT,
            rep(R::NoRepeat, R::NoRepeat),
            area(100.0, 40.0),
            Some(intrinsic),
        )?;
        Some((p.tile.width, p.tile.height))
    }

    #[test]
    fn raster_images_use_their_intrinsic_size_and_ratio() {
        let auto = BackgroundSize::Dims(D::Auto, D::Auto);
        assert_eq!(tile_size(auto, (20.0, 10.0)), Some((20.0, 10.0)));
        assert_eq!(
            tile_size(BackgroundSize::Cover, (20.0, 10.0)),
            Some((100.0, 50.0))
        );
        assert_eq!(
            tile_size(BackgroundSize::Contain, (20.0, 10.0)),
            Some((80.0, 40.0))
        );
        assert_eq!(
            tile_size(BackgroundSize::Dims(D::Px(30.0), D::Auto), (20.0, 10.0)),
            Some((30.0, 15.0))
        );
        assert_eq!(
            tile_size(
                BackgroundSize::Dims(D::Auto, D::Percent(50.0)),
                (20.0, 10.0)
            ),
            Some((40.0, 20.0))
        );
        assert_eq!(
            tile_size(BackgroundSize::Dims(D::Px(7.0), D::Px(9.0)), (20.0, 10.0)),
            Some((7.0, 9.0))
        );
    }

    #[test]
    fn degenerate_images_and_sizes_place_nothing() {
        let auto = BackgroundSize::Dims(D::Auto, D::Auto);
        assert_eq!(tile_size(auto, (0.0, 10.0)), None);
        assert_eq!(tile_size(auto, (f32::NAN, 10.0)), None);
        assert_eq!(
            tile_size(BackgroundSize::Dims(D::Px(0.0), D::Auto), (20.0, 10.0)),
            None
        );
    }
}
