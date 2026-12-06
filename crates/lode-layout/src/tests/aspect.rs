//! `aspect-ratio` sizing of block and inline-block boxes (CSS Box Sizing 4 §7).
//!
//! The fake text system makes every character 8px wide and every line 19.2px tall at 16px.

use super::*;

fn ratio_block(ratio: f32, f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    let mut s = ComputedStyle {
        aspect_ratio: Some(ratio),
        ..block()
    };
    f(&mut s);
    s
}

fn ratio_ib(ratio: f32, f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    ib_with(|s| {
        s.aspect_ratio = Some(ratio);
        f(s);
    })
}

/// Lays out one `div` with `style` in the body and returns its content (width, height).
fn block_size(style: ComputedStyle) -> (f32, f32) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let div = d.el(body, "div", style);
    let t = d.layout();
    let c = get(&t, div).dimensions.content;
    (c.width, c.height)
}

/// Lays out one inline-block `style` in a paragraph and returns its content (width, height).
fn ib_size(style: ComputedStyle) -> (f32, f32) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let b = d.el(p, "span", style);
    let t = d.layout();
    let c = get_any(&t, b).dimensions.content;
    (c.width, c.height)
}

#[test]
fn definite_width_and_auto_height_give_the_height() {
    assert_eq!(
        block_size(ratio_block(2.0, |s| s.width = LPA::Px(200.0))),
        (200.0, 100.0)
    );
    assert_eq!(
        block_size(ratio_block(0.5, |s| s.width = LPA::Px(200.0))),
        (200.0, 400.0)
    );
    // Auto width resolves from the containing block (the 800px viewport).
    assert_eq!(block_size(ratio_block(4.0, |_| {})), (800.0, 200.0));
    // Without a ratio nothing changes.
    assert_eq!(block_size(block()), (800.0, 0.0));
}

#[test]
fn percentage_widths_and_heights() {
    assert_eq!(
        block_size(ratio_block(2.0, |s| s.width = LPA::Percent(50.0))),
        (400.0, 200.0)
    );
    // A percentage height of an indefinite containing block is auto: the ratio still applies.
    assert_eq!(
        block_size(ratio_block(2.0, |s| {
            s.width = LPA::Px(100.0);
            s.height = LPA::Percent(50.0);
        })),
        (100.0, 50.0)
    );
    // A definite containing height makes the percentage height definite.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let outer = d.el(body, "div", sized(200.0));
    // The paragraph is the inline-block's containing block: its height must be definite.
    let p = d.el(outer, "p", sized(200.0));
    let b = d.el(p, "span", ratio_ib(2.0, |s| s.height = LPA::Percent(50.0)));
    let t = d.layout();
    let c = get_any(&t, b).dimensions.content;
    assert_eq!((c.width, c.height), (200.0, 100.0));
}

#[test]
fn definite_height_and_auto_width() {
    // Inline-block: the width follows from the height.
    assert_eq!(
        ib_size(ratio_ib(2.0, |s| s.height = LPA::Px(100.0))),
        (200.0, 100.0)
    );
    assert_eq!(
        ib_size(ratio_ib(0.5, |s| s.height = LPA::Px(100.0))),
        (50.0, 100.0)
    );
    // The ratio wins over the shrink-to-fit width of the content.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let b = d.el(p, "span", ratio_ib(1.0, |s| s.height = LPA::Px(30.0)));
    d.text(b, "hello");
    let t = d.layout();
    assert_eq!(get_any(&t, b).dimensions.content.width, 30.0);
    // Block-level: an auto width stretches, the ratio only supplies a missing size.
    assert_eq!(
        block_size(ratio_block(2.0, |s| s.height = LPA::Px(100.0))),
        (800.0, 100.0)
    );
}

#[test]
fn inline_block_with_auto_width_and_height_uses_the_shrink_to_fit_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let b = d.el(p, "span", ratio_ib(2.0, |_| {}));
    d.text(b, "hello"); // 40px wide, one 19.2px line: the content is shorter than 20px
    let t = d.layout();
    let c = get_any(&t, b).dimensions.content;
    assert_eq!((c.width, c.height), (40.0, 20.0));
    // And a definite width.
    assert_eq!(
        ib_size(ratio_ib(2.0, |s| s.width = LPA::Px(60.0))),
        (60.0, 30.0)
    );
    // The inline-block's width also feeds its parent's shrink-to-fit width.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let outer = d.el(body, "div", ib_with(|_| {}));
    d.el(outer, "div", ratio_ib(2.0, |s| s.height = LPA::Px(50.0)));
    let t = d.layout();
    assert_eq!(get_any(&t, outer).dimensions.content.width, 100.0);
}

#[test]
fn min_and_max_sizes_clamp_both_axes() {
    assert_eq!(
        block_size(ratio_block(2.0, |s| {
            s.width = LPA::Px(200.0);
            s.max_height = LPA::Px(60.0);
        })),
        (200.0, 60.0)
    );
    assert_eq!(
        block_size(ratio_block(2.0, |s| {
            s.width = LPA::Px(200.0);
            s.min_height = LPA::Px(150.0);
        })),
        (200.0, 150.0)
    );
    // The width is clamped first, the ratio then follows the clamped width.
    assert_eq!(
        block_size(ratio_block(2.0, |s| s.max_width = LPA::Px(100.0))),
        (100.0, 50.0)
    );
    assert_eq!(
        block_size(ratio_block(2.0, |s| {
            s.width = LPA::Px(10.0);
            s.min_width = LPA::Px(80.0);
        })),
        (80.0, 40.0)
    );
    // Inline-block, height definite: the width is clamped and the height stays.
    assert_eq!(
        ib_size(ratio_ib(2.0, |s| {
            s.height = LPA::Px(100.0);
            s.max_width = LPA::Px(150.0);
        })),
        (150.0, 100.0)
    );
    assert_eq!(
        ib_size(ratio_ib(2.0, |s| {
            s.height = LPA::Px(100.0);
            s.min_width = LPA::Px(300.0);
        })),
        (300.0, 100.0)
    );
    // The height is clamped by its own limits before it gives the width.
    assert_eq!(
        ib_size(ratio_ib(2.0, |s| {
            s.height = LPA::Px(100.0);
            s.max_height = LPA::Px(40.0);
        })),
        (80.0, 40.0)
    );
}

#[test]
fn box_sizing_selects_the_box_the_ratio_applies_to() {
    let edges = |s: &mut ComputedStyle| {
        s.width = LPA::Px(200.0);
        s.padding = Edges::all(LP::Px(10.0));
        s.border_width = Edges::all(5.0);
    };
    // content-box: the content is 200 x 100, the border box 230 x 130.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(body, "div", ratio_block(2.0, edges));
    let t = d.layout();
    assert_eq!(get(&t, a).dimensions.content.height, 100.0);
    assert_eq!(get(&t, a).dimensions.border_box().height, 130.0);
    // border-box: the border box is 200 x 100, the content 170 x 70.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let b = d.el(
        body,
        "div",
        ratio_block(2.0, |s| {
            edges(s);
            s.box_sizing = BoxSizing::BorderBox;
        }),
    );
    let t = d.layout();
    let bb = get(&t, b).dimensions;
    assert_eq!((bb.content.width, bb.content.height), (170.0, 70.0));
    assert_eq!(
        (bb.border_box().width, bb.border_box().height),
        (200.0, 100.0)
    );
    // Inline-block border-box with a definite height: the border box is 200 x 100.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let c = d.el(
        p,
        "span",
        ratio_ib(2.0, |s| {
            s.height = LPA::Px(100.0);
            s.padding = Edges::all(LP::Px(10.0));
            s.border_width = Edges::all(5.0);
            s.box_sizing = BoxSizing::BorderBox;
        }),
    );
    let t = d.layout();
    let cb = get_any(&t, c).dimensions;
    assert_eq!(
        (cb.border_box().width, cb.border_box().height),
        (200.0, 100.0)
    );
    assert_eq!((cb.content.width, cb.content.height), (170.0, 70.0));
}

/// A 100px wide, ratio 1 box holding a 300px tall child, with `f` applied to the box.
fn tall_content(f: impl FnOnce(&mut ComputedStyle)) -> (f32, f32) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let b = d.el(
        body,
        "div",
        ratio_block(1.0, |s| {
            s.width = LPA::Px(100.0);
            f(s);
        }),
    );
    d.el(b, "div", sized(300.0));
    let after = d.el(body, "div", sized(10.0));
    let t = d.layout();
    // The next sibling starts below the grown box.
    let below = get(&t, after).dimensions.border_box().y;
    (get(&t, b).dimensions.content.height, below)
}

#[test]
fn content_taller_than_the_ratio_grows_the_box() {
    assert_eq!(tall_content(|_| {}), (300.0, 300.0));
    // Content that fits changes nothing.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let b = d.el(body, "div", ratio_block(1.0, |s| s.width = LPA::Px(100.0)));
    d.el(b, "div", sized(20.0));
    let t = d.layout();
    assert_eq!(get(&t, b).dimensions.content.height, 100.0);
    // Text content grows an inline-block too: 3 lines of 19.2px in a 20px wide box.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let b = d.el(p, "span", ratio_ib(1.0, |s| s.width = LPA::Px(20.0)));
    d.text(b, "ab cd ef");
    let t = d.layout();
    let h = get_any(&t, b).dimensions.content.height;
    assert!(approx(h, 3.0 * 19.2), "{h}");
}

#[test]
fn the_automatic_minimum_is_off_for_overflow_min_height_and_max_height() {
    for overflow in [Overflow::Hidden, Overflow::Scroll, Overflow::Auto] {
        assert_eq!(
            tall_content(|s| s.overflow_y = overflow),
            (100.0, 100.0),
            "{overflow:?}"
        );
    }
    // overflow-x alone does not matter for the block axis.
    assert_eq!(tall_content(|s| s.overflow_x = Overflow::Hidden).0, 300.0);
    // An explicit min-height replaces the automatic minimum.
    assert_eq!(tall_content(|s| s.min_height = LPA::Px(0.0)).0, 100.0);
    assert_eq!(tall_content(|s| s.min_height = LPA::Px(120.0)).0, 120.0);
    // max-height limits the growth.
    assert_eq!(tall_content(|s| s.max_height = LPA::Px(200.0)).0, 200.0);
    assert_eq!(tall_content(|s| s.max_height = LPA::Px(50.0)).0, 50.0);
    // A definite height is not a ratio-derived one: it never grows.
    assert_eq!(tall_content(|s| s.height = LPA::Px(100.0)).0, 100.0);
}

#[test]
fn hostile_values_stay_finite() {
    let sizes = [
        0.0f32,
        1e-30,
        1.0,
        1e9,
        1e30,
        f32::MAX,
        f32::NAN,
        f32::INFINITY,
    ];
    let ratios = [
        lode_css::MIN_ASPECT_RATIO,
        1e-30,
        1.0,
        lode_css::MAX_ASPECT_RATIO,
        1e30,
        f32::MAX,
        f32::NAN,
        f32::INFINITY,
        0.0,
        -1.0,
    ];
    for r in ratios {
        for w in sizes {
            for display_ib in [false, true] {
                let mut d = Doc::new();
                let (_, body) = d.html_body();
                let host = if display_ib {
                    para(&mut d, body, None)
                } else {
                    body
                };
                let style = |wd: LPA, ht: LPA| {
                    let mut s = ComputedStyle {
                        aspect_ratio: Some(r),
                        width: wd,
                        height: ht,
                        padding: Edges::all(LP::Px(w)),
                        ..if display_ib { ib() } else { block() }
                    };
                    s.box_sizing = BoxSizing::BorderBox;
                    s
                };
                let a = d.el(host, "div", style(LPA::Px(w), LPA::Auto));
                d.text(a, "x");
                let b = d.el(host, "div", style(LPA::Auto, LPA::Px(w)));
                d.text(b, "x");
                d.el(host, "div", style(LPA::Percent(w), LPA::Percent(w)));
                assert_finite_box(d.layout().root.as_ref().unwrap());
            }
        }
    }
}

#[test]
fn flex_items_tables_and_out_of_flow_boxes_ignore_the_ratio() {
    // A flex item keeps its content height (aspect-ratio is not applied to flex items).
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let flex = d.el(
        body,
        "div",
        ComputedStyle {
            display: Display::Flex,
            align_items: lode_css::AlignItems::FlexStart,
            ..ComputedStyle::default()
        },
    );
    let item = d.el(flex, "div", ratio_block(2.0, |s| s.width = LPA::Px(100.0)));
    let t = d.layout();
    assert_eq!(get(&t, item).dimensions.content.height, 0.0);
    // An absolutely positioned box too.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let abs = d.el(
        body,
        "div",
        ratio_block(2.0, |s| {
            s.width = LPA::Px(100.0);
            s.position = Position::Absolute;
        }),
    );
    let t = d.layout();
    assert_eq!(get(&t, abs).dimensions.content.height, 0.0);
}
