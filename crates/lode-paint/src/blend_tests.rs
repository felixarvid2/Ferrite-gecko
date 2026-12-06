//! Tests for `mix-blend-mode` and `isolation`: display list structure, pixels and hostile input.

use super::*;
use lode_css::{BlendMode as M, ComputedStyle};
use lode_layout::{BoxKind, Dimensions, LayoutBox, LayoutTree, Size};
use lode_text::FontContext;

/// The page backdrop colour and the source colour of the blended box.
const BACK: Color = Color::rgb(200, 100, 50);
const SRC: Color = Color::rgb(100, 200, 150);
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

fn blended(mut b: LayoutBox, m: M) -> LayoutBox {
    b.style.mix_blend_mode = m;
    b
}

fn isolated(mut b: LayoutBox) -> LayoutBox {
    b.style.isolate = true;
    b
}

fn faded(mut b: LayoutBox, o: f32) -> LayoutBox {
    b.style.opacity = o;
    b
}

fn with_children(mut b: LayoutBox, children: Vec<LayoutBox>) -> LayoutBox {
    b.children = children;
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

fn list_of(children: Vec<LayoutBox>) -> DisplayList {
    build_display_list(&tree(children, 60.0, 60.0))
}

fn render(l: &DisplayList) -> Image {
    rasterize(l, &FontContext::with_bundled_fonts(), 60, 60, 1.0)
}

fn close(got: [u8; 4], want: [u8; 3]) -> bool {
    got[3] == 255
        && got[..3]
            .iter()
            .zip(want)
            .all(|(g, w)| (i32::from(*g) - i32::from(w)).abs() <= 2)
}

/// The backdrop box over (0, 0, 60, 60) and a `m`-blended source box over (10, 10, 40, 40).
fn over_backdrop(m: M) -> Image {
    let l = list_of(vec![
        lbox(r(0.0, 0.0, 60.0, 60.0), BACK),
        blended(lbox(r(10.0, 10.0, 40.0, 40.0), SRC), m),
    ]);
    render(&l)
}

fn kinds(l: &DisplayList) -> Vec<&'static str> {
    l.items
        .iter()
        .map(|i| match i {
            DisplayItem::SolidRect { .. } => "rect",
            DisplayItem::PushLayer { .. } => "push",
            DisplayItem::PopLayer => "pop",
            DisplayItem::PushBlend { .. } => "pushB",
            DisplayItem::PopBlend => "popB",
            _ => "?",
        })
        .collect()
}

// ---------- display list ----------

#[test]
fn a_blended_box_is_a_group_with_the_content_bounds() {
    let l = list_of(vec![blended(
        lbox(r(10.0, 10.0, 40.0, 40.0), SRC),
        M::Multiply,
    )]);
    assert_eq!(kinds(&l), ["pushB", "rect", "popB"]);
    let DisplayItem::PushBlend { bounds, mode } = &l.items[0] else {
        panic!()
    };
    assert_eq!(*mode, M::Multiply);
    assert_eq!(*bounds, r(10.0, 10.0, 40.0, 40.0));
}

#[test]
fn normal_and_auto_make_no_group() {
    let l = list_of(vec![blended(lbox(r(0.0, 0.0, 10.0, 10.0), SRC), M::Normal)]);
    assert_eq!(kinds(&l), ["rect"]);
}

#[test]
fn isolate_makes_an_isolated_group_of_normal_mode() {
    let l = list_of(vec![isolated(lbox(r(0.0, 0.0, 10.0, 10.0), SRC))]);
    assert_eq!(kinds(&l), ["pushB", "rect", "popB"]);
    assert!(matches!(
        l.items[0],
        DisplayItem::PushBlend {
            mode: M::Normal,
            ..
        }
    ));
}

#[test]
fn isolate_on_a_box_that_already_has_a_group_adds_none() {
    let l = list_of(vec![isolated(faded(
        lbox(r(0.0, 0.0, 10.0, 10.0), SRC),
        0.5,
    ))]);
    assert_eq!(kinds(&l), ["push", "rect", "pop"]);
}

#[test]
fn the_blend_group_wraps_the_opacity_layer() {
    let l = list_of(vec![blended(
        faded(lbox(r(0.0, 0.0, 10.0, 10.0), SRC), 0.5),
        M::Screen,
    )]);
    assert_eq!(kinds(&l), ["pushB", "push", "rect", "pop", "popB"]);
}

#[test]
fn a_blended_box_paints_in_the_stacking_order_of_a_context() {
    // A blended box is a stacking context: with a z-index of -1 it paints before the in-flow
    // sibling that comes after it in the tree.
    let mut under = blended(lbox(r(0.0, 0.0, 10.0, 10.0), SRC), M::Multiply);
    under.style.position = lode_css::Position::Relative;
    under.style.z_index = Some(-1);
    let l = list_of(vec![lbox(r(20.0, 0.0, 10.0, 10.0), BACK), under]);
    assert_eq!(kinds(&l), ["pushB", "rect", "popB", "rect"]);
    // Without a z-index it paints in tree order, as a context.
    let l = list_of(vec![
        lbox(r(20.0, 0.0, 10.0, 10.0), BACK),
        blended(lbox(r(0.0, 0.0, 10.0, 10.0), SRC), M::Multiply),
    ]);
    assert_eq!(kinds(&l), ["rect", "pushB", "rect", "popB"]);
}

#[test]
fn an_empty_blend_group_is_dropped() {
    let l = list_of(vec![blended(
        lbox(r(0.0, 0.0, 10.0, 10.0), Color::TRANSPARENT),
        M::Difference,
    )]);
    assert!(l.items.is_empty());
}

#[test]
fn display_items_stay_small() {
    assert!(std::mem::size_of::<DisplayItem>() <= 160);
}

// ---------- pixels ----------

#[test]
fn normal_covers_the_backdrop() {
    assert!(close(
        over_backdrop(M::Normal).pixel(30, 30),
        [100, 200, 150]
    ));
}

#[test]
fn multiply_over_a_coloured_backdrop_gives_the_product() {
    let img = over_backdrop(M::Multiply);
    assert!(
        close(img.pixel(30, 30), [78, 78, 29]),
        "{:?}",
        img.pixel(30, 30)
    );
    // Outside the blended box the backdrop is untouched.
    assert!(close(img.pixel(5, 5), [200, 100, 50]));
}

#[test]
fn screen_difference_and_the_other_separable_modes() {
    assert!(close(
        over_backdrop(M::Screen).pixel(30, 30),
        [222, 222, 171]
    ));
    assert!(close(
        over_backdrop(M::Difference).pixel(30, 30),
        [100, 100, 100]
    ));
    assert!(close(
        over_backdrop(M::Darken).pixel(30, 30),
        [100, 100, 50]
    ));
    assert!(close(
        over_backdrop(M::Lighten).pixel(30, 30),
        [200, 200, 150]
    ));
    // exclusion = a + b - 2ab
    assert!(close(
        over_backdrop(M::Exclusion).pixel(30, 30),
        [143, 143, 141]
    ));
}

#[test]
fn every_mode_paints_something_over_the_backdrop() {
    for m in [
        M::Overlay,
        M::ColorDodge,
        M::ColorBurn,
        M::HardLight,
        M::SoftLight,
        M::Hue,
        M::Saturation,
        M::Color,
        M::Luminosity,
    ] {
        let p = over_backdrop(m).pixel(30, 30);
        assert_eq!(p[3], 255, "{m:?}");
        assert_ne!(p[..3], [200, 100, 50], "{m:?} changed nothing");
    }
}

#[test]
fn luminosity_keeps_the_hue_of_the_backdrop() {
    let p = over_backdrop(M::Luminosity).pixel(30, 30);
    // The backdrop is orange: red stays the largest channel.
    assert!(p[0] > p[1] && p[1] > p[2], "{p:?}");
}

#[test]
fn blending_with_the_page_background_when_nothing_else_is_behind() {
    // Multiply with the white page is the identity; difference with white inverts.
    let l = list_of(vec![blended(
        lbox(r(10.0, 10.0, 40.0, 40.0), SRC),
        M::Multiply,
    )]);
    assert!(close(render(&l).pixel(30, 30), [100, 200, 150]));
    let l = list_of(vec![blended(
        lbox(r(10.0, 10.0, 40.0, 40.0), SRC),
        M::Difference,
    )]);
    assert!(close(render(&l).pixel(30, 30), [155, 55, 105]));
}

#[test]
fn isolation_stops_blending_with_what_is_behind() {
    // The parent is isolated: its multiply child blends only with the (transparent) group, so
    // the page backdrop does not take part in the blend.
    let child = blended(lbox(r(10.0, 10.0, 40.0, 40.0), SRC), M::Multiply);
    let parent = isolated(with_children(
        lbox(r(0.0, 0.0, 60.0, 60.0), Color::TRANSPARENT),
        vec![child.clone()],
    ));
    let l = list_of(vec![lbox(r(0.0, 0.0, 60.0, 60.0), BACK), parent]);
    assert!(close(render(&l).pixel(30, 30), [100, 200, 150]));
    // Without `isolation` the child blends with the page: the product.
    let parent = with_children(
        lbox(r(0.0, 0.0, 60.0, 60.0), Color::TRANSPARENT),
        vec![child],
    );
    let l = list_of(vec![lbox(r(0.0, 0.0, 60.0, 60.0), BACK), parent]);
    assert!(close(render(&l).pixel(30, 30), [78, 78, 29]));
}

#[test]
fn an_isolated_group_blends_with_its_own_content() {
    let child = blended(lbox(r(10.0, 10.0, 40.0, 40.0), SRC), M::Multiply);
    let parent = isolated(with_children(
        lbox(r(0.0, 0.0, 60.0, 60.0), BACK),
        vec![child],
    ));
    let img = render(&list_of(vec![parent]));
    assert!(close(img.pixel(30, 30), [78, 78, 29]));
    assert!(close(img.pixel(5, 5), [200, 100, 50]));
}

#[test]
fn blending_inside_an_opacity_group_uses_the_group_as_backdrop() {
    // Inside the 50 % group the child multiplies with the group's own backdrop box, and the
    // result is then faded over the white page.
    let child = blended(lbox(r(10.0, 10.0, 40.0, 40.0), SRC), M::Multiply);
    let group = faded(
        with_children(lbox(r(0.0, 0.0, 60.0, 60.0), BACK), vec![child.clone()]),
        0.5,
    );
    let img = render(&list_of(vec![group]));
    assert!(
        close(img.pixel(30, 30), [167, 167, 142]),
        "{:?}",
        img.pixel(30, 30)
    );
    // A faded group is isolated: the page behind it does not take part in the blend.
    let group = faded(
        with_children(
            lbox(r(0.0, 0.0, 60.0, 60.0), Color::TRANSPARENT),
            vec![child],
        ),
        0.5,
    );
    let l = list_of(vec![lbox(r(0.0, 0.0, 60.0, 60.0), BACK), group]);
    // Source faded 50 % over the backdrop, not multiplied with it.
    assert!(close(render(&l).pixel(30, 30), [150, 150, 100]));
}

#[test]
fn a_blended_box_with_opacity_blends_its_faded_result() {
    let b = blended(
        faded(lbox(r(10.0, 10.0, 40.0, 40.0), SRC), 0.5),
        M::Difference,
    );
    let l = list_of(vec![lbox(r(0.0, 0.0, 60.0, 60.0), BACK), b]);
    // Source at 50 % alpha: back + a * (|back - src| - back) per channel.
    assert!(close(render(&l).pixel(30, 30), [150, 100, 75]));
}

#[test]
fn a_blended_box_in_a_clip_is_clipped() {
    let mut clipper = lbox(r(0.0, 0.0, 30.0, 60.0), Color::TRANSPARENT);
    clipper.style.overflow_x = lode_css::Overflow::Hidden;
    clipper.style.overflow_y = lode_css::Overflow::Hidden;
    clipper.children = vec![blended(lbox(r(10.0, 10.0, 40.0, 40.0), SRC), M::Multiply)];
    let l = list_of(vec![lbox(r(0.0, 0.0, 60.0, 60.0), BACK), clipper]);
    let img = render(&l);
    assert!(close(img.pixel(20, 30), [78, 78, 29]));
    assert!(close(img.pixel(40, 30), [200, 100, 50]));
}

// ---------- fallback and hostile input ----------

#[test]
fn a_group_past_the_depth_cap_paints_with_normal_blending() {
    let mut items = vec![DisplayItem::SolidRect {
        rect: r(0.0, 0.0, 60.0, 60.0),
        color: BACK,
    }];
    let depth = MAX_LAYER_DEPTH + 8;
    for _ in 0..depth {
        items.push(DisplayItem::PushBlend {
            bounds: r(0.0, 0.0, 60.0, 60.0),
            mode: M::Multiply,
        });
    }
    items.push(DisplayItem::SolidRect {
        rect: r(10.0, 10.0, 40.0, 40.0),
        color: SRC,
    });
    items.extend(std::iter::repeat_n(DisplayItem::PopBlend, depth));
    let img = render(&DisplayList {
        background: Color::WHITE,
        items,
    });
    // The content shows (it is not dropped) and the page outside it is intact.
    let p = img.pixel(30, 30);
    assert_eq!(p[3], 255);
    assert_ne!(p[..3], [200, 100, 50]);
    assert!(close(img.pixel(5, 5), [200, 100, 50]));
}

#[test]
fn unmatched_blend_items_are_tolerated() {
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![
            DisplayItem::PopBlend,
            DisplayItem::PushBlend {
                bounds: r(0.0, 0.0, 10.0, 10.0),
                mode: M::Multiply,
            },
            DisplayItem::SolidRect {
                rect: r(0.0, 0.0, 10.0, 10.0),
                color: SRC,
            },
        ],
    };
    assert!(close(render(&l).pixel(5, 5), [100, 200, 150]));
}

#[test]
fn non_finite_bounds_do_not_panic() {
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![
            DisplayItem::PushBlend {
                bounds: r(f32::NAN, f32::INFINITY, f32::NAN, -1.0),
                mode: M::Hue,
            },
            DisplayItem::SolidRect {
                rect: r(0.0, 0.0, 10.0, 10.0),
                color: SRC,
            },
            DisplayItem::PopBlend,
        ],
    };
    let _ = render(&l);
}

#[test]
fn deeply_nested_blended_boxes_render() {
    let mut b = blended(lbox(r(5.0, 5.0, 10.0, 10.0), SRC), M::Multiply);
    for i in 0..300 {
        let mode = if i % 2 == 0 { M::Screen } else { M::Difference };
        b = with_children(blended(lbox(r(0.0, 0.0, 30.0, 30.0), BACK), mode), vec![b]);
    }
    let img = render(&list_of(vec![b]));
    assert_eq!(img.pixel(1, 1)[3], 255);
}

#[test]
fn many_blended_siblings_render() {
    let kids: Vec<LayoutBox> = (0..3000)
        .map(|i| {
            blended(
                lbox(r((i % 50) as f32, ((i / 50) % 50) as f32, 3.0, 3.0), SRC),
                M::Multiply,
            )
        })
        .collect();
    let img = render(&list_of(kids));
    assert_eq!(img.pixel(59, 59), WHITE_PX);
    assert_eq!(img.pixel(10, 10)[3], 255);
}
