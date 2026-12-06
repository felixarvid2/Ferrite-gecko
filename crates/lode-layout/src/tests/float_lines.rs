//! Floats, part 1b: lines are shortened around floats (CSS 2.1 §9.5), floats reach nested
//! blocks that do not establish a block formatting context, and boxes that do are narrowed to
//! fit beside them.
//!
//! Fake metrics at 16px: 8px per character, a line is 19.2px tall. The viewport is 800px wide.

use lode_css::{
    Clear, ComputedStyle, Direction, Float, LengthPercentage, LengthPercentageAuto as LPA, Overflow,
};

use super::*;

fn with(mut s: ComputedStyle, f: impl FnOnce(&mut ComputedStyle)) -> ComputedStyle {
    f(&mut s);
    s
}

/// A float `w` wide and `h` tall.
fn float(side: Float, w: f32, h: f32) -> ComputedStyle {
    with(block(), |s| {
        s.float = side;
        s.width = LPA::Px(w);
        s.height = LPA::Px(h);
    })
}

fn hidden() -> ComputedStyle {
    with(block(), |s| {
        s.overflow_x = Overflow::Hidden;
        s.overflow_y = Overflow::Hidden;
    })
}

/// `n` words of 9 letters (72px) separated by a space: 80px per word but the last.
fn words(n: usize) -> String {
    vec!["aaaaaaaaa"; n].join(" ")
}

/// (x, y, width) of each line box.
fn line_rects(b: &LayoutBox) -> Vec<(f32, f32, f32)> {
    b.lines
        .iter()
        .map(|l| (l.rect.x, l.rect.y, l.rect.width))
        .collect()
}

/// The number of words on each line.
fn words_per_line(b: &LayoutBox) -> Vec<usize> {
    line_texts(b)
        .iter()
        .map(|t| t.split_whitespace().count())
        .collect()
}

/// The x of the first fragment and the right edge of the last one of every line.
fn extents(b: &LayoutBox) -> Vec<(f32, f32)> {
    b.lines
        .iter()
        .map(|l| {
            let first = l.fragments.first().map_or(0.0, |f| f.origin.x);
            let last = l.fragments.last().map_or(0.0, |f| f.origin.x + f.width);
            (first, last)
        })
        .collect()
}

fn setup(side: Float, w: f32, h: f32, n: usize) -> (LayoutTree, NodeId) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(side, w, h));
    let p = d.el(body, "div", block());
    d.text(p, &words(n));
    (d.layout(), p)
}

#[test]
fn a_left_float_shortens_the_lines_beside_it() {
    // 100 x 40 float: the lines at y = 0, 19.2 and 38.4 (the last one still reaches 40) are
    // 700 wide (8 words), then the text returns to the full width (10 words).
    let (t, p) = setup(Float::Left, 100.0, 40.0, 40);
    let p = get(&t, p);
    assert_eq!(words_per_line(p), vec![8, 8, 8, 10, 6]);
    let r = line_rects(p);
    for (i, l) in r.iter().enumerate().take(3) {
        assert!(approx(l.0, 100.0) && approx(l.2, 700.0), "line {i}: {l:?}");
    }
    assert!(approx(r[3].0, 0.0) && approx(r[3].2, 800.0), "{:?}", r[3]);
    assert!(approx(r[3].1, 57.6));
    // The text starts after the float.
    assert!(approx(extents(p)[0].0, 100.0));
    assert!(approx(extents(p)[3].0, 0.0));
}

#[test]
fn a_right_float_shortens_the_lines_from_the_right() {
    let (t, p) = setup(Float::Right, 100.0, 40.0, 40);
    let p = get(&t, p);
    assert_eq!(words_per_line(p), vec![8, 8, 8, 10, 6]);
    let r = line_rects(p);
    assert!(approx(r[0].0, 0.0) && approx(r[0].2, 700.0), "{:?}", r[0]);
    assert!(approx(r[3].2, 800.0));
    // Nothing reaches into the float at x = 700.
    for (i, (_, right)) in extents(p).iter().enumerate().take(3) {
        assert!(*right <= 700.0 + 1e-3, "line {i} ends at {right}");
    }
}

#[test]
fn floats_on_both_sides_shorten_from_both() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 100.0, 40.0));
    d.el(body, "div", float(Float::Right, 150.0, 20.0));
    let p = d.el(body, "div", block());
    d.text(p, &words(40));
    let t = d.layout();
    let p = get(&t, p);
    let r = line_rects(p);
    // First line (0 .. 19.2): both floats, 550 wide.
    assert!(approx(r[0].0, 100.0) && approx(r[0].2, 550.0), "{:?}", r[0]);
    // The right float reaches 20 > 19.2, so the second line is beside it too.
    assert!(approx(r[1].0, 100.0) && approx(r[1].2, 550.0), "{:?}", r[1]);
    // The third (38.4) only has the left float.
    assert!(approx(r[2].0, 100.0) && approx(r[2].2, 700.0), "{:?}", r[2]);
}

#[test]
fn a_word_that_does_not_fit_beside_the_float_moves_below_it() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 200.0, 50.0));
    let p = d.el(body, "div", block());
    // 80 letters are 640px: beside the float there are 600px, in the full width 800.
    d.text(p, &"b".repeat(80));
    let t = d.layout();
    let p = get(&t, p);
    let r = line_rects(p);
    assert_eq!(r.len(), 1);
    assert!(
        approx(r[0].0, 0.0) && approx(r[0].1, 50.0) && approx(r[0].2, 800.0),
        "{:?}",
        r[0]
    );
    assert!(approx(p.dimensions.content.height, 50.0 + 19.2));
}

#[test]
fn a_long_word_after_text_moves_the_second_line_below_the_float() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 200.0, 50.0));
    let p = d.el(body, "div", block());
    d.text(p, &format!("hi {}", "b".repeat(80)));
    let t = d.layout();
    let p = get(&t, p);
    let r = line_rects(p);
    assert_eq!(line_texts(p), vec!["hi".to_string(), "b".repeat(80)]);
    assert!(approx(r[0].0, 200.0) && approx(r[0].1, 0.0) && approx(r[0].2, 600.0));
    // The second line would be beside the float (19.2 < 50), but the word does not fit in 600:
    // the line moves to the float's bottom edge.
    assert!(
        approx(r[1].0, 0.0) && approx(r[1].1, 50.0) && approx(r[1].2, 800.0),
        "{:?}",
        r[1]
    );
}

#[test]
fn a_word_wider_than_every_line_goes_below_the_float_and_overflows() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 200.0, 50.0));
    let p = d.el(body, "div", block());
    d.text(p, &"b".repeat(150));
    let t = d.layout();
    let r = line_rects(get(&t, p));
    assert_eq!(r.len(), 1);
    assert!(approx(r[0].1, 50.0) && approx(r[0].2, 800.0), "{:?}", r[0]);
}

#[test]
fn a_float_in_a_nested_block_reaches_the_text_of_the_blocks_after_it() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let nested = d.el(body, "div", block());
    d.el(nested, "div", float(Float::Left, 100.0, 40.0));
    let p = d.el(body, "div", block());
    d.text(p, &words(40));
    let t = d.layout();
    // The nested block has no height of its own (the float takes no space), so the text
    // starts at the top, beside the float.
    let p = get(&t, p);
    assert_eq!(words_per_line(p), vec![8, 8, 8, 10, 6]);
    assert!(approx(line_rects(p)[0].0, 100.0));
}

#[test]
fn a_float_of_the_parent_reaches_the_text_of_a_nested_block() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 100.0, 40.0));
    let outer = d.el(body, "div", block());
    let inner = d.el(outer, "div", block());
    let p = d.el(inner, "div", block());
    d.text(p, &words(40));
    let t = d.layout();
    let p = get(&t, p);
    assert_eq!(words_per_line(p), vec![8, 8, 8, 10, 6]);
    assert!(approx(line_rects(p)[0].0, 100.0));
}

#[test]
fn a_float_inside_a_block_formatting_context_stays_inside_it() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let bfc = d.el(body, "div", hidden());
    d.el(bfc, "div", float(Float::Left, 100.0, 40.0));
    let p = d.el(body, "div", block());
    d.text(p, &words(5));
    let t = d.layout();
    // The float belongs to the `overflow: hidden` box; the text after it is full width.
    let r = line_rects(get(&t, p));
    assert!(approx(r[0].0, 0.0) && approx(r[0].2, 800.0), "{:?}", r[0]);
}

#[test]
fn a_bfc_box_beside_a_float_is_narrowed_to_the_space_beside_it() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 100.0, 40.0));
    let bfc = d.el(body, "div", hidden());
    d.text(bfc, &words(40));
    let t = d.layout();
    let b = get(&t, bfc);
    // The box is 700 wide from x = 100, and its lines fill that box (it does not widen below
    // the float: its border box must not overlap the float's margin box).
    let c = b.dimensions.content;
    assert!(
        approx(c.x, 100.0) && approx(c.y, 0.0) && approx(c.width, 700.0),
        "{c:?}"
    );
    assert_eq!(words_per_line(b)[0], 8);
    assert!(
        line_rects(b)
            .iter()
            .all(|l| approx(l.0, 100.0) && approx(l.2, 700.0))
    );
}

#[test]
fn a_bfc_box_with_a_width_that_does_not_fit_beside_the_float_moves_below() {
    let box_of = |width: f32| {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        d.el(body, "div", float(Float::Left, 100.0, 40.0));
        let b = d.el(
            body,
            "div",
            with(hidden(), |s| {
                s.height = LPA::Px(10.0);
                s.width = LPA::Px(width);
            }),
        );
        let t = d.layout();
        get(&t, b).dimensions.content
    };
    let r = box_of(500.0);
    assert!(
        approx(r.x, 100.0) && approx(r.y, 0.0) && approx(r.width, 500.0),
        "{r:?}"
    );
    // 100 + 750 > 800: below the float, at the left edge.
    let r = box_of(750.0);
    assert!(
        approx(r.x, 0.0) && approx(r.y, 40.0) && approx(r.width, 750.0),
        "{r:?}"
    );
}

#[test]
fn a_plain_block_beside_a_float_is_not_narrowed() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 100.0, 40.0));
    let plain = d.el(body, "div", sized(10.0));
    let t = d.layout();
    let r = get(&t, plain).dimensions.content;
    assert!(approx(r.x, 0.0) && approx(r.width, 800.0), "{r:?}");
}

#[test]
fn clear_with_shortened_lines() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 100.0, 100.0));
    let a = d.el(body, "div", block());
    d.text(a, &words(10));
    let b = d.el(body, "div", with(block(), |s| s.clear = Clear::Left));
    d.text(b, &words(10));
    let t = d.layout();
    let a = get(&t, a);
    let b = get(&t, b);
    // Beside the float: 8 words on a 700 px line.
    assert_eq!(words_per_line(a), vec![8, 2]);
    assert!(approx(line_rects(a)[0].0, 100.0));
    // The cleared block starts below the float, at the full width.
    assert!(approx(b.dimensions.content.y, 100.0));
    assert_eq!(words_per_line(b), vec![10]);
    assert!(approx(line_rects(b)[0].0, 0.0) && approx(line_rects(b)[0].2, 800.0));
}

#[test]
fn rtl_text_beside_a_left_float_is_aligned_to_the_right_edge() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 100.0, 40.0));
    let p = d.el(body, "div", with(block(), |s| s.direction = Direction::Rtl));
    d.text(p, "abc def");
    let t = d.layout();
    let p = get(&t, p);
    let r = line_rects(p);
    assert!(approx(r[0].0, 100.0) && approx(r[0].2, 700.0), "{:?}", r[0]);
    // `text-align: start` is the right side in an rtl block: the text ends at the right edge.
    let (first, last) = extents(p)[0];
    assert!(approx(last, 800.0), "ends at {last}");
    assert!(first >= 100.0);
}

#[test]
fn rtl_text_beside_a_right_float_ends_before_the_float() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Right, 100.0, 40.0));
    let p = d.el(body, "div", with(block(), |s| s.direction = Direction::Rtl));
    d.text(p, "abc def");
    let t = d.layout();
    let p = get(&t, p);
    let r = line_rects(p);
    assert!(approx(r[0].0, 0.0) && approx(r[0].2, 700.0), "{:?}", r[0]);
    assert!(approx(extents(p)[0].1, 700.0), "{:?}", extents(p));
}

#[test]
fn text_indent_applies_inside_the_shortened_first_line() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 100.0, 100.0));
    let p = d.el(
        body,
        "div",
        with(block(), |s| s.text_indent = LengthPercentage::Px(20.0)),
    );
    d.text(p, &words(20));
    let t = d.layout();
    let p = get(&t, p);
    let r = line_rects(p);
    // The first line starts after the float and the indent and is 20 narrower: 680 fits
    // 8 words (632); the second line has the full 700.
    assert!(approx(r[0].0, 120.0) && approx(r[0].2, 680.0), "{:?}", r[0]);
    assert!(approx(r[1].0, 100.0) && approx(r[1].2, 700.0), "{:?}", r[1]);
    assert!(approx(extents(p)[0].0, 120.0));
}

/// The x of the first fragment of the text node `node` under `b`.
fn text_x(b: &LayoutBox, node: NodeId) -> Option<f32> {
    b.lines
        .iter()
        .flat_map(|l| &l.fragments)
        .find(|f| f.node == node)
        .map(|f| f.origin.x)
        .or_else(|| b.children.iter().find_map(|c| text_x(c, node)))
}

#[test]
fn a_float_after_text_goes_beside_the_line_it_follows_when_it_fits() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "div", block());
    d.text(p, "aaa bbb");
    let f = d.el(p, "div", float(Float::Right, 100.0, 60.0));
    let after = d.text(p, &words(30));
    let t = d.layout();
    // The float sits at the top of the line that has the text before it.
    let fb = get(&t, f).dimensions.content;
    assert!(approx(fb.x, 700.0) && approx(fb.y, 0.0), "{fb:?}");
    // The text after it is shortened beside the float (the rest of its 60px), then full width.
    let root = t.root.as_ref().expect("root");
    let mut widths = Vec::new();
    fn collect(b: &LayoutBox, out: &mut Vec<f32>) {
        out.extend(b.lines.iter().map(|l| l.rect.width));
        for c in &b.children {
            collect(c, out);
        }
    }
    collect(root, &mut widths);
    assert!(widths.iter().any(|w| approx(*w, 700.0)), "{widths:?}");
    assert!(widths.iter().any(|w| approx(*w, 800.0)), "{widths:?}");
    assert!(text_x(root, after).is_some());
}

#[test]
fn a_left_float_after_text_pushes_the_text_of_its_line() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "div", block());
    let before = d.text(p, "aaa bbb");
    d.el(p, "div", float(Float::Left, 100.0, 60.0));
    let t = d.layout();
    // The text of the line the float is on starts after it.
    let x = text_x(t.root.as_ref().expect("root"), before).expect("text laid out");
    assert!(approx(x, 100.0), "{x}");
}

#[test]
fn a_float_after_a_full_line_goes_below_it() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "div", block());
    // 99 letters fill 792 of the 800 px.
    d.text(p, &"c".repeat(99));
    let f = d.el(p, "div", float(Float::Right, 100.0, 60.0));
    d.text(p, "dd");
    let t = d.layout();
    let fb = get(&t, f).dimensions.content;
    // It does not fit beside the line: it goes below it.
    assert!(approx(fb.x, 700.0) && approx(fb.y, 19.2), "{fb:?}");
}

#[test]
fn a_huge_float_height_moves_the_line_below_it_and_stays_finite() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(body, "div", float(Float::Left, 790.0, 1e9));
    let p = d.el(body, "div", block());
    d.text(p, &words(3));
    let t = d.layout();
    let p = get(&t, p);
    for l in &p.lines {
        assert!(l.rect.y.is_finite() && l.rect.height.is_finite() && l.rect.x.is_finite());
    }
    assert!(p.lines[0].rect.y >= 1e9 - 1.0, "{:?}", p.lines[0].rect);
}

#[test]
fn negative_margins_on_floats_stay_sane() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    d.el(
        body,
        "div",
        with(float(Float::Left, 100.0, 40.0), |s| {
            s.margin.left = LPA::Px(-300.0);
            s.margin.right = LPA::Px(-300.0);
            s.margin.top = LPA::Px(-1e9);
        }),
    );
    let p = d.el(body, "div", block());
    d.text(p, &words(40));
    let t = d.layout();
    for l in &get(&t, p).lines {
        assert!(l.rect.width >= 0.0 && l.rect.x.is_finite() && l.rect.y.is_finite());
    }
}

#[test]
fn many_floats_and_many_lines_finish_quickly() {
    // 128 floats (the cap) on both sides, then 10 000 lines of text.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    for i in 0..crate::block::MAX_FLOATS {
        let side = if i % 2 == 0 {
            Float::Left
        } else {
            Float::Right
        };
        d.el(body, "div", float(side, 50.0, 5.0));
    }
    let p = d.el(body, "div", block());
    // A 20 letter word is 160px: one per line in a 170px viewport.
    d.text(p, &vec!["w".repeat(20); 10_000].join(" "));
    let start = std::time::Instant::now();
    let t = d.layout_at(Size {
        width: 170.0,
        height: 600.0,
    });
    let elapsed = start.elapsed();
    assert!(get(&t, p).lines.len() >= 10_000);
    assert!(elapsed.as_secs() < 60, "took {elapsed:?}");
}

#[test]
fn floats_past_the_cap_do_not_shorten_lines() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    for _ in 0..=crate::block::MAX_FLOATS {
        d.el(body, "div", float(Float::Left, 1.0, 1e6));
    }
    let p = d.el(body, "div", block());
    d.text(p, &words(3));
    let t = d.layout();
    for l in &get(&t, p).lines {
        assert!(l.rect.x.is_finite() && l.rect.width >= 0.0);
    }
}
