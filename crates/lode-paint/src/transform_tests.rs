//! Tests for 2D transforms: matrix maths, display list structure and pixels.

use super::*;
use lode_css::{
    ComputedStyle, LengthPercentage, Overflow, TransformFunction as TF, TransformOrigin,
};
use lode_layout::{BoxKind, Dimensions, LayoutBox, LayoutTree, Size};
use lode_text::FontContext;

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);
const WHITE_PX: [u8; 4] = [255, 255, 255, 255];
const RED_PX: [u8; 4] = [255, 0, 0, 255];
const BLUE_PX: [u8; 4] = [0, 0, 255, 255];

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn lbox(rect: Rect, bg: Color) -> LayoutBox {
    LayoutBox {
        kind: BoxKind::Block,
        node: None,
        style: Box::new(ComputedStyle {
            background_color: bg,
            ..Default::default()
        }),
        dimensions: Dimensions {
            content: rect,
            ..Default::default()
        },
        children: vec![],
        lines: vec![],
        marker: None,
        replaced: None,
    }
}

fn with_transform(mut b: LayoutBox, t: Vec<TF>) -> LayoutBox {
    b.style.transform = t;
    b
}

fn origin(mut b: LayoutBox, x: LengthPercentage, y: LengthPercentage) -> LayoutBox {
    b.style.transform_origin = TransformOrigin { x, y };
    b
}

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::Px(v)
}

fn pct(v: f32) -> LengthPercentage {
    LengthPercentage::Percent(v)
}

fn list_of(children: Vec<LayoutBox>, size: u32) -> DisplayList {
    let size = size as f32;
    let mut root = lbox(r(0.0, 0.0, size, size), Color::TRANSPARENT);
    root.children = children;
    build_display_list(&LayoutTree {
        root: Some(root),
        viewport: Size {
            width: size,
            height: size,
        },
        document_height: size,
        canvas_background: Color::WHITE,
    })
}

fn render(l: &DisplayList, size: u32) -> Image {
    rasterize(l, &FontContext::with_bundled_fonts(), size, size, 1.0)
}

fn kinds(l: &DisplayList) -> Vec<&'static str> {
    l.items
        .iter()
        .map(|i| match i {
            DisplayItem::PushTransform { .. } => "pushT",
            DisplayItem::PopTransform => "popT",
            DisplayItem::PushLayer { .. } => "pushL",
            DisplayItem::PopLayer => "popL",
            DisplayItem::PushClip { .. } => "pushC",
            DisplayItem::PopClip => "popC",
            DisplayItem::SolidRect { .. } => "rect",
            _ => "other",
        })
        .collect()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    close(a.0, b.0) && close(a.1, b.1)
}

/// Whether the image pixel is within `tol` of `want` on every channel.
fn is(img: &Image, x: u32, y: u32, want: [u8; 4], tol: i32) -> bool {
    let p = img.pixel(x, y);
    p.iter()
        .zip(want)
        .all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= tol)
}

// ---------- matrix maths ----------

#[test]
fn matrix_composition_applies_the_last_function_first() {
    let m = Matrix::translate(10.0, 0.0).compose(Matrix::scale(2.0, 2.0));
    // scale first, then translate.
    assert!(near(m.apply(1.0, 1.0), (12.0, 2.0)));
    let m = Matrix::scale(2.0, 2.0).compose(Matrix::translate(10.0, 0.0));
    assert!(near(m.apply(1.0, 1.0), (22.0, 2.0)));
    assert!(near(Matrix::IDENTITY.apply(3.0, 4.0), (3.0, 4.0)));
}

#[test]
fn rotate_is_clockwise_with_the_y_axis_down() {
    let m = Matrix::rotate(90.0);
    assert!(near(m.apply(1.0, 0.0), (0.0, 1.0)));
    assert!(near(m.apply(0.0, 1.0), (-1.0, 0.0)));
    assert!(near(Matrix::rotate(360.0).apply(5.0, 7.0), (5.0, 7.0)));
    assert!(near(Matrix::rotate(-90.0).apply(1.0, 0.0), (0.0, -1.0)));
    // Huge angles reduce first and stay finite.
    assert!(Matrix::rotate(1e30).apply(1.0, 0.0).0.is_finite());
}

#[test]
fn skew_shears_along_the_named_axis() {
    let m = Matrix::skew(45.0, 0.0);
    assert!(near(m.apply(0.0, 10.0), (10.0, 10.0)));
    let m = Matrix::skew(0.0, 45.0);
    assert!(near(m.apply(10.0, 0.0), (10.0, 10.0)));
}

#[test]
fn matrix_inverse_round_trips_and_degenerates_are_rejected() {
    let m = Matrix::translate(5.0, -3.0)
        .compose(Matrix::rotate(33.0))
        .compose(Matrix::scale(2.0, 0.5))
        .compose(Matrix::skew(10.0, 5.0));
    let inv = m.invert().unwrap();
    let (x, y) = m.apply(7.0, 11.0);
    assert!(near(inv.apply(x, y), (7.0, 11.0)));
    assert!(Matrix::scale(0.0, 1.0).invert().is_none());
    assert!(Matrix::scale(1.0, 1e-30).invert().is_none());
    let nan = Matrix {
        a: f64::NAN,
        ..Matrix::IDENTITY
    };
    assert!(nan.invert().is_none());
    assert!(!nan.is_paintable());
    // skewX(90deg) has an infinite tangent: not paintable.
    assert!(!Matrix::skew(90.0, 0.0).is_paintable());
    assert!(!Matrix::scale(1e9, 1.0).is_paintable());
    assert!(!Matrix::translate(1e12, 0.0).is_paintable());
    assert!(Matrix::scale(-1.0, 1.0).is_paintable());
}

#[test]
fn bounds_of_a_rotated_rect_is_the_axis_aligned_hull() {
    let b = Matrix::rotate(90.0)
        .bounds_rect(r(0.0, 0.0, 40.0, 10.0))
        .unwrap();
    assert!((b.x + 10.0).abs() < 1e-4 && b.y.abs() < 1e-4);
    assert!((b.width - 10.0).abs() < 1e-4 && (b.height - 40.0).abs() < 1e-4);
    let nan = Matrix {
        e: f64::NAN,
        ..Matrix::IDENTITY
    };
    assert!(nan.bounds_rect(r(0.0, 0.0, 1.0, 1.0)).is_none());
}

#[test]
fn box_matrix_applies_percentages_and_the_origin() {
    let mut style = ComputedStyle {
        transform: vec![TF::Translate(pct(50.0), pct(-10.0)), TF::Scale(2.0, 2.0)],
        ..Default::default()
    };
    let bb = r(100.0, 200.0, 40.0, 20.0);
    // Default origin 50% 50% = (120, 210): scale about it, then translate (20, -2).
    let m = transform::box_matrix(&style, bb).unwrap();
    assert!(near(m.apply(120.0, 210.0), (140.0, 208.0)));
    assert!(near(m.apply(121.0, 210.0), (142.0, 208.0)));
    style.transform_origin = TransformOrigin {
        x: px(0.0),
        y: px(0.0),
    };
    let m = transform::box_matrix(&style, bb).unwrap();
    assert!(near(m.apply(100.0, 200.0), (120.0, 198.0)));
    // A non-invertible product paints nothing.
    style.transform.push(TF::Scale(0.0, 1.0));
    assert!(transform::box_matrix(&style, bb).is_none());
    // A calc() translation resolves against the border box.
    let calc = lode_css::Calc {
        value: lode_css::Linear {
            px: 5.0,
            percent: 50.0,
        },
        ..Default::default()
    };
    style.transform = vec![TF::Translate(LengthPercentage::Calc(calc), px(0.0))];
    let m = transform::box_matrix(&style, bb).unwrap();
    assert!(close(m.e, 25.0));
}

#[test]
fn box_matrix_handles_hostile_numbers() {
    let style = ComputedStyle {
        transform: vec![
            TF::Scale(f32::MAX, f32::MAX),
            TF::Rotate(f32::MAX),
            TF::Skew(f32::MAX, -f32::MAX),
            TF::Matrix([f32::MAX; 6]),
        ],
        ..Default::default()
    };
    assert!(transform::box_matrix(&style, r(0.0, 0.0, 10.0, 10.0)).is_none());
    assert!(transform::box_matrix(&style, r(f32::NAN, 0.0, 10.0, 10.0)).is_none());
    let style = ComputedStyle {
        transform: vec![TF::Translate(pct(f32::MAX), pct(f32::MAX))],
        ..Default::default()
    };
    assert!(transform::box_matrix(&style, r(0.0, 0.0, f32::MAX, 10.0)).is_none());
}

// ---------- display list ----------

#[test]
fn a_transformed_box_is_wrapped_in_a_group() {
    let b = with_transform(
        lbox(r(10.0, 10.0, 20.0, 20.0), RED),
        vec![TF::Translate(px(40.0), px(0.0))],
    );
    let l = list_of(vec![b], 100);
    assert_eq!(kinds(&l), ["pushT", "rect", "popT"]);
    let DisplayItem::PushTransform { bounds, matrix } = &l.items[0] else {
        panic!()
    };
    assert_eq!(*bounds, r(10.0, 10.0, 20.0, 20.0));
    assert_eq!(*matrix, [1.0, 0.0, 0.0, 1.0, 40.0, 0.0]);
}

#[test]
fn none_identity_and_empty_groups_make_no_group() {
    let plain = lbox(r(0.0, 0.0, 10.0, 10.0), RED);
    assert_eq!(kinds(&list_of(vec![plain], 50)), ["rect"]);
    let id = with_transform(
        lbox(r(0.0, 0.0, 10.0, 10.0), RED),
        vec![TF::Translate(px(0.0), px(0.0)), TF::Scale(1.0, 1.0)],
    );
    assert_eq!(kinds(&list_of(vec![id], 50)), ["rect"]);
    // A transformed box that paints nothing leaves no group behind.
    let empty = with_transform(
        lbox(r(0.0, 0.0, 10.0, 10.0), Color::TRANSPARENT),
        vec![TF::Rotate(10.0)],
    );
    assert!(kinds(&list_of(vec![empty], 50)).is_empty());
}

#[test]
fn a_non_invertible_transform_paints_the_box_and_its_children_as_nothing() {
    let mut b = with_transform(
        lbox(r(0.0, 0.0, 10.0, 10.0), RED),
        vec![TF::Scale(0.0, 1.0)],
    );
    b.children = vec![lbox(r(0.0, 0.0, 5.0, 5.0), BLUE)];
    let l = list_of(vec![b, lbox(r(20.0, 0.0, 5.0, 5.0), BLUE)], 50);
    assert_eq!(kinds(&l), ["rect"]);
}

#[test]
fn opacity_wraps_the_transform_group() {
    let mut b = with_transform(lbox(r(0.0, 0.0, 10.0, 10.0), RED), vec![TF::Rotate(45.0)]);
    b.style.opacity = 0.5;
    assert_eq!(
        kinds(&list_of(vec![b], 50)),
        ["pushL", "pushT", "rect", "popT", "popL"]
    );
}

#[test]
fn nested_groups_propagate_transformed_bounds() {
    let mut outer = with_transform(
        lbox(r(0.0, 0.0, 10.0, 10.0), RED),
        vec![TF::Translate(px(0.0), px(30.0))],
    );
    let inner = with_transform(
        lbox(r(0.0, 0.0, 10.0, 10.0), BLUE),
        vec![TF::Translate(px(50.0), px(0.0))],
    );
    outer.children = vec![inner];
    let l = list_of(vec![outer], 100);
    assert_eq!(
        kinds(&l),
        ["pushT", "rect", "pushT", "rect", "popT", "popT"]
    );
    let DisplayItem::PushTransform { bounds, .. } = &l.items[0] else {
        panic!()
    };
    // The outer group's bounds include the inner one moved 50px right.
    assert_eq!(*bounds, r(0.0, 0.0, 60.0, 10.0));
}

#[test]
fn clips_outside_a_group_apply_to_its_transformed_bounds_not_its_items() {
    // A 20x20 clip at the top-left; the child sits at (60, 60) untransformed (outside the clip)
    // and is translated back into it.
    let child = with_transform(
        lbox(r(60.0, 60.0, 10.0, 10.0), RED),
        vec![TF::Translate(px(-55.0), px(-55.0))],
    );
    let mut clipper = lbox(r(0.0, 0.0, 20.0, 20.0), Color::TRANSPARENT);
    clipper.style.overflow_x = Overflow::Hidden;
    clipper.style.overflow_y = Overflow::Hidden;
    clipper.children = vec![child];
    let l = list_of(vec![clipper], 100);
    assert_eq!(kinds(&l), ["pushC", "pushT", "rect", "popT", "popC"]);
    let img = render(&l, 100);
    assert!(is(&img, 7, 7, RED_PX, 0));
    assert!(is(&img, 4, 4, WHITE_PX, 0));
    assert!(is(&img, 17, 17, WHITE_PX, 0));

    // A group moved wholly out of the clip is removed.
    let away = with_transform(
        lbox(r(2.0, 2.0, 10.0, 10.0), RED),
        vec![TF::Translate(px(50.0), px(50.0))],
    );
    let mut clipper = lbox(r(0.0, 0.0, 20.0, 20.0), Color::TRANSPARENT);
    clipper.style.overflow_x = Overflow::Hidden;
    clipper.style.overflow_y = Overflow::Hidden;
    clipper.children = vec![away];
    assert!(kinds(&list_of(vec![clipper], 100)).is_empty());
}

#[test]
fn deep_nesting_builds_and_renders() {
    let mut b = with_transform(
        lbox(r(0.0, 0.0, 40.0, 40.0), RED),
        vec![TF::Translate(px(0.5), px(0.5))],
    );
    for _ in 0..300 {
        let mut p = with_transform(
            lbox(r(0.0, 0.0, 40.0, 40.0), BLUE),
            vec![TF::Rotate(1.0), TF::Scale(1.001, 1.001)],
        );
        p.children = vec![b];
        b = p;
    }
    let l = list_of(vec![b], 60);
    assert_eq!(
        l.items
            .iter()
            .filter(|i| matches!(i, DisplayItem::PushTransform { .. }))
            .count(),
        301
    );
    let img = render(&l, 60);
    assert_eq!((img.width, img.height), (60, 60));
}

// ---------- pixels ----------

#[test]
fn translate_moves_pixels() {
    let b = with_transform(
        lbox(r(10.0, 10.0, 20.0, 20.0), RED),
        vec![TF::Translate(px(40.0), px(5.0))],
    );
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 55, 20, RED_PX, 0));
    assert!(is(&img, 50, 15, RED_PX, 0));
    assert!(is(&img, 69, 34, RED_PX, 0));
    // Nothing left at the original place or outside the moved box.
    assert!(is(&img, 15, 15, WHITE_PX, 0));
    assert!(is(&img, 49, 20, WHITE_PX, 0));
    assert!(is(&img, 70, 20, WHITE_PX, 0));
    assert!(is(&img, 55, 14, WHITE_PX, 0));
    assert!(is(&img, 55, 35, WHITE_PX, 0));
}

#[test]
fn rotate_90_turns_a_wide_box_tall_around_its_centre() {
    // 40x10 at (30,45): centre (50,50). Rotated: 10 wide, 40 tall, x 45..55, y 30..70.
    let b = with_transform(lbox(r(30.0, 45.0, 40.0, 10.0), RED), vec![TF::Rotate(90.0)]);
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 50, 31, RED_PX, 2));
    assert!(is(&img, 50, 68, RED_PX, 2));
    assert!(is(&img, 46, 50, RED_PX, 2));
    assert!(is(&img, 53, 50, RED_PX, 2));
    assert!(is(&img, 35, 50, WHITE_PX, 2));
    assert!(is(&img, 64, 50, WHITE_PX, 2));
    assert!(is(&img, 50, 25, WHITE_PX, 2));
    assert!(is(&img, 50, 75, WHITE_PX, 2));
}

#[test]
fn rotate_45_covers_the_rotated_square() {
    let b = with_transform(lbox(r(30.0, 30.0, 40.0, 40.0), RED), vec![TF::Rotate(45.0)]);
    let img = render(&list_of(vec![b], 100), 100);
    // The diamond reaches about 28px from the centre along the axes and not into the corners.
    assert!(is(&img, 50, 25, RED_PX, 12));
    assert!(is(&img, 50, 50, RED_PX, 0));
    assert!(is(&img, 74, 50, RED_PX, 12));
    assert!(is(&img, 32, 32, WHITE_PX, 0));
    assert!(is(&img, 68, 68, WHITE_PX, 0));
}

#[test]
fn scale_grows_around_the_origin() {
    // Default origin (centre): 20x20 at (40,40) doubled covers 30..70.
    let b = with_transform(
        lbox(r(40.0, 40.0, 20.0, 20.0), RED),
        vec![TF::Scale(2.0, 2.0)],
    );
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 31, 31, RED_PX, 0));
    assert!(is(&img, 68, 68, RED_PX, 0));
    assert!(is(&img, 28, 50, WHITE_PX, 0));
    assert!(is(&img, 72, 50, WHITE_PX, 0));
    // Origin at the top-left corner: covers 40..80.
    let b = origin(
        with_transform(
            lbox(r(40.0, 40.0, 20.0, 20.0), RED),
            vec![TF::Scale(2.0, 2.0)],
        ),
        pct(0.0),
        pct(0.0),
    );
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 41, 41, RED_PX, 0));
    assert!(is(&img, 78, 78, RED_PX, 0));
    assert!(is(&img, 38, 50, WHITE_PX, 0));
    assert!(is(&img, 82, 50, WHITE_PX, 0));
}

#[test]
fn scale_down_and_mirror() {
    let b = with_transform(
        lbox(r(20.0, 20.0, 40.0, 40.0), RED),
        vec![TF::Scale(0.5, 0.5)],
    );
    let img = render(&list_of(vec![b], 100), 100);
    // 20x20 around the centre (40,40): 30..50.
    assert!(is(&img, 35, 35, RED_PX, 0));
    assert!(is(&img, 25, 25, WHITE_PX, 0));
    assert!(is(&img, 55, 55, WHITE_PX, 0));
    // scaleX(-1) about the left edge moves the box to the left of it.
    let b = origin(
        with_transform(
            lbox(r(50.0, 10.0, 20.0, 20.0), RED),
            vec![TF::Scale(-1.0, 1.0)],
        ),
        px(0.0),
        px(0.0),
    );
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 40, 20, RED_PX, 0));
    assert!(is(&img, 55, 20, WHITE_PX, 0));
}

#[test]
fn skew_shifts_rows() {
    // skewX(45deg) about the top edge shifts each row right by its distance below the origin.
    let b = origin(
        with_transform(
            lbox(r(10.0, 10.0, 20.0, 20.0), RED),
            vec![TF::Skew(45.0, 0.0)],
        ),
        px(0.0),
        px(0.0),
    );
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 15, 12, RED_PX, 0));
    assert!(is(&img, 45, 28, RED_PX, 0));
    assert!(is(&img, 12, 28, WHITE_PX, 0));
    assert!(is(&img, 48, 12, WHITE_PX, 0));
}

#[test]
fn matrix_function_matches_translate() {
    let b = with_transform(
        lbox(r(10.0, 10.0, 20.0, 20.0), RED),
        vec![TF::Matrix([1.0, 0.0, 0.0, 1.0, 40.0, 0.0])],
    );
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 55, 20, RED_PX, 0));
    assert!(is(&img, 15, 20, WHITE_PX, 0));
}

#[test]
fn nested_transforms_compose() {
    // The parent translates by 30 and the child scales by 2 about its own centre inside it.
    let mut parent = with_transform(
        lbox(r(0.0, 0.0, 100.0, 100.0), Color::TRANSPARENT),
        vec![TF::Translate(px(30.0), px(0.0))],
    );
    let child = with_transform(
        lbox(r(10.0, 10.0, 10.0, 10.0), BLUE),
        vec![TF::Scale(2.0, 2.0)],
    );
    parent.children = vec![child];
    // The child covers 5..25 untransformed, 35..55 after the parent's move.
    let img = render(&list_of(vec![parent], 100), 100);
    assert!(is(&img, 36, 7, BLUE_PX, 0));
    assert!(is(&img, 54, 23, BLUE_PX, 0));
    assert!(is(&img, 33, 7, WHITE_PX, 0));
    assert!(is(&img, 57, 7, WHITE_PX, 0));
    assert!(is(&img, 12, 12, WHITE_PX, 0));
}

#[test]
fn children_and_borders_move_with_the_box() {
    let mut b = with_transform(
        lbox(r(10.0, 10.0, 30.0, 30.0), Color::TRANSPARENT),
        vec![TF::Translate(px(50.0), px(0.0))],
    );
    b.children = vec![lbox(r(15.0, 15.0, 10.0, 10.0), BLUE)];
    b.style.border_width = Edges::all(2.0);
    b.style.border_style = Edges::all(BorderStyle::Solid);
    b.style.border_color = Edges::all(RED);
    b.dimensions.border = EdgeSizes {
        top: 2.0,
        right: 2.0,
        bottom: 2.0,
        left: 2.0,
    };
    b.dimensions.content = r(12.0, 12.0, 26.0, 26.0);
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 61, 20, RED_PX, 0));
    assert!(is(&img, 70, 20, BLUE_PX, 0));
    assert!(is(&img, 11, 20, WHITE_PX, 0));
    assert!(is(&img, 20, 20, WHITE_PX, 0));
}

#[test]
fn an_outer_clip_crops_the_composited_group() {
    // Clip 0..50 wide; the child moved 40px right is cut at x = 50.
    let child = with_transform(
        lbox(r(0.0, 0.0, 30.0, 30.0), RED),
        vec![TF::Translate(px(40.0), px(0.0))],
    );
    let mut clipper = lbox(r(0.0, 0.0, 50.0, 50.0), Color::TRANSPARENT);
    clipper.style.overflow_x = Overflow::Hidden;
    clipper.style.overflow_y = Overflow::Hidden;
    clipper.children = vec![child];
    let img = render(&list_of(vec![clipper], 100), 100);
    assert!(is(&img, 45, 10, RED_PX, 0));
    assert!(is(&img, 49, 10, RED_PX, 0));
    assert!(is(&img, 50, 10, WHITE_PX, 0));
    assert!(is(&img, 60, 10, WHITE_PX, 0));
}

#[test]
fn an_inner_clip_is_transformed_with_the_content() {
    // overflow:hidden inside the transformed box clips its (rotated) overflow in local space.
    let mut b = with_transform(
        lbox(r(30.0, 45.0, 40.0, 10.0), Color::TRANSPARENT),
        vec![TF::Rotate(90.0)],
    );
    b.style.overflow_x = Overflow::Hidden;
    b.style.overflow_y = Overflow::Hidden;
    b.children = vec![lbox(r(30.0, 45.0, 200.0, 200.0), RED)];
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 50, 60, RED_PX, 2));
    // Without the clip the child would reach far past the box; rotated, it would cover the
    // left half of the image.
    assert!(is(&img, 20, 50, WHITE_PX, 2));
    assert!(is(&img, 50, 90, WHITE_PX, 2));
}

#[test]
fn opacity_and_transform_compose() {
    let mut b = with_transform(
        lbox(r(10.0, 10.0, 20.0, 20.0), RED),
        vec![TF::Translate(px(40.0), px(0.0))],
    );
    b.style.opacity = 0.5;
    let img = render(&list_of(vec![b], 100), 100);
    assert!(is(&img, 55, 20, [255, 128, 128, 255], 2));
    assert!(is(&img, 15, 20, WHITE_PX, 0));
}

#[test]
fn device_scale_and_scroll_are_respected() {
    let b = with_transform(
        lbox(r(10.0, 110.0, 20.0, 20.0), RED),
        vec![TF::Translate(px(40.0), px(0.0))],
    );
    let l = list_of(vec![b], 300);
    let fonts = FontContext::with_bundled_fonts();
    // 2x: the moved box covers x 100..140, y (110-100)*2 .. +40 after scrolling 100px.
    let img = rasterize_viewport(&l, &fonts, 200, 200, 2.0, Point { x: 0.0, y: 100.0 });
    assert!(is(&img, 120, 40, RED_PX, 0));
    assert!(is(&img, 120, 18, WHITE_PX, 0));
    assert!(is(&img, 80, 40, WHITE_PX, 0));
    assert!(is(&img, 144, 40, WHITE_PX, 0));
    // Rotation about the centre with scroll: the centre stays put.
    let b = with_transform(
        lbox(r(40.0, 140.0, 20.0, 20.0), RED),
        vec![TF::Rotate(30.0)],
    );
    let l = list_of(vec![b], 300);
    let img = rasterize_viewport(&l, &fonts, 100, 100, 1.0, Point { x: 0.0, y: 100.0 });
    assert!(is(&img, 50, 50, RED_PX, 0));
    assert!(is(&img, 30, 30, WHITE_PX, 0));
}

#[test]
fn a_box_translated_into_view_is_not_culled() {
    // Far below the 100px viewport untransformed, moved up into it.
    let b = with_transform(
        lbox(r(10.0, 5000.0, 20.0, 20.0), RED),
        vec![TF::Translate(px(0.0), px(-4960.0))],
    );
    let mut tall = lbox(r(0.0, 0.0, 100.0, 6000.0), Color::TRANSPARENT);
    tall.children = vec![b, lbox(r(60.0, 5000.0, 20.0, 20.0), BLUE)];
    let l = build_display_list(&LayoutTree {
        root: Some(tall),
        viewport: Size {
            width: 100.0,
            height: 100.0,
        },
        document_height: 6000.0,
        canvas_background: Color::WHITE,
    });
    let fonts = FontContext::with_bundled_fonts();
    let direct = rasterize(&l, &fonts, 100, 100, 1.0);
    assert!(is(&direct, 20, 50, RED_PX, 0));
    // The untransformed blue box is far away and stays culled.
    assert!(is(&direct, 70, 50, WHITE_PX, 0));
    let index = DisplayIndex::build(&l);
    let indexed =
        rasterize_viewport_indexed(&l, &index, &fonts, 100, 100, 1.0, Point { x: 0.0, y: 0.0 });
    assert_eq!(direct, indexed);
    // The index visits the group's items only when its transformed extent is on screen.
    let q = index.query(0.0, 100.0);
    assert!(q.items.iter().any(|&i| matches!(
        l.items[i as usize],
        DisplayItem::SolidRect { color, .. } if color == RED
    )));
    assert!(!q.items.iter().any(|&i| matches!(
        l.items[i as usize],
        DisplayItem::SolidRect { color, .. } if color == BLUE
    )));
    let far = index.query(3000.0, 3100.0);
    assert!(
        !far.items
            .iter()
            .any(|&i| matches!(l.items[i as usize], DisplayItem::SolidRect { .. }))
    );
}

#[test]
fn a_box_translated_out_of_view_paints_nothing_and_indexed_equals_direct() {
    let b = with_transform(
        lbox(r(10.0, 10.0, 20.0, 20.0), RED),
        vec![TF::Translate(px(0.0), px(500.0))],
    );
    let l = list_of(vec![b, lbox(r(60.0, 60.0, 10.0, 10.0), BLUE)], 100);
    let fonts = FontContext::with_bundled_fonts();
    let direct = rasterize(&l, &fonts, 100, 100, 1.0);
    let index = DisplayIndex::build(&l);
    let indexed =
        rasterize_viewport_indexed(&l, &index, &fonts, 100, 100, 1.0, Point { x: 0.0, y: 0.0 });
    assert_eq!(direct, indexed);
    assert!(is(&direct, 15, 15, WHITE_PX, 0));
    assert!(is(&direct, 65, 65, BLUE_PX, 0));
}

fn push(bounds: Rect, matrix: [f32; 6]) -> DisplayItem {
    DisplayItem::PushTransform { bounds, matrix }
}

fn raw(items: Vec<DisplayItem>) -> DisplayList {
    DisplayList {
        background: Color::WHITE,
        items,
    }
}

fn solid(rect: Rect, color: Color) -> DisplayItem {
    DisplayItem::SolidRect { rect, color }
}

#[test]
fn hostile_matrices_and_bounds_do_not_panic_or_paint() {
    let rect = r(10.0, 10.0, 20.0, 20.0);
    for m in [
        [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        [f32::NAN, 0.0, 0.0, 1.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 1.0, f32::INFINITY, 0.0],
        [f32::MAX, 0.0, 0.0, f32::MAX, 0.0, 0.0],
        [1e-30, 0.0, 0.0, 1e-30, 0.0, 0.0],
    ] {
        let l = raw(vec![
            push(rect, m),
            solid(rect, RED),
            DisplayItem::PopTransform,
        ]);
        let img = render(&l, 60);
        assert!(is(&img, 15, 15, WHITE_PX, 0), "{m:?}");
        let index = DisplayIndex::build(&l);
        let _ = index.query(0.0, 60.0);
    }
    for bounds in [
        r(f32::NAN, 0.0, 10.0, 10.0),
        r(0.0, 0.0, f32::INFINITY, 10.0),
        r(-1e30, -1e30, 2e30, 2e30),
        r(0.0, 0.0, -5.0, -5.0),
    ] {
        let l = raw(vec![
            push(bounds, [1.0, 0.0, 0.0, 1.0, 5.0, 5.0]),
            solid(rect, RED),
            DisplayItem::PopTransform,
        ]);
        let _ = render(&l, 60);
        let _ = DisplayIndex::build(&l).query(0.0, 60.0);
    }
}

#[test]
fn unbalanced_groups_are_tolerated() {
    let rect = r(10.0, 10.0, 20.0, 20.0);
    // An unmatched pop and an unclosed group.
    let l = raw(vec![
        DisplayItem::PopTransform,
        push(rect, [1.0, 0.0, 0.0, 1.0, 20.0, 0.0]),
        solid(rect, RED),
    ]);
    let img = render(&l, 60);
    assert!(is(&img, 35, 15, RED_PX, 0));
    let _ = DisplayIndex::build(&l).query(0.0, 60.0);
}

#[test]
fn a_huge_scaled_down_group_is_bounded() {
    // A 100000 x 100000 px box scaled to 1/2000: the surface would need 10^10 pixels.
    let big = r(0.0, 0.0, 100_000.0, 100_000.0);
    let l = raw(vec![
        push(big, [0.0005, 0.0, 0.0, 0.0005, 0.0, 0.0]),
        solid(big, RED),
        DisplayItem::PopTransform,
    ]);
    let img = render(&l, 100);
    // Over the pixel cap: nothing is painted (documented), and nothing blows up.
    assert!(is(&img, 10, 10, WHITE_PX, 0));
    // A big box that only needs a small surface is painted.
    let l = raw(vec![
        push(big, [1.0, 0.0, 0.0, 1.0, -50_000.0, -50_000.0]),
        solid(big, RED),
        DisplayItem::PopTransform,
    ]);
    let img = render(&l, 100);
    assert!(is(&img, 10, 10, RED_PX, 0));
}

fn positioned(mut b: LayoutBox, z: Option<i32>) -> LayoutBox {
    b.style.position = lode_css::Position::Relative;
    b.style.z_index = z;
    b
}

#[test]
fn a_transformed_box_is_one_stacking_context_group_with_its_z_layers() {
    // P is not positioned but transformed: a stacking context at layer 0 that paints its own
    // negative and positive z-index descendants inside the one group.
    let mut p = with_transform(
        lbox(r(0.0, 0.0, 40.0, 40.0), Color::rgb(0, 255, 0)),
        vec![TF::Translate(px(50.0), px(0.0))],
    );
    let neg = positioned(lbox(r(5.0, 5.0, 10.0, 10.0), BLUE), Some(-1));
    let pos = positioned(lbox(r(10.0, 10.0, 10.0, 10.0), RED), Some(1));
    p.children = vec![pos, neg];
    // Outside siblings in the root context: one far below (-5), one above everything (5).
    let low = positioned(
        lbox(r(0.0, 60.0, 10.0, 10.0), Color::rgb(1, 1, 1)),
        Some(-5),
    );
    let high = positioned(
        lbox(r(20.0, 60.0, 10.0, 10.0), Color::rgb(2, 2, 2)),
        Some(5),
    );
    let l = list_of(vec![p, high, low], 100);
    let colors: Vec<String> = l
        .items
        .iter()
        .map(|i| match i {
            DisplayItem::PushTransform { .. } => "pushT".into(),
            DisplayItem::PopTransform => "popT".into(),
            DisplayItem::SolidRect { color, .. } => {
                format!("{},{},{}", color.r, color.g, color.b)
            }
            _ => "other".into(),
        })
        .collect();
    // P's background, then its negative child, then its positive child, all inside the group.
    assert_eq!(
        colors,
        [
            "1,1,1", "pushT", "0,255,0", "0,0,255", "255,0,0", "popT", "2,2,2"
        ]
    );
    let img = render(&l, 100);
    // The negative-z child paints above P's own background (inside the context) and moved with it.
    assert!(is(&img, 57, 7, BLUE_PX, 0));
    assert!(is(&img, 65, 15, RED_PX, 0));
    assert!(is(&img, 10, 10, WHITE_PX, 0));
}
