//! Tests for the CSS `filter` property: display list structure, culling and pixels.

use super::*;
use lode_css::{ComputedStyle, FilterFunction as F, Overflow, Position};
use lode_layout::{BoxKind, Dimensions, LayoutBox, LayoutTree, Size};
use lode_text::FontContext;

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);
const BLACK: Color = Color::rgb(0, 0, 0);
const WHITE_PX: [u8; 4] = [255, 255, 255, 255];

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

fn filtered(mut b: LayoutBox, f: Vec<F>) -> LayoutBox {
    b.style.filter = f;
    b
}

fn tree(children: Vec<LayoutBox>, w: f32, h: f32) -> LayoutTree {
    let mut root = lbox(r(0.0, 0.0, w, h), Color::TRANSPARENT);
    root.children = children;
    LayoutTree {
        root: Some(root),
        viewport: Size {
            width: w,
            height: h,
        },
        document_height: h,
        canvas_background: Color::WHITE,
    }
}

fn list_of(children: Vec<LayoutBox>, size: u32) -> DisplayList {
    build_display_list(&tree(children, size as f32, size as f32))
}

fn render(l: &DisplayList, size: u32) -> Image {
    rasterize(l, &FontContext::with_bundled_fonts(), size, size, 1.0)
}

/// The colour at (30, 30) of a 60 x 60 canvas with a `bg` box over (10, 10, 40, 40) under `f`.
fn through(bg: Color, f: Vec<F>) -> [u8; 4] {
    let l = list_of(vec![filtered(lbox(r(10.0, 10.0, 40.0, 40.0), bg), f)], 60);
    render(&l, 60).pixel(30, 30)
}

fn close(got: [u8; 4], want: [u8; 3]) -> bool {
    got[3] == 255
        && got[..3]
            .iter()
            .zip(want)
            .all(|(g, w)| (i32::from(*g) - i32::from(w)).abs() <= 2)
}

fn kinds(l: &DisplayList) -> Vec<&'static str> {
    l.items
        .iter()
        .map(|i| match i {
            DisplayItem::SolidRect { color, .. } if *color == RED => "red",
            DisplayItem::SolidRect { color, .. } if *color == BLUE => "blue",
            DisplayItem::SolidRect { .. } => "rect",
            DisplayItem::PushLayer { .. } => "push",
            DisplayItem::PopLayer => "pop",
            DisplayItem::PushTransform { .. } => "pushT",
            DisplayItem::PopTransform => "popT",
            DisplayItem::PushFilter { .. } => "pushF",
            DisplayItem::PopFilter => "popF",
            DisplayItem::PushClip { .. } => "clip",
            DisplayItem::PopClip => "unclip",
            _ => "?",
        })
        .collect()
}

// ---------- display list ----------

#[test]
fn a_filtered_box_is_a_group_with_grown_bounds() {
    let l = list_of(
        vec![filtered(
            lbox(r(20.0, 20.0, 10.0, 10.0), RED),
            vec![F::Blur(2.0)],
        )],
        100,
    );
    assert_eq!(kinds(&l), ["pushF", "red", "popF"]);
    let DisplayItem::PushFilter { bounds, filters } = &l.items[0] else {
        panic!()
    };
    assert_eq!(filters, &vec![F::Blur(2.0)]);
    // 3 * 2 + 4 on every side.
    assert_eq!(*bounds, r(10.0, 10.0, 30.0, 30.0));
}

#[test]
fn drop_shadow_grows_the_bounds_towards_its_offset() {
    let f = vec![F::DropShadow {
        offset_x: 10.0,
        offset_y: -6.0,
        blur: 0.0,
        color: None,
    }];
    let b = filter_bounds(r(20.0, 20.0, 10.0, 10.0), &f);
    assert_eq!(b, r(20.0, 14.0, 20.0, 16.0));
}

#[test]
fn none_and_empty_filters_make_no_group() {
    let l = list_of(vec![lbox(r(0.0, 0.0, 10.0, 10.0), RED)], 20);
    assert_eq!(kinds(&l), ["red"]);
    // A filtered box with nothing to paint adds nothing.
    let l = list_of(
        vec![filtered(
            lbox(r(0.0, 0.0, 10.0, 10.0), Color::TRANSPARENT),
            vec![F::Blur(3.0)],
        )],
        20,
    );
    assert!(l.items.is_empty());
}

#[test]
fn a_filtered_box_is_a_stacking_context() {
    assert!(!is_stacking_context(&lbox(r(0.0, 0.0, 1.0, 1.0), RED)));
    assert!(is_stacking_context(&filtered(
        lbox(r(0.0, 0.0, 1.0, 1.0), RED),
        vec![F::Grayscale(1.0)]
    )));
}

#[test]
fn a_filtered_box_contains_its_negative_z_children() {
    let mut child = lbox(r(0.0, 0.0, 10.0, 10.0), BLUE);
    child.style.position = Position::Relative;
    child.style.z_index = Some(-1);
    let mut parent = lbox(r(0.0, 0.0, 20.0, 20.0), RED);
    parent.children = vec![child.clone()];
    // Without a filter the child escapes behind the parent's background.
    let l = list_of(vec![parent.clone()], 40);
    assert_eq!(kinds(&l), ["blue", "red"]);
    // With one, the child stays inside the group, above the parent's own background.
    let l = list_of(vec![filtered(parent, vec![F::Grayscale(1.0)])], 40);
    assert_eq!(kinds(&l), ["pushF", "red", "blue", "popF"]);
    // The child is not hidden behind the box, and the filter reaches it.
    let img = render(&l, 40);
    assert!(close(img.pixel(5, 5), [18, 18, 18]));
}

#[test]
fn opacity_wraps_the_transform_which_wraps_the_filter() {
    use lode_css::TransformFunction as TF;
    let mut b = filtered(lbox(r(10.0, 10.0, 10.0, 10.0), RED), vec![F::Invert(1.0)]);
    b.style.opacity = 0.5;
    b.style.transform = vec![TF::Translate(
        lode_css::LengthPercentage::Px(5.0),
        lode_css::LengthPercentage::Px(0.0),
    )];
    let l = list_of(vec![b], 60);
    assert_eq!(
        kinds(&l),
        ["push", "pushT", "pushF", "red", "popF", "popT", "pop"]
    );
}

#[test]
fn clips_outside_a_group_apply_to_its_grown_bounds() {
    let mut clip = lbox(r(0.0, 0.0, 30.0, 30.0), Color::TRANSPARENT);
    clip.style.overflow_x = Overflow::Hidden;
    clip.style.overflow_y = Overflow::Hidden;
    clip.children = vec![filtered(
        lbox(r(20.0, 20.0, 40.0, 40.0), RED),
        vec![F::Blur(5.0)],
    )];
    let l = list_of(vec![clip], 80);
    assert_eq!(kinds(&l), ["clip", "pushF", "red", "popF", "unclip"]);
    let DisplayItem::PushFilter { bounds, .. } = &l.items[1] else {
        panic!()
    };
    // The content is not cut by the clip (it can blur in from outside) ...
    assert_eq!(*bounds, r(1.0, 1.0, 78.0, 78.0));
    // ... but the picture is.
    let img = render(&l, 80);
    assert_eq!(img.pixel(40, 40), WHITE_PX);
    assert_eq!(img.pixel(70, 70), WHITE_PX);
    assert_ne!(img.pixel(28, 28), WHITE_PX);
}

#[test]
fn a_filtered_box_wholly_outside_a_clip_is_removed() {
    let mut clip = lbox(r(0.0, 0.0, 10.0, 10.0), Color::TRANSPARENT);
    clip.style.overflow_x = Overflow::Hidden;
    clip.style.overflow_y = Overflow::Hidden;
    clip.children = vec![filtered(
        lbox(r(50.0, 50.0, 10.0, 10.0), RED),
        vec![F::Blur(1.0)],
    )];
    let l = list_of(vec![clip], 80);
    assert!(!kinds(&l).contains(&"pushF"), "{:?}", kinds(&l));
}

#[test]
fn growth_counts_only_the_filters_that_are_applied() {
    let eight = vec![F::Blur(1.0); MAX_FILTER_BLURS];
    let nine = vec![F::Blur(1.0); MAX_FILTER_BLURS + 1];
    assert_eq!(filter_growth(&eight), filter_growth(&nine));
    assert_eq!(
        filter_growth(&[F::Brightness(2.0), F::HueRotate(10.0)]),
        [0.0; 4]
    );
}

// ---------- pixels: one per function ----------

#[test]
fn grayscale_uses_the_spec_matrix() {
    assert!(close(through(RED, vec![F::Grayscale(1.0)]), [54, 54, 54]));
    assert!(close(
        through(Color::rgb(0, 255, 0), vec![F::Grayscale(1.0)]),
        [182, 182, 182]
    ));
    assert!(close(through(BLUE, vec![F::Grayscale(1.0)]), [18, 18, 18]));
    // Half way between the colour and its grey.
    assert!(close(through(RED, vec![F::Grayscale(0.5)]), [155, 27, 27]));
    assert!(close(through(RED, vec![F::Grayscale(0.0)]), [255, 0, 0]));
}

#[test]
fn sepia_uses_the_spec_matrix() {
    assert!(close(through(RED, vec![F::Sepia(1.0)]), [100, 89, 69]));
    assert!(close(through(RED, vec![F::Sepia(0.0)]), [255, 0, 0]));
}

#[test]
fn saturate_scales_the_distance_from_grey() {
    assert!(close(through(RED, vec![F::Saturate(0.0)]), [54, 54, 54]));
    assert!(close(through(RED, vec![F::Saturate(1.0)]), [255, 0, 0]));
    // Over-saturation clamps.
    let c = through(RED, vec![F::Saturate(3.0)]);
    assert!(close(c, [255, 0, 0]));
}

#[test]
fn hue_rotate_turns_the_hue() {
    assert!(close(
        through(RED, vec![F::HueRotate(180.0)]),
        [0, 109, 109]
    ));
    assert!(close(through(RED, vec![F::HueRotate(0.0)]), [255, 0, 0]));
    assert!(close(through(RED, vec![F::HueRotate(360.0)]), [255, 0, 0]));
    // Grey does not change.
    let grey = Color::rgb(100, 100, 100);
    assert!(close(
        through(grey, vec![F::HueRotate(77.0)]),
        [100, 100, 100]
    ));
}

#[test]
fn invert_flips_the_channels() {
    assert!(close(through(RED, vec![F::Invert(1.0)]), [0, 255, 255]));
    assert!(close(through(RED, vec![F::Invert(0.0)]), [255, 0, 0]));
    // At one half every colour becomes mid grey.
    assert!(close(through(RED, vec![F::Invert(0.5)]), [128, 128, 128]));
}

#[test]
fn brightness_scales_the_channels() {
    assert!(close(through(RED, vec![F::Brightness(0.5)]), [128, 0, 0]));
    assert!(close(through(RED, vec![F::Brightness(0.0)]), [0, 0, 0]));
    assert!(close(
        through(Color::rgb(100, 50, 0), vec![F::Brightness(2.0)]),
        [200, 100, 0]
    ));
}

#[test]
fn contrast_pivots_around_mid_grey() {
    assert!(close(through(RED, vec![F::Contrast(0.5)]), [191, 64, 64]));
    assert!(close(through(RED, vec![F::Contrast(0.0)]), [128, 128, 128]));
    assert!(close(through(RED, vec![F::Contrast(1.0)]), [255, 0, 0]));
}

#[test]
fn opacity_fades_the_box_over_the_backdrop() {
    assert!(close(through(RED, vec![F::Opacity(0.5)]), [255, 128, 128]));
    assert!(close(through(RED, vec![F::Opacity(0.0)]), [255, 255, 255]));
    assert!(close(through(RED, vec![F::Opacity(1.0)]), [255, 0, 0]));
}

#[test]
fn a_chain_applies_left_to_right() {
    assert!(close(
        through(RED, vec![F::Brightness(0.5), F::Invert(1.0)]),
        [127, 255, 255]
    ));
    assert!(close(
        through(RED, vec![F::Invert(1.0), F::Brightness(0.5)]),
        [0, 128, 128]
    ));
    assert!(close(
        through(RED, vec![F::Grayscale(1.0), F::Invert(1.0)]),
        [201, 201, 201]
    ));
}

#[test]
fn colour_functions_leave_transparent_pixels_alone() {
    let l = list_of(
        vec![filtered(
            lbox(r(10.0, 10.0, 10.0, 10.0), BLACK),
            vec![F::Invert(1.0), F::Brightness(5.0)],
        )],
        40,
    );
    let img = render(&l, 40);
    assert_eq!(img.pixel(30, 30), WHITE_PX);
    assert!(close(img.pixel(15, 15), [255, 255, 255]));
}

#[test]
fn blur_spreads_ink_and_softens_edges() {
    let l = list_of(
        vec![filtered(
            lbox(r(20.0, 20.0, 40.0, 40.0), BLACK),
            vec![F::Blur(4.0)],
        )],
        80,
    );
    let img = render(&l, 80);
    // Ink outside the box, fading with distance.
    let near = img.pixel(17, 40)[0];
    let far = img.pixel(10, 40)[0];
    assert!(near < 250, "{near}");
    assert!(far > near, "{far} {near}");
    assert_eq!(img.pixel(2, 40), WHITE_PX);
    // A soft edge: half ink on the box's edge, the middle still solid.
    let edge = img.pixel(20, 40)[0];
    assert!((100..=155).contains(&edge), "{edge}");
    assert!(img.pixel(40, 40)[0] < 10);
    // And inside the box the colour has lightened near the edge.
    assert!(img.pixel(23, 40)[0] > img.pixel(40, 40)[0]);
}

#[test]
fn blur_zero_changes_nothing() {
    assert!(close(through(RED, vec![F::Blur(0.0)]), [255, 0, 0]));
}

#[test]
fn blur_works_at_device_scale() {
    let l = list_of(
        vec![filtered(
            lbox(r(10.0, 10.0, 20.0, 20.0), BLACK),
            vec![F::Blur(3.0)],
        )],
        50,
    );
    let img = rasterize(&l, &FontContext::with_bundled_fonts(), 100, 100, 2.0);
    // 2 css px = 4 device px left of the box.
    assert!(img.pixel(16, 40)[0] < 250);
    assert_eq!(img.pixel(2, 40), WHITE_PX);
}

#[test]
fn drop_shadow_is_an_offset_tinted_copy_below_the_box() {
    let f = vec![F::DropShadow {
        offset_x: 10.0,
        offset_y: 10.0,
        blur: 0.0,
        color: Some(RED),
    }];
    let l = list_of(vec![filtered(lbox(r(10.0, 10.0, 10.0, 10.0), BLUE), f)], 60);
    let img = render(&l, 60);
    // The box itself, the visible part of the shadow, and the empty rest.
    assert_eq!(img.pixel(12, 12), [0, 0, 255, 255]);
    assert_eq!(img.pixel(25, 25), [255, 0, 0, 255]);
    assert_eq!(img.pixel(15, 25), WHITE_PX);
    assert_eq!(img.pixel(35, 35), WHITE_PX);
    assert_eq!(img.pixel(5, 25), WHITE_PX);
    // The shadow is hidden behind the box where they overlap: (15, 15) is the box.
    assert_eq!(img.pixel(15, 15), [0, 0, 255, 255]);
}

#[test]
fn drop_shadow_blur_and_alpha() {
    let f = vec![F::DropShadow {
        offset_x: 0.0,
        offset_y: 0.0,
        blur: 4.0,
        color: Some(Color {
            r: 0,
            g: 0,
            b: 0,
            a: 128,
        }),
    }];
    let l = list_of(vec![filtered(lbox(r(20.0, 20.0, 20.0, 20.0), BLUE), f)], 60);
    let img = render(&l, 60);
    assert_eq!(img.pixel(30, 30), [0, 0, 255, 255]);
    let near = img.pixel(17, 30);
    assert!(near[0] < 255 && near[0] > 100, "{near:?}");
    // The tint is half transparent at most.
    assert!(near[0] >= 127, "{near:?}");
    assert_eq!(img.pixel(3, 30), WHITE_PX);
}

#[test]
fn drop_shadow_without_a_colour_is_black() {
    let f = vec![F::DropShadow {
        offset_x: 6.0,
        offset_y: 0.0,
        blur: 0.0,
        color: None,
    }];
    let l = list_of(vec![filtered(lbox(r(10.0, 10.0, 10.0, 10.0), RED), f)], 40);
    assert_eq!(render(&l, 40).pixel(22, 15), [0, 0, 0, 255]);
}

#[test]
fn drop_shadow_follows_the_alpha_of_the_filtered_chain() {
    // `opacity(0.5)` first: the shadow is cast by half-transparent ink.
    let f = vec![
        F::Opacity(0.5),
        F::DropShadow {
            offset_x: 20.0,
            offset_y: 0.0,
            blur: 0.0,
            color: Some(BLACK),
        },
    ];
    let l = list_of(vec![filtered(lbox(r(5.0, 5.0, 10.0, 10.0), RED), f)], 40);
    let img = render(&l, 40);
    assert!(close(img.pixel(10, 10), [255, 128, 128]));
    assert!(close(img.pixel(30, 10), [127, 127, 127]));
}

#[test]
fn a_filter_inside_a_transform_is_rotated_with_the_box() {
    use lode_css::TransformFunction as TF;
    let mut b = filtered(
        lbox(r(20.0, 20.0, 20.0, 20.0), BLACK),
        vec![F::DropShadow {
            offset_x: 10.0,
            offset_y: 0.0,
            blur: 0.0,
            color: Some(RED),
        }],
    );
    b.style.transform = vec![TF::Rotate(90.0)];
    let l = list_of(vec![b], 80);
    let img = render(&l, 80);
    // Rotated 90 degrees about (30, 30), "right" of the box becomes "below" it.
    assert_eq!(img.pixel(30, 30), [0, 0, 0, 255]);
    assert_eq!(img.pixel(30, 45), [255, 0, 0, 255]);
    assert_eq!(img.pixel(45, 30), WHITE_PX);
}

// ---------- culling ----------

fn indexed(l: &DisplayList, w: u32, h: u32, scroll: f32) -> (Image, Image) {
    let fonts = FontContext::with_bundled_fonts();
    let index = DisplayIndex::build(l);
    let pt = Point { x: 0.0, y: scroll };
    (
        rasterize_viewport(l, &fonts, w, h, 1.0, pt),
        rasterize_viewport_indexed(l, &index, &fonts, w, h, 1.0, pt),
    )
}

#[test]
fn a_blurred_box_just_below_the_view_still_blurs_into_it() {
    let l = list_of(
        vec![filtered(
            lbox(r(10.0, 108.0, 40.0, 30.0), BLACK),
            vec![F::Blur(4.0)],
        )],
        200,
    );
    let (plain, fast) = indexed(&l, 100, 100, 0.0);
    // The box starts 8px below the view, its blur reaches up into it.
    assert!(plain.pixel(30, 99)[0] < 255, "{:?}", plain.pixel(30, 99));
    assert_eq!(plain, fast);
}

#[test]
fn a_blurred_box_just_above_the_view_still_blurs_into_it() {
    let l = list_of(
        vec![filtered(
            lbox(r(10.0, 0.0, 40.0, 92.0), BLACK),
            vec![F::Blur(4.0)],
        )],
        200,
    );
    let (plain, fast) = indexed(&l, 100, 100, 100.0);
    assert!(plain.pixel(30, 0)[0] < 255, "{:?}", plain.pixel(30, 0));
    assert_eq!(plain, fast);
}

#[test]
fn a_partly_visible_blurred_box_matches_the_unclipped_picture() {
    // The same box and filter, drawn in a tall viewport and in a short one scrolled to it.
    let b = || {
        filtered(
            lbox(r(10.0, 60.0, 40.0, 80.0), BLACK),
            vec![F::Blur(5.0), F::Invert(1.0), F::Invert(1.0)],
        )
    };
    let l = list_of(vec![b()], 200);
    let fonts = FontContext::with_bundled_fonts();
    let full = rasterize_viewport(&l, &fonts, 100, 200, 1.0, Point { x: 0.0, y: 0.0 });
    let part = rasterize_viewport(&l, &fonts, 100, 100, 1.0, Point { x: 0.0, y: 100.0 });
    for y in 0..100u32 {
        for x in 0..100 {
            assert_eq!(part.pixel(x, y), full.pixel(x, y + 100), "{x},{y}");
        }
    }
    let (plain, fast) = indexed(&l, 100, 100, 100.0);
    assert_eq!(plain, fast);
}

#[test]
fn a_filtered_box_far_outside_the_view_is_not_visited() {
    let l = list_of(
        vec![filtered(
            lbox(r(10.0, 5000.0, 40.0, 30.0), BLACK),
            vec![F::Blur(4.0)],
        )],
        200,
    );
    let index = DisplayIndex::build(&l);
    let q = index.query(0.0, 100.0);
    // Only push/pop items are always returned; the rectangle is culled.
    assert!(q.items.len() <= 2, "{:?}", q.items);
}

// ---------- hit testing ----------

#[test]
fn hit_testing_ignores_the_filter_group() {
    let mut doc = lode_dom::Document::new();
    let root = doc.root();
    let node = doc.create_element("div", vec![]);
    doc.append_child(root, node).unwrap();
    let mut b = filtered(lbox(r(10.0, 10.0, 20.0, 20.0), RED), vec![F::Blur(5.0)]);
    b.node = Some(node);
    let (list, hits) = build_display_list_with_hits(&tree(vec![b], 60.0, 60.0));
    assert_eq!(kinds(&list), ["pushF", "red", "popF"]);
    let hit = hits.hit(15.0, 15.0).expect("inside the box");
    assert_eq!(hit.node, node);
    // The blur is not part of the box.
    assert!(hits.hit(8.0, 15.0).is_none());
}

// ---------- hostile values ----------

#[test]
fn hostile_values_do_not_panic_or_blow_up() {
    let f = vec![
        F::Blur(f32::INFINITY),
        F::Blur(f32::NAN),
        F::Blur(1e30),
        F::Brightness(f32::INFINITY),
        F::Contrast(f32::NAN),
        F::Grayscale(f32::NAN),
        F::HueRotate(f32::INFINITY),
        F::HueRotate(1e30),
        F::Invert(-3.0),
        F::Opacity(f32::NAN),
        F::Saturate(1e30),
        F::Sepia(f32::NEG_INFINITY),
        F::DropShadow {
            offset_x: f32::INFINITY,
            offset_y: 1e30,
            blur: f32::NAN,
            color: None,
        },
    ];
    let l = list_of(vec![filtered(lbox(r(5.0, 5.0, 20.0, 20.0), RED), f)], 60);
    let _ = render(&l, 60);
    let b = filter_bounds(r(0.0, 0.0, 10.0, 10.0), &[F::Blur(f32::NAN)]);
    assert!(b.x.is_finite() && b.width.is_finite());
}

#[test]
fn a_chain_of_the_most_functions_stays_bounded() {
    let f = vec![F::Blur(100.0); 32];
    let g = filter_growth(&f);
    assert!(g.iter().all(|v| v.is_finite() && *v < 10_000.0), "{g:?}");
    let l = list_of(vec![filtered(lbox(r(5.0, 5.0, 20.0, 20.0), RED), f)], 60);
    let _ = render(&l, 60);
}

#[test]
fn a_surface_over_the_pixel_cap_paints_nothing() {
    // Visible area beyond MAX_FILTER_PIXELS: the whole group is skipped, never allocated.
    let side = (MAX_FILTER_PIXELS as f64).sqrt() as u32 + 64;
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![
            DisplayItem::PushFilter {
                bounds: r(0.0, 0.0, side as f32, side as f32),
                filters: vec![F::Invert(1.0)],
            },
            DisplayItem::SolidRect {
                rect: r(0.0, 0.0, side as f32, side as f32),
                color: RED,
            },
            DisplayItem::PopFilter,
        ],
    };
    let img = rasterize(&l, &FontContext::with_bundled_fonts(), side, side, 1.0);
    assert_eq!(img.pixel(10, 10), WHITE_PX);
}

#[test]
fn unmatched_filter_items_are_tolerated() {
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![
            DisplayItem::PopFilter,
            DisplayItem::PushFilter {
                bounds: r(0.0, 0.0, 10.0, 10.0),
                filters: vec![F::Invert(1.0)],
            },
            DisplayItem::SolidRect {
                rect: r(0.0, 0.0, 10.0, 10.0),
                color: RED,
            },
        ],
    };
    let img = render(&l, 20);
    assert!(close(img.pixel(5, 5), [0, 255, 255]));
}

#[test]
fn deeply_nested_filters_render() {
    let mut b = filtered(lbox(r(5.0, 5.0, 10.0, 10.0), RED), vec![F::Invert(1.0)]);
    for _ in 0..200 {
        let mut outer = filtered(
            lbox(r(0.0, 0.0, 30.0, 30.0), Color::TRANSPARENT),
            vec![F::Brightness(1.0)],
        );
        outer.children = vec![b];
        b = outer;
    }
    let l = list_of(vec![b], 30);
    let _ = render(&l, 30);
}

#[test]
fn filter_work_past_the_frame_budget_paints_nothing() {
    // Viewport-sized sibling groups: the first ones are filtered, those past MAX_FILTER_WORK
    // paint nothing at all (not their unfiltered content).
    let filters = vec![F::Blur(0.0), F::Invert(1.0)];
    let per_group = 256 * 256 * filter::passes(&filters);
    let fit = (MAX_FILTER_WORK / per_group) as usize;
    let groups = 2 * fit;
    let mut items = Vec::new();
    for i in 0..groups {
        items.push(DisplayItem::PushFilter {
            bounds: r(0.0, 0.0, 256.0, 256.0),
            filters: filters.clone(),
        });
        items.push(DisplayItem::SolidRect {
            rect: r((i % 256) as f32, (i / 256) as f32, 1.0, 1.0),
            color: RED,
        });
        items.push(DisplayItem::PopFilter);
    }
    let l = DisplayList {
        background: Color::WHITE,
        items,
    };
    let img = render(&l, 256);
    let at = |i: usize| img.pixel((i % 256) as u32, (i / 256) as u32);
    assert!(close(at(0), [0, 255, 255]), "first group is filtered");
    assert!(close(at(fit / 2), [0, 255, 255]));
    assert_eq!(at(groups - 1), WHITE_PX, "last group is over the budget");
}
