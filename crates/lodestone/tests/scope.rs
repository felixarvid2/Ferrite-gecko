//! End to end: `@scope` (CSS Cascade 6 §2.5) through the HTML parser, the cascade, layout and
//! paint, checked on painted pixels.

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

const RED: [u8; 4] = [255, 0, 0, 255];
const LIME: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn page(css: &str, body: &str) -> String {
    format!("<!DOCTYPE html><style>body{{margin:0;background:#fff}}{css}</style>{body}")
}

#[test]
fn donut_scope_paints_only_between_root_and_limit() {
    // Each bar is 20px high: the first is in scope (lime), the one inside the limit is not
    // (red from the default rule), and the one after the limit is in scope again.
    let f = render(&page(
        ".bar{height:20px;background:red} \
         @scope (.card) to (.slot){ .bar{background:lime} }",
        "<div class=card><div class=bar></div>\
         <div class=slot><div class=bar></div></div>\
         <div class=bar></div></div>\
         <div class=bar></div>",
    ));
    assert_eq!(px(&f, 10, 10), LIME, "inside the scope");
    assert_eq!(px(&f, 10, 30), RED, "inside the limit");
    assert_eq!(px(&f, 10, 50), LIME, "after the limit");
    assert_eq!(px(&f, 10, 70), RED, "outside the scope");
}

#[test]
fn nearer_scope_wins_over_document_order() {
    let f = render(&page(
        ".bar{height:20px} \
         @scope (.inner){ .bar{background:lime} } \
         @scope (.outer){ .bar{background:blue} }",
        "<div class=outer><div class=bar></div>\
         <div class=inner><div class=bar></div></div></div>",
    ));
    assert_eq!(px(&f, 10, 10), BLUE, "only the outer scope applies");
    assert_eq!(px(&f, 10, 30), LIME, "the inner scope is nearer");
}

#[test]
fn prelude_less_scope_and_scope_pseudo_class() {
    // The style element sits in .box: the rules apply to .box and below only.
    let f = render(&page(
        ".bar{height:20px;background:red}",
        "<div class=box style='padding-top:20px'><style>\
         @scope { :scope{background:blue} .bar{background:lime} }</style>\
         <div class=bar></div></div>\
         <div class=bar></div>",
    ));
    assert_eq!(px(&f, 10, 10), BLUE, ":scope is the style element's parent");
    assert_eq!(px(&f, 10, 30), LIME, "descendant of the root");
    assert_eq!(px(&f, 10, 50), RED, "outside the root");
}
