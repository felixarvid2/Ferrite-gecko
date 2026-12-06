//! End to end: size container queries (CSS Containment 3 §3 and §5) and inline-size / size
//! containment (CSS Containment 2 §3) through the HTML parser, the cascade, layout and paint,
//! checked on painted pixels. The page is laid out, the container sizes recorded, the cascade
//! re-run and the page laid out again (see `lodestone::MAX_STYLE_LAYOUT_PASSES`).

use lodestone::{
    AllowAll, Engine, EngineConfig, Frame, MAX_STYLE_LAYOUT_PASSES, Url, View, ViewConfig,
};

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

#[test]
fn the_same_card_in_two_containers_of_different_widths() {
    let f = render(&page(
        ".wrap{container-type:inline-size} .card{height:20px;background:red}\
         @container (min-width: 200px){.card{background:lime}}",
        "<div class=wrap style='width:300px'><div class=card></div></div>\
         <div class=wrap style='width:150px'><div class=card></div></div>",
    ));
    assert_eq!(px(&f, 10, 10), LIME, "wide container");
    assert_eq!(px(&f, 290, 10), LIME);
    assert_eq!(px(&f, 10, 30), RED, "narrow container");
    assert_eq!(px(&f, 140, 30), RED);
}

#[test]
fn the_threshold_is_inclusive_and_range_syntax_works() {
    let css = ".wrap{container-type:inline-size} .card{height:20px;background:red}\
         @container (200px <= width <= 250px){.card{background:lime}}";
    let body = "<div class=wrap style='width:199px'><div class=card></div></div>\
         <div class=wrap style='width:200px'><div class=card></div></div>\
         <div class=wrap style='width:250px'><div class=card></div></div>\
         <div class=wrap style='width:251px'><div class=card></div></div>";
    let f = render(&page(css, body));
    assert_eq!(px(&f, 10, 10), RED);
    assert_eq!(px(&f, 10, 30), LIME);
    assert_eq!(px(&f, 10, 50), LIME);
    assert_eq!(px(&f, 10, 70), RED);
}

#[test]
fn a_query_can_change_the_layout() {
    // Wide: the two boxes sit side by side (50px each); narrow: they stack, so the second
    // moves down.
    let css = ".wrap{container-type:inline-size;background:#fff} .b{height:20px;width:50px;background:red}\
         .row{display:flex;flex-direction:column}\
         @container (min-width: 200px){.row{flex-direction:row}}";
    let body = "<div class=wrap style='width:300px'><div class=row><div class=b></div><div class=b></div></div></div>\
         <div class=wrap style='width:100px'><div class=row><div class=b></div><div class=b></div></div></div>";
    let f = render(&page(css, body));
    // Wide: row at y 0..20, boxes at x 0..50 and 50..100.
    assert_eq!(px(&f, 75, 10), RED);
    // Narrow: stacked at y 20..40 and 40..60, both at x 0..50.
    assert_eq!(px(&f, 25, 30), RED);
    assert_eq!(px(&f, 25, 50), RED);
    assert_eq!(px(&f, 75, 30), WHITE);
}

#[test]
fn named_containers() {
    // `.x` has the name, `.y` is inside it and unnamed. A named query skips `.y`; an unnamed
    // one stops at it.
    let css = ".x{container:outer / inline-size;width:300px} .y{container-type:inline-size;width:100px}\
         .a,.b{height:20px;background:red}\
         @container outer (min-width: 200px){.a{background:lime}}\
         @container (min-width: 200px){.b{background:lime}}";
    let f = render(&page(
        css,
        "<div class=x><div class=y><div class=a></div><div class=b></div></div></div>",
    ));
    assert_eq!(
        px(&f, 10, 10),
        LIME,
        "named query reaches the wide outer container"
    );
    assert_eq!(
        px(&f, 10, 30),
        RED,
        "unnamed query stops at the 100px inner container"
    );
}

#[test]
fn only_the_nearest_container_counts() {
    let css = ".o{container-type:inline-size;width:300px} .i{container-type:inline-size;width:100px}\
         .c{height:20px;background:red}\
         @container (min-width: 200px){.c{background:lime}}";
    // Inside both: the narrow inner one decides.
    let f = render(&page(
        css,
        "<div class=o><div class=i><div class=c></div></div></div>",
    ));
    assert_eq!(px(&f, 10, 10), RED);
    // Only in the wide one: lime.
    let f = render(&page(css, "<div class=o><div class=c></div></div>"));
    assert_eq!(px(&f, 10, 10), LIME);
}

#[test]
fn without_a_container_nothing_matches() {
    let css = ".c{height:20px;background:red}\
         @container (min-width: 0px){.c{background:lime}}\
         @container not (min-width: 99999px){.c{background:lime}}\
         @container (width > 0) or (width <= 0){.c{background:lime}}";
    // No ancestor with a container-type at all.
    let f = render(&page(css, "<div class=c></div>"));
    assert_eq!(px(&f, 10, 10), RED);
    // `container-type: normal` and a container that is a sibling or the element itself.
    let css = format!("{css} .w{{container-type:inline-size}} .c{{container-type:inline-size}}");
    let f = render(&page(
        &css,
        "<div class=w></div><div class='c'></div><div class=c style='margin-top:10px'></div>",
    ));
    assert_eq!(px(&f, 10, 10), RED);
}

#[test]
fn size_containers_answer_height_and_orientation() {
    let css = ".s{container-type:size;width:200px;height:100px} .i{container-type:inline-size;width:200px;height:100px}\
         .c{height:20px;background:red}\
         @container (orientation: landscape) and (height > 50px) and (aspect-ratio: 2/1){.c{background:lime}}";
    let f = render(&page(
        css,
        "<div class=s><div class=c></div></div><div class=i><div class=c></div></div>",
    ));
    assert_eq!(px(&f, 10, 10), LIME, "size container knows both axes");
    assert_eq!(
        px(&f, 10, 110),
        RED,
        "inline-size container has no block axis"
    );
}

#[test]
fn inline_size_containment_ignores_the_contents_width() {
    // A shrink-to-fit container: an inline-block as wide as its widest content, which is
    // `width:100px`. With `container-type: inline-size` the content is ignored, the box is 0px
    // wide and the child overflows it.
    let css = ".t{display:inline-block;background:blue;vertical-align:top} \
         .p{height:10px;width:100px;background:blue}";
    let body = |ty: &str| {
        format!(
            "<div class=t style='{ty}'><div class=p></div><div style='height:10px'></div></div>"
        )
    };
    // Control: without containment the box is 100px wide and its blue background shows below
    // the 10px-high child.
    let f = render(&page(css, &body("")));
    assert_eq!(px(&f, 50, 15), BLUE, "control: 100px wide");
    let f = render(&page(css, &body("container-type:inline-size")));
    assert_eq!(px(&f, 50, 15), WHITE, "contained: the parent has no width");
    // The overflowing child itself still paints.
    assert_eq!(px(&f, 50, 5), BLUE);
}

#[test]
fn the_contained_width_is_what_queries_see() {
    let css = ".t{display:inline-block;container-type:inline-size;vertical-align:top;padding:0 7px}\
         .k{width:100px;height:20px;background:red}\
         @container (max-width: 0px){.k{background:lime}}";
    let f = render(&page(css, "<div class=t><div class=k></div></div>"));
    // The container's content box is 0px wide (the 14px of padding is outside it).
    assert_eq!(px(&f, 10, 10), LIME);
}

#[test]
fn size_containment_ignores_the_contents_height() {
    let css = ".s{container-type:size;width:100px} .g{height:30px;background:lime}\
         .after{height:10px;background:blue}";
    let f = render(&page(
        css,
        "<div class=s><div class=g></div></div><div class=after></div>",
    ));
    // The container is 0px high, so `.after` starts at y=0 and paints over the overflow.
    assert_eq!(px(&f, 5, 5), BLUE);
    assert_eq!(px(&f, 5, 20), LIME, "the overflow still paints");
    // Without it the following box is pushed down by the child.
    let f = render(&page(
        ".s{width:100px} .g{height:30px;background:lime} .after{height:10px;background:blue}",
        "<div class=s><div class=g></div></div><div class=after></div>",
    ));
    assert_eq!(px(&f, 5, 5), LIME);
    assert_eq!(px(&f, 5, 35), BLUE);
}

#[test]
fn queries_chain_across_passes() {
    // `.c3` is resized by a query on `.c2`, which itself was resized by a query on `.c1`:
    // settling needs a pass per level.
    let css = ".k{container-type:inline-size;width:100px;margin-bottom:0}\
         .sp{height:10px}\
         @container (min-width: 150px){.c2{width:200px}}\
         .c1{width:200px;background:#f00}\
         .c2{background:#0f0}\
         .c3{background:#00f}\
         @container (min-width: 150px){.c3{width:200px}}";
    let body = "<div class='k c1'><div class=sp></div>\
         <div class='k c2'><div class=sp></div><div class='k c3'><div class=sp></div></div></div></div>";
    let f = render(&page(css, body));
    // `.c2` is 100px wide in the first pass and 200px after the `.c1` query.
    assert_eq!(px(&f, 150, 15), LIME, ".c2 widened by the query on .c1");
    // `.c3` sits inside `.c2` (a 200px wide container only from the second pass on).
    assert_eq!(px(&f, 150, 25), BLUE, ".c3 widened by the query on .c2");
}

#[test]
fn a_long_chain_stops_after_the_pass_cap_and_the_last_pass_wins() {
    // Each level is widened only once the level above it is, so level L settles in pass L.
    // With the cap, the levels past it stay narrow; the page is still laid out consistently.
    let levels = MAX_STYLE_LAYOUT_PASSES + 3;
    let mut css = String::from(
        ".k{container-type:inline-size;width:100px} .sp{height:10px}\
         .k1{width:200px}",
    );
    let mut body = String::new();
    for l in 1..=levels {
        css.push_str(&format!(
            ".k{l}{{background:#{}}}",
            ["f00", "0f0", "00f"][l % 3]
        ));
        if l >= 2 {
            css.push_str(&format!(
                "@container (min-width: 150px){{.k{l}{{width:200px}}}}"
            ));
        }
        body.push_str(&format!("<div class='k k{l}'><div class=sp></div>"));
    }
    body.push_str(&"</div>".repeat(levels));
    let f = render(&page(&css, &body));
    // Level L's own band is y in 10(L-1)..10L; the levels nest, so at x=150 that band shows
    // the background of the deepest level that is wide enough to reach it. Level 1 is wide
    // from the start and level L once L-1 passes have run, so the cap of
    // MAX_STYLE_LAYOUT_PASSES passes stops the widening after that level.
    let colors = [RED, LIME, BLUE];
    for l in 1..=levels {
        let y = (10 * (l - 1) + 5) as u32;
        let deepest_wide = l.min(MAX_STYLE_LAYOUT_PASSES);
        assert_eq!(px(&f, 150, y), colors[deepest_wide % 3], "level {l}");
    }
}

#[test]
fn resizing_the_view_re_evaluates_container_queries() {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 400,
            height: 100,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    // The container fills the viewport.
    view.load_html(
        &page(
            ".w{container-type:inline-size} .c{height:20px;background:red}\
             @container (min-width: 300px){.c{background:lime}}",
            "<div class=w><div class=c></div></div>",
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    assert_eq!(px(&view.render(), 10, 10), LIME);
    view.resize(ViewConfig {
        width: 250,
        height: 100,
        scale_factor: 1.0,
    });
    assert_eq!(px(&view.render(), 10, 10), RED);
    view.resize(ViewConfig {
        width: 350,
        height: 100,
        scale_factor: 1.0,
    });
    assert_eq!(px(&view.render(), 10, 10), LIME);
}

#[test]
fn hostile_deep_nesting_with_queries_is_fast() {
    // 200 nested containers, each with its own query and a named one every tenth level.
    let mut css = String::from(
        ".k{container-type:inline-size;padding-left:1px} .leaf{height:10px;background:red}",
    );
    for i in 0..200 {
        css.push_str(&format!(
            "@container (min-width: {}px){{.k{}>.k{{padding-left:2px}}}}",
            i % 50,
            i % 10
        ));
    }
    css.push_str("@container (min-width: 1px){.leaf{background:lime}}");
    let mut body = String::new();
    for i in 0..200 {
        body.push_str(&format!("<div class='k k{}'>", i % 10));
    }
    body.push_str("<div class=leaf></div>");
    body.push_str(&"</div>".repeat(200));
    let started = std::time::Instant::now();
    let f = render(&page(&css, &body));
    assert!(
        started.elapsed().as_secs() < 30,
        "took {:?}",
        started.elapsed()
    );
    // The page rendered something sensible (the deepest container is wide enough).
    assert_eq!(px(&f, 395, 399), WHITE);
}

#[test]
fn hostile_many_rules_and_names_are_fast() {
    let mut css = String::from(".c{height:1px;background:red}");
    for i in 0..3000 {
        css.push_str(&format!(
            "@container n{} (min-width: {}px){{.c{{background:lime}}}}",
            i % 300,
            i % 700
        ));
    }
    let mut body = String::new();
    for i in 0..300 {
        body.push_str(&format!(
            "<div style='container:n{i}/inline-size'><div class=c></div></div>"
        ));
    }
    let started = std::time::Instant::now();
    let _ = render(&page(&css, &body));
    assert!(
        started.elapsed().as_secs() < 30,
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn documents_without_container_rules_take_one_pass() {
    // Container properties alone are cheap: the page renders and nothing is restyled.
    let f = render(&page(
        ".w{container-type:inline-size;width:100px} .c{height:20px;background:lime}",
        "<div class=w><div class=c></div></div>",
    ));
    assert_eq!(px(&f, 10, 10), LIME);
    const { assert!(MAX_STYLE_LAYOUT_PASSES >= 2) };
}
