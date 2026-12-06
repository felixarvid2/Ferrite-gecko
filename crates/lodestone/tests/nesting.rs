//! End to end: CSS Nesting 1 through the HTML parser, the cascade, layout and paint, checked on
//! painted pixels. Each stripe is a 20px-high block whose background comes from nested rules.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str, w: u32) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: w,
            height: 200,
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
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn stripe(f: &Frame, n: u32) -> [u8; 4] {
    px(f, 10, n * 20 + 10)
}

fn page(css: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html><style>html,body{{margin:0;background:#fff}}\
         div,p,ul,li{{display:block;margin:0;padding:0;height:20px}}{css}</style><body>{body}</body>"
    )
}

#[test]
fn nested_rules_paint_like_their_flat_equivalents() {
    let f = render(
        &page(
            ".card, .plain { height: auto; min-height: 20px }\
             .card { background: #fff; .title { background: red }\
                     > .body { background: #008000 }\
                     .title + .body { background: blue }\
                     &.hot { background: red } }\
             .plain { background: #fff; .nope { background: red } background: blue }",
            "<div class=card><p class=title></p></div>\
             <div class=card><div class=body></div></div>\
             <div class=card><p class=title></p><div class=body></div></div>\
             <div class='card hot'></div>\
             <div class=plain></div>",
        ),
        100,
    );
    assert_eq!(px(&f, 10, 10), RED, "`.card .title`");
    assert_eq!(px(&f, 10, 30), GREEN, "`.card > .body`");
    assert_eq!(px(&f, 10, 50), RED, "`.title` before `.body`");
    assert_eq!(px(&f, 10, 70), BLUE, "`.title + .body`");
    assert_eq!(px(&f, 10, 90), RED, "`&.hot`");
    assert_eq!(px(&f, 10, 110), BLUE, "declaration after a nested rule");
}

#[test]
fn nested_media_and_container_queries() {
    let css = ".wrap { container-type: inline-size }\
               .card { background: red;\
                       @container (min-width: 200px) { background: #008000 }\
                       @media (min-width: 500px) { background: blue } }";
    let body = "<div class=wrap style='width:300px'><div class=card></div></div>\
                <div class=wrap style='width:150px'><div class=card></div></div>";
    let narrow = render(&page(css, body), 400);
    assert_eq!(stripe(&narrow, 0), GREEN, "wide container, narrow viewport");
    assert_eq!(stripe(&narrow, 1), RED, "narrow container");
    let wide = render(&page(css, body), 600);
    assert_eq!(stripe(&wide, 0), BLUE, "@media comes later in the source");
    assert_eq!(stripe(&wide, 1), BLUE);
}

#[test]
fn invalid_nested_rules_and_hostile_expansion_do_not_break_the_page() {
    let mut css = String::from(
        ".a { background: #008000; &:nope { background: red } @font-face { font-family: x } }",
    );
    // Exponential `&` expansion: bounded and must not hang.
    for _ in 0..16 {
        css.push_str(".a, .b, .c, .d { & &, & & & & { ");
    }
    css.push_str("background: red");
    css.push_str(&"} }".repeat(16));
    let start = std::time::Instant::now();
    let f = render(&page(&css, "<div class=a></div><div class=b></div>"), 100);
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    assert_eq!(stripe(&f, 0), GREEN);
    assert_eq!(stripe(&f, 1), WHITE);
}
