//! Replaced `<img>` sizing and placement (CSS 2.2 §10.3.2, §10.3.4, §10.6.2, §10.4).
//!
//! The fake text system makes every character 8px wide and every line 19.2px tall at 16px.

use std::sync::Arc;

use lode_image::DecodedImage;

use super::*;
use crate::ImageMap;
use crate::layout_images;

fn image(w: u32, h: u32) -> Arc<DecodedImage> {
    Arc::new(
        DecodedImage::from_premultiplied(w, h, vec![255; (w * h * 4) as usize]).expect("image"),
    )
}

/// Lays out `<p>` containing an `<img>` with `style` (inline unless the style says otherwise),
/// whose image is `natural` (`None`: broken). Returns the box of the `img`.
fn img_box(natural: Option<(u32, u32)>, f: impl FnOnce(&mut ComputedStyle)) -> LayoutBox {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, Some(400.0));
    let mut s = inline();
    f(&mut s);
    let img = d.el(p, "img", s);
    let mut images = ImageMap::new();
    if let Some((w, h)) = natural {
        images.insert(img, image(w, h));
    }
    let t = layout_images(&d.doc, &d.styles, &FakeText, VIEWPORT, None, &images);
    get_any(&t, img).clone()
}

fn size_of(b: &LayoutBox) -> (f32, f32) {
    (b.dimensions.content.width, b.dimensions.content.height)
}

#[test]
fn natural_size_is_the_default() {
    let b = img_box(Some((30, 20)), |_| {});
    assert_eq!(size_of(&b), (30.0, 20.0));
    assert!(b.replaced.as_ref().is_some_and(|r| r.image.is_some()));
}

#[test]
fn width_alone_keeps_the_ratio_and_height_alone_too() {
    let b = img_box(Some((30, 20)), |s| s.width = LPA::Px(60.0));
    assert_eq!(size_of(&b), (60.0, 40.0));
    let b = img_box(Some((30, 20)), |s| s.height = LPA::Px(10.0));
    assert_eq!(size_of(&b), (15.0, 10.0));
}

#[test]
fn both_sizes_stretch_the_image() {
    let b = img_box(Some((30, 20)), |s| {
        s.width = LPA::Px(7.0);
        s.height = LPA::Px(90.0);
    });
    assert_eq!(size_of(&b), (7.0, 90.0));
}

#[test]
fn percentage_width_resolves_against_the_containing_block() {
    // The paragraph is 400 wide.
    let b = img_box(Some((30, 20)), |s| s.width = LPA::Percent(50.0));
    assert_eq!(size_of(&b), (200.0, 400.0 / 3.0));
}

#[test]
fn max_width_scales_down_with_the_ratio() {
    let b = img_box(Some((300, 150)), |s| s.max_width = LPA::Px(100.0));
    assert_eq!(size_of(&b), (100.0, 50.0));
    // The responsive idiom: `max-width: 100%` of a 400 wide block, image 1000 wide.
    let b = img_box(Some((1000, 500)), |s| s.max_width = LPA::Percent(100.0));
    assert_eq!(size_of(&b), (400.0, 200.0));
}

#[test]
fn min_width_scales_up_with_the_ratio() {
    let b = img_box(Some((10, 20)), |s| s.min_width = LPA::Px(40.0));
    assert_eq!(size_of(&b), (40.0, 80.0));
}

#[test]
fn min_and_max_clamp_a_given_size() {
    let b = img_box(Some((30, 20)), |s| {
        s.width = LPA::Px(500.0);
        s.max_width = LPA::Px(120.0);
    });
    assert_eq!(size_of(&b), (120.0, 80.0));
}

#[test]
fn aspect_ratio_property_replaces_the_natural_ratio() {
    let b = img_box(Some((30, 20)), |s| {
        s.aspect_ratio = Some(1.0);
        s.width = LPA::Px(50.0);
    });
    assert_eq!(size_of(&b), (50.0, 50.0));
    // Without a size: the natural width and the height from the ratio.
    let b = img_box(Some((30, 20)), |s| s.aspect_ratio = Some(2.0));
    assert_eq!(size_of(&b), (30.0, 15.0));
}

#[test]
fn box_sizing_border_box_counts_padding_and_border() {
    let b = img_box(Some((30, 20)), |s| {
        s.box_sizing = BoxSizing::BorderBox;
        s.width = LPA::Px(60.0);
        s.padding.left = LP::Px(5.0);
        s.padding.right = LP::Px(5.0);
        s.border_width.left = 2.0;
        s.border_width.right = 2.0;
    });
    // Content 46 wide, height from the ratio of the content box.
    assert_eq!(b.dimensions.content.width, 46.0);
    assert!(approx(b.dimensions.content.height, 46.0 * 20.0 / 30.0));
}

#[test]
fn broken_image_keeps_its_specified_size_or_is_empty() {
    let b = img_box(None, |s| {
        s.width = LPA::Px(30.0);
        s.height = LPA::Px(20.0);
    });
    assert_eq!(size_of(&b), (30.0, 20.0));
    assert!(b.replaced.as_ref().is_some_and(|r| r.image.is_none()));
    // Width only, no natural ratio: height 0.
    let b = img_box(None, |s| s.width = LPA::Px(30.0));
    assert_eq!(size_of(&b), (30.0, 0.0));
    // Nothing specified: 0 x 0.
    let b = img_box(None, |_| {});
    assert_eq!(size_of(&b), (0.0, 0.0));
}

#[test]
fn inline_image_sits_on_the_baseline_and_makes_the_line_tall() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, Some(400.0));
    d.text(p, "ab");
    let img = d.el(p, "img", inline());
    d.text(p, "cd");
    let mut images = ImageMap::new();
    images.insert(img, image(20, 50));
    let t = layout_images(&d.doc, &d.styles, &FakeText, VIEWPORT, None, &images);
    let pb = get(&t, p);
    assert_eq!(pb.lines.len(), 1);
    let line = &pb.lines[0];
    assert_eq!(line.atomics.len(), 1);
    let im = &line.atomics[0].layout;
    // Its bottom margin edge is the baseline (§10.8): the line holds the 50 px above it.
    let m = im.dimensions.margin_box();
    assert!(
        approx(m.y + m.height, line.baseline),
        "{m:?} {}",
        line.baseline
    );
    assert!(pb.dimensions.content.height >= 50.0);
    // Placed between the two text runs: 16 px of "ab" before it.
    assert!(approx(m.x, pb.dimensions.content.x + 16.0));
}

#[test]
fn block_image_is_block_level_and_auto_margins_centre_it() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let mut s = block();
    s.margin.left = LPA::Auto;
    s.margin.right = LPA::Auto;
    let img = d.el(body, "img", s);
    let below = d.el(body, "div", sized(10.0));
    let mut images = ImageMap::new();
    images.insert(img, image(100, 40));
    let t = layout_images(&d.doc, &d.styles, &FakeText, VIEWPORT, None, &images);
    let b = get(&t, img);
    assert_eq!(size_of(b), (100.0, 40.0));
    // 800 wide viewport: centred.
    assert!(approx(b.dimensions.content.x, 350.0));
    // No baseline gap: the next block starts right below.
    assert!(approx(get(&t, below).dimensions.border_box().y, 40.0));
    assert!(b.lines.is_empty() && b.children.is_empty());
}

#[test]
fn block_image_does_not_stretch_to_the_container() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let img = d.el(body, "img", block());
    let mut images = ImageMap::new();
    images.insert(img, image(100, 40));
    let t = layout_images(&d.doc, &d.styles, &FakeText, VIEWPORT, None, &images);
    assert_eq!(size_of(get(&t, img)), (100.0, 40.0));
}

#[test]
fn image_contributes_its_width_to_shrink_to_fit() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let holder = d.el(p, "span", ib());
    let img = d.el(holder, "img", inline());
    let mut images = ImageMap::new();
    images.insert(img, image(70, 10));
    let t = layout_images(&d.doc, &d.styles, &FakeText, VIEWPORT, None, &images);
    assert_eq!(get_any(&t, holder).dimensions.content.width, 70.0);
}

#[test]
fn image_children_and_generated_content_are_ignored() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, Some(400.0));
    let img = d.el(p, "img", inline());
    d.text(img, "fallback");
    let mut images = ImageMap::new();
    images.insert(img, image(5, 5));
    let t = layout_images(&d.doc, &d.styles, &FakeText, VIEWPORT, None, &images);
    let b = get_any(&t, img);
    assert!(b.lines.is_empty() && b.children.is_empty());
    assert_eq!(size_of(b), (5.0, 5.0));
}

#[test]
fn no_image_map_means_broken_images() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, Some(400.0));
    let img = d.el(p, "img", inline());
    let t = d.layout();
    let b = get_any(&t, img);
    assert_eq!(size_of(b), (0.0, 0.0));
    assert!(b.replaced.is_some());
}

#[test]
fn huge_natural_sizes_stay_finite() {
    let b = img_box(Some((16384, 2048)), |s| s.width = LPA::Px(1e30));
    assert!(b.dimensions.content.width.is_finite() && b.dimensions.content.height.is_finite());
}
