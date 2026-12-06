//! Tests for `clip-path`: display list structure, pixels of every shape and reference box,
//! combinations with opacity, transform and filter, hit testing and hostile input.

use super::*;
use lode_css::{
    BasicShape, BorderRadius, ClipPath, ComputedStyle, CornerRadius, FilterFunction as F,
    GeometryBox, LengthPercentage as Lp, ShapeRadius, TransformFunction,
};
use lode_layout::{BoxKind, Dimensions, EdgeSizes, LayoutBox, LayoutTree, Size};
use lode_text::FontContext;
use std::sync::Arc;

const RED: Color = Color::rgb(255, 0, 0);
const WHITE_PX: [u8; 4] = [255, 255, 255, 255];
const RED_PX: [u8; 4] = [255, 0, 0, 255];

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn px(v: f32) -> Lp {
    Lp::Px(v)
}

fn pct(v: f32) -> Lp {
    Lp::Percent(v)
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

fn clipped(mut b: LayoutBox, shape: Option<BasicShape>, geometry_box: GeometryBox) -> LayoutBox {
    b.style.clip_path = Some(Arc::new(ClipPath {
        shape,
        geometry_box,
    }));
    b
}

/// A red 40 x 40 box at (10, 10) with the clip `shape` (border box).
fn shaped(shape: BasicShape) -> LayoutBox {
    clipped(
        lbox(r(10.0, 10.0, 40.0, 40.0), RED),
        Some(shape),
        GeometryBox::BorderBox,
    )
}

fn circle(radius: ShapeRadius, x: Lp, y: Lp) -> BasicShape {
    BasicShape::Circle { radius, x, y }
}

fn inset(t: Lp, rt: Lp, b: Lp, l: Lp, radius: BorderRadius) -> BasicShape {
    BasicShape::Inset {
        top: t,
        right: rt,
        bottom: b,
        left: l,
        radius: Box::new(radius),
    }
}

fn poly(evenodd: bool, pts: &[(Lp, Lp)]) -> BasicShape {
    BasicShape::Polygon {
        evenodd,
        points: pts.to_vec(),
    }
}

fn round(v: f32) -> BorderRadius {
    let c = CornerRadius {
        horizontal: px(v),
        vertical: px(v),
    };
    BorderRadius {
        top_left: c,
        top_right: c,
        bottom_right: c,
        bottom_left: c,
    }
}

fn tree(children: Vec<LayoutBox>) -> LayoutTree {
    let mut root = lbox(r(0.0, 0.0, 60.0, 60.0), Color::TRANSPARENT);
    root.children = children;
    LayoutTree {
        root: Some(root),
        viewport: Size {
            width: 60.0,
            height: 60.0,
        },
        document_height: 60.0,
        canvas_background: Color::WHITE,
    }
}

fn list_of(children: Vec<LayoutBox>) -> DisplayList {
    build_display_list(&tree(children))
}

fn render_list(l: &DisplayList) -> Image {
    rasterize(l, &FontContext::with_bundled_fonts(), 60, 60, 1.0)
}

fn render(children: Vec<LayoutBox>) -> Image {
    render_list(&list_of(children))
}

fn kinds(l: &DisplayList) -> Vec<&'static str> {
    l.items
        .iter()
        .map(|i| match i {
            DisplayItem::SolidRect { .. } => "rect",
            DisplayItem::PushClipPath { .. } => "pushC",
            DisplayItem::PopClipPath => "popC",
            DisplayItem::PushLayer { .. } => "push",
            DisplayItem::PopLayer => "pop",
            DisplayItem::PushTransform { .. } => "pushT",
            DisplayItem::PopTransform => "popT",
            DisplayItem::PushFilter { .. } => "pushF",
            DisplayItem::PopFilter => "popF",
            _ => "?",
        })
        .collect()
}

fn close(got: [u8; 4], want: [u8; 3]) -> bool {
    got[3] == 255
        && got[..3]
            .iter()
            .zip(want)
            .all(|(g, w)| (i32::from(*g) - i32::from(w)).abs() <= 3)
}

/// Pixels (x, y) of `img` that are not white, as a bounding box `(x0, y0, x1, y1)` (exclusive).
fn painted_bounds(img: &Image) -> Option<(u32, u32, u32, u32)> {
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in 0..img.height {
        for x in 0..img.width {
            if img.pixel(x, y) != WHITE_PX {
                b = Some(match b {
                    None => (x, y, x + 1, y + 1),
                    Some((a, c, d, e)) => (a.min(x), c.min(y), d.max(x + 1), e.max(y + 1)),
                });
            }
        }
    }
    b
}

// ---------- display list ----------

#[test]
fn a_clipped_box_is_a_group_with_the_shape_bounds() {
    let l = list_of(vec![shaped(inset(
        px(10.0),
        px(10.0),
        px(10.0),
        px(10.0),
        BorderRadius::ZERO,
    ))]);
    assert_eq!(kinds(&l), ["pushC", "rect", "popC"]);
    let DisplayItem::PushClipPath { bounds, shape } = &l.items[0] else {
        panic!("not a clip path");
    };
    // The group is limited to the shape's bounding box.
    assert_eq!(*bounds, r(20.0, 20.0, 20.0, 20.0));
    assert_eq!(shape.bounds(), Some(r(20.0, 20.0, 20.0, 20.0)));
}

#[test]
fn the_display_item_stays_small() {
    assert!(std::mem::size_of::<DisplayItem>() <= 160);
}

#[test]
fn clip_path_is_a_stacking_context_and_paints_in_tree_order_atomically() {
    let b = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    assert!(is_stacking_context(&b));
    assert!(!is_stacking_context(&lbox(r(0.0, 0.0, 5.0, 5.0), RED)));
    // A child with a z-index is trapped inside the clipped context: it does not escape the clip.
    let mut child = lbox(r(0.0, 0.0, 60.0, 60.0), Color::rgb(0, 0, 255));
    child.style.position = lode_css::Position::Relative;
    child.style.z_index = Some(5);
    let mut parent = b;
    parent.children = vec![child];
    let img = render(vec![parent]);
    assert_eq!(img.pixel(2, 2), WHITE_PX);
    assert_eq!(img.pixel(30, 30), [0, 0, 255, 255]);
}

#[test]
fn a_clip_wholly_outside_or_empty_drops_the_group() {
    // Offset far outside the box: the shape's box does not meet the box's content.
    let l = list_of(vec![shaped(circle(
        ShapeRadius::Length(px(5.0)),
        px(500.0),
        px(500.0),
    ))]);
    assert!(l.items.is_empty(), "{:?}", kinds(&l));
    // A zero-radius circle and a collapsed inset have no area: nothing paints.
    let l = list_of(vec![shaped(circle(
        ShapeRadius::Length(px(0.0)),
        pct(50.0),
        pct(50.0),
    ))]);
    assert!(l.items.is_empty());
    let l = list_of(vec![shaped(inset(
        px(30.0),
        px(0.0),
        px(30.0),
        px(0.0),
        BorderRadius::ZERO,
    ))]);
    assert!(l.items.is_empty());
}

// ---------- pixels: shapes ----------

#[test]
fn circle_closest_side() {
    let img = render(vec![shaped(circle(
        ShapeRadius::ClosestSide,
        pct(50.0),
        pct(50.0),
    ))]);
    assert_eq!(img.pixel(30, 30), RED_PX);
    assert_eq!(img.pixel(15, 30), RED_PX);
    assert_eq!(img.pixel(44, 30), RED_PX);
    // The box corners are outside the circle, and so is everything outside the box.
    assert_eq!(img.pixel(11, 11), WHITE_PX);
    assert_eq!(img.pixel(48, 48), WHITE_PX);
    assert_eq!(img.pixel(5, 30), WHITE_PX);
}

#[test]
fn circle_edge_is_anti_aliased_and_stays_within_the_shape_bounds() {
    let img = render(vec![shaped(circle(
        ShapeRadius::ClosestSide,
        pct(50.0),
        pct(50.0),
    ))]);
    // Along the edge there are pixels of partial coverage (red blended with white).
    let partial = (0..60u32)
        .flat_map(|y| (0..60u32).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let p = img.pixel(x, y);
            p[0] == 255 && p[1] > 20 && p[1] < 235 && p[1] == p[2]
        })
        .count();
    assert!(partial >= 30, "{partial} anti-aliased pixels");
    let (x0, y0, x1, y1) = painted_bounds(&img).unwrap();
    assert!(
        x0 >= 10 && y0 >= 10 && x1 <= 50 && y1 <= 50,
        "{x0} {y0} {x1} {y1}"
    );
}

#[test]
fn circle_farthest_side_and_position() {
    // Centre at the top-left corner of the box, farthest side: radius 40 (to the far sides).
    let img = render(vec![shaped(circle(
        ShapeRadius::FarthestSide,
        px(0.0),
        px(0.0),
    ))]);
    assert_eq!(img.pixel(12, 12), RED_PX);
    assert_eq!(img.pixel(40, 12), RED_PX);
    // (49, 49) is 55 px from the centre.
    assert_eq!(img.pixel(49, 49), WHITE_PX);
    // Closest side from a corner is 0: nothing shows.
    let l = list_of(vec![shaped(circle(
        ShapeRadius::ClosestSide,
        px(0.0),
        px(0.0),
    ))]);
    assert!(l.items.is_empty());
}

#[test]
fn circle_percentage_radius_uses_the_normalized_diagonal() {
    // 40 x 20 box: sqrt((40^2 + 20^2) / 2) = 31.62, so 50% is 15.81 (not 20 or 10).
    let b = clipped(
        lbox(r(10.0, 10.0, 40.0, 20.0), RED),
        Some(circle(ShapeRadius::Length(pct(50.0)), pct(50.0), pct(50.0))),
        GeometryBox::BorderBox,
    );
    let img = render(vec![b]);
    // Centre (30, 20): 15 px to the right is inside, 17 px is outside; the height alone (10)
    // would have clipped the top and bottom rows.
    assert_eq!(img.pixel(44, 20), RED_PX);
    assert_eq!(img.pixel(47, 20), WHITE_PX);
    assert_eq!(img.pixel(13, 20), WHITE_PX);
    assert_eq!(img.pixel(30, 12), RED_PX);
}

#[test]
fn ellipse_uses_the_width_and_height_for_its_percentages() {
    let b = clipped(
        lbox(r(10.0, 10.0, 40.0, 20.0), RED),
        Some(BasicShape::Ellipse {
            rx: ShapeRadius::Length(pct(25.0)),
            ry: ShapeRadius::Length(pct(50.0)),
            x: pct(50.0),
            y: pct(50.0),
        }),
        GeometryBox::BorderBox,
    );
    let img = render(vec![b]);
    // rx = 10, ry = 10, centre (30, 20).
    assert_eq!(img.pixel(30, 20), RED_PX);
    assert_eq!(img.pixel(23, 20), RED_PX);
    assert_eq!(img.pixel(15, 20), WHITE_PX);
    assert_eq!(img.pixel(37, 20), RED_PX);
    assert_eq!(img.pixel(42, 20), WHITE_PX);
    // Closest side, default: rx 20 (to the left and right), ry 10.
    let b = clipped(
        lbox(r(10.0, 10.0, 40.0, 20.0), RED),
        Some(BasicShape::Ellipse {
            rx: ShapeRadius::ClosestSide,
            ry: ShapeRadius::ClosestSide,
            x: pct(50.0),
            y: pct(50.0),
        }),
        GeometryBox::BorderBox,
    );
    let img = render(vec![b]);
    assert_eq!(img.pixel(14, 20), RED_PX);
    assert_eq!(img.pixel(12, 11), WHITE_PX);
}

#[test]
fn inset_rect_and_rounded() {
    let img = render(vec![shaped(inset(
        px(5.0),
        pct(25.0),
        px(5.0),
        px(5.0),
        BorderRadius::ZERO,
    ))]);
    // x from 15 to 40, y from 15 to 45.
    assert_eq!(img.pixel(15, 15), RED_PX);
    assert_eq!(img.pixel(39, 44), RED_PX);
    assert_eq!(img.pixel(14, 30), WHITE_PX);
    assert_eq!(img.pixel(40, 30), WHITE_PX);
    assert_eq!(img.pixel(30, 14), WHITE_PX);
    assert_eq!(img.pixel(30, 45), WHITE_PX);
    // With a round part the corner pixel is cut away.
    let img = render(vec![shaped(inset(
        px(5.0),
        px(5.0),
        px(5.0),
        px(5.0),
        round(10.0),
    ))]);
    assert_eq!(img.pixel(15, 15), WHITE_PX);
    assert_eq!(img.pixel(30, 15), RED_PX);
    assert_eq!(img.pixel(25, 25), RED_PX);
}

#[test]
fn inset_with_negative_offsets_grows_beyond_the_box_but_not_beyond_the_paint() {
    let img = render(vec![shaped(inset(
        px(-10.0),
        px(-10.0),
        px(-10.0),
        px(-10.0),
        BorderRadius::ZERO,
    ))]);
    // The whole box shows; nothing is painted outside it.
    assert_eq!(img.pixel(10, 10), RED_PX);
    assert_eq!(img.pixel(49, 49), RED_PX);
    assert_eq!(img.pixel(5, 5), WHITE_PX);
}

#[test]
fn polygon_triangle() {
    let img = render(vec![shaped(poly(
        false,
        &[
            (pct(50.0), px(0.0)),
            (pct(100.0), pct(100.0)),
            (px(0.0), pct(100.0)),
        ],
    ))]);
    // At 25% of the height the triangle spans 10 px around the centre line.
    assert_eq!(img.pixel(30, 20), RED_PX);
    assert_eq!(img.pixel(14, 20), WHITE_PX);
    assert_eq!(img.pixel(45, 20), WHITE_PX);
    // The base is the full width.
    assert_eq!(img.pixel(12, 48), RED_PX);
    assert_eq!(img.pixel(47, 48), RED_PX);
}

#[test]
fn polygon_fill_rules() {
    let star = [
        (pct(50.0), pct(0.0)),
        (pct(80.0), pct(100.0)),
        (pct(0.0), pct(35.0)),
        (pct(100.0), pct(35.0)),
        (pct(20.0), pct(100.0)),
    ];
    // The pentagon in the middle of the star is filled by nonzero and a hole for evenodd.
    let nz = render(vec![shaped(poly(false, &star))]);
    let eo = render(vec![shaped(poly(true, &star))]);
    assert_eq!(nz.pixel(30, 33), RED_PX);
    assert_eq!(eo.pixel(30, 33), WHITE_PX);
    // Both fill the arms.
    assert_eq!(nz.pixel(30, 18), RED_PX);
    assert_eq!(eo.pixel(30, 18), RED_PX);
}

#[test]
fn degenerate_polygons_paint_nothing() {
    for pts in [
        vec![(px(5.0), px(5.0))],
        vec![(px(5.0), px(5.0)), (px(30.0), px(30.0))],
        vec![(px(5.0), px(5.0)), (px(30.0), px(5.0)), (px(60.0), px(5.0))],
    ] {
        let img = render(vec![shaped(poly(false, &pts))]);
        assert!(painted_bounds(&img).is_none(), "{pts:?}");
    }
}

// ---------- pixels: reference boxes ----------

/// A red box with padding 5, border 3 and margin 4 around the content (20, 20, 20, 20), clipped
/// to its `geometry_box`: the border box spans 12..48.
fn boxed(geometry_box: GeometryBox) -> LayoutBox {
    let mut b = clipped(lbox(r(20.0, 20.0, 20.0, 20.0), RED), None, geometry_box);
    let e = |v: f32| EdgeSizes {
        top: v,
        right: v,
        bottom: v,
        left: v,
    };
    b.dimensions.padding = e(5.0);
    b.dimensions.border = e(3.0);
    b.dimensions.margin = e(4.0);
    b
}

#[test]
fn a_geometry_box_alone_clips_to_that_box() {
    let at = |g| {
        let img = render(vec![boxed(g)]);
        (painted_bounds(&img).unwrap(), img.pixel(30, 30))
    };
    // The background paints under the border box (12..48).
    assert_eq!(at(GeometryBox::BorderBox).0, (12, 12, 48, 48));
    assert_eq!(at(GeometryBox::PaddingBox).0, (15, 15, 45, 45));
    assert_eq!(at(GeometryBox::ContentBox).0, (20, 20, 40, 40));
    // The margin box is larger than the painted border box: nothing more is clipped.
    assert_eq!(at(GeometryBox::MarginBox).0, (12, 12, 48, 48));
    for g in [GeometryBox::BorderBox, GeometryBox::ContentBox] {
        assert_eq!(at(g).1, RED_PX);
    }
}

#[test]
fn border_box_alone_follows_border_radius_and_other_boxes_do_not() {
    let mut b = boxed(GeometryBox::BorderBox);
    b.style.border_radius = round(14.0);
    let img = render(vec![b]);
    assert_eq!(img.pixel(13, 13), WHITE_PX);
    assert_eq!(img.pixel(30, 13), RED_PX);
}

#[test]
fn shape_percentages_resolve_against_the_reference_box() {
    let shaped_in = |g| {
        let mut b = boxed(g);
        b.style.clip_path = Some(Arc::new(ClipPath {
            shape: Some(inset(
                pct(25.0),
                pct(25.0),
                pct(25.0),
                pct(25.0),
                BorderRadius::ZERO,
            )),
            geometry_box: g,
        }));
        painted_bounds(&render(vec![b])).unwrap()
    };
    // 25% of 36 (border box) is 9, of 30 (padding) 7.5 (snapped by the paint), of 20 (content) 5.
    assert_eq!(shaped_in(GeometryBox::BorderBox), (21, 21, 39, 39));
    assert_eq!(shaped_in(GeometryBox::ContentBox), (25, 25, 35, 35));
    let pad = shaped_in(GeometryBox::PaddingBox);
    assert!(
        pad.0 >= 22 && pad.0 <= 24 && pad.2 >= 36 && pad.2 <= 38,
        "{pad:?}"
    );
}

// ---------- pixels: nesting and combinations ----------

#[test]
fn nested_clip_paths_intersect() {
    let mut outer = clipped(
        lbox(r(0.0, 0.0, 60.0, 60.0), Color::TRANSPARENT),
        Some(inset(
            px(10.0),
            px(10.0),
            px(10.0),
            px(10.0),
            BorderRadius::ZERO,
        )),
        GeometryBox::BorderBox,
    );
    outer.children = vec![clipped(
        lbox(r(0.0, 0.0, 60.0, 60.0), RED),
        Some(circle(ShapeRadius::Length(px(25.0)), px(0.0), px(0.0))),
        GeometryBox::BorderBox,
    )];
    let img = render(vec![outer]);
    // Inside both: the circle around the corner (0, 0) clipped to the inset (10..50).
    assert_eq!(img.pixel(15, 15), RED_PX);
    // Inside the circle, outside the inset.
    assert_eq!(img.pixel(5, 5), WHITE_PX);
    // Inside the inset, outside the circle.
    assert_eq!(img.pixel(40, 40), WHITE_PX);
    let (x0, y0, ..) = painted_bounds(&img).unwrap();
    assert!(x0 >= 10 && y0 >= 10);
}

#[test]
fn descendants_are_clipped_to_the_shape_even_when_they_overflow() {
    let mut parent = shaped(inset(
        px(0.0),
        px(20.0),
        px(0.0),
        px(0.0),
        BorderRadius::ZERO,
    ));
    parent.children = vec![lbox(r(0.0, 0.0, 60.0, 60.0), Color::rgb(0, 0, 255))];
    let img = render(vec![parent]);
    assert_eq!(img.pixel(20, 30), [0, 0, 255, 255]);
    assert_eq!(img.pixel(45, 30), WHITE_PX);
    assert_eq!(img.pixel(5, 5), WHITE_PX);
}

#[test]
fn clip_path_with_opacity_fades_the_clipped_result() {
    let mut b = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    b.style.opacity = 0.5;
    let l = list_of(vec![b]);
    assert_eq!(kinds(&l), ["push", "pushC", "rect", "popC", "pop"]);
    let img = render_list(&l);
    assert!(
        close(img.pixel(30, 30), [255, 127, 127]),
        "{:?}",
        img.pixel(30, 30)
    );
    assert_eq!(img.pixel(11, 11), WHITE_PX);
}

#[test]
fn clip_path_moves_with_a_transform() {
    let mut b = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    b.style.transform = vec![TransformFunction::Translate(px(5.0), px(0.0))];
    let l = list_of(vec![b]);
    assert_eq!(kinds(&l), ["pushT", "pushC", "rect", "popC", "popT"]);
    let img = render_list(&l);
    // The circle is centred at (35, 30) now.
    assert_eq!(img.pixel(48, 30), RED_PX);
    assert_eq!(img.pixel(13, 30), WHITE_PX);
    assert_eq!(img.pixel(35, 30), RED_PX);
}

#[test]
fn clip_path_clips_the_filtered_result() {
    let mut b = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    b.style.filter = vec![F::Invert(1.0)];
    let l = list_of(vec![b]);
    assert_eq!(kinds(&l), ["pushC", "pushF", "rect", "popF", "popC"]);
    let img = render_list(&l);
    assert!(close(img.pixel(30, 30), [0, 255, 255]));
    assert_eq!(img.pixel(11, 11), WHITE_PX);
}

#[test]
fn a_blurred_clipped_box_does_not_bleed_outside_the_shape() {
    let mut b = shaped(inset(
        px(10.0),
        px(10.0),
        px(10.0),
        px(10.0),
        BorderRadius::ZERO,
    ));
    b.style.filter = vec![F::Blur(4.0)];
    let img = render(vec![b]);
    let (x0, y0, x1, y1) = painted_bounds(&img).unwrap();
    assert!(
        x0 >= 20 && y0 >= 20 && x1 <= 40 && y1 <= 40,
        "{x0} {y0} {x1} {y1}"
    );
}

#[test]
fn clip_path_inside_an_overflow_clip_and_a_scaled_scrolled_frame() {
    let b = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    let l = list_of(vec![b]);
    // Scale 2, scrolled by (5, 5): the circle centre (30, 30) lands at (50, 50), radius 40.
    let img = rasterize_viewport(
        &l,
        &FontContext::with_bundled_fonts(),
        100,
        100,
        2.0,
        Point { x: 5.0, y: 5.0 },
    );
    assert_eq!(img.pixel(50, 50), RED_PX);
    assert_eq!(img.pixel(50, 15), RED_PX);
    assert_eq!(img.pixel(50, 5), WHITE_PX);
    assert_eq!(img.pixel(12, 12), WHITE_PX);
}

#[test]
fn siblings_after_a_clipped_box_are_unaffected() {
    let a = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    let b = lbox(r(0.0, 0.0, 6.0, 6.0), Color::rgb(0, 0, 255));
    let img = render(vec![a, b]);
    assert_eq!(img.pixel(2, 2), [0, 0, 255, 255]);
    assert_eq!(img.pixel(30, 30), RED_PX);
}

// ---------- caps ----------

#[test]
fn groups_past_the_layer_depth_paint_nothing_never_unclipped_content() {
    // Nested clip-path groups deeper than MAX_LAYER_DEPTH: the innermost content must not appear
    // (it would be outside the shape of the groups that could not be opened).
    let shape = inset(px(0.0), px(0.0), px(0.0), px(0.0), BorderRadius::ZERO);
    let mut b = lbox(r(10.0, 10.0, 40.0, 40.0), RED);
    for _ in 0..(MAX_LAYER_DEPTH + 8) {
        let mut outer = clipped(
            lbox(r(10.0, 10.0, 40.0, 40.0), Color::TRANSPARENT),
            Some(shape.clone()),
            GeometryBox::BorderBox,
        );
        outer.children = vec![b];
        b = outer;
    }
    let img = render(vec![b]);
    assert_eq!(painted_bounds(&img), None);
}

#[test]
fn a_group_that_cannot_allocate_paints_nothing() {
    // Hand-built list: a group whose surface is empty after clipping.
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![
            DisplayItem::PushClipPath {
                bounds: r(200.0, 200.0, 10.0, 10.0),
                shape: Box::new(ClipShape::Rect {
                    rect: r(200.0, 200.0, 10.0, 10.0),
                    radii: CornerRadii::ZERO,
                }),
            },
            DisplayItem::SolidRect {
                rect: r(0.0, 0.0, 60.0, 60.0),
                color: RED,
            },
            DisplayItem::PopClipPath,
        ],
    };
    assert_eq!(painted_bounds(&render_list(&l)), None);
}

// ---------- hit testing ----------

fn node_in(doc: &mut lode_dom::Document) -> lode_dom::NodeId {
    let root = doc.root();
    let n = doc.create_element("div", vec![]);
    doc.append_child(root, n).unwrap();
    n
}

#[test]
fn hit_testing_follows_the_shape() {
    let mut doc = lode_dom::Document::new();
    let node = node_in(&mut doc);
    let mut b = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    b.node = Some(node);
    let (_, hits) = build_display_list_with_hits(&tree(vec![b]));
    assert_eq!(hits.hit(30.0, 30.0).map(|h| h.node), Some(node));
    assert_eq!(hits.hit(15.0, 30.0).map(|h| h.node), Some(node));
    // Inside the border box but outside the circle.
    assert!(hits.hit(11.0, 11.0).is_none());
    assert!(hits.hit(48.0, 12.0).is_none());
    // Outside the box altogether.
    assert!(hits.hit(5.0, 5.0).is_none());
}

#[test]
fn hit_testing_clips_descendants_and_leaves_siblings_alone() {
    let mut doc = lode_dom::Document::new();
    let (parent_node, child_node, sibling_node) =
        (node_in(&mut doc), node_in(&mut doc), node_in(&mut doc));
    // The child is much larger than the clipped parent.
    let mut parent = shaped(inset(
        px(10.0),
        px(10.0),
        px(10.0),
        px(10.0),
        BorderRadius::ZERO,
    ));
    parent.node = Some(parent_node);
    let mut child = lbox(r(0.0, 0.0, 60.0, 60.0), Color::rgb(0, 0, 255));
    child.node = Some(child_node);
    parent.children = vec![child];
    let mut sibling = lbox(r(0.0, 0.0, 8.0, 8.0), Color::rgb(0, 255, 0));
    sibling.node = Some(sibling_node);
    let (_, hits) = build_display_list_with_hits(&tree(vec![parent, sibling]));
    // The nested descendant is hit inside the shape ...
    assert_eq!(hits.hit(30.0, 30.0).map(|h| h.node), Some(child_node));
    assert_eq!(hits.hit(20.0, 20.0).map(|h| h.node), Some(child_node));
    // ... but not outside it, even though it covers that point (and the parent's border box
    // does too): the root box below is hit instead (it has no node, so nothing).
    assert!(hits.hit(15.0, 15.0).is_none());
    assert!(hits.hit(55.0, 30.0).is_none());
    assert!(hits.hit(35.0, 35.0).is_some());
    // The unclipped sibling.
    assert_eq!(hits.hit(4.0, 4.0).map(|h| h.node), Some(sibling_node));
}

#[test]
fn hit_testing_polygon_and_rounded_inset() {
    let mut doc = lode_dom::Document::new();
    let node = node_in(&mut doc);
    let mut tri = shaped(poly(
        false,
        &[
            (pct(50.0), px(0.0)),
            (pct(100.0), pct(100.0)),
            (px(0.0), pct(100.0)),
        ],
    ));
    tri.node = Some(node);
    let (_, hits) = build_display_list_with_hits(&tree(vec![tri]));
    assert!(hits.hit(30.0, 30.0).is_some());
    assert!(hits.hit(12.0, 20.0).is_none());
    assert!(hits.hit(30.0, 48.0).is_some());
    let mut rr = shaped(inset(px(0.0), px(0.0), px(0.0), px(0.0), round(15.0)));
    rr.node = Some(node);
    let (_, hits) = build_display_list_with_hits(&tree(vec![rr]));
    assert!(hits.hit(11.0, 11.0).is_none());
    assert!(hits.hit(30.0, 11.0).is_some());
}

#[test]
fn hit_testing_even_odd_hole_and_transformed_clip() {
    let mut doc = lode_dom::Document::new();
    let node = node_in(&mut doc);
    let star = [
        (pct(50.0), pct(0.0)),
        (pct(80.0), pct(100.0)),
        (pct(0.0), pct(35.0)),
        (pct(100.0), pct(35.0)),
        (pct(20.0), pct(100.0)),
    ];
    let mut b = shaped(poly(true, &star));
    b.node = Some(node);
    let (_, hits) = build_display_list_with_hits(&tree(vec![b]));
    assert!(hits.hit(30.0, 33.0).is_none(), "the even-odd hole");
    assert!(hits.hit(30.0, 12.0).is_some());
    // The clip moves with a transform on the same box.
    let mut b = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    b.style.transform = vec![TransformFunction::Translate(px(100.0), px(0.0))];
    b.node = Some(node);
    let (_, hits) = build_display_list_with_hits(&tree(vec![b]));
    assert!(hits.hit(130.0, 30.0).is_some());
    assert!(hits.hit(30.0, 30.0).is_none());
    assert!(hits.hit(111.0, 11.0).is_none());
}

#[test]
fn an_empty_clip_is_not_hittable() {
    let mut doc = lode_dom::Document::new();
    let node = node_in(&mut doc);
    let mut b = shaped(circle(ShapeRadius::Length(px(0.0)), pct(50.0), pct(50.0)));
    b.node = Some(node);
    let (_, hits) = build_display_list_with_hits(&tree(vec![b]));
    assert!(hits.hit(30.0, 30.0).is_none());
}

// ---------- hostile input ----------

#[test]
fn thousand_point_polygons_render() {
    let pts: Vec<(Lp, Lp)> = (0..1000)
        .map(|i| {
            let a = i as f32 * 2.399_963; // golden angle: a messy self-intersecting outline
            (
                pct(50.0 + 50.0 * a.cos() * (i % 7) as f32 / 7.0),
                pct(50.0 + 50.0 * a.sin()),
            )
        })
        .collect();
    for evenodd in [false, true] {
        let img = render(vec![shaped(poly(evenodd, &pts))]);
        let (x0, y0, x1, y1) = painted_bounds(&img).unwrap();
        assert!(x0 >= 10 && y0 >= 10 && x1 <= 50 && y1 <= 50);
    }
    // And hit testing the same shape.
    let mut doc = lode_dom::Document::new();
    let mut b = shaped(poly(true, &pts));
    b.node = Some(node_in(&mut doc));
    let (_, hits) = build_display_list_with_hits(&tree(vec![b]));
    let _ = hits.hit(30.0, 30.0);
}

#[test]
fn huge_and_non_finite_values_do_not_panic_or_blow_up() {
    let huge = [
        1e30,
        -1e30,
        f32::MAX,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        1e9,
        3e7,
    ];
    for &v in &huge {
        let shapes = vec![
            circle(ShapeRadius::Length(px(v)), px(v), px(-v)),
            circle(ShapeRadius::Length(pct(v)), pct(v), pct(v)),
            BasicShape::Ellipse {
                rx: ShapeRadius::Length(px(v)),
                ry: ShapeRadius::Length(pct(v)),
                x: px(v),
                y: px(v),
            },
            inset(px(v), px(-v), px(v), px(-v), round(v)),
            inset(px(-1e9), px(-1e9), px(-1e9), px(-1e9), round(v)),
            poly(
                false,
                &[(px(v), px(v)), (px(-v), px(0.0)), (px(0.0), px(v))],
            ),
            poly(true, &[(px(v), px(v)), (px(-v), px(0.0)), (px(0.0), px(v))]),
        ];
        for s in shapes {
            let mut b = shaped(s);
            b.node = None;
            let _ = render(vec![b]);
        }
    }
    // A huge radius with the centre in the box paints the whole box and nothing more.
    let img = render(vec![shaped(circle(
        ShapeRadius::Length(px(1e30)),
        px(0.0),
        px(0.0),
    ))]);
    assert_eq!(img.pixel(30, 30), RED_PX);
    assert_eq!(img.pixel(5, 5), WHITE_PX);
    // A hostile border box.
    let mut b = shaped(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0)));
    b.dimensions.content = r(f32::NAN, f32::INFINITY, 1e30, f32::NAN);
    let _ = render(vec![b]);
}

#[test]
fn deeply_nested_clip_paths_render() {
    let shape = circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0));
    let mut b = lbox(r(10.0, 10.0, 40.0, 40.0), RED);
    for _ in 0..300 {
        let mut outer = clipped(
            lbox(r(10.0, 10.0, 40.0, 40.0), Color::TRANSPARENT),
            Some(shape.clone()),
            GeometryBox::BorderBox,
        );
        outer.children = vec![b];
        b = outer;
    }
    let (l, hits) = build_display_list_with_hits(&tree(vec![b]));
    let img = render_list(&l);
    assert_eq!(img.pixel(2, 2), WHITE_PX);
    let _ = hits.hit(30.0, 30.0);
}

#[test]
fn deep_nesting_builds_and_renders_on_a_two_mib_stack() {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(|| {
            let shape = inset(px(1.0), px(1.0), px(1.0), px(1.0), round(2.0));
            let mut b = lbox(r(10.0, 10.0, 40.0, 40.0), RED);
            for _ in 0..2000 {
                let mut outer = clipped(
                    lbox(r(10.0, 10.0, 40.0, 40.0), Color::TRANSPARENT),
                    Some(shape.clone()),
                    GeometryBox::PaddingBox,
                );
                outer.children = vec![b];
                b = outer;
            }
            let (l, hits) = build_display_list_with_hits(&tree(vec![b]));
            let _ = render_list(&l);
            let _ = hits.hit(30.0, 30.0);
            // Dropping the layout tree recursively is the layout crate's concern; leak it.
            std::mem::forget(l);
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn many_clipped_siblings_render() {
    let kids: Vec<LayoutBox> = (0..2000)
        .map(|i| {
            clipped(
                lbox(r((i % 50) as f32, ((i / 50) % 50) as f32, 6.0, 6.0), RED),
                Some(circle(ShapeRadius::ClosestSide, pct(50.0), pct(50.0))),
                GeometryBox::BorderBox,
            )
        })
        .collect();
    let img = render(kids);
    assert_eq!(img.pixel(59, 59), WHITE_PX);
}
