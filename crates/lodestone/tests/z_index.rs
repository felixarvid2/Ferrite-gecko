//! End to end: `z-index` and stacking contexts through parse, cascade, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str, w: u32, h: u32) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 136, 0, 255];

/// Two 60x60 boxes overlapping in x, y in 30..60: `a` (red, first in the tree) and `b` (blue,
/// shifted by 30px right and 30px up from where the flow puts it). The overlap is at (45, 45).
fn two_boxes(a_style: &str, b_style: &str) -> Frame {
    render(
        &format!(
            "<style>body{{margin:0}} div{{width:60px;height:60px}}\
             #a{{background:#f00;{a_style}}}\
             #b{{background:#00f;position:relative;left:30px;top:-30px;{b_style}}}</style>\
             <div id=a></div><div id=b></div>"
        ),
        100,
        100,
    )
}

#[test]
fn later_positioned_box_paints_over_the_earlier_one_by_default() {
    let f = two_boxes("position:relative", "");
    assert_eq!(px(&f, 45, 45), BLUE);
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 80, 40), BLUE);
}

#[test]
fn z_index_swaps_overlapping_relatively_positioned_boxes() {
    let f = two_boxes("position:relative;z-index:2", "z-index:1");
    assert_eq!(px(&f, 45, 45), RED);
    let f = two_boxes("position:relative;z-index:-1", "z-index:auto");
    assert_eq!(px(&f, 45, 45), BLUE);
    // Equal z-index: tree order.
    let f = two_boxes("position:relative;z-index:1", "z-index:1");
    assert_eq!(px(&f, 45, 45), BLUE);
}

#[test]
fn z_index_on_a_static_box_does_nothing() {
    // `a` is static, so it paints below the positioned `b` whatever its z-index.
    let f = two_boxes("z-index:99", "z-index:1");
    assert_eq!(px(&f, 45, 45), BLUE);
    // A negative layer is below the in-flow `a`.
    let f = two_boxes("z-index:99", "z-index:-1");
    assert_eq!(px(&f, 45, 45), RED);
}

#[test]
fn a_context_keeps_its_children_together() {
    // #a (z 1) has a z-index:100 child; #c (z 2) still paints over all of #a.
    let f = render(
        "<style>body{margin:0} div{width:60px;height:60px}\
         #a{position:relative;z-index:1;background:#f00}\
         #a i{display:block;position:relative;z-index:100;background:#080;width:30px;height:30px}\
         #c{position:relative;z-index:2;top:-60px;left:10px;background:#00f}</style>\
         <div id=a><i></i></div><div id=c></div>",
        100,
        100,
    );
    assert_eq!(px(&f, 5, 5), GREEN);
    assert_eq!(px(&f, 20, 20), BLUE);
}

#[test]
fn a_negative_z_index_paints_below_in_flow_content_of_its_context() {
    // #n (z -1) is inside the root context: below #f's in-flow background although after it.
    let f = render(
        "<style>body{margin:0}\
         #f{background:#f00;width:60px;height:60px}\
         #n{position:relative;z-index:-1;background:#00f;width:60px;height:60px;top:-30px}</style>\
         <div id=f></div><div id=n></div>",
        100,
        100,
    );
    assert_eq!(px(&f, 30, 45), RED);
    assert_eq!(px(&f, 30, 75), BLUE);
}

#[test]
fn opacity_creates_a_context_painted_above_in_flow_content() {
    // The faded box comes first in the tree but paints after the in-flow #b.
    let f = render(
        "<style>body{margin:0} div{width:60px;height:60px}\
         #a{opacity:.5;background:#f00}\
         #b{background:#00f;position:relative;top:-30px;left:30px;z-index:-1}</style>\
         <div id=a></div><div id=b></div>",
        100,
        100,
    );
    // #b is at z -1 (below #a); #a is half red over it: purple at the overlap.
    let p = px(&f, 45, 45);
    assert!(p[0] > 100 && p[2] > 100 && p[1] < 10, "{p:?}");
    let f = render(
        "<style>body{margin:0} div{width:60px;height:60px}\
         #a{opacity:.5;background:#f00}\
         #b{background:#00f;margin-top:-30px;margin-left:30px}</style>\
         <div id=a></div><div id=b></div>",
        100,
        100,
    );
    // The in-flow #b paints before the context #a, which is composited half-red on top.
    let p = px(&f, 45, 45);
    assert!(p[0] > 100 && p[2] > 100 && p[1] < 10, "{p:?}");
}

#[test]
fn overflow_hidden_still_clips_a_raised_descendant() {
    let f = render(
        "<style>body{margin:0} #c{overflow:hidden;width:50px;height:50px}\
         #r{position:relative;z-index:5;width:80px;height:80px;background:#f00}</style>\
         <div id=c><div id=r></div></div>",
        100,
        100,
    );
    assert_eq!(px(&f, 25, 25), RED);
    assert_eq!(px(&f, 70, 70), WHITE);
}

// Flex and grid items (CSS Flexbox 1 §4.3, CSS Grid 1 §9.5): a `z-index` other than `auto`
// makes a stacking context even with `position: static`.

/// Two 60x60 flex items overlapping at (45, 45): `a` (red) sits 30px down, `b` (blue) is pulled
/// 30px left by a negative margin.
fn flex_pair(a_style: &str, b_style: &str, container: &str) -> Frame {
    render(
        &format!(
            "<style>body{{margin:0}} #c{{display:flex;align-items:flex-start;{container}}}\
             #c>div{{width:60px;height:60px}}\
             #a{{background:#f00;margin-top:30px;{a_style}}}\
             #b{{background:#00f;margin-left:-30px;{b_style}}}</style>\
             <div id=c><div id=a></div><div id=b></div></div>"
        ),
        100,
        100,
    )
}

#[test]
fn static_flex_items_paint_in_tree_order_by_default() {
    let f = flex_pair("", "", "");
    assert_eq!(px(&f, 45, 45), BLUE);
    assert_eq!(px(&f, 10, 80), RED);
}

#[test]
fn z_index_on_a_static_flex_item_reorders_it() {
    assert_eq!(px(&flex_pair("z-index:1", "", ""), 45, 45), RED);
    assert_eq!(px(&flex_pair("z-index:2", "z-index:1", ""), 45, 45), RED);
    assert_eq!(px(&flex_pair("z-index:1", "z-index:1", ""), 45, 45), BLUE);
    assert_eq!(
        px(&flex_pair("z-index:auto", "z-index:0", ""), 45, 45),
        BLUE
    );
    // Negative: below the container's own in-flow content, above its background (the container
    // is made a stacking context so the layer stays inside it).
    let f = flex_pair(
        "",
        "z-index:-1",
        "background:#0a0;position:relative;z-index:0",
    );
    assert_eq!(px(&f, 45, 45), RED);
    assert_eq!(px(&f, 80, 10), BLUE);
}

#[test]
fn flex_item_z_index_follows_order() {
    let page = |bz: u8| {
        render(
            &format!(
                "<style>body{{margin:0}} #c{{display:flex;align-items:flex-start}}\
                 #c>div{{width:60px;height:60px}}\
                 #a{{background:#f00;order:2;z-index:1;margin-left:-30px;margin-top:30px}}\
                 #b{{background:#00f;order:1;z-index:{bz}}}</style>\
                 <div id=c><div id=a></div><div id=b></div></div>"
            ),
            100,
            100,
        )
    };
    // b is laid out first (order 1); on equal z-index the later one in order, a, is on top.
    assert_eq!(px(&page(1), 45, 45), RED);
    assert_eq!(px(&page(2), 45, 45), BLUE);
}

#[test]
fn z_index_on_a_non_item_static_box_is_still_ignored() {
    // The container is a plain block, so its children are not items.
    let f = render(
        "<style>body{margin:0} #c>div{width:60px;height:60px}\
         #a{background:#f00;z-index:5}\
         #b{background:#00f;margin-left:30px;margin-top:-30px;z-index:1}</style>\
         <div id=c><div id=a></div><div id=b></div></div>",
        100,
        100,
    );
    assert_eq!(px(&f, 45, 45), BLUE);
}

#[test]
fn a_flex_item_context_scopes_its_positioned_descendants() {
    // a's child has z-index 9 but lives in a's context (z 1), so b (z 2) still covers it.
    let f = render(
        "<style>body{margin:0} #c{display:flex;align-items:flex-start}\
         #c>div{width:60px;height:60px}\
         #a{background:#f00;z-index:1;margin-top:30px}\
         #k{position:relative;width:60px;height:60px;background:#0a0;z-index:9}\
         #b{background:#00f;margin-left:-30px;z-index:2}</style>\
         <div id=c><div id=a><div id=k></div></div><div id=b></div></div>",
        100,
        100,
    );
    assert_eq!(px(&f, 45, 45), BLUE);
}

#[test]
fn absolute_children_of_a_flex_container_keep_working() {
    let f = render(
        "<style>body{margin:0} #c{display:flex;position:relative}\
         #c>div{width:60px;height:60px}\
         #a{background:#f00;position:absolute;left:0;top:0;z-index:3}\
         #b{background:#00f;z-index:1}</style>\
         <div id=c><div id=a></div><div id=b></div></div>",
        100,
        100,
    );
    assert_eq!(px(&f, 30, 30), RED);
}

fn grid_pair(a: &str, b: &str) -> Frame {
    render(
        &format!(
            "<style>body{{margin:0}} #c{{display:grid;grid-template-columns:100px}}\
             #c>div{{grid-area:1/1;width:60px;height:60px}}\
             #a{{background:#f00;{a}}}\
             #b{{background:#00f;{b}}}</style>\
             <div id=c><div id=a></div><div id=b></div></div>"
        ),
        100,
        100,
    )
}

#[test]
fn z_index_on_grid_items_in_the_same_cell() {
    assert_eq!(px(&grid_pair("", ""), 30, 30), BLUE);
    assert_eq!(px(&grid_pair("z-index:1", ""), 30, 30), RED);
    assert_eq!(px(&grid_pair("z-index:2", "z-index:3"), 30, 30), BLUE);
    assert_eq!(px(&grid_pair("", "z-index:-1"), 30, 30), RED);
    // z-index 0 is a context painted in the layer 0 step, above the auto item (inline-block-like).
    assert_eq!(px(&grid_pair("z-index:0", ""), 30, 30), RED);
    assert_eq!(px(&grid_pair("", "z-index:0"), 30, 30), BLUE);
}

#[test]
fn grid_order_with_z_index() {
    let f = grid_pair("order:2;z-index:1", "order:1;z-index:1");
    assert_eq!(px(&f, 30, 30), RED);
    let f = grid_pair("order:2;z-index:1", "order:1;z-index:2");
    assert_eq!(px(&f, 30, 30), BLUE);
}
