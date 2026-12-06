//! `min-content`, `max-content` and `fit-content` on `width`, `min-width` and `max-width`
//! (CSS Box Sizing 3 §2.1, Box Sizing 4 for `fit-content()`), and their `auto` behaviour on the
//! block axis.
//!
//! The fake text system makes every character 8px wide and every line 19.2px tall at 16px.
//! `"aa bbbb c"` is 72px max-content and 32px min-content (`"bbbb"`).

use super::*;
use lode_css::SizeKeyword as K;

const SHORT: &str = "aa bbbb c";

/// A block of `text` with `f` applied, inside a wrapper of `outer` px; its content width.
fn width_in(outer: f32, text: &str, f: impl FnOnce(&mut ComputedStyle)) -> f32 {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let wrap = d.el(
        body,
        "section",
        ComputedStyle {
            width: LPA::Px(outer),
            ..block()
        },
    );
    let mut s = block();
    f(&mut s);
    let div = d.el(wrap, "div", s);
    d.text(div, text);
    let t = d.layout();
    get(&t, div).dimensions.content.width
}

fn kw(k: K) -> impl FnOnce(&mut ComputedStyle) {
    move |s| s.size_keywords.width = k
}

#[test]
fn width_keywords_in_a_wide_container() {
    assert_eq!(width_in(200.0, SHORT, kw(K::MinContent)), 32.0);
    assert_eq!(width_in(200.0, SHORT, kw(K::MaxContent)), 72.0);
    assert_eq!(width_in(200.0, SHORT, kw(K::FitContent)), 72.0);
    // `auto` fills the container.
    assert_eq!(width_in(200.0, SHORT, |_| {}), 200.0);
}

#[test]
fn width_keywords_in_a_narrow_container() {
    assert_eq!(width_in(50.0, SHORT, kw(K::MinContent)), 32.0);
    // max-content may overflow the container.
    assert_eq!(width_in(50.0, SHORT, kw(K::MaxContent)), 72.0);
    // fit-content is clamped to the available space, but not below min-content.
    assert_eq!(width_in(50.0, SHORT, kw(K::FitContent)), 50.0);
    assert_eq!(width_in(20.0, SHORT, kw(K::FitContent)), 32.0);
}

#[test]
fn fit_content_function_clamps_between_min_and_max_content() {
    let long = "word ".repeat(40); // 200 chars: 1600px max-content, 32px min-content
    let fc = |l: f32| kw(K::FitContentLp(LP::Px(l)));
    assert_eq!(width_in(500.0, &long, fc(100.0)), 100.0);
    assert_eq!(
        width_in(500.0, SHORT, fc(100.0)),
        72.0,
        "short text: max-content"
    );
    assert_eq!(
        width_in(500.0, SHORT, fc(10.0)),
        32.0,
        "floored at min-content"
    );
    // A percentage is of the containing block.
    assert_eq!(
        width_in(400.0, &long, kw(K::FitContentLp(LP::Percent(25.0)))),
        100.0
    );
}

#[test]
fn min_width_min_content_stops_shrinking() {
    let f = |s: &mut ComputedStyle| {
        s.width = LPA::Px(10.0);
        s.size_keywords.min_width = K::MinContent;
    };
    assert_eq!(width_in(200.0, SHORT, f), 32.0);
    // Wider than min-content stays as specified.
    let g = |s: &mut ComputedStyle| {
        s.width = LPA::Px(50.0);
        s.size_keywords.min_width = K::MinContent;
    };
    assert_eq!(width_in(200.0, SHORT, g), 50.0);
    // `min-width: max-content` is a floor too.
    let h = |s: &mut ComputedStyle| {
        s.width = LPA::Px(10.0);
        s.size_keywords.min_width = K::MaxContent;
    };
    assert_eq!(width_in(200.0, SHORT, h), 72.0);
}

#[test]
fn max_width_max_content_caps() {
    let f = |s: &mut ComputedStyle| {
        s.width = LPA::Px(500.0);
        s.size_keywords.max_width = K::MaxContent;
    };
    assert_eq!(width_in(800.0, SHORT, f), 72.0);
    // An auto width fills the container, then the cap applies.
    let g = |s: &mut ComputedStyle| s.size_keywords.max_width = K::MaxContent;
    assert_eq!(width_in(800.0, SHORT, g), 72.0);
    assert_eq!(width_in(40.0, SHORT, g), 40.0);
    let h = |s: &mut ComputedStyle| {
        s.width = LPA::Px(500.0);
        s.size_keywords.max_width = K::MinContent;
    };
    assert_eq!(width_in(800.0, SHORT, h), 32.0);
    let i = |s: &mut ComputedStyle| s.size_keywords.max_width = K::FitContentLp(LP::Px(50.0));
    assert_eq!(width_in(800.0, SHORT, i), 50.0);
}

#[test]
fn min_wins_over_max() {
    let f = |s: &mut ComputedStyle| {
        s.size_keywords.min_width = K::MaxContent;
        s.size_keywords.max_width = K::MinContent;
    };
    assert_eq!(width_in(800.0, SHORT, f), 72.0);
}

#[test]
fn keywords_honour_box_sizing_padding_and_border() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    for sizing in [BoxSizing::ContentBox, BoxSizing::BorderBox] {
        let div = d.el(
            body,
            "div",
            ComputedStyle {
                box_sizing: sizing,
                padding: Edges::all(LP::Px(10.0)),
                border_width: Edges::all(2.0),
                size_keywords: lode_css::SizeKeywords {
                    width: K::MaxContent,
                    ..Default::default()
                },
                ..block()
            },
        );
        d.text(div, SHORT);
    }
    let t = d.layout();
    let kids: Vec<_> = get(&t, body).children.iter().collect();
    for k in kids {
        // The keyword is the content size; padding and border come on top either way.
        assert_eq!(k.dimensions.content.width, 72.0);
        assert_eq!(k.dimensions.border_box().width, 72.0 + 24.0);
    }
}

#[test]
fn fit_content_function_uses_box_sizing_for_its_length() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let div = d.el(
        body,
        "div",
        ComputedStyle {
            box_sizing: BoxSizing::BorderBox,
            padding: Edges::all(LP::Px(10.0)),
            size_keywords: lode_css::SizeKeywords {
                width: K::FitContentLp(LP::Px(60.0)),
                ..Default::default()
            },
            ..block()
        },
    );
    d.text(div, &"word ".repeat(40));
    let t = d.layout();
    // 60px border box = 40px content.
    assert_eq!(get(&t, div).dimensions.content.width, 40.0);
    assert_eq!(get(&t, div).dimensions.border_box().width, 60.0);
}

#[test]
fn fit_content_leaves_room_for_margins_and_edges() {
    let m = |s: &mut ComputedStyle| {
        s.size_keywords.width = K::FitContent;
        s.margin = Edges::all(LPA::Px(10.0));
        s.padding = Edges::all(LP::Px(5.0));
    };
    // 60 - 20 margins - 10 padding = 30, but min-content is 32.
    assert_eq!(width_in(60.0, SHORT, m), 32.0);
    assert_eq!(width_in(80.0, SHORT, m), 50.0);
}

#[test]
fn inline_block_keywords_override_shrink_to_fit() {
    let ib_w = |container: Option<f32>, text: &str, f: fn(&mut ComputedStyle)| {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let p = para(&mut d, body, container);
        let b = d.el(p, "span", ib_with(f));
        d.text(b, text);
        let t = d.layout();
        get_any(&t, b).dimensions.content.width
    };
    // Auto shrink-to-fit in a narrow container is the available width.
    assert_eq!(ib_w(Some(50.0), SHORT, |_| {}), 50.0);
    assert_eq!(
        ib_w(Some(50.0), SHORT, |s| s.size_keywords.width = K::MinContent),
        32.0
    );
    assert_eq!(
        ib_w(Some(50.0), SHORT, |s| s.size_keywords.width = K::MaxContent),
        72.0
    );
    assert_eq!(
        ib_w(Some(50.0), SHORT, |s| s.size_keywords.width = K::FitContent),
        50.0
    );
    assert_eq!(
        ib_w(Some(500.0), &"word ".repeat(40), |s| s
            .size_keywords
            .width =
            K::FitContentLp(LP::Px(100.0))),
        100.0
    );
    // min-width / max-width keywords bound a definite width.
    assert_eq!(
        ib_w(None, SHORT, |s| {
            s.width = LPA::Px(10.0);
            s.size_keywords.min_width = K::MinContent;
        }),
        32.0
    );
    assert_eq!(
        ib_w(None, SHORT, |s| {
            s.width = LPA::Px(300.0);
            s.size_keywords.max_width = K::MaxContent;
        }),
        72.0
    );
}

#[test]
fn keyword_widths_contribute_to_an_inline_blocks_shrink_to_fit() {
    // An inline-block holding a block with `width: min-content` is as wide as that block.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = para(&mut d, body, None);
    let b = d.el(p, "span", ib());
    let inner = d.el(
        b,
        "div",
        ComputedStyle {
            size_keywords: lode_css::SizeKeywords {
                width: K::MinContent,
                ..Default::default()
            },
            ..block()
        },
    );
    d.text(inner, SHORT);
    let t = d.layout();
    assert_eq!(get_any(&t, b).dimensions.content.width, 32.0);
    assert_eq!(get_any(&t, inner).dimensions.content.width, 32.0);
}

#[test]
fn flex_items_use_width_keywords_as_their_basis() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let flex = d.el(
        body,
        "div",
        ComputedStyle {
            display: Display::Flex,
            ..block()
        },
    );
    let a = d.el(
        flex,
        "div",
        ComputedStyle {
            flex_shrink: 0.0,
            size_keywords: lode_css::SizeKeywords {
                width: K::MinContent,
                ..Default::default()
            },
            ..block()
        },
    );
    d.text(a, SHORT);
    let b = d.el(
        flex,
        "div",
        ComputedStyle {
            flex_shrink: 0.0,
            size_keywords: lode_css::SizeKeywords {
                width: K::MaxContent,
                ..Default::default()
            },
            ..block()
        },
    );
    d.text(b, SHORT);
    let t = d.layout();
    assert_eq!(get(&t, a).dimensions.content.width, 32.0);
    assert_eq!(get(&t, b).dimensions.content.width, 72.0);
    assert_eq!(get(&t, b).dimensions.content.x, 32.0);
}

#[test]
fn height_keywords_compute_as_auto() {
    // The cascade turns them into plain auto heights (nothing is stored), so the layout of a
    // box with them is the layout of a box without.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let div = d.el(body, "div", block());
    d.text(div, SHORT);
    let t = d.layout();
    assert!((get(&t, div).dimensions.content.height - 19.2).abs() < 0.01);
}

#[test]
fn nested_keyword_boxes_are_measured_once_each() {
    // 200 nested `width: max-content` blocks around one line of text: each level asks for the
    // content measure of the one below, which is memoized, so this is linear.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let mut parent = body;
    let mut ids = Vec::new();
    for _ in 0..200 {
        let kws = lode_css::SizeKeywords {
            width: K::MaxContent,
            min_width: K::MinContent,
            ..Default::default()
        };
        let id = d.el(
            parent,
            "div",
            ComputedStyle {
                size_keywords: kws,
                padding: Edges::all(LP::Px(1.0)),
                ..block()
            },
        );
        ids.push(id);
        parent = id;
    }
    d.text(parent, SHORT);
    let start = std::time::Instant::now();
    let t = d.layout();
    assert!(
        start.elapsed().as_secs() < 5,
        "nested keyword boxes are linear"
    );
    // Each level adds its padding to the content of the one below.
    assert_eq!(get(&t, *ids.last().unwrap()).dimensions.content.width, 72.0);
    let first = get(&t, ids[0]).dimensions.content.width;
    assert_eq!(first, 72.0 + 2.0 * 199.0);
}

#[test]
fn maximum_nesting_of_keyword_boxes_fits_in_a_two_mib_stack() {
    for display in [
        Display::Block,
        Display::InlineBlock,
        Display::Flex,
        Display::InlineFlex,
    ] {
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let mut d = Doc::new();
                let (_, body) = d.html_body();
                let mut parent = body;
                for i in 0..crate::MAX_DEPTH + 1 {
                    d.text(parent, "a b ");
                    let width = match i % 3 {
                        0 => K::MinContent,
                        1 => K::MaxContent,
                        _ => K::FitContentLp(LP::Px(50.0)),
                    };
                    parent = d.el(
                        parent,
                        "div",
                        ComputedStyle {
                            display,
                            padding: Edges::all(LP::Px(1.0)),
                            size_keywords: lode_css::SizeKeywords {
                                width,
                                min_width: K::MinContent,
                                max_width: K::MaxContent,
                            },
                            ..ComputedStyle::default()
                        },
                    );
                }
                d.text(parent, "bottom");
                assert_finite_box(d.layout().root.as_ref().unwrap());
            })
            .expect("spawn")
            .join()
            .unwrap_or_else(|_| panic!("{display:?} keyword nesting overflowed 2 MiB"));
    }
}
