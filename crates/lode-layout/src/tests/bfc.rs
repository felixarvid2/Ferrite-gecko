//! Block formatting contexts: boxes that establish one do not collapse their margins with their
//! children's, and are not collapsed through (CSS 2.1 §8.3.1, CSS Display 3 §2.7).

use lode_css::{ComputedStyle, Display, Overflow, Position, TransformFunction};

use super::*;

/// A parent styled by `f` holding a 10px child with margins 30 (top) and 20 (bottom), in a body
/// without margins. Returns (parent y, parent height, child y).
fn parent_with(f: impl FnOnce(&mut ComputedStyle)) -> (f32, f32, f32) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let mut ps = block();
    f(&mut ps);
    let parent = d.el(body, "div", ps);
    let child = d.el(
        parent,
        "div",
        ComputedStyle {
            margin: margins(30.0, 20.0),
            ..sized(10.0)
        },
    );
    let t = d.layout();
    let p = get(&t, parent).dimensions;
    (
        p.border_box().y,
        p.content.height,
        get(&t, child).dimensions.border_box().y,
    )
}

fn hidden_block() -> ComputedStyle {
    ComputedStyle {
        overflow_x: Overflow::Hidden,
        overflow_y: Overflow::Hidden,
        ..block()
    }
}

#[test]
fn child_margins_collapse_through_a_plain_parent_and_overflow_clip() {
    // Top and bottom margins escape (height auto): the parent is only the child's border box.
    assert_eq!(parent_with(|_| {}), (30.0, 10.0, 30.0));
    assert_eq!(
        parent_with(|s| {
            s.overflow_x = Overflow::Clip;
            s.overflow_y = Overflow::Clip;
        }),
        (30.0, 10.0, 30.0)
    );
    assert_eq!(
        parent_with(|s| s.overflow_x = Overflow::Visible),
        (30.0, 10.0, 30.0)
    );
}

#[test]
fn overflow_other_than_visible_and_clip_keeps_child_margins_inside() {
    for o in [Overflow::Hidden, Overflow::Scroll, Overflow::Auto] {
        let both = parent_with(|s| {
            s.overflow_x = o;
            s.overflow_y = o;
        });
        assert_eq!(both, (0.0, 60.0, 30.0), "{o:?}");
        // One axis is enough.
        assert_eq!(
            parent_with(|s| s.overflow_y = o),
            (0.0, 60.0, 30.0),
            "{o:?} y only"
        );
        assert_eq!(
            parent_with(|s| s.overflow_x = o),
            (0.0, 60.0, 30.0),
            "{o:?} x only"
        );
    }
}

#[test]
fn flow_root_keeps_child_margins_inside_but_transform_and_filter_do_not() {
    assert_eq!(
        parent_with(|s| s.display = Display::FlowRoot),
        (0.0, 60.0, 30.0)
    );
    // A transform or filter makes a stacking context and a containing block, not a block
    // formatting context: margins still collapse through.
    assert_eq!(
        parent_with(|s| s.transform = vec![TransformFunction::Scale(1.0, 1.0)]),
        (30.0, 10.0, 30.0)
    );
    assert_eq!(
        parent_with(|s| s.filter = vec![lode_css::FilterFunction::Opacity(0.5)]),
        (30.0, 10.0, 30.0)
    );
}

#[test]
fn out_of_flow_and_flex_item_keep_child_margins_inside() {
    let (_, h, cy) = parent_with(|s| s.position = Position::Absolute);
    assert_eq!((h, cy), (60.0, 30.0));

    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let flex = d.el(
        body,
        "div",
        ComputedStyle {
            display: Display::Flex,
            ..ComputedStyle::default()
        },
    );
    let item = d.el(flex, "div", block());
    let child = d.el(
        item,
        "div",
        ComputedStyle {
            margin: margins(30.0, 20.0),
            ..sized(10.0)
        },
    );
    let t = d.layout();
    assert_eq!(get(&t, item).dimensions.content.height, 60.0);
    assert_eq!(get(&t, child).dimensions.border_box().y, 30.0);
}

#[test]
fn bfc_root_still_collapses_its_own_margins_with_siblings() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let a = d.el(
        body,
        "div",
        ComputedStyle {
            margin: margins(0.0, 40.0),
            ..sized(10.0)
        },
    );
    let b = d.el(
        body,
        "div",
        ComputedStyle {
            margin: margins(25.0, 0.0),
            ..hidden_block()
        },
    );
    let t = d.layout();
    assert_eq!(get(&t, a).dimensions.border_box().y, 0.0);
    assert_eq!(get(&t, b).dimensions.border_box().y, 50.0);
}

#[test]
fn empty_bfc_root_does_not_collapse_through() {
    for bfc in [false, true] {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let mut es = ComputedStyle {
            margin: margins(30.0, 20.0),
            ..block()
        };
        if bfc {
            es.overflow_x = Overflow::Hidden;
            es.overflow_y = Overflow::Hidden;
        }
        d.el(body, "div", es);
        let next = d.el(body, "div", sized(10.0));
        let t = d.layout();
        let y = get(&t, next).dimensions.border_box().y;
        // BFC root: 30 + 0 + 20; plain (collapses through): max(30, 20).
        assert_eq!(y, if bfc { 50.0 } else { 30.0 }, "bfc={bfc}");
    }
}

#[test]
fn nested_bfc_roots_and_collapsing_inside_them() {
    // outer (hidden) > middle (plain, margin 10) > inner (margin 30, 5): middle and inner
    // collapse with each other but stay inside outer.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let outer = d.el(body, "div", hidden_block());
    let middle = d.el(
        outer,
        "div",
        ComputedStyle {
            margin: margins(10.0, 10.0),
            ..block()
        },
    );
    let inner = d.el(
        middle,
        "div",
        ComputedStyle {
            margin: margins(30.0, 5.0),
            ..sized(10.0)
        },
    );
    let t = d.layout();
    assert_eq!(get(&t, outer).dimensions.border_box().y, 0.0);
    assert_eq!(get(&t, middle).dimensions.border_box().y, 30.0);
    assert_eq!(get(&t, inner).dimensions.border_box().y, 30.0);
    // 30 above + 10 + max(5, 10) below.
    assert_eq!(get(&t, outer).dimensions.content.height, 50.0);

    // A BFC root inside a BFC root: the inner one keeps its child's margins too.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let outer = d.el(body, "div", hidden_block());
    let inner = d.el(
        outer,
        "div",
        ComputedStyle {
            display: Display::FlowRoot,
            ..block()
        },
    );
    let leaf = d.el(
        inner,
        "div",
        ComputedStyle {
            margin: margins(30.0, 20.0),
            ..sized(10.0)
        },
    );
    let t = d.layout();
    assert_eq!(get(&t, inner).dimensions.content.height, 60.0);
    assert_eq!(get(&t, outer).dimensions.content.height, 60.0);
    assert_eq!(get(&t, leaf).dimensions.border_box().y, 30.0);
}
