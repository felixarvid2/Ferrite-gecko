//! End to end: complex selectors inside `:is()`, `:where()` and `:not()` through parse, style,
//! layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str, w: u32, h: u32) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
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
const GREEN: [u8; 4] = [0, 128, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// The colour of the 20px stripe number `n` (0-based), sampled at its centre.
fn stripe(f: &Frame, n: u32) -> [u8; 4] {
    px(f, 10, n * 20 + 10)
}

const BODY: &str = "\
<div class=x><section class=a><p></p></section></div>\
<div><p></p></div>\
<ul><li class=c></li><li></li><li></li></ul>\
<ul><li class=q></li><li class=r></li></ul>\
<div class=z></div>";

fn page(css: &str) -> String {
    format!(
        "<!DOCTYPE html><style>html,body{{margin:0;background:#fff}}\
         div,section,ul,p,li{{display:block;margin:0;padding:0}}\
         p,li,div.z{{height:20px}}{css}</style><body>{BODY}</body>"
    )
}

#[test]
fn complex_arguments_select_and_style() {
    let f = render(
        &page(
            // Stripe 0: a `p` with `.a` and `.x` ancestors.
            ".x :is(.a p){background:#f00}\
             p:not(section p){background:#00f}\
             :is(ul > li):where(.c ~ li){background:#008000}\
             :is(:visited, .nope .z){background:#f00}\
             .z:is(:unknown){background:#f00}",
        ),
        100,
        200,
    );
    assert_eq!(stripe(&f, 0), RED);
    assert_eq!(stripe(&f, 1), BLUE);
    assert_eq!(stripe(&f, 2), WHITE, "li.c has no .c before it");
    assert_eq!(stripe(&f, 3), GREEN);
    assert_eq!(stripe(&f, 4), GREEN);
    // `:is(:visited, .nope .z)` keeps only the second argument, which does not match.
    assert_eq!(stripe(&f, 7), WHITE);
}

#[test]
fn complex_argument_specificity_decides_the_cascade() {
    // `:is(#zz a, ul > li)` has the specificity of its most specific argument (an id and a
    // type), although only the second argument matches the `li`, so it beats `li.q`; the
    // zero-specificity `:where()` loses to `li.r`.
    let f = render(
        &page(
            "li.q{background:#008000}:is(#zz a, ul > li.q){background:#f00}\
             li.r{background:#008000}:where(#zz a, ul > li.r){background:#f00}",
        ),
        100,
        200,
    );
    assert_eq!(stripe(&f, 5), RED);
    assert_eq!(stripe(&f, 6), GREEN);
}

#[test]
fn invalid_not_arguments_drop_the_rule_and_nested_is_works() {
    let f = render(
        &page(
            // Unforgiving: the `:visited` makes the whole rule invalid, so the div stays white.
            ".z:not(.x .y, :visited){background:#f00}\
             p:is(:is(div section) p, :is(ul li) p){background:#00f}",
        ),
        100,
        200,
    );
    assert_eq!(stripe(&f, 7), WHITE);
    // The first `p` is below `div section`.
    assert_eq!(stripe(&f, 0), BLUE);
    assert_eq!(stripe(&f, 1), WHITE);
}
