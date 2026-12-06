//! Tests for dashed/dotted/double borders and outlines.

use super::*;
use lode_css::ComputedStyle;
use lode_layout::{BoxKind, Dimensions, LayoutBox, LayoutTree, Size};
use lode_text::FontContext;

const BLACK_PX: [u8; 4] = [0, 0, 0, 255];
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

fn widths(w: f32) -> EdgeSizes {
    EdgeSizes {
        top: w,
        right: w,
        bottom: w,
        left: w,
    }
}

fn border(rect: Rect, w: f32, style: BorderStyle) -> DisplayList {
    DisplayList {
        background: Color::WHITE,
        items: vec![DisplayItem::Border {
            rect,
            widths: widths(w),
            colors: Edges::all(Color::BLACK),
            styles: Edges::all(style),
        }],
    }
}

fn render(l: &DisplayList, w: u32, h: u32) -> Image {
    rasterize(l, &FontContext::with_bundled_fonts(), w, h, 1.0)
}

/// The pixels `x0..x1` of row `y` that are painted (darker than half grey).
fn row(img: &Image, y: u32, x0: u32, x1: u32) -> Vec<bool> {
    (x0..x1).map(|x| img.pixel(x, y)[0] < 128).collect()
}

fn runs(v: &[bool]) -> usize {
    v.windows(2).filter(|w| !w[0] && w[1]).count() + usize::from(v[0])
}

#[test]
fn dashed_has_gaps_and_whole_dashes_at_both_ends() {
    let img = render(
        &border(r(10.0, 10.0, 100.0, 40.0), 4.0, BorderStyle::Dashed),
        130,
        70,
    );
    let top = row(&img, 12, 10, 110);
    assert!(top[0] && top[99]);
    assert!(top.iter().any(|b| !b));
    // 3 x width dashes with equal gaps: (100 + 12) / 24 rounds to 5 dashes.
    assert_eq!(runs(&top), 5);
    let left: Vec<bool> = (10..50).map(|y| img.pixel(12, y)[0] < 128).collect();
    assert!(left[0] && left[39] && left.iter().any(|b| !b));
    assert_eq!(img.pixel(60, 30), WHITE_PX);
}

#[test]
fn dotted_dots_are_round() {
    let img = render(
        &border(r(10.0, 10.0, 100.0, 40.0), 8.0, BorderStyle::Dotted),
        130,
        70,
    );
    // First dot: centre (14, 14), radius 4.
    assert_eq!(img.pixel(14, 14), BLACK_PX);
    assert!(img.pixel(10, 10)[0] > 200, "the corner of its box is empty");
    let top = row(&img, 14, 10, 110);
    assert!(top[0] && top[99], "whole dots at both ends");
    assert!(runs(&top) >= 5);
}

#[test]
fn double_has_two_lines_and_a_transparent_gap() {
    let img = render(
        &border(r(10.0, 10.0, 60.0, 40.0), 9.0, BorderStyle::Double),
        90,
        70,
    );
    let col = |y| img.pixel(40, y);
    assert_eq!(col(11), BLACK_PX);
    assert_eq!(col(14), WHITE_PX);
    assert_eq!(col(15), WHITE_PX);
    assert_eq!(col(16), BLACK_PX);
    assert_eq!(col(18), BLACK_PX);
    assert_eq!(col(19), WHITE_PX);
    // Both lines turn the corner.
    assert_eq!(img.pixel(11, 11), BLACK_PX);
    assert_eq!(img.pixel(14, 14), WHITE_PX);
}

#[test]
fn double_below_three_px_and_3d_styles_are_solid() {
    for (w, style) in [
        (2.0, BorderStyle::Double),
        (4.0, BorderStyle::Groove),
        (4.0, BorderStyle::Ridge),
        (4.0, BorderStyle::Inset),
        (4.0, BorderStyle::Outset),
    ] {
        let solid = render(
            &border(r(5.0, 5.0, 40.0, 30.0), w, BorderStyle::Solid),
            50,
            40,
        );
        let img = render(&border(r(5.0, 5.0, 40.0, 30.0), w, style), 50, 40);
        assert!(img == solid, "{style:?} {w}");
    }
}

fn rounded_radii(r: f32, w: f32, h: f32) -> CornerRadii {
    let c = lode_css::CornerRadius {
        horizontal: LengthPercentage::Px(r),
        vertical: LengthPercentage::Px(r),
    };
    CornerRadii::resolve(
        &lode_css::BorderRadius {
            top_left: c,
            top_right: c,
            bottom_right: c,
            bottom_left: c,
        },
        w,
        h,
    )
}

fn rounded_border(rect: Rect, w: f32, style: BorderStyle, radius: f32) -> DisplayList {
    DisplayList {
        background: Color::WHITE,
        items: vec![DisplayItem::RoundedBorder {
            rect,
            widths: widths(w),
            colors: Edges::all(Color::BLACK),
            styles: Edges::all(style),
            radii: rounded_radii(radius, rect.width, rect.height),
        }],
    }
}

#[test]
fn rounded_groove_ridge_inset_outset_paint_as_solid() {
    let rect = r(5.0, 5.0, 40.0, 30.0);
    let solid = render(&rounded_border(rect, 4.0, BorderStyle::Solid, 8.0), 50, 40);
    for s in [
        BorderStyle::Groove,
        BorderStyle::Ridge,
        BorderStyle::Inset,
        BorderStyle::Outset,
    ] {
        assert!(render(&rounded_border(rect, 4.0, s, 8.0), 50, 40) == solid);
    }
}

#[test]
fn rounded_patterned_borders_differ_from_solid_and_keep_the_corner_clear() {
    let rect = r(5.0, 5.0, 40.0, 30.0);
    let solid = render(&rounded_border(rect, 4.0, BorderStyle::Solid, 12.0), 50, 40);
    for s in [
        BorderStyle::Dashed,
        BorderStyle::Dotted,
        BorderStyle::Double,
    ] {
        let img = render(&rounded_border(rect, 4.0, s, 12.0), 50, 40);
        assert!(img != solid, "{s:?} differs from solid");
        // The pixel in the very corner is outside the radius, the middle is unpainted.
        assert_eq!(img.pixel(5, 5), WHITE_PX, "{s:?} corner");
        assert_eq!(img.pixel(25, 20), WHITE_PX, "{s:?} inside");
    }
}

#[test]
fn rounded_dashed_border_dashes_follow_the_curve() {
    // A circle of diameter 80 (radius 40), 6px dashed: sample the centre line (radius 37).
    let rect = r(10.0, 10.0, 80.0, 80.0);
    let img = render(
        &rounded_border(rect, 6.0, BorderStyle::Dashed, 40.0),
        100,
        100,
    );
    let ring: Vec<bool> = (0..720)
        .map(|d| {
            let a = (d as f32 / 2.0).to_radians();
            img.pixel(
                (50.0 + 37.0 * a.cos()).round() as u32,
                (50.0 + 37.0 * a.sin()).round() as u32,
            ) == BLACK_PX
        })
        .collect();
    let n = runs(&ring);
    // Perimeter of the centre line is 2*pi*37 = 232px; dash + gap is about 36px.
    assert!((5..=8).contains(&n), "{n} dashes");
    let painted = ring.iter().filter(|&&b| b).count();
    assert!(
        (250..=470).contains(&painted),
        "about half the ring is painted: {painted} of 720"
    );
}

#[test]
fn rounded_dotted_border_dots_are_round_and_evenly_spaced() {
    let rect = r(10.0, 10.0, 80.0, 80.0);
    let img = render(
        &rounded_border(rect, 6.0, BorderStyle::Dotted, 40.0),
        100,
        100,
    );
    let ring: Vec<bool> = (0..720)
        .map(|d| {
            let a = (d as f32 / 2.0).to_radians();
            img.pixel(
                (50.0 + 37.0 * a.cos()).round() as u32,
                (50.0 + 37.0 * a.sin()).round() as u32,
            ) == BLACK_PX
        })
        .collect();
    // Pitch 12px on a 232px circle: about 19 dots.
    let n = runs(&ring);
    assert!((17..=21).contains(&n), "{n} dots");
}

#[test]
fn rounded_double_border_has_two_rings_with_a_gap() {
    let rect = r(10.0, 10.0, 80.0, 80.0);
    let img = render(
        &rounded_border(rect, 9.0, BorderStyle::Double, 40.0),
        100,
        100,
    );
    // Along the horizontal through the centre, left edge: x 10..13 line, 13..16 gap, 16..19 line.
    assert_eq!(img.pixel(11, 50), BLACK_PX);
    assert_eq!(img.pixel(14, 50), WHITE_PX);
    assert_eq!(img.pixel(17, 50), BLACK_PX);
    assert_eq!(img.pixel(25, 50), WHITE_PX);
}

#[test]
fn rounded_double_under_three_px_and_huge_perimeters_paint_solid() {
    let rect = r(5.0, 5.0, 40.0, 30.0);
    let solid = |w| render(&rounded_border(rect, w, BorderStyle::Solid, 8.0), 50, 40);
    assert!(render(&rounded_border(rect, 2.0, BorderStyle::Double, 8.0), 50, 40) == solid(2.0));
    // Direct: more segments than the cap along the perimeter is `None` (solid).
    let g = RoundedGeometry {
        outer: (0.0, 0.0, 100_000.0, 100_000.0),
        radii: rounded_radii(10.0, 100_000.0, 100_000.0),
        widths: widths(1.0),
    };
    assert!(rounded_side_pattern(BorderStyle::Dotted, 1.0, &g).is_none());
    assert!(rounded_side_pattern(BorderStyle::Dashed, 1.0, &g).is_none());
    let small = RoundedGeometry {
        outer: (0.0, 0.0, 100.0, 100.0),
        radii: rounded_radii(10.0, 100.0, 100.0),
        widths: widths(4.0),
    };
    assert!(rounded_side_pattern(BorderStyle::Dotted, 4.0, &small).is_some());
    assert!(rounded_side_pattern(BorderStyle::Double, 2.0, &small).is_none());
    assert!(rounded_side_pattern(BorderStyle::Solid, 4.0, &small).is_none());
    assert!(rounded_side_pattern(BorderStyle::Dashed, f32::NAN, &small).is_none());
}

#[test]
fn rounded_perimeter_matches_known_shapes() {
    let c = rounded_radii(50.0, 100.0, 100.0);
    let p = rounded_perimeter(100.0, 100.0, &c);
    assert!((p - 2.0 * std::f64::consts::PI * 50.0).abs() < 0.01, "{p}");
    let sq = rounded_perimeter(40.0, 30.0, &CornerRadii::ZERO);
    assert!((sq - 140.0).abs() < 1e-9);
}

#[test]
fn rounded_mixed_sides_split_at_the_corner_diagonal() {
    let rect = r(10.0, 10.0, 60.0, 40.0);
    let radii = rounded_radii(14.0, 60.0, 40.0);
    let blue = Color::rgb(0, 0, 255);
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![DisplayItem::RoundedBorder {
            rect,
            widths: widths(6.0),
            colors: Edges {
                top: Color::BLACK,
                right: blue,
                bottom: Color::BLACK,
                left: blue,
            },
            styles: Edges {
                top: BorderStyle::Dashed,
                right: BorderStyle::Solid,
                bottom: BorderStyle::Dotted,
                left: BorderStyle::Double,
            },
            radii,
        }],
    };
    let img = render(&l, 80, 60);
    // Right edge solid blue along its straight run.
    assert_eq!(img.pixel(66, 30), [0, 0, 255, 255]);
    assert_eq!(img.pixel(66, 24), [0, 0, 255, 255]);
    // Left edge double: outer line, gap, inner line.
    assert_eq!(img.pixel(11, 30), [0, 0, 255, 255]);
    assert_eq!(img.pixel(13, 30), WHITE_PX);
    assert_eq!(img.pixel(15, 30), [0, 0, 255, 255]);
    // Top is dashed: gaps exist along the straight middle of its centre line.
    let top = row(&img, 13, 26, 55);
    assert!(top.iter().any(|&b| b) && top.iter().any(|&b| !b), "{top:?}");
    // Corners outside the radius stay clear.
    assert_eq!(img.pixel(10, 10), WHITE_PX);
    assert_eq!(img.pixel(69, 49), WHITE_PX);
}

#[test]
fn rounded_corner_with_one_square_corner_pattern_is_bounded() {
    // Radii on only one corner: sharp corners elsewhere still paint inside the ring.
    let rect = r(5.0, 5.0, 40.0, 30.0);
    let c = lode_css::CornerRadius {
        horizontal: LengthPercentage::Px(12.0),
        vertical: LengthPercentage::Px(12.0),
    };
    let radii = CornerRadii::resolve(
        &lode_css::BorderRadius {
            top_left: c,
            ..lode_css::BorderRadius::ZERO
        },
        40.0,
        30.0,
    );
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![DisplayItem::RoundedBorder {
            rect,
            widths: widths(4.0),
            colors: Edges::all(Color::BLACK),
            styles: Edges::all(BorderStyle::Dashed),
            radii,
        }],
    };
    let img = render(&l, 50, 40);
    assert_eq!(img.pixel(5, 5), WHITE_PX, "rounded corner clear");
    assert_eq!(img.pixel(25, 20), WHITE_PX, "inside clear");
    let any_dark = (5..45).any(|x| img.pixel(x, 33)[0] < 128);
    assert!(any_dark, "the bottom edge paints");
}

#[test]
fn mixed_styles_and_colours_per_side() {
    let blue = Color::rgb(0, 0, 255);
    let l = DisplayList {
        background: Color::WHITE,
        items: vec![DisplayItem::Border {
            rect: r(10.0, 10.0, 80.0, 40.0),
            widths: widths(6.0),
            colors: Edges {
                top: Color::rgb(255, 0, 0),
                right: blue,
                bottom: Color::rgb(255, 0, 0),
                left: blue,
            },
            styles: Edges {
                top: BorderStyle::Solid,
                right: BorderStyle::Dashed,
                bottom: BorderStyle::Dotted,
                left: BorderStyle::None,
            },
        }],
    };
    let img = render(&l, 100, 60);
    assert_eq!(img.pixel(50, 12), RED_PX, "solid top");
    let right: Vec<[u8; 4]> = (16..44).map(|y| img.pixel(87, y)).collect();
    assert!(right.contains(&[0, 0, 255, 255]) && right.contains(&WHITE_PX));
    assert_eq!(img.pixel(12, 30), WHITE_PX, "left side is none");
    let bottom: Vec<[u8; 4]> = (10..90).map(|x| img.pixel(x, 47)).collect();
    assert!(bottom.contains(&RED_PX) && bottom.contains(&WHITE_PX));
}

#[test]
fn pattern_segments_are_capped() {
    let big = (0.0, 0.0, 1.0e6, 10.0);
    let small = (0.0, 0.0, 1000.0, 10.0);
    assert!(side_pattern(0, BorderStyle::Dotted, 1.0, small, false).is_some());
    assert!(side_pattern(0, BorderStyle::Dotted, 1.0, big, false).is_none());
    assert!(side_pattern(0, BorderStyle::Dashed, 1.0, big, false).is_none());
    assert!(side_pattern(0, BorderStyle::Dashed, 1.0, small, false).is_some());
    assert!(side_pattern(0, BorderStyle::Double, 2.0, small, false).is_none());
    // Degenerate input paints solid instead of failing.
    let nan = (0.0, 0.0, f32::NAN, 10.0);
    assert!(side_pattern(0, BorderStyle::Dashed, 1.0, nan, false).is_none());
    // A giant box still rasterizes.
    let _ = render(
        &border(r(0.0, 0.0, 1.0e6, 1.0e6), 2.0, BorderStyle::Dotted),
        20,
        20,
    );
}

fn outline_box(style: ComputedStyle, rect: Rect) -> LayoutBox {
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
        replaced: None,
    }
}

fn tree(root: LayoutBox) -> LayoutTree {
    LayoutTree {
        root: Some(root),
        viewport: Size {
            width: 100.0,
            height: 100.0,
        },
        document_height: 100.0,
        canvas_background: Color::WHITE,
    }
}

fn outlined(w: f32, off: f32, style: BorderStyle) -> ComputedStyle {
    ComputedStyle {
        outline_width: w,
        outline_offset: off,
        outline_style: style,
        outline_color: Color::rgb(255, 0, 0),
        ..Default::default()
    }
}

#[test]
fn outline_item_is_inflated_and_paints_after_children() {
    let mut root = outline_box(
        ComputedStyle {
            background_color: Color::rgb(0, 255, 0),
            ..outlined(4.0, 2.0, BorderStyle::Dashed)
        },
        r(20.0, 20.0, 40.0, 30.0),
    );
    root.children = vec![outline_box(
        ComputedStyle {
            background_color: Color::rgb(0, 0, 255),
            ..Default::default()
        },
        r(25.0, 25.0, 10.0, 10.0),
    )];
    let l = build_display_list(&tree(root));
    assert_eq!(l.items.len(), 3, "{:?}", l.items);
    assert!(matches!(l.items[0], DisplayItem::SolidRect { .. }));
    assert!(matches!(l.items[1], DisplayItem::SolidRect { .. }));
    let DisplayItem::Border {
        rect,
        widths: w,
        styles,
        colors,
    } = &l.items[2]
    else {
        panic!("outline last: {:?}", l.items[2]);
    };
    assert_eq!(*rect, r(14.0, 14.0, 52.0, 42.0));
    assert_eq!(*w, widths(4.0));
    assert_eq!(*styles, Edges::all(BorderStyle::Dashed));
    assert_eq!(*colors, Edges::all(Color::rgb(255, 0, 0)));
}

#[test]
fn no_outline_item_when_none_zero_transparent_or_collapsed() {
    let b = r(20.0, 20.0, 40.0, 30.0);
    let count = |s: ComputedStyle| build_display_list(&tree(outline_box(s, b))).items.len();
    assert_eq!(count(outlined(4.0, 0.0, BorderStyle::None)), 0);
    assert_eq!(count(outlined(0.0, 0.0, BorderStyle::Solid)), 0);
    assert_eq!(
        count(ComputedStyle {
            outline_color: Color::TRANSPARENT,
            ..outlined(4.0, 0.0, BorderStyle::Solid)
        }),
        0
    );
    // An inward offset larger than the box leaves no ring geometry.
    assert_eq!(count(outlined(1.0, -30.0, BorderStyle::Solid)), 0);
    assert_eq!(count(outlined(1.0, 0.0, BorderStyle::Solid)), 1);
}

#[test]
fn outline_is_outside_overflow_clip_and_inside_opacity_layer() {
    let mut root = outline_box(
        ComputedStyle {
            overflow_x: lode_css::Overflow::Hidden,
            overflow_y: lode_css::Overflow::Hidden,
            opacity: 0.5,
            ..outlined(3.0, 0.0, BorderStyle::Solid)
        },
        r(20.0, 20.0, 40.0, 30.0),
    );
    root.children = vec![outline_box(
        ComputedStyle {
            background_color: Color::BLACK,
            ..Default::default()
        },
        r(25.0, 25.0, 10.0, 10.0),
    )];
    let kinds: Vec<&str> = build_display_list(&tree(root))
        .items
        .iter()
        .map(|i| match i {
            DisplayItem::PushLayer { .. } => "layer",
            DisplayItem::PopLayer => "/layer",
            DisplayItem::PushClip { .. } => "clip",
            DisplayItem::PopClip => "/clip",
            DisplayItem::SolidRect { .. } => "rect",
            DisplayItem::Border { .. } => "outline",
            _ => "?",
        })
        .collect();
    assert_eq!(
        kinds,
        ["layer", "clip", "rect", "/clip", "outline", "/layer"]
    );
}

#[test]
fn outline_pixels_positive_and_negative_offset() {
    let rect = r(30.0, 30.0, 40.0, 30.0);
    // Offset 3, width 4: ring x in 23..27, gap 27..30.
    let l = build_display_list(&tree(outline_box(
        outlined(4.0, 3.0, BorderStyle::Solid),
        rect,
    )));
    let img = render(&l, 100, 100);
    assert_eq!(img.pixel(25, 45), RED_PX);
    assert_eq!(img.pixel(28, 45), WHITE_PX);
    assert_eq!(img.pixel(45, 45), WHITE_PX);
    assert_eq!(img.pixel(45, 25), RED_PX);
    // Offset -2, width 2: the ring sits inside the box edge (x 30..32).
    let l = build_display_list(&tree(outline_box(
        outlined(2.0, -2.0, BorderStyle::Solid),
        rect,
    )));
    let img = render(&l, 100, 100);
    assert_eq!(img.pixel(30, 45), RED_PX);
    assert_eq!(img.pixel(31, 45), RED_PX);
    assert_eq!(img.pixel(32, 45), WHITE_PX);
    assert_eq!(img.pixel(29, 45), WHITE_PX);
}

#[test]
fn culling_equivalence_with_outlines_near_the_viewport_edge() {
    let f = FontContext::with_bundled_fonts();
    let styles = [
        BorderStyle::Solid,
        BorderStyle::Dashed,
        BorderStyle::Dotted,
        BorderStyle::Double,
    ];
    let mut items = Vec::new();
    for i in 0..40 {
        let y = i as f32 * 30.0 + 5.0;
        let style = styles[i % 4];
        let offset = (i % 5) as f32 * 3.0 - 3.0;
        items.extend(outline_item(
            &outlined(5.0, offset, style),
            r(10.0, y, 60.0, 15.0),
        ));
        items.push(DisplayItem::Border {
            rect: r(80.0, y, 30.0, 15.0),
            widths: widths(3.0),
            colors: Edges::all(Color::BLACK),
            styles: Edges::all(style),
        });
    }
    let l = DisplayList {
        background: Color::WHITE,
        items,
    };
    let ix = DisplayIndex::build(&l);
    for scroll in [
        0.0, 1.0, 4.0, 5.5, 17.0, 29.0, 30.0, 61.0, 100.0, 333.0, 700.0, 1199.0,
    ] {
        for scale in [1.0, 2.0] {
            let at = Point { x: 0.0, y: scroll };
            let a = rasterize_viewport(&l, &f, 120, 60, scale, at);
            let b = rasterize_viewport_indexed(&l, &ix, &f, 120, 60, scale, at);
            assert!(a == b, "differs at scroll {scroll} scale {scale}");
        }
    }
    // An outline reaching into the viewport from above is visible: the box starts at y 100,
    // the ring's outer edge at 94, and the viewport starts at 96.
    let one = DisplayList {
        background: Color::WHITE,
        items: outline_item(
            &outlined(6.0, 0.0, BorderStyle::Solid),
            r(10.0, 100.0, 50.0, 20.0),
        )
        .into_iter()
        .collect(),
    };
    let ix = DisplayIndex::build(&one);
    let at = Point { x: 0.0, y: 96.0 };
    let img = rasterize_viewport_indexed(&one, &ix, &f, 80, 10, 1.0, at);
    assert_eq!(img.pixel(30, 0), RED_PX);
    assert_eq!(img.pixel(30, 5), WHITE_PX);
}
