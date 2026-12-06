//! Tests for mask groups: pixels, the coverage maths and the caps.

use super::*;
use lode_css::MaskComposite;
use lode_text::FontContext;

fn r(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

/// A layer filling `area` with one flat colour.
fn flat(color: Color, area: Rect, luminance: bool, composite: MaskComposite) -> MaskLayer {
    MaskLayer {
        luminance,
        composite,
        gradient: Some(MaskGradient {
            rect: Some(area),
            radii: CornerRadii::ZERO,
            tile: area,
            tiling: Tiling::both(area),
            shape: GradientShape::Linear {
                start: Point {
                    x: area.x,
                    y: area.y,
                },
                end: Point {
                    x: area.x,
                    y: area.y + area.height,
                },
            },
            repeat: false,
            stops: vec![
                ColorStop { offset: 0.0, color },
                ColorStop { offset: 1.0, color },
            ],
        }),
    }
}

fn masked(bounds: Rect, layers: Vec<MaskLayer>) -> DisplayList {
    DisplayList {
        background: Color::WHITE,
        items: vec![
            DisplayItem::PushMask {
                bounds,
                area: None,
                layers,
            },
            DisplayItem::SolidRect {
                rect: bounds,
                color: Color::rgb(255, 0, 0),
            },
            DisplayItem::PopMask,
        ],
    }
}

fn render(list: &DisplayList, w: u32, h: u32) -> Image {
    rasterize_viewport(
        list,
        &FontContext::with_bundled_fonts(),
        w,
        h,
        1.0,
        Point { x: 0.0, y: 0.0 },
    )
}

fn px(img: &Image, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * img.width + x) * 4) as usize;
    [
        img.rgba[i],
        img.rgba[i + 1],
        img.rgba[i + 2],
        img.rgba[i + 3],
    ]
}

const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: Color = Color::rgb(0, 0, 0);

#[test]
fn an_opaque_layer_shows_the_content_and_a_clear_one_hides_it() {
    let b = r(0.0, 0.0, 20.0, 20.0);
    let img = render(
        &masked(b, vec![flat(BLACK, b, false, MaskComposite::Add)]),
        20,
        20,
    );
    assert_eq!(px(&img, 10, 10), RED);
    let img = render(
        &masked(
            b,
            vec![flat(Color::TRANSPARENT, b, false, MaskComposite::Add)],
        ),
        20,
        20,
    );
    assert_eq!(px(&img, 10, 10), WHITE);
}

#[test]
fn luminance_is_weighted_by_alpha() {
    let b = r(0.0, 0.0, 20.0, 20.0);
    let white_half = Color {
        r: 255,
        g: 255,
        b: 255,
        a: 128,
    };
    let img = render(
        &masked(b, vec![flat(white_half, b, true, MaskComposite::Add)]),
        20,
        20,
    );
    let p = px(&img, 10, 10);
    // Half covered: red over white at 50 %.
    assert_eq!(p[0], 255);
    assert!((120..135).contains(&p[1]), "{p:?}");
    // The luminance of pure green is 0.7154.
    let green = Color::rgb(0, 255, 0);
    let img = render(
        &masked(b, vec![flat(green, b, true, MaskComposite::Add)]),
        20,
        20,
    );
    let p = px(&img, 10, 10);
    assert!((60..80).contains(&p[1]), "{p:?}");
}

#[test]
fn the_composite_of_the_last_layer_is_ignored() {
    let b = r(0.0, 0.0, 20.0, 20.0);
    for op in [
        MaskComposite::Add,
        MaskComposite::Subtract,
        MaskComposite::Intersect,
        MaskComposite::Exclude,
    ] {
        let img = render(&masked(b, vec![flat(BLACK, b, false, op)]), 20, 20);
        assert_eq!(px(&img, 10, 10), RED, "{op:?}");
    }
}

#[test]
fn a_layer_subtracts_from_the_ones_below() {
    let b = r(0.0, 0.0, 20.0, 20.0);
    let top = flat(BLACK, b, false, MaskComposite::Subtract);
    let below = flat(BLACK, b, false, MaskComposite::Add);
    // Fully covered minus fully covered is nothing.
    let img = render(&masked(b, vec![top, below]), 20, 20);
    assert_eq!(px(&img, 10, 10), WHITE);
}

#[test]
fn a_group_over_the_pixel_cap_paints_nothing() {
    // 4200 x 4100 px is over MAX_MASK_PIXELS: the red box is not painted, and in particular
    // not painted unmasked.
    let (w, h) = (4200u32, 4100u32);
    assert!(u64::from(w) * u64::from(h) > MAX_MASK_PIXELS);
    let b = r(0.0, 0.0, w as f32, h as f32);
    let img = render(
        &masked(b, vec![flat(BLACK, b, false, MaskComposite::Add)]),
        w,
        h,
    );
    assert_eq!(px(&img, 100, 100), WHITE);
    // Exactly at the cap it paints.
    let (w, h) = (4096u32, 4096u32);
    let b = r(0.0, 0.0, w as f32, h as f32);
    let img = render(
        &masked(b, vec![flat(BLACK, b, false, MaskComposite::Add)]),
        w,
        h,
    );
    assert_eq!(px(&img, 100, 100), RED);
}

#[test]
fn degenerate_groups_are_harmless() {
    let b = r(0.0, 0.0, 20.0, 20.0);
    let mut list = masked(b, vec![flat(BLACK, b, false, MaskComposite::Add)]);
    if let DisplayItem::PushMask { bounds, .. } = &mut list.items[0] {
        *bounds = r(f32::NAN, 0.0, f32::INFINITY, 20.0);
    }
    let img = render(&list, 20, 20);
    assert_eq!(px(&img, 10, 10), WHITE);
    // No layers: nothing is painted.
    let img = render(&masked(b, Vec::new()), 20, 20);
    assert_eq!(px(&img, 10, 10), WHITE);
    // An unmatched pop is ignored.
    let img = render(
        &DisplayList {
            background: Color::WHITE,
            items: vec![DisplayItem::PopMask],
        },
        4,
        4,
    );
    assert_eq!(px(&img, 1, 1), WHITE);
}
