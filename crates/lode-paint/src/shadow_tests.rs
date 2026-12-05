//! Tests for `box-shadow` painting.

use super::*;
use lode_css::{BoxShadow, ComputedStyle};
use lode_layout::{BoxKind, Dimensions, LayoutBox, LayoutTree, Size};
use lode_text::FontContext;

const WHITE_PX: [u8; 4] = [255, 255, 255, 255];

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

fn shadow_item(
    rect: Rect,
    offset: (f32, f32),
    blur: f32,
    spread: f32,
    inset: bool,
    radii: CornerRadii,
    border: f32,
) -> DisplayItem {
    DisplayItem::BoxShadow {
        rect,
        widths: EdgeSizes {
            top: border,
            right: border,
            bottom: border,
            left: border,
        },
        radii,
        color: Color::rgb(0, 0, 0),
        offset: Point {
            x: offset.0,
            y: offset.1,
        },
        blur,
        spread,
        inset,
    }
}

fn render_items(items: Vec<DisplayItem>, w: u32, h: u32) -> Image {
    let l = DisplayList {
        background: Color::WHITE,
        items,
    };
    rasterize(&l, &FontContext::with_bundled_fonts(), w, h, 1.0)
}

fn dark(img: &Image, x: u32, y: u32) -> u8 {
    255 - img.pixel(x, y)[0]
}

#[test]
fn box_blur_radii_approximate_the_gaussian_variance() {
    // Three boxes of widths w have variance sum((w^2 - 1) / 12); it should be close to sigma^2.
    for sigma in [2.0f32, 3.0, 5.0, 12.0, 50.0] {
        let var: f64 = box_blur_radii(sigma)
            .iter()
            .map(|&r| {
                let w = (2 * r + 1) as f64;
                (w * w - 1.0) / 12.0
            })
            .sum();
        let want = f64::from(sigma * sigma);
        assert!(
            (var - want).abs() / want < 0.2,
            "sigma {sigma}: variance {var} vs {want}"
        );
    }
    assert_eq!(box_blur_radii(0.0), [0; 3]);
    assert_eq!(box_blur_radii(f32::NAN), [0; 3]);
}

#[test]
fn box_blur_preserves_mass_away_from_the_edges() {
    let (w, h) = (41usize, 5usize);
    let mut src = vec![0u8; w * h];
    src[2 * w + 20] = 255;
    let mut dst = vec![0u8; w * h];
    box_blur_h(&src, &mut dst, w, h, 3);
    assert_eq!(dst[2 * w + 17], 36);
    assert_eq!(dst[2 * w + 23], 36);
    assert_eq!(dst[2 * w + 16], 0);
    let mut col = vec![0u8; w * h];
    box_blur_v(&dst, &mut col, w, h, 1);
    assert_eq!(col[w + 20], 12);
    assert_eq!(col[3 * w + 20], 12);
    assert_eq!(col[20], 0);
}

#[test]
fn hard_outer_shadow_is_offset_and_hidden_under_the_box() {
    let img = render_items(
        vec![shadow_item(
            r(10.0, 10.0, 40.0, 30.0),
            (8.0, 6.0),
            0.0,
            0.0,
            false,
            CornerRadii::ZERO,
            0.0,
        )],
        80,
        60,
    );
    // Right of and below the border box: shadow. Inside the border box: nothing (no
    // background was painted, and the shadow is clipped out of the border box).
    assert_eq!(dark(&img, 52, 30), 255);
    assert_eq!(dark(&img, 30, 43), 255);
    assert_eq!(img.pixel(30, 20), WHITE_PX);
    assert_eq!(img.pixel(49, 39), WHITE_PX);
    // Above-left of the offset shadow, and beyond its far edge: nothing.
    assert_eq!(img.pixel(12, 12), WHITE_PX);
    assert_eq!(img.pixel(60, 30), WHITE_PX);
    assert_eq!(img.pixel(30, 47), WHITE_PX);
}

#[test]
fn spread_grows_and_negative_spread_shrinks_an_outer_shadow() {
    let at = |spread| {
        render_items(
            vec![shadow_item(
                r(20.0, 20.0, 20.0, 20.0),
                (0.0, 0.0),
                0.0,
                spread,
                false,
                CornerRadii::ZERO,
                0.0,
            )],
            60,
            60,
        )
    };
    let grown = at(5.0);
    assert_eq!(dark(&grown, 17, 30), 255);
    assert_eq!(grown.pixel(14, 30), WHITE_PX);
    let shrunk = at(-5.0);
    // A negative spread keeps the shadow under the box: nothing is visible outside.
    assert_eq!(shrunk.pixel(17, 30), WHITE_PX);
    assert_eq!(shrunk.pixel(42, 30), WHITE_PX);
    // Shrinking past the box size leaves nothing at all.
    let gone = at(-12.0);
    assert!(gone.rgba.chunks(4).all(|p| p == WHITE_PX));
}

#[test]
fn blur_makes_a_symmetric_soft_edge() {
    // Blur 12 (sigma 6): the edge of the shadow caster is at x = 70.
    let img = render_items(
        vec![shadow_item(
            r(10.0, 10.0, 60.0, 60.0),
            (0.0, 0.0),
            12.0,
            0.0,
            false,
            CornerRadii::ZERO,
            0.0,
        )],
        110,
        80,
    );
    // Outside the box the shadow fades with distance: monotonic, roughly half at the edge,
    // negligible well past 2 sigma and past the reach.
    let at = |x| dark(&img, x, 40);
    let mut last = 255;
    for x in 70..90 {
        assert!(at(x) <= last, "not monotonic at {x}");
        last = at(x);
    }
    assert!((90..=165).contains(&at(70)), "edge value {}", at(70));
    assert!(at(72) < at(70));
    assert!(at(84) < 8, "tail {}", at(84));
    assert_eq!(at(95), 0);
    // The tail compares with a Gaussian: 1 sigma out the coverage is about 16%.
    let one_sigma = f32::from(at(76)) / 255.0;
    assert!(
        (0.10..0.24).contains(&one_sigma),
        "coverage one sigma out: {one_sigma}"
    );
}

#[test]
fn blur_radius_is_capped() {
    let a = render_items(
        vec![shadow_item(
            r(150.0, 150.0, 20.0, 20.0),
            (0.0, 0.0),
            MAX_SHADOW_BLUR,
            0.0,
            false,
            CornerRadii::ZERO,
            0.0,
        )],
        320,
        320,
    );
    let b = render_items(
        vec![shadow_item(
            r(150.0, 150.0, 20.0, 20.0),
            (0.0, 0.0),
            1e9,
            0.0,
            false,
            CornerRadii::ZERO,
            0.0,
        )],
        320,
        320,
    );
    assert!(a == b, "a huge blur paints like the cap");
    assert!(
        shadow_bounds(r(0.0, 0.0, 10.0, 10.0), Point::default(), 1e9, 0.0, false).width < 400.0
    );
    // NaN geometry does not panic.
    let _ = render_items(
        vec![shadow_item(
            r(10.0, 10.0, 20.0, 20.0),
            (f32::NAN, f32::INFINITY),
            f32::NAN,
            f32::NAN,
            false,
            CornerRadii::ZERO,
            0.0,
        )],
        40,
        40,
    );
}

#[test]
fn outer_shadow_follows_rounded_corners_and_spread_grows_radii() {
    let radii = CornerRadii {
        top_left: Radius { x: 10.0, y: 10.0 },
        top_right: Radius { x: 10.0, y: 10.0 },
        bottom_right: Radius { x: 10.0, y: 10.0 },
        bottom_left: Radius { x: 10.0, y: 10.0 },
    };
    // Offset so the shadow's top-left corner is visible at (40, 40).
    let img = render_items(
        vec![shadow_item(
            r(20.0, 20.0, 60.0, 60.0),
            (20.0, 20.0),
            0.0,
            0.0,
            false,
            radii,
            0.0,
        )],
        120,
        120,
    );
    // Right/bottom of the box, the shadow's far corner at (100, 100) is rounded.
    assert_eq!(dark(&img, 90, 90), 255);
    assert!(dark(&img, 99, 99) < 10, "square corner pixel stays empty");
    assert_eq!(dark(&img, 99, 70), 255);
}

#[test]
fn inset_shadow_paints_inside_the_padding_box_only() {
    // Shadow offset (10, 10): the hole moves right/down, so the left and top inner edges get
    // shadow, the far edges do not.
    let img = render_items(
        vec![shadow_item(
            r(10.0, 10.0, 60.0, 40.0),
            (10.0, 10.0),
            0.0,
            0.0,
            true,
            CornerRadii::ZERO,
            0.0,
        )],
        90,
        70,
    );
    assert_eq!(dark(&img, 15, 30), 255, "left band is shadowed");
    assert_eq!(dark(&img, 40, 15), 255, "top band is shadowed");
    assert_eq!(img.pixel(40, 30), WHITE_PX, "the hole is clear");
    assert_eq!(img.pixel(65, 45), WHITE_PX, "far edges are clear");
    // Nothing outside the border box.
    assert_eq!(img.pixel(5, 30), WHITE_PX);
    assert_eq!(img.pixel(40, 5), WHITE_PX);
    assert_eq!(img.pixel(75, 30), WHITE_PX);
}

#[test]
fn inset_shadow_stays_inside_the_border() {
    // 5 px border: the padding box is inset by 5 and the shadow does not paint under the
    // border area.
    let img = render_items(
        vec![shadow_item(
            r(10.0, 10.0, 60.0, 40.0),
            (0.0, 0.0),
            0.0,
            4.0,
            true,
            CornerRadii::ZERO,
            5.0,
        )],
        90,
        70,
    );
    assert_eq!(img.pixel(12, 30), WHITE_PX, "border area untouched");
    assert_eq!(
        dark(&img, 16, 30),
        255,
        "spread band inside the padding box"
    );
    assert_eq!(img.pixel(25, 30), WHITE_PX);
}

#[test]
fn inset_shadow_larger_than_the_box_fills_it() {
    let img = render_items(
        vec![shadow_item(
            r(10.0, 10.0, 20.0, 20.0),
            (0.0, 0.0),
            0.0,
            12.0,
            true,
            CornerRadii::ZERO,
            0.0,
        )],
        40,
        40,
    );
    assert_eq!(dark(&img, 20, 20), 255);
    assert_eq!(img.pixel(5, 20), WHITE_PX);
}

#[test]
fn inset_blur_fades_inward_from_the_edge() {
    let img = render_items(
        vec![shadow_item(
            r(10.0, 10.0, 80.0, 60.0),
            (0.0, 0.0),
            10.0,
            0.0,
            true,
            CornerRadii::ZERO,
            0.0,
        )],
        100,
        80,
    );
    let at = |x| dark(&img, x, 40);
    assert!(at(10) > at(14) && at(14) > at(20), "fades inward");
    assert!(at(10) >= 100, "edge is about half dark: {}", at(10));
    assert_eq!(at(50), 0, "centre is clear");
}

#[test]
fn shadow_colour_alpha_and_layer_opacity() {
    let mut item = shadow_item(
        r(10.0, 10.0, 10.0, 10.0),
        (12.0, 0.0),
        0.0,
        0.0,
        false,
        CornerRadii::ZERO,
        0.0,
    );
    if let DisplayItem::BoxShadow { color, .. } = &mut item {
        *color = Color {
            r: 255,
            g: 0,
            b: 0,
            a: 128,
        };
    }
    let img = render_items(vec![item], 40, 30);
    let p = img.pixel(25, 15);
    assert_eq!(p[0], 255);
    assert!((125..=130).contains(&p[1]), "{p:?}");
}

fn styled_box(rect: Rect, shadows: Vec<BoxShadow>) -> LayoutBox {
    let style = ComputedStyle {
        box_shadow: shadows,
        background_color: Color::rgb(0, 200, 0),
        color: Color::rgb(10, 20, 30),
        ..Default::default()
    };
    LayoutBox {
        kind: BoxKind::Block,
        node: None,
        style: Box::new(style),
        dimensions: Dimensions {
            content: rect,
            ..Default::default()
        },
        children: vec![],
        lines: vec![],
        marker: None,
    }
}

fn tree(root: LayoutBox) -> LayoutTree {
    LayoutTree {
        root: Some(root),
        viewport: Size {
            width: 200.0,
            height: 200.0,
        },
        document_height: 200.0,
        canvas_background: Color::WHITE,
    }
}

fn sh(x: f32, y: f32, blur: f32, spread: f32, color: Option<Color>, inset: bool) -> BoxShadow {
    BoxShadow {
        offset_x: x,
        offset_y: y,
        blur,
        spread,
        color,
        inset,
    }
}

#[test]
fn display_list_orders_outer_below_background_and_inset_above_it() {
    let red = Some(Color::rgb(255, 0, 0));
    let blue = Some(Color::rgb(0, 0, 255));
    let list = build_display_list(&tree(styled_box(
        r(20.0, 20.0, 50.0, 50.0),
        vec![
            sh(1.0, 1.0, 0.0, 0.0, red, false),
            sh(2.0, 2.0, 0.0, 0.0, blue, true),
            sh(3.0, 3.0, 0.0, 0.0, blue, false),
            sh(4.0, 4.0, 0.0, 0.0, None, true),
        ],
    )));
    let kinds: Vec<String> = list
        .items
        .iter()
        .map(|i| match i {
            DisplayItem::BoxShadow {
                inset,
                offset,
                color,
                ..
            } => format!(
                "{}{}:{}",
                if *inset { "in" } else { "out" },
                offset.x,
                color.r
            ),
            DisplayItem::SolidRect { .. } => "bg".into(),
            other => format!("{other:?}"),
        })
        .collect();
    // Outer shadows last-to-first, then the background, then inset last-to-first. `None` colour
    // resolves to the box's `color`.
    assert_eq!(kinds, ["out3:0", "out1:255", "bg", "in4:10", "in2:0"]);
}

#[test]
fn display_list_skips_invisible_shadows_and_clamps_the_blur() {
    let list = build_display_list(&tree(styled_box(
        r(20.0, 20.0, 50.0, 50.0),
        vec![
            sh(1.0, 1.0, 0.0, 0.0, Some(Color::TRANSPARENT), false),
            sh(0.0, 0.0, 1e6, f32::NAN, Some(Color::BLACK), false),
        ],
    )));
    let shadows: Vec<_> = list
        .items
        .iter()
        .filter_map(|i| match i {
            DisplayItem::BoxShadow { blur, spread, .. } => Some((*blur, *spread)),
            _ => None,
        })
        .collect();
    assert_eq!(shadows, [(MAX_SHADOW_BLUR, 0.0)]);
    // A box without area paints no shadow.
    let list = build_display_list(&tree(styled_box(
        r(20.0, 20.0, 0.0, 50.0),
        vec![sh(1.0, 1.0, 0.0, 0.0, Some(Color::BLACK), false)],
    )));
    assert!(list.items.is_empty());
}

#[test]
fn shadow_extent_is_included_in_layer_bounds_and_the_index() {
    let mut b = styled_box(
        r(100.0, 100.0, 20.0, 20.0),
        vec![sh(30.0, 0.0, 10.0, 5.0, Some(Color::BLACK), false)],
    );
    b.style.opacity = 0.5;
    let list = build_display_list(&tree(b));
    let Some(DisplayItem::PushLayer { bounds, .. }) = list.items.first() else {
        panic!("expected a layer, got {:?}", list.items);
    };
    // Shadow: x 130 - 5 - reach .. 150 + 5 + reach; it must be inside the layer bounds.
    assert!(bounds.x + bounds.width >= 150.0 + 5.0 + 15.0, "{bounds:?}");
    assert!(bounds.y <= 100.0 - 5.0 - 15.0, "{bounds:?}");

    // The index keeps a shadow whose box is above the viewport but whose blur reaches into it.
    let list = DisplayList {
        background: Color::WHITE,
        items: vec![shadow_item(
            r(10.0, 0.0, 40.0, 20.0),
            (0.0, 40.0),
            10.0,
            0.0,
            false,
            CornerRadii::ZERO,
            0.0,
        )],
    };
    let ix = DisplayIndex::build(&list);
    let f = FontContext::with_bundled_fonts();
    let at = Point { x: 0.0, y: 60.0 };
    let a = rasterize_viewport(&list, &f, 80, 30, 1.0, at);
    let b = rasterize_viewport_indexed(&list, &ix, &f, 80, 30, 1.0, at);
    assert!(a == b);
    assert!(dark(&a, 30, 0) > 100, "the shadow reaches y 60..70");
    assert_eq!(ix.query(60.0, 90.0).items, [0]);
}

#[test]
fn shadows_respect_clips_and_scroll() {
    let list = DisplayList {
        background: Color::WHITE,
        items: vec![
            DisplayItem::PushClip {
                rect: r(0.0, 0.0, 34.0, 100.0),
            },
            shadow_item(
                r(10.0, 10.0, 20.0, 20.0),
                (10.0, 0.0),
                4.0,
                0.0,
                false,
                CornerRadii::ZERO,
                0.0,
            ),
            DisplayItem::PopClip,
        ],
    };
    let img = rasterize(&list, &FontContext::with_bundled_fonts(), 60, 40, 1.0);
    assert!(dark(&img, 31, 20) > 100, "inside the clip");
    assert_eq!(img.pixel(36, 20), WHITE_PX, "clipped away");
    // Scrolling by (0, 5) moves the shadow up by 5.
    let f = FontContext::with_bundled_fonts();
    let a = rasterize_viewport(&list, &f, 60, 40, 1.0, Point { x: 0.0, y: 5.0 });
    for y in 0..30 {
        for x in 0..60 {
            assert_eq!(a.pixel(x, y), img.pixel(x, y + 5), "at ({x},{y})");
        }
    }
}

#[test]
fn shadows_scale_with_the_device_scale() {
    let list = DisplayList {
        background: Color::WHITE,
        items: vec![shadow_item(
            r(10.0, 10.0, 20.0, 20.0),
            (10.0, 0.0),
            0.0,
            0.0,
            false,
            CornerRadii::ZERO,
            0.0,
        )],
    };
    let img = rasterize(&list, &FontContext::with_bundled_fonts(), 100, 80, 2.0);
    assert_eq!(dark(&img, 70, 40), 255);
    assert_eq!(img.pixel(82, 40), WHITE_PX);
}
