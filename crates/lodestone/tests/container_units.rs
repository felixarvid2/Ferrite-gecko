//! End to end: container query length units (CSS Containment 3 §6) and size containment of flex
//! and grid items and containers (CSS Containment 2 §3), checked on painted pixels. Container
//! sizes come from the previous style and layout pass, so the first pass uses the fallback (the
//! viewport units) and a second pass resolves the units.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 400,
            height: 400,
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
const LIME: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn page(css: &str, body: &str) -> String {
    format!("<!DOCTYPE html><style>body{{margin:0;background:#fff}}{css}</style>{body}")
}

/// The number of rows in `y0..y1` with a non-white pixel in `x0..x1`.
fn ink_rows(f: &Frame, (x0, x1): (u32, u32), (y0, y1): (u32, u32)) -> u32 {
    (y0..y1)
        .filter(|&y| (x0..x1).any(|x| px(f, x, y) != WHITE))
        .count() as u32
}

#[test]
fn cqw_and_cqi_resolve_against_the_nearest_inline_size_container() {
    let css = ".w{container-type:inline-size} .b{height:10px;background:lime;width:50cqw}\
         .i{height:10px;background:blue;width:25cqi}";
    let f = render(&page(
        css,
        "<div class=w style='width:300px'><div class=b></div><div class=i></div></div>\
         <div class=w style='width:100px'><div class=b></div></div>",
    ));
    assert_eq!(px(&f, 149, 5), LIME);
    assert_eq!(px(&f, 151, 5), WHITE, "50cqw of 300px");
    assert_eq!(px(&f, 74, 15), BLUE);
    assert_eq!(px(&f, 76, 15), WHITE, "25cqi of 300px");
    assert_eq!(px(&f, 49, 25), LIME);
    assert_eq!(px(&f, 51, 25), WHITE, "50cqw of 100px");
}

#[test]
fn units_use_the_content_box_of_the_container() {
    let css = ".w{container-type:inline-size;width:300px;padding:0 20px;box-sizing:border-box}\
         .b{height:10px;background:lime;width:100cqw}";
    let f = render(&page(css, "<div class=w><div class=b></div></div>"));
    // Content box: 260px wide, from x=20.
    assert_eq!(px(&f, 279, 5), LIME);
    assert_eq!(px(&f, 281, 5), WHITE);
}

#[test]
fn text_sized_in_cqi_follows_its_container() {
    // `font-size: 20cqi` is 40px in a 200px container and 10px in a 50px one: the same "H"
    // is four times as tall in the wide one.
    let css = ".w{container-type:inline-size} .t{font-size:20cqi;line-height:1;color:#000}";
    let f = render(&page(
        css,
        "<div style='display:flex'>\
         <div class=w style='width:200px'><div class=t>HHH</div></div>\
         <div class=w style='width:50px'><div class=t>HHH</div></div></div>",
    ));
    let wide = ink_rows(&f, (0, 200), (0, 100));
    let narrow = ink_rows(&f, (200, 250), (0, 100));
    assert!(narrow >= 5, "narrow text painted: {narrow} rows");
    assert!(
        wide >= 3 * narrow && wide <= 5 * narrow,
        "wide {wide} rows, narrow {narrow} rows"
    );
}

#[test]
fn cqh_and_cqb_need_a_size_container_and_fall_back_to_the_viewport() {
    // The viewport is 400x400 (`svh` = 400px, so 10cqh falls back to 40px).
    let css = ".s{container-type:size;width:200px;height:100px} \
         .i{container-type:inline-size;width:200px;height:100px}\
         .b{width:10px;background:lime;height:10cqh}\
         .n{width:10px;background:blue;height:10cqb}";
    let f = render(&page(
        css,
        "<div class=s><div class=b></div><div class=n></div></div>\
         <div style='position:absolute;left:100px;top:0'>\
         <div class=i><div class=b></div><div class=n></div></div></div>",
    ));
    // In the `size` container: 10% of 100px = 10px each.
    assert_eq!(px(&f, 5, 9), LIME);
    assert_eq!(px(&f, 5, 11), BLUE);
    assert_eq!(px(&f, 5, 19), BLUE);
    assert_eq!(px(&f, 5, 21), WHITE);
    // In the `inline-size` container: no eligible container, 10% of the 400px viewport.
    assert_eq!(px(&f, 105, 39), LIME);
    assert_eq!(px(&f, 105, 41), BLUE);
    assert_eq!(px(&f, 105, 79), BLUE);
    assert_eq!(px(&f, 105, 81), WHITE);
}

#[test]
fn without_any_container_the_units_are_viewport_units() {
    let css = ".b{height:10px;background:lime;width:50cqw}\
         .c{height:10px;background:blue;width:calc(10cqmin + 10cqmax)}";
    let f = render(&page(css, "<div class=b></div><div class=c></div>"));
    assert_eq!(px(&f, 199, 5), LIME);
    assert_eq!(px(&f, 201, 5), WHITE);
    // 10% + 10% of 400px.
    assert_eq!(px(&f, 79, 15), BLUE);
    assert_eq!(px(&f, 81, 15), WHITE);
}

#[test]
fn units_work_in_margins_padding_calc_and_font_size() {
    let css = ".w{container-type:inline-size;width:200px} \
         .a{margin-left:10cqw;width:calc(50cqw - 4px);height:10px;background:lime}\
         .p{padding-left:5cqw;height:10px;background:blue}\
         .p>div{height:10px;background:red;width:10px}\
         .f{font-size:10cqw;width:1em;height:10px;background:blue}";
    let f = render(&page(
        css,
        "<div class=w><div class=a></div><div class=p><div></div></div><div class=f></div></div>",
    ));
    // Margin 20px, width 96px.
    assert_eq!(px(&f, 19, 5), WHITE);
    assert_eq!(px(&f, 21, 5), LIME);
    assert_eq!(px(&f, 115, 5), LIME);
    assert_eq!(px(&f, 117, 5), WHITE);
    // Padding 10px: blue, then the red child.
    assert_eq!(px(&f, 5, 15), BLUE);
    assert_eq!(px(&f, 15, 15), RED);
    // font-size 20px: a 20px wide box.
    assert_eq!(px(&f, 19, 25), BLUE);
    assert_eq!(px(&f, 21, 25), WHITE);
}

#[test]
fn units_in_style_attributes_and_custom_properties() {
    let css = ".w{container-type:inline-size;width:200px;--x:25cqw} \
         .v{height:10px;background:lime;width:var(--x)}";
    let f = render(&page(
        css,
        "<div class=w><div class=v></div>\
         <div style='height:10px;background:blue;width:50cqi'></div></div>",
    ));
    assert_eq!(px(&f, 49, 5), LIME);
    assert_eq!(px(&f, 51, 5), WHITE);
    assert_eq!(px(&f, 99, 15), BLUE);
    assert_eq!(px(&f, 101, 15), WHITE);
}

#[test]
fn a_container_does_not_resolve_units_against_itself() {
    // The container's own width uses the viewport (400px): its size is no input to itself.
    let css = ".w{container-type:inline-size;width:50cqw;height:10px;background:lime}";
    let f = render(&page(css, "<div class=w></div>"));
    assert_eq!(px(&f, 199, 5), LIME);
    assert_eq!(px(&f, 201, 5), WHITE);
}

#[test]
fn units_and_queries_in_the_same_page() {
    let css = ".w{container-type:inline-size} .b{height:10px;width:50cqw;background:red}\
         @container (min-width: 200px){.b{background:lime}}";
    let f = render(&page(
        css,
        "<div class=w style='width:300px'><div class=b></div></div>",
    ));
    assert_eq!(px(&f, 100, 5), LIME);
    assert_eq!(px(&f, 149, 5), LIME);
    assert_eq!(px(&f, 151, 5), WHITE);
}

#[test]
fn invalid_units_are_rejected() {
    let css = ".b{height:10px;background:lime;width:100px;width:50cqx;width:5cq}";
    let f = render(&page(css, "<div class=b></div>"));
    assert_eq!(px(&f, 99, 5), LIME);
    assert_eq!(px(&f, 101, 5), WHITE);
}

#[test]
fn hostile_nested_containers_with_cq_sizes_are_fast() {
    // 300 nested containers whose sizes use cq units: each pass resolves one more level, and
    // the pass cap ends the loop.
    let mut body = String::new();
    for _ in 0..300 {
        body.push_str("<div class=k>");
    }
    body.push_str("<div class=leaf></div>");
    body.push_str(&"</div>".repeat(300));
    let css = ".k{container-type:size;width:99cqw;height:99cqh;padding-left:1cqi} \
         .leaf{height:10cqb;width:50cqmin;background:lime}";
    let started = std::time::Instant::now();
    let f = render(&page(css, &body));
    assert!(
        started.elapsed().as_secs() < 30,
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(px(&f, 399, 399), WHITE);
}

#[test]
fn a_contained_flex_item_is_sized_as_if_empty() {
    // Row flex, 100px wide: the first item grows from a basis of 0 (`flex: 1`), the second is
    // 40px. Its wide child makes its content-based minimum width 200px, unless the item is
    // inline-size contained.
    let css = ".f{display:flex;width:100px;height:10px} .a{flex:1 1 0%;background:lime} \
         .a>div{width:200px;height:10px;background:blue} \
         .b{width:40px;background:red;flex:none}";
    let body = |ty: &str| {
        format!("<div class=f><div class=a style='{ty}'><div></div></div><div class=b></div></div>")
    };
    let f = render(&page(css, &body("")));
    assert_eq!(px(&f, 5, 5), BLUE, "control: the item is 200px wide");
    assert_eq!(px(&f, 210, 5), RED, "control: red follows at x=200");
    let f = render(&page(css, &body("container-type:inline-size")));
    // The red item is at x=60..100, painted after the first item's overflowing child.
    assert_eq!(px(&f, 5, 5), BLUE, "the child overflows the 60px item");
    assert_eq!(px(&f, 61, 5), RED);
    assert_eq!(px(&f, 99, 5), RED);
    assert_eq!(px(&f, 101, 5), BLUE);
    assert_eq!(px(&f, 205, 5), WHITE);
}

#[test]
fn a_contained_flex_item_has_no_content_flex_basis() {
    // `flex-basis: content` is the max-content width: 0 when contained, so the red item
    // starts at x=0.
    let css = ".f{display:flex;width:300px;height:10px} .a{flex:0 0 content;background:lime} \
         .a>div{width:200px;height:10px;background:blue} \
         .b{width:40px;background:red;flex:none}";
    let f = render(&page(
        css,
        "<div class=f><div class=a style='container-type:inline-size'><div></div></div>\
         <div class=b></div></div>",
    ));
    assert_eq!(px(&f, 39, 5), RED);
    assert_eq!(
        px(&f, 41, 5),
        BLUE,
        "the overflowing child, red is only 40px"
    );
}

#[test]
fn a_size_contained_flex_item_in_a_column_has_no_content_height() {
    let css = ".f{display:flex;flex-direction:column;width:100px} \
         .a{container-type:size;background:lime} .a>div{width:50px;height:80px;background:blue}\
         .b{height:10px;background:red}";
    let f = render(&page(
        css,
        "<div class=f><div class=a><div></div></div><div class=b></div></div>",
    ));
    // The item is 0px high: the red box starts at y=0, painted over the overflow.
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 5, 50), BLUE, "the overflow still paints");
}

#[test]
fn a_contained_grid_item_contributes_nothing_to_auto_tracks() {
    let css = ".g{display:grid;grid-template-columns:auto 50px;justify-content:start;height:10px} \
         .a{background:lime} .a>div{width:200px;height:10px;background:blue} \
         .b{background:red}";
    let body = |ty: &str| {
        format!("<div class=g><div class=a style='{ty}'><div></div></div><div class=b></div></div>")
    };
    let f = render(&page(css, &body("")));
    assert_eq!(px(&f, 205, 5), RED, "control: the auto track is 200px");
    let f = render(&page(css, &body("container-type:inline-size")));
    // The auto track is 0px: the red item is at x=0..50 over the overflowing child.
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 49, 5), RED);
    assert_eq!(px(&f, 51, 5), BLUE);
}

#[test]
fn a_contained_grid_item_has_zero_min_and_max_content_contributions() {
    let css = ".g{display:grid;grid-template-columns:min-content max-content 30px;\
         justify-content:start;height:10px} \
         .a,.m{container-type:inline-size} .a>div,.m>div{width:200px;height:10px;background:blue} \
         .c{background:red}";
    let f = render(&page(
        css,
        "<div class=g><div class=a><div></div></div><div class=m><div></div></div>\
         <div class=c></div></div>",
    ));
    // Both tracks are 0px: the red item is at x=0..30.
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 29, 5), RED);
    assert_eq!(px(&f, 31, 5), BLUE);
}

#[test]
fn contained_flex_and_grid_containers_have_no_intrinsic_inline_size() {
    for display in ["inline-flex", "inline-grid"] {
        let css = format!(
            ".o{{display:{display};vertical-align:top;background:lime;height:10px;padding:0 5px}} \
             .o>div{{width:100px;height:10px;background:blue}} \
             .z{{display:inline-block;width:20px;height:10px;background:red;vertical-align:top}}"
        );
        let body =
            |ty: &str| format!("<div class=o style='{ty}'><div></div></div><div class=z></div>");
        // The inline-level container sits on a line with the red box, which follows its width
        // (10px of padding plus the content: 100px, or nothing when contained).
        let f = render(&page(&css, &body("")));
        assert_eq!(px(&f, 107, 5), LIME, "{display} control: 110px wide");
        assert_eq!(px(&f, 115, 5), RED, "{display} control");
        let f = render(&page(&css, &body("container-type:inline-size")));
        assert_eq!(px(&f, 2, 5), LIME, "{display}: 10px wide");
        assert_eq!(px(&f, 15, 5), RED, "{display}: red follows at x=10");
    }
}

#[test]
fn a_size_contained_flex_container_has_no_content_height() {
    let css = ".f{display:flex;container-type:size;width:100px;background:lime} \
         .f>div{width:50px;height:30px;background:blue} .after{height:10px;background:red}";
    let f = render(&page(
        css,
        "<div class=f><div></div></div><div class=after></div>",
    ));
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 5, 25), BLUE);
}

#[test]
fn a_size_contained_grid_container_has_no_content_height() {
    let css = ".g{display:grid;container-type:size;width:100px;background:lime} \
         .g>div{width:50px;height:30px;background:blue} .after{height:10px;background:red}";
    let f = render(&page(
        css,
        "<div class=g><div></div></div><div class=after></div>",
    ));
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 5, 25), BLUE);
}

#[test]
fn size_contained_flex_and_grid_items_that_are_containers_have_no_content_height() {
    // The items are themselves a flex and a grid container with a tall child; as `size`
    // containers they are 0px high in a column flex and in an auto grid row.
    for inner in ["flex", "grid"] {
        let css = format!(
            ".o{{display:flex;flex-direction:column;width:100px}} .p{{display:grid;width:100px}} \
             .a{{display:{inner};container-type:size}} \
             .a>div{{width:50px;height:60px;background:blue}} \
             .r{{height:10px;background:red}}"
        );
        let f = render(&page(
            &css,
            "<div class=o><div class=a><div></div></div><div class=r></div></div>",
        ));
        assert_eq!(px(&f, 5, 5), RED, "{inner} in a flex column");
        let f = render(&page(
            &css,
            "<div class=p><div class=a><div></div></div><div class=r></div></div>",
        ));
        assert_eq!(px(&f, 5, 5), RED, "{inner} in an auto grid row");
    }
}
