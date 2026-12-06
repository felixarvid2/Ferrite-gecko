//! Floats: the placement of block boxes with `float: left | right` and their effect on the
//! flow. Lines are shortened around them (part 1b), `clear` moves a box below the floats it
//! clears (part 2a), and a box that establishes a block formatting context is as tall as its
//! floats (part 2b, CSS 2.1 §10.6.7).
//!
//! Fake metrics at 16px: 8px per character, a line is 19.2px tall.

use lode_css::{
    Clear, ComputedStyle, Display, Float, LengthPercentageAuto as LPA, Overflow, SizeKeyword as K,
};

use super::*;

fn floater(side: Float) -> ComputedStyle {
    ComputedStyle {
        display: Display::Block,
        float: side,
        ..ComputedStyle::default()
    }
}

fn with(mut s: ComputedStyle, f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    f(&mut s);
    s
}

/// A float `w` wide and `h` tall.
fn sized_float(side: Float, w: f32, h: f32) -> ComputedStyle {
    with(floater(side), |s| {
        s.width = LPA::Px(w);
        s.height = LPA::Px(h);
    })
}

/// (x, y, width, height) of a box's content box.
fn rect(b: &LayoutBox) -> (f32, f32, f32, f32) {
    let c = b.dimensions.content;
    (c.x, c.y, c.width, c.height)
}

#[test]
fn a_left_float_sits_at_the_left_edge_and_takes_no_flow_space() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let f = d.el(body, "div", sized_float(Float::Left, 100.0, 50.0));
    let after = d.el(body, "div", sized(30.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, f)), (0.0, 0.0, 100.0, 50.0));
    // The in-flow block after it starts at the top: the float takes no space.
    assert_eq!(rect(get(&t, after)), (0.0, 0.0, 800.0, 30.0));
    // The float adds nothing to the parent's height.
    assert_eq!(get(&t, body).dimensions.content.height, 30.0);
}

#[test]
fn left_floats_sit_side_by_side_until_one_does_not_fit() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(body, "div", sized_float(Float::Left, 100.0, 40.0));
    let b = d.el(body, "div", sized_float(Float::Left, 200.0, 30.0));
    // 100 + 200 + 600 > 800: below both floats, at the bottom of the lower one.
    let c = d.el(body, "div", sized_float(Float::Left, 600.0, 10.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, a)), (0.0, 0.0, 100.0, 40.0));
    assert_eq!(rect(get(&t, b)), (100.0, 0.0, 200.0, 30.0));
    assert_eq!(rect(get(&t, c)), (0.0, 40.0, 600.0, 10.0));
}

#[test]
fn right_floats_sit_against_the_right_edge() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(body, "div", sized_float(Float::Right, 150.0, 20.0));
    let b = d.el(body, "div", sized_float(Float::Right, 60.0, 20.0));
    let left = d.el(body, "div", sized_float(Float::Left, 100.0, 20.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, a)), (650.0, 0.0, 150.0, 20.0));
    // Beside the first right float, on its left.
    assert_eq!(rect(get(&t, b)), (590.0, 0.0, 60.0, 20.0));
    // A left float starts at the left edge, whatever right floats are there.
    assert_eq!(rect(get(&t, left)), (0.0, 0.0, 100.0, 20.0));
}

#[test]
fn a_float_moves_below_the_floats_it_does_not_fit_beside() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(body, "div", sized_float(Float::Left, 500.0, 100.0));
    let b = d.el(body, "div", sized_float(Float::Left, 400.0, 20.0));
    // It fits beside the first float, above the second one's bottom.
    let c = d.el(body, "div", sized_float(Float::Left, 100.0, 5.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, a)), (0.0, 0.0, 500.0, 100.0));
    assert_eq!(rect(get(&t, b)), (0.0, 100.0, 400.0, 20.0));
    assert_eq!(rect(get(&t, c)), (500.0, 0.0, 100.0, 5.0));
}

#[test]
fn a_float_without_a_width_shrinks_to_fit_its_text() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let f = d.el(body, "div", floater(Float::Left));
    d.text(f, "aa bbbb c");
    let t = d.layout();
    // max-content is 72px ("aa bbbb c" is 9 characters).
    assert_eq!(rect(get(&t, f)), (0.0, 0.0, 72.0, 19.2));
}

#[test]
fn a_float_wider_than_the_content_box_overflows_on_its_side() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let left = d.el(body, "div", sized_float(Float::Left, 900.0, 10.0));
    let right = d.el(body, "div", sized_float(Float::Right, 900.0, 10.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, left)), (0.0, 0.0, 900.0, 10.0));
    // Below the left float: its right edge is at -100.
    assert_eq!(rect(get(&t, right)), (-100.0, 10.0, 900.0, 10.0));
}

#[test]
fn float_margins_do_not_collapse_nor_move_the_flow() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let f = d.el(
        body,
        "div",
        with(sized_float(Float::Left, 100.0, 20.0), |s| {
            s.margin = margins(20.0, 0.0);
        }),
    );
    let after = d.el(body, "div", sized(10.0));
    let t = d.layout();
    // The margin box's top is the flow position; the content box is below its margin.
    assert_eq!(rect(get(&t, f)), (0.0, 20.0, 100.0, 20.0));
    assert_eq!(rect(get(&t, after)), (0.0, 0.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 10.0);
}

#[test]
fn a_float_does_not_add_to_the_intrinsic_widths_of_its_parent() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", block());
    d.text(p, "x ");
    let ib = d.el(
        p,
        "div",
        with(inline(), |s| {
            s.display = Display::InlineBlock;
            s.size_keywords.width = K::MaxContent;
        }),
    );
    d.el(ib, "div", sized_float(Float::Left, 500.0, 10.0));
    d.text(ib, "aa");
    let t = d.layout();
    // The float is 500px wide but takes no space: only "aa" counts (16px).
    assert_eq!(get_any(&t, ib).dimensions.content.width, 16.0);
}

#[test]
fn floats_beyond_the_cap_are_laid_out_in_flow() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let mut all = Vec::new();
    for _ in 0..=crate::block::MAX_FLOATS {
        all.push(d.el(body, "div", sized_float(Float::Left, 100.0, 10.0)));
    }
    let t = d.layout();
    // The first MAX_FLOATS floats take no space; the last one is in flow and is the only
    // content of the body, so the body is as tall as it.
    assert_eq!(rect(get(&t, all[0])), (0.0, 0.0, 100.0, 10.0));
    assert_eq!(
        rect(get(&t, all[crate::block::MAX_FLOATS])),
        (0.0, 0.0, 100.0, 10.0)
    );
    assert_eq!(get(&t, body).dimensions.content.height, 10.0);
}

#[test]
fn float_has_no_effect_on_a_flex_item() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let flex = d.el(body, "div", with(block(), |s| s.display = Display::Flex));
    let a = d.el(flex, "div", with(sized(20.0), |s| s.width = LPA::Px(100.0)));
    let b = d.el(
        flex,
        "div",
        with(sized_float(Float::Left, 50.0, 20.0), |s| {
            s.display = Display::Block;
        }),
    );
    let t = d.layout();
    assert_eq!(rect(get(&t, a)), (0.0, 0.0, 100.0, 20.0));
    // An ordinary flex item beside the first one, not floated.
    assert_eq!(rect(get(&t, b)), (100.0, 0.0, 50.0, 20.0));
}

#[test]
fn hostile_float_sizes_stay_finite() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let f = d.el(
        body,
        "div",
        with(sized_float(Float::Right, 1e30, 1e30), |s| {
            s.margin.top = LPA::Px(-1e30);
            s.margin.left = LPA::Px(1e30);
        }),
    );
    let g = d.el(body, "div", sized_float(Float::Left, f32::MAX, f32::MAX));
    let t = d.layout();
    for b in [get(&t, f), get(&t, g)] {
        let c = b.dimensions.content;
        assert!(
            c.x.is_finite() && c.y.is_finite() && c.width.is_finite() && c.height.is_finite(),
            "{c:?}"
        );
        assert!(c.width >= 0.0 && c.height >= 0.0, "{c:?}");
    }
}

#[test]
fn a_float_inside_a_float_is_placed_in_its_parent() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let outer = d.el(
        body,
        "div",
        with(floater(Float::Left), |s| s.width = LPA::Px(300.0)),
    );
    let inner = d.el(outer, "div", sized_float(Float::Left, 100.0, 40.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, inner)), (0.0, 0.0, 100.0, 40.0));
    // The outer float's margins do not collapse with the inner box's (it is a formatting
    // context root) and it is as tall as the inner float (CSS 2.1 §10.6.7).
    assert_eq!(get(&t, outer).dimensions.content.height, 40.0);
}

/// A block that establishes a block formatting context through `overflow: hidden`.
fn hidden() -> ComputedStyle {
    with(block(), |s| {
        s.overflow_x = Overflow::Hidden;
        s.overflow_y = Overflow::Hidden;
    })
}

#[test]
fn a_box_that_establishes_a_block_formatting_context_contains_its_floats() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let wrapper = d.el(body, "div", hidden());
    d.el(wrapper, "div", sized_float(Float::Left, 100.0, 50.0));
    let after = d.el(body, "div", sized(10.0));
    let t = d.layout();
    // The wrapper grows to the bottom margin edge of its float.
    assert_eq!(get(&t, wrapper).dimensions.content.height, 50.0);
    // The content after it starts below the float, not level with it.
    assert_eq!(rect(get(&t, after)), (0.0, 50.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 60.0);
}

#[test]
fn flow_root_contains_its_floats() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let wrapper = d.el(
        body,
        "div",
        with(block(), |s| s.display = Display::FlowRoot),
    );
    d.el(wrapper, "div", sized_float(Float::Right, 80.0, 30.0));
    let t = d.layout();
    assert_eq!(get(&t, wrapper).dimensions.content.height, 30.0);
}

#[test]
fn containment_includes_the_bottom_margin_edge_of_the_float() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let wrapper = d.el(body, "div", hidden());
    d.el(
        wrapper,
        "div",
        with(sized_float(Float::Left, 100.0, 50.0), |s| {
            s.margin = margins(0.0, 10.0);
        }),
    );
    let t = d.layout();
    // 50 of border box plus the 10px bottom margin.
    assert_eq!(get(&t, wrapper).dimensions.content.height, 60.0);
}

#[test]
fn taller_in_flow_content_still_decides_the_height() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let wrapper = d.el(body, "div", hidden());
    d.el(wrapper, "div", sized_float(Float::Left, 100.0, 30.0));
    d.el(wrapper, "div", sized(80.0));
    let t = d.layout();
    // The in-flow content is taller than the float.
    assert_eq!(get(&t, wrapper).dimensions.content.height, 80.0);
}

#[test]
fn a_definite_height_ignores_its_floats() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let wrapper = d.el(
        body,
        "div",
        with(sized(20.0), |s| {
            s.overflow_x = Overflow::Hidden;
            s.overflow_y = Overflow::Hidden;
        }),
    );
    d.el(wrapper, "div", sized_float(Float::Left, 100.0, 50.0));
    let after = d.el(body, "div", sized(10.0));
    let t = d.layout();
    // The float overflows the 20px-tall wrapper; the content after it follows the wrapper.
    assert_eq!(get(&t, wrapper).dimensions.content.height, 20.0);
    assert_eq!(rect(get(&t, after)), (0.0, 20.0, 800.0, 10.0));
}

#[test]
fn max_height_clamps_the_height_of_the_floats() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let wrapper = d.el(
        body,
        "div",
        with(hidden(), |s| s.max_height = LPA::Px(30.0)),
    );
    d.el(wrapper, "div", sized_float(Float::Left, 100.0, 50.0));
    let t = d.layout();
    // The floats overflow the wrapper, which is capped by `max-height`.
    assert_eq!(get(&t, wrapper).dimensions.content.height, 30.0);
}

#[test]
fn size_containment_ignores_its_floats() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let wrapper = d.el(
        body,
        "div",
        with(hidden(), |s| {
            s.container_type = lode_css::ContainerType::Size
        }),
    );
    d.el(wrapper, "div", sized_float(Float::Left, 100.0, 50.0));
    let t = d.layout();
    assert_eq!(get(&t, wrapper).dimensions.content.height, 0.0);
}

/// A block `h` tall that fills the width, with `clear`.
fn sized_clear(side: Clear, h: f32) -> ComputedStyle {
    with(sized(h), |s| s.clear = side)
}

#[test]
fn clear_moves_a_block_below_the_left_floats_it_clears() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let f = d.el(body, "div", sized_float(Float::Left, 100.0, 50.0));
    let clear = d.el(body, "div", sized_clear(Clear::Left, 30.0));
    let after = d.el(body, "div", sized(10.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, f)), (0.0, 0.0, 100.0, 50.0));
    // Its top border edge is at the bottom margin edge of the float.
    assert_eq!(rect(get(&t, clear)), (0.0, 50.0, 800.0, 30.0));
    // The flow continues below it, so the parent's height includes the clearance.
    assert_eq!(rect(get(&t, after)), (0.0, 80.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 90.0);
}

#[test]
fn clear_none_leaves_a_block_in_flow_beside_a_float() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", sized_float(Float::Left, 100.0, 50.0));
    let after = d.el(body, "div", sized_clear(Clear::None, 30.0));
    let t = d.layout();
    // Part 1b is not done: a block is not moved beside a float, only `clear` moves it.
    assert_eq!(rect(get(&t, after)), (0.0, 0.0, 800.0, 30.0));
    assert_eq!(get(&t, body).dimensions.content.height, 30.0);
}

#[test]
fn clear_left_ignores_right_floats_and_clear_right_ignores_left_floats() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", sized_float(Float::Right, 100.0, 50.0));
    let left = d.el(body, "div", sized_clear(Clear::Left, 10.0));
    let right = d.el(body, "div", sized_clear(Clear::Right, 10.0));
    let t = d.layout();
    // The left-cleared box stays beside the right float; the right-cleared one moves
    // below it, and the flow after it follows.
    assert_eq!(rect(get(&t, left)), (0.0, 0.0, 800.0, 10.0));
    assert_eq!(rect(get(&t, right)), (0.0, 50.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 60.0);
}

#[test]
fn clear_both_moves_below_the_lowest_float_on_either_side() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let left = d.el(body, "div", sized_float(Float::Left, 100.0, 30.0));
    let right = d.el(body, "div", sized_float(Float::Right, 120.0, 60.0));
    let clear = d.el(body, "div", sized_clear(Clear::Both, 10.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, left)), (0.0, 0.0, 100.0, 30.0));
    assert_eq!(rect(get(&t, right)), (680.0, 0.0, 120.0, 60.0));
    // The right float is taller, so it decides the clearance.
    assert_eq!(rect(get(&t, clear)), (0.0, 60.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 70.0);
}

#[test]
fn the_top_margin_still_applies_above_the_clearance() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", sized_float(Float::Left, 100.0, 100.0));
    let before = d.el(body, "div", sized(10.0));
    let clear = d.el(
        body,
        "div",
        with(sized_clear(Clear::Left, 10.0), |s| {
            s.margin = margins(20.0, 0.0);
        }),
    );
    let t = d.layout();
    assert_eq!(rect(get(&t, before)), (0.0, 0.0, 800.0, 10.0));
    // The top border edge is at the bottom margin edge of the float (100), not below
    // it by the 20px top margin: the hypothetical position was 30.
    assert_eq!(rect(get(&t, clear)), (0.0, 100.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 110.0);
}

#[test]
fn clear_does_not_move_a_box_that_is_already_below_the_floats() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", sized_float(Float::Left, 100.0, 50.0));
    let before = d.el(body, "div", sized(100.0));
    let clear = d.el(body, "div", sized_clear(Clear::Left, 10.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, before)), (0.0, 0.0, 800.0, 100.0));
    // No clearance: the hypothetical position (100) is already past the float (50).
    assert_eq!(rect(get(&t, clear)), (0.0, 100.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 110.0);
}

#[test]
fn clear_moves_a_box_below_a_float_that_moved_down() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(body, "div", sized_float(Float::Left, 100.0, 50.0));
    // 750 does not fit beside the first float: it moves below it.
    let b = d.el(body, "div", sized_float(Float::Left, 750.0, 20.0));
    let clear = d.el(body, "div", sized_clear(Clear::Left, 10.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, a)), (0.0, 0.0, 100.0, 50.0));
    assert_eq!(rect(get(&t, b)), (0.0, 50.0, 750.0, 20.0));
    assert_eq!(rect(get(&t, clear)), (0.0, 70.0, 800.0, 10.0));
}

#[test]
fn a_cleared_float_starts_below_the_floats_it_clears() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(body, "div", sized_float(Float::Left, 100.0, 50.0));
    let b = d.el(
        body,
        "div",
        with(sized_float(Float::Left, 100.0, 20.0), |s| {
            s.clear = Clear::Left;
        }),
    );
    let t = d.layout();
    assert_eq!(rect(get(&t, a)), (0.0, 0.0, 100.0, 50.0));
    // Beside the first float it would start at 0, so the clearance moves it below.
    assert_eq!(rect(get(&t, b)), (0.0, 50.0, 100.0, 20.0));
}

#[test]
fn clear_with_collapsed_margins_places_the_border_edge_at_the_float() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", sized_float(Float::Left, 100.0, 100.0));
    let before = d.el(
        body,
        "div",
        with(sized(10.0), |s| s.margin = margins(0.0, 30.0)),
    );
    let clear = d.el(
        body,
        "div",
        with(sized_clear(Clear::Left, 10.0), |s| {
            s.margin = margins(10.0, 0.0);
        }),
    );
    let t = d.layout();
    assert_eq!(rect(get(&t, before)), (0.0, 0.0, 800.0, 10.0));
    // The collapsed margin (30) is below the clearance, which puts the top border edge
    // at the float's bottom.
    assert_eq!(rect(get(&t, clear)), (0.0, 100.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 110.0);
}

#[test]
fn a_negative_top_margin_still_clears() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", sized_float(Float::Left, 100.0, 100.0));
    let clear = d.el(
        body,
        "div",
        with(sized_clear(Clear::Left, 10.0), |s| {
            s.margin = margins(-20.0, 0.0);
        }),
    );
    let t = d.layout();
    // The hypothetical position is -20, so the clearance is 120 and the border edge
    // still ends up at the float's bottom.
    assert_eq!(rect(get(&t, clear)), (0.0, 100.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 110.0);
}

#[test]
fn an_empty_cleared_block_makes_the_parent_tall_enough_for_the_float() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let f = d.el(body, "div", sized_float(Float::Left, 100.0, 50.0));
    let clear = d.el(body, "div", sized_clear(Clear::Both, 0.0));
    let after = d.el(body, "div", sized(10.0));
    let t = d.layout();
    assert_eq!(rect(get(&t, f)), (0.0, 0.0, 100.0, 50.0));
    // The empty box collapses through but still moves down: the classic clearfix.
    assert_eq!(rect(get(&t, clear)), (0.0, 50.0, 800.0, 0.0));
    assert_eq!(rect(get(&t, after)), (0.0, 50.0, 800.0, 10.0));
    assert_eq!(get(&t, body).dimensions.content.height, 60.0);
}

#[test]
fn clear_sees_the_floats_of_an_ancestors_flow() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", sized_float(Float::Left, 100.0, 100.0));
    let nested = d.el(body, "div", block());
    let clear = d.el(nested, "div", sized_clear(Clear::Left, 10.0));
    let t = d.layout();
    // The outer float reaches the nested block (part 1b): the cleared box is below it.
    assert_eq!(rect(get(&t, clear)), (0.0, 100.0, 800.0, 10.0));
}

#[test]
fn hostile_clearances_stay_finite() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    for i in 0..=crate::block::MAX_FLOATS {
        let h = if i % 2 == 0 { 1e30 } else { -1e30 };
        d.el(
            body,
            "div",
            with(sized_float(Float::Left, 1.0, h), |s| {
                s.margin.top = LPA::Px(if i % 3 == 0 { -1e30 } else { 1e30 });
            }),
        );
    }
    let clear = d.el(
        body,
        "div",
        with(sized_clear(Clear::Both, 10.0), |s| {
            s.margin.top = LPA::Px(f32::MAX);
        }),
    );
    let t = d.layout();
    let c = get(&t, clear).dimensions.content;
    assert!(
        c.x.is_finite() && c.y.is_finite() && c.width.is_finite() && c.height.is_finite(),
        "{c:?}"
    );
    assert!(c.width >= 0.0 && c.height >= 0.0, "{c:?}");
}
