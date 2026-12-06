//! Multi-column layout: used column count and width (CSS Multicol 1 §3.4), balancing, break
//! opportunities, sliced boxes, overflow columns, rules and hostile input.

use lode_css::{BorderStyle, Color, ColumnFill, ComputedStyle, Gap, Overflow};

use super::*;
use crate::multicol::{MAX_COLUMNS, resolve_columns};

fn cols(avail: f32, count: Option<u32>, width: Option<f32>, gap: f32) -> (usize, f32) {
    let c = resolve_columns(avail, count, width, gap);
    (c.count, c.width)
}

#[test]
fn used_count_and_width_follow_the_pseudo_algorithm() {
    // Only a count: (600 - 2 * 20) / 3.
    let (n, w) = cols(600.0, Some(3), None, 20.0);
    assert_eq!(n, 3);
    assert!(approx(w, 560.0 / 3.0));
    // Only a width: floor((600 + 20) / (100 + 20)) = 5 columns, stretched to fill: 104.
    assert_eq!(cols(600.0, None, Some(100.0), 20.0), (5, 104.0));
    // Both: the count is a maximum.
    assert_eq!(cols(600.0, Some(2), Some(100.0), 0.0), (2, 300.0));
    assert_eq!(cols(600.0, Some(9), Some(200.0), 0.0), (3, 200.0));
    // A width wider than the container: one column as wide as the container.
    assert_eq!(cols(600.0, None, Some(700.0), 10.0), (1, 600.0));
    assert_eq!(cols(600.0, Some(4), Some(700.0), 10.0), (1, 600.0));
    // Nothing set: a single column.
    assert_eq!(cols(600.0, None, None, 10.0), (1, 600.0));
    // Gaps wider than the container leave width 0, never negative.
    let (n, w) = cols(50.0, Some(4), None, 40.0);
    assert_eq!((n, w), (4, 0.0));
    assert_eq!(cols(0.0, Some(3), None, 10.0), (3, 0.0));
    // The count is capped, also from a tiny width.
    assert_eq!(cols(1e6, None, Some(1.0), 0.0).0, MAX_COLUMNS);
    assert_eq!(cols(1e6, Some(u32::MAX), None, 0.0).0, MAX_COLUMNS);
    // Non-finite input is harmless.
    let (n, w) = cols(f32::NAN, Some(2), None, f32::INFINITY);
    assert!(n >= 1 && w.is_finite());
}

/// A multicol container in a body without margins.
fn container(d: &mut Doc, body: NodeId, f: impl FnOnce(&mut ComputedStyle)) -> NodeId {
    let mut s = block();
    s.width = LPA::Px(420.0);
    s.column_gap = Gap::Size(LP::Px(20.0));
    f(&mut s);
    d.el(body, "div", s)
}

/// `n` blocks of height `h`.
fn blocks(d: &mut Doc, parent: NodeId, n: usize, h: f32) -> Vec<NodeId> {
    (0..n).map(|_| d.el(parent, "div", sized(h))).collect()
}

fn xy(t: &LayoutTree, n: NodeId) -> (f32, f32) {
    let b = get(t, n).dimensions.border_box();
    (b.x, b.y)
}

/// Every box of `node` (a box cut across columns has one per column), in tree order.
fn fragments(b: &LayoutBox, node: NodeId, out: &mut Vec<Rect>) {
    if b.node == Some(node) {
        out.push(b.dimensions.border_box());
    }
    for c in &b.children {
        fragments(c, node, out);
    }
}

use crate::Rect;

fn frags(t: &LayoutTree, node: NodeId) -> Vec<Rect> {
    let mut v = Vec::new();
    fragments(t.root.as_ref().unwrap(), node, &mut v);
    v
}

/// The anonymous column boxes of a container.
fn column_boxes(t: &LayoutTree, c: NodeId) -> Vec<&LayoutBox> {
    get(t, c)
        .children
        .iter()
        .filter(|b| b.node.is_none() && b.style.overflow_y == Overflow::Hidden)
        .collect()
}

fn count_boxes(b: &LayoutBox) -> usize {
    1 + b.children.iter().map(count_boxes).sum::<usize>()
}

#[test]
fn equal_blocks_balance_over_two_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let kids = blocks(&mut d, c, 4, 100.0);
    let t = d.layout();
    // Column width (420 - 20) / 2 = 200, stride 220.
    for (i, k) in kids.iter().enumerate() {
        let (x, y) = xy(&t, *k);
        assert_eq!(
            (x, y),
            ((i / 2) as f32 * 220.0, (i % 2) as f32 * 100.0),
            "{i}"
        );
        assert_eq!(get(&t, *k).dimensions.content.width, 200.0);
    }
    assert_eq!(get(&t, c).dimensions.content.height, 200.0);
    assert_eq!(column_boxes(&t, c).len(), 2);
}

#[test]
fn six_blocks_balance_over_three_columns_and_five_over_two() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(3));
    let kids = blocks(&mut d, c, 6, 40.0);
    let t = d.layout();
    // (420 - 40) / 3 wide.
    assert_eq!(get(&t, c).dimensions.content.height, 80.0);
    let stride = 380.0 / 3.0 + 20.0;
    for (i, k) in kids.iter().enumerate() {
        let (x, y) = xy(&t, *k);
        assert!(approx(x, (i / 2) as f32 * stride), "{i}: {x}");
        assert!(approx(y, (i % 2) as f32 * 40.0), "{i}: {y}");
    }

    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let kids = blocks(&mut d, c, 5, 100.0);
    let t = d.layout();
    // 3 + 2: the first column is the tallest.
    assert_eq!(get(&t, c).dimensions.content.height, 300.0);
    assert_eq!(xy(&t, kids[2]), (0.0, 200.0));
    assert_eq!(xy(&t, kids[3]), (220.0, 0.0));
}

#[test]
fn fewer_blocks_than_columns_use_fewer_columns_and_no_rule_beyond() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(4);
        s.column_rule_style = BorderStyle::Solid;
        s.column_rule_width = 2.0;
    });
    blocks(&mut d, c, 2, 60.0);
    let t = d.layout();
    assert_eq!(column_boxes(&t, c).len(), 2);
    let rules: Vec<_> = get(&t, c)
        .children
        .iter()
        .filter(|b| b.dimensions.border.left == 2.0)
        .collect();
    assert_eq!(rules.len(), 1, "one rule between the two filled columns");
    assert_eq!(get(&t, c).dimensions.content.height, 60.0);
}

#[test]
fn tall_monolithic_box_is_not_cut_and_sets_the_column_height() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let a = d.el(c, "div", sized(50.0));
    let mono = d.el(
        c,
        "div",
        ComputedStyle {
            overflow_x: Overflow::Hidden,
            overflow_y: Overflow::Hidden,
            ..sized(300.0)
        },
    );
    let z = d.el(c, "div", sized(50.0));
    let t = d.layout();
    assert_eq!(frags(&t, mono).len(), 1);
    assert_eq!(get(&t, mono).dimensions.border_box().height, 300.0);
    // 350 either way; the box and its predecessor share the first column.
    assert_eq!(get(&t, c).dimensions.content.height, 350.0);
    assert_eq!(xy(&t, a), (0.0, 0.0));
    assert_eq!(xy(&t, mono), (0.0, 50.0));
    assert_eq!(xy(&t, z), (220.0, 0.0));
}

#[test]
fn a_box_taller_than_a_fixed_column_overflows_and_is_clipped() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(2);
        s.height = LPA::Px(100.0);
        s.column_fill = ColumnFill::Auto;
    });
    let big = d.el(c, "div", sized(250.0));
    let next = d.el(c, "div", sized(30.0));
    let t = d.layout();
    // The 250px block is a leaf: it stays whole in column 0 (its overflow is clipped there).
    assert_eq!(frags(&t, big).len(), 1);
    assert_eq!(xy(&t, next), (220.0, 0.0));
    let cols = column_boxes(&t, c);
    assert_eq!(cols[0].dimensions.content.height, 100.0);
    assert_eq!(cols[0].style.overflow_y, Overflow::Hidden);
}

#[test]
fn column_fill_auto_with_a_height_fills_sequentially_into_overflow_columns() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(2);
        s.height = LPA::Px(150.0);
        s.column_fill = ColumnFill::Auto;
    });
    let kids = blocks(&mut d, c, 5, 100.0);
    let t = d.layout();
    // Only one 100px block fits a 150px column: five columns, the last three beyond the
    // container (to the inline end).
    for (i, k) in kids.iter().enumerate() {
        assert_eq!(xy(&t, *k), (i as f32 * 220.0, 0.0), "{i}");
    }
    assert_eq!(get(&t, c).dimensions.content.height, 150.0);
    // Two columns fit: the content is not spread out.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(2);
        s.height = LPA::Px(250.0);
        s.column_fill = ColumnFill::Auto;
    });
    let kids = blocks(&mut d, c, 3, 100.0);
    let t = d.layout();
    assert_eq!(xy(&t, kids[1]), (0.0, 100.0));
    assert_eq!(xy(&t, kids[2]), (220.0, 0.0));
}

#[test]
fn balance_inside_a_fixed_height_stays_within_it() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(2);
        s.height = LPA::Px(500.0);
    });
    let kids = blocks(&mut d, c, 4, 100.0);
    let t = d.layout();
    // Balanced (2 + 2) although 500px would hold all four in one column; height stays 500.
    assert_eq!(xy(&t, kids[2]), (220.0, 0.0));
    assert_eq!(get(&t, c).dimensions.content.height, 500.0);
    // Does not fit in 2 columns of 150: sequential, with overflow columns.
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(2);
        s.height = LPA::Px(150.0);
    });
    let kids = blocks(&mut d, c, 4, 100.0);
    let t = d.layout();
    assert_eq!(xy(&t, kids[3]), (660.0, 0.0));
}

#[test]
fn lines_are_whole_and_distributed() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(2);
        s.width = LPA::Px(200.0);
        s.column_gap = Gap::Size(LP::Px(0.0));
    });
    // Columns of 100px: "wwww wwww " (9 chars of 8px) per line, 3 lines of 19.2px each.
    let words = "wwww ".repeat(12);
    d.text(c, &words);
    let t = d.layout();
    let cols = column_boxes(&t, c);
    assert_eq!(cols.len(), 2);
    let counts: Vec<usize> = cols.iter().map(|b| b.lines.len()).collect();
    assert_eq!(counts, vec![3, 3]);
    assert!(approx(cols[1].lines[0].rect.y, cols[0].lines[0].rect.y));
    assert!(approx(cols[1].lines[0].rect.x, 100.0));
    assert!(approx(get(&t, c).dimensions.content.height, 3.0 * 19.2));
    // No line crosses its column.
    for b in &cols {
        for l in &b.lines {
            assert!(l.rect.y >= b.dimensions.content.y - 1e-3);
            assert!(
                l.rect.y + l.rect.height
                    <= b.dimensions.content.y + b.dimensions.content.height + 1e-3
            );
        }
    }
}

#[test]
fn margins_at_a_break_are_truncated() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let mk = |d: &mut Doc| {
        d.el(
            c,
            "div",
            ComputedStyle {
                margin: margins(10.0, 10.0),
                ..sized(50.0)
            },
        )
    };
    let a = mk(&mut d);
    let b = mk(&mut d);
    let t = d.layout();
    // The container is a BFC: the first margin stays inside; the second column starts at the
    // border edge of its first box.
    assert_eq!(xy(&t, a), (0.0, 10.0));
    assert_eq!(xy(&t, b), (220.0, 0.0));
}

#[test]
fn a_box_across_a_break_is_sliced() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let parent = d.el(
        c,
        "div",
        ComputedStyle {
            padding: Edges::all(LP::Px(5.0)),
            border_width: Edges::all(2.0),
            ..block()
        },
    );
    blocks(&mut d, parent, 4, 50.0);
    let t = d.layout();
    let f = frags(&t, parent);
    assert_eq!(f.len(), 2, "one fragment per column");
    assert_eq!((f[0].x, f[1].x), (0.0, 220.0));
    assert_eq!(f[1].y, 0.0, "the second fragment starts at the column top");
    // First: 2 + 5 + 100 content; the cut bottom has no border or padding.
    let boxes: Vec<&LayoutBox> = {
        fn all<'a>(b: &'a LayoutBox, n: NodeId, out: &mut Vec<&'a LayoutBox>) {
            if b.node == Some(n) {
                out.push(b);
            }
            for c in &b.children {
                all(c, n, out);
            }
        }
        let mut v = Vec::new();
        all(t.root.as_ref().unwrap(), parent, &mut v);
        v
    };
    let (a, b) = (boxes[0], boxes[1]);
    assert_eq!(
        (a.dimensions.border.top, a.dimensions.border.bottom),
        (2.0, 0.0)
    );
    assert_eq!(
        (b.dimensions.border.top, b.dimensions.border.bottom),
        (0.0, 2.0)
    );
    assert_eq!(
        (a.dimensions.padding.bottom, b.dimensions.padding.top),
        (0.0, 0.0)
    );
    assert_eq!(
        (a.style.border_width.bottom, b.style.border_width.top),
        (0.0, 0.0)
    );
    assert_eq!(a.dimensions.border_box().height, 2.0 + 5.0 + 100.0);
    assert_eq!(b.dimensions.border_box().height, 100.0 + 5.0 + 2.0);
}

#[test]
fn flex_grid_table_and_inner_multicol_boxes_are_monolithic() {
    for kind in 0..3 {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let c = container(&mut d, body, |s| s.column_count = Some(2));
        let first = d.el(c, "div", sized(40.0));
        let mut s = block();
        match kind {
            0 => s.display = Display::Flex,
            1 => s.display = Display::Grid,
            _ => s.column_count = Some(2),
        }
        let inner = d.el(c, "div", s);
        blocks(&mut d, inner, 4, 50.0);
        let _ = first;
        let t = d.layout();
        assert_eq!(frags(&t, inner).len(), 1, "kind {kind}");
    }
}

#[test]
fn content_beyond_the_column_cap_stays_in_the_last_column() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(2);
        s.height = LPA::Px(10.0);
        s.column_fill = ColumnFill::Auto;
    });
    let kids = blocks(&mut d, c, MAX_COLUMNS + 50, 10.0);
    let t = d.layout();
    assert_eq!(column_boxes(&t, c).len(), MAX_COLUMNS);
    let last = xy(&t, kids[kids.len() - 1]).0;
    assert!(approx(last, (MAX_COLUMNS - 1) as f32 * 220.0), "{last}");
}

#[test]
fn hostile_huge_count_tiny_width_and_many_lines_stay_bounded() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.width = LPA::Px(2000.0);
        s.column_count = Some(1_000_000);
        s.column_width = Some(0.5);
        s.column_gap = Gap::Size(LP::Px(0.0));
    });
    // Thousands of lines, and thousands of tiny blocks.
    d.text(c, &"ab ".repeat(6000));
    for _ in 0..3000 {
        let p = d.el(c, "div", sized(1.0));
        d.text(p, "x");
    }
    let t = d.layout();
    assert!(column_boxes(&t, c).len() <= MAX_COLUMNS);
    assert!(count_boxes(t.root.as_ref().unwrap()) < 20_000);
    assert!(t.document_height.is_finite());
}

#[test]
fn rules_are_boxes_with_a_left_border_centred_in_the_gap() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(3);
        s.width = LPA::Px(320.0);
        s.column_gap = Gap::Size(LP::Px(20.0));
        s.column_rule_style = BorderStyle::Dashed;
        s.column_rule_width = 4.0;
        s.column_rule_color = Color::rgb(255, 0, 0);
    });
    blocks(&mut d, c, 3, 40.0);
    let t = d.layout();
    // Columns of 93.33 + 20 gap; the rule is centred in the gap.
    let rules: Vec<&LayoutBox> = get(&t, c)
        .children
        .iter()
        .filter(|b| b.dimensions.border.left == 4.0)
        .collect();
    assert_eq!(rules.len(), 2);
    let w = 280.0 / 3.0;
    for (i, r) in rules.iter().enumerate() {
        let bb = r.dimensions.border_box();
        assert!(approx(bb.x, w + i as f32 * (w + 20.0) + 8.0), "{}", bb.x);
        assert_eq!((bb.y, bb.height), (0.0, 40.0));
        assert_eq!(r.style.border_style.left, BorderStyle::Dashed);
        assert_eq!(r.style.border_color.left, Color::rgb(255, 0, 0));
    }
    assert_eq!(rules[0].dimensions.border_box().width, 4.0);
}

#[test]
fn no_rule_without_a_style_or_width() {
    for (style, width) in [(BorderStyle::None, 3.0), (BorderStyle::Solid, 0.0)] {
        let mut d = Doc::new();
        let (_, body) = d.html_body();
        let c = container(&mut d, body, |s| {
            s.column_count = Some(2);
            s.column_rule_style = style;
            s.column_rule_width = width;
        });
        blocks(&mut d, c, 2, 40.0);
        let t = d.layout();
        assert_eq!(get(&t, c).children.len(), 2, "only the two columns");
    }
}

#[test]
fn normal_gap_is_one_em_and_the_container_establishes_a_bfc() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(2);
        s.column_gap = Gap::Normal;
        s.font_size = 10.0;
        s.width = LPA::Px(210.0);
    });
    let kid = d.el(
        c,
        "div",
        ComputedStyle {
            margin: margins(30.0, 0.0),
            ..sized(10.0)
        },
    );
    let t = d.layout();
    // 1em = 10px: columns of 100px; the child's 30px margin stays inside the container.
    assert_eq!(get(&t, kid).dimensions.content.width, 100.0);
    assert_eq!(get(&t, c).dimensions.border_box().y, 0.0);
    assert_eq!(xy(&t, kid).1, 30.0);
}

#[test]
fn an_empty_container_and_a_percentage_gap_do_not_panic() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(3);
        s.column_gap = Gap::Size(LP::Percent(50.0));
    });
    let t = d.layout();
    assert_eq!(get(&t, c).dimensions.content.height, 0.0);
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| {
        s.column_count = Some(3);
        s.column_gap = Gap::Size(LP::Percent(50.0));
    });
    blocks(&mut d, c, 3, 10.0);
    let t = d.layout();
    // 420 * 50% = 210 gaps: no room left for columns, they have width 0 but still lay out.
    assert!(get(&t, c).dimensions.content.height.is_finite());
}

/// A block of height `h` with `column-span: all`.
fn spanner(d: &mut Doc, parent: NodeId, h: f32) -> NodeId {
    let mut s = sized(h);
    s.column_span = lode_css::ColumnSpan::All;
    d.el(parent, "div", s)
}

#[test]
fn a_spanner_splits_the_columns_into_two_balanced_segments() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let before = blocks(&mut d, c, 4, 50.0);
    let sp = spanner(&mut d, c, 30.0);
    let after = blocks(&mut d, c, 2, 40.0);
    let t = d.layout();
    // Before: four 50px blocks balanced over two columns (100px tall), stride 220.
    for (i, k) in before.iter().enumerate() {
        assert_eq!(
            xy(&t, *k),
            ((i / 2) as f32 * 220.0, (i % 2) as f32 * 50.0),
            "{i}"
        );
    }
    // The spanner is as wide as the container, below the first segment.
    let s = get(&t, sp).dimensions.border_box();
    assert_eq!((s.x, s.y, s.width, s.height), (0.0, 100.0, 420.0, 30.0));
    // After: two 40px blocks balanced, one per column, below the spanner.
    assert_eq!(xy(&t, after[0]), (0.0, 130.0));
    assert_eq!(xy(&t, after[1]), (220.0, 130.0));
    assert_eq!(get(&t, after[0]).dimensions.content.width, 200.0);
    assert_eq!(get(&t, c).dimensions.content.height, 170.0);
    assert_eq!(column_boxes(&t, c).len(), 4);
}

#[test]
fn two_spanners_make_three_segments() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let a = blocks(&mut d, c, 2, 20.0);
    let s1 = spanner(&mut d, c, 10.0);
    let b = blocks(&mut d, c, 2, 30.0);
    let s2 = spanner(&mut d, c, 10.0);
    let e = blocks(&mut d, c, 2, 40.0);
    let t = d.layout();
    assert_eq!(xy(&t, a[1]), (220.0, 0.0));
    assert_eq!(get(&t, s1).dimensions.border_box().y, 20.0);
    assert_eq!(xy(&t, b[0]), (0.0, 30.0));
    assert_eq!(xy(&t, b[1]), (220.0, 30.0));
    assert_eq!(get(&t, s2).dimensions.border_box().y, 60.0);
    assert_eq!(get(&t, s2).dimensions.border_box().width, 420.0);
    assert_eq!(xy(&t, e[0]), (0.0, 70.0));
    assert_eq!(xy(&t, e[1]), (220.0, 70.0));
    assert_eq!(get(&t, c).dimensions.content.height, 110.0);
}

#[test]
fn a_spanner_as_first_or_last_child() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let first = spanner(&mut d, c, 25.0);
    let kids = blocks(&mut d, c, 2, 40.0);
    let last = spanner(&mut d, c, 15.0);
    let t = d.layout();
    assert_eq!(get(&t, first).dimensions.border_box().y, 0.0);
    assert_eq!(get(&t, first).dimensions.border_box().width, 420.0);
    assert_eq!(xy(&t, kids[0]), (0.0, 25.0));
    assert_eq!(xy(&t, kids[1]), (220.0, 25.0));
    assert_eq!(get(&t, last).dimensions.border_box().y, 65.0);
    assert_eq!(get(&t, c).dimensions.content.height, 80.0);
}

#[test]
fn a_spanner_in_a_nested_block_is_not_promoted() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let wrap = d.el(c, "div", block());
    let a = d.el(wrap, "div", sized(50.0));
    let sp = spanner(&mut d, wrap, 50.0);
    let t = d.layout();
    // Limitation: no effect, the nested spanner stays in its column (50 + 50 balanced).
    assert_eq!(xy(&t, a), (0.0, 0.0));
    assert_eq!(get(&t, sp).dimensions.border_box().width, 200.0);
    assert_eq!(xy(&t, sp).0, 220.0);
}

#[test]
fn spanners_beyond_the_cap_act_as_none() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let c = container(&mut d, body, |s| s.column_count = Some(2));
    let mut all = Vec::new();
    for _ in 0..crate::multicol::MAX_SPANNERS + 1 {
        all.push(spanner(&mut d, c, 1.0));
    }
    let t = d.layout();
    let w = |i: usize| get(&t, all[i]).dimensions.border_box().width;
    assert_eq!(w(crate::multicol::MAX_SPANNERS - 1), 420.0);
    assert_eq!(
        w(crate::multicol::MAX_SPANNERS),
        200.0,
        "the 65th is a normal box"
    );
}
