//! Tests for `DisplayItem::Image`: drawing, scaling, clips, opacity layers, rounding and hostile
//! input; and the display list built for a replaced box.

use std::sync::Arc;

use super::*;
use lode_css::ComputedStyle;
use lode_image::DecodedImage;
use lode_layout::{BoxKind, Dimensions, LayoutBox, LayoutTree, ReplacedContent, Size};
use lode_text::FontContext;

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// `w` x `h` pixels, the left half `left`, the right half `right` (premultiplied, opaque).
fn halves(w: u32, h: u32, left: [u8; 4], right: [u8; 4]) -> Arc<DecodedImage> {
    let mut data = Vec::new();
    for _y in 0..h {
        for x in 0..w {
            data.extend_from_slice(if x < w / 2 { &left } else { &right });
        }
    }
    Arc::new(DecodedImage::from_premultiplied(w, h, data).unwrap())
}

fn item(rect: Rect, image: Arc<DecodedImage>, radii: CornerRadii) -> DisplayItem {
    DisplayItem::Image {
        rect,
        dest: rect,
        rendering: lode_css::ImageRendering::Auto,
        image,
        radii,
    }
}

fn paint(items: Vec<DisplayItem>, w: u32, h: u32) -> Image {
    let list = DisplayList {
        background: Color::WHITE,
        items,
    };
    rasterize(&list, &FontContext::with_bundled_fonts(), w, h, 1.0)
}

#[test]
fn unscaled_image_is_exact() {
    let img = paint(
        vec![item(
            r(2.0, 3.0, 4.0, 2.0),
            halves(4, 2, RED, BLUE),
            CornerRadii::ZERO,
        )],
        10,
        10,
    );
    assert_eq!(img.pixel(2, 3), RED);
    assert_eq!(img.pixel(3, 4), RED);
    assert_eq!(img.pixel(4, 3), BLUE);
    assert_eq!(img.pixel(5, 4), BLUE);
    assert_eq!(img.pixel(1, 3), WHITE);
    assert_eq!(img.pixel(6, 3), WHITE);
    assert_eq!(img.pixel(2, 2), WHITE);
    assert_eq!(img.pixel(2, 5), WHITE);
}

#[test]
fn enlarged_image_is_filtered_bilinearly() {
    // 2 x 1 stretched over 20 x 4: the middle blends red into blue, the ends are pure.
    let img = paint(
        vec![item(
            r(0.0, 0.0, 20.0, 4.0),
            halves(2, 1, RED, BLUE),
            CornerRadii::ZERO,
        )],
        20,
        4,
    );
    assert_eq!(img.pixel(1, 1), RED);
    assert_eq!(img.pixel(18, 1), BLUE);
    let mid = img.pixel(10, 1);
    assert!(
        mid[0] > 40 && mid[0] < 215 && mid[2] > 40 && mid[2] < 215,
        "{mid:?}"
    );
    // Monotone from red to blue.
    let mut last = 256;
    for x in 0..20 {
        let p = img.pixel(x, 1);
        assert!(i32::from(p[0]) <= last);
        last = i32::from(p[0]);
    }
}

#[test]
fn rounded_corners_are_cut_out() {
    let all = Radius { x: 10.0, y: 10.0 };
    let radii = CornerRadii {
        top_left: all,
        top_right: all,
        bottom_right: all,
        bottom_left: all,
    };
    let img = paint(
        vec![item(r(0.0, 0.0, 20.0, 20.0), halves(2, 2, RED, RED), radii)],
        20,
        20,
    );
    assert_eq!(img.pixel(10, 10), RED);
    assert_eq!(img.pixel(0, 0), WHITE);
    assert_eq!(img.pixel(19, 19), WHITE);
    assert_eq!(img.pixel(10, 0), RED);
}

#[test]
fn clip_and_opacity_layer_apply() {
    let im = halves(10, 10, RED, RED);
    let img = paint(
        vec![
            DisplayItem::PushClip {
                rect: r(0.0, 0.0, 5.0, 10.0),
            },
            item(r(0.0, 0.0, 10.0, 10.0), Arc::clone(&im), CornerRadii::ZERO),
            DisplayItem::PopClip,
        ],
        10,
        10,
    );
    assert_eq!(img.pixel(2, 5), RED);
    assert_eq!(img.pixel(7, 5), WHITE);
    let img = paint(
        vec![
            DisplayItem::PushLayer {
                bounds: r(0.0, 0.0, 10.0, 10.0),
                opacity: 0.5,
            },
            item(r(0.0, 0.0, 10.0, 10.0), im, CornerRadii::ZERO),
            DisplayItem::PopLayer,
        ],
        10,
        10,
    );
    let p = img.pixel(5, 5);
    assert!(
        p[0] >= 254 && (126..=130).contains(&p[1]) && (126..=130).contains(&p[2]),
        "{p:?}"
    );
}

#[test]
fn offscreen_degenerate_and_non_finite_rects_do_nothing() {
    let im = halves(2, 2, RED, RED);
    let bad = [
        r(100.0, 0.0, 5.0, 5.0),
        r(0.0, 0.0, 0.0, 5.0),
        r(0.0, 0.0, -3.0, 5.0),
        r(f32::NAN, 0.0, 5.0, 5.0),
        r(0.0, 0.0, f32::INFINITY, 5.0),
        r(0.0, 0.0, 1e30, 1e30),
    ];
    for rect in bad {
        let img = paint(vec![item(rect, Arc::clone(&im), CornerRadii::ZERO)], 10, 10);
        // A rect too large for the rasterizer paints nothing (it must not panic either).
        assert_eq!(img.pixel(5, 5), WHITE, "{rect:?}");
    }
}

fn replaced_box(rect: Rect, image: Option<Arc<DecodedImage>>) -> LayoutBox {
    LayoutBox {
        kind: BoxKind::InlineBlock,
        node: None,
        style: Box::new(ComputedStyle::default()),
        dimensions: Dimensions {
            content: rect,
            ..Default::default()
        },
        children: vec![],
        lines: vec![],
        marker: None,
        replaced: Some(ReplacedContent {
            image,
            control: None,
        }),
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

#[test]
fn a_replaced_box_emits_an_image_item_over_its_background() {
    let mut b = replaced_box(r(5.0, 5.0, 10.0, 10.0), Some(halves(2, 2, RED, BLUE)));
    b.style.background_color = Color::rgb(0, 255, 0);
    let list = build_display_list(&tree(b));
    let kinds: Vec<&str> = list
        .items
        .iter()
        .map(|i| match i {
            DisplayItem::SolidRect { .. } => "rect",
            DisplayItem::Image { .. } => "image",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["rect", "image"]);
}

#[test]
fn a_broken_or_hidden_replaced_box_emits_no_image() {
    let broken = replaced_box(r(5.0, 5.0, 10.0, 10.0), None);
    assert!(build_display_list(&tree(broken)).items.is_empty());
    let mut hidden = replaced_box(r(5.0, 5.0, 10.0, 10.0), Some(halves(2, 2, RED, BLUE)));
    hidden.style.visibility = lode_css::Visibility::Hidden;
    assert!(build_display_list(&tree(hidden)).items.is_empty());
    let empty = replaced_box(r(5.0, 5.0, 0.0, 10.0), Some(halves(2, 2, RED, BLUE)));
    assert!(build_display_list(&tree(empty)).items.is_empty());
}

#[test]
fn border_radius_rounds_the_content_edge() {
    let mut b = replaced_box(r(5.0, 5.0, 20.0, 20.0), Some(halves(2, 2, RED, RED)));
    let c = lode_css::CornerRadius {
        horizontal: lode_css::LengthPercentage::Px(10.0),
        vertical: lode_css::LengthPercentage::Px(10.0),
    };
    b.style.border_radius = lode_css::BorderRadius {
        top_left: c,
        top_right: c,
        bottom_right: c,
        bottom_left: c,
    };
    let list = build_display_list(&tree(b));
    let Some(DisplayItem::Image { radii, .. }) = list.items.last() else {
        panic!("{:?}", list.items);
    };
    assert!(!radii.is_zero());
}
