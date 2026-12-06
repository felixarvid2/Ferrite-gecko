//! End to end: `::before` / `::after` with `content` through parse, style, layout and paint.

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

/// Number of pixels in `x0..x1`, `y0..y1` that are not white.
fn ink(f: &Frame, x0: u32, y0: u32, x1: u32, y1: u32) -> usize {
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| px(f, x, y) != WHITE)
        .count()
}

fn page(css: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html><style>html,body{{margin:0;background:#fff}}{css}</style><body>{body}</body>"
    )
}

#[test]
fn generated_text_renders_and_takes_space() {
    // Plain: no generated content, and the text of the paragraph is black.
    let plain = render(&page("p{margin:0;font-size:32px}", "<p>M</p>"), 200, 80);
    // Generated red text before, green after, around the black "M".
    let f = render(
        &page(
            "p{margin:0;font-size:32px}\
             p::before{content:'M';color:#f00}p::after{content:'M';color:#008000}",
            "<p>M</p>",
        ),
        200,
        80,
    );
    let has = |c: [u8; 4], x0: u32, x1: u32| (0..60).any(|y| (x0..x1).any(|x| px(&f, x, y) == c));
    assert!(has(RED, 0, 30), "red generated text on the left");
    assert!(has(GREEN, 50, 120), "green generated text on the right");
    assert!(
        has([0, 0, 0, 255], 20, 70),
        "the element's own text in the middle"
    );
    // The first glyph column is red, so the black "M" moved to the right of where it is without.
    assert!(ink(&plain, 0, 0, 25, 60) > 0);
    let black_left = |fr: &Frame| {
        (0..fr.width)
            .find(|&x| (0..60).any(|y| px(fr, x, y) == [0, 0, 0, 255]))
            .unwrap()
    };
    assert!(black_left(&f) > black_left(&plain) + 10);
}

#[test]
fn escapes_and_string_concatenation_render() {
    let one = render(
        &page(
            "p{margin:0;font-size:32px}p::before{content:'AB'}",
            "<p></p>",
        ),
        200,
        80,
    );
    let two = render(
        &page(
            "p{margin:0;font-size:32px}p::before{content:'\\41' \"\\42\"}",
            "<p></p>",
        ),
        200,
        80,
    );
    assert!(ink(&one, 0, 0, 100, 60) > 100);
    assert_eq!(one.rgba, two.rgba);
}

#[test]
fn colored_generated_block_paints_its_box() {
    let f = render(
        &page(
            "div::before{content:'';display:block;width:60px;height:20px;background:#f00;margin:10px}\
             div::after{content:'';display:block;width:40px;height:10px;background:#008000}",
            "<div></div>",
        ),
        200,
        100,
    );
    // The red block: 60x20 at (10, 10); the green one follows at y 40 (10 + 20 + 10 margin).
    assert_eq!(px(&f, 12, 12), RED);
    assert_eq!(px(&f, 69, 29), RED);
    assert_eq!(px(&f, 71, 20), WHITE);
    assert_eq!(px(&f, 5, 5), WHITE);
    assert_eq!(px(&f, 5, 35), WHITE);
    assert_eq!(px(&f, 1, 41), GREEN);
    assert_eq!(px(&f, 39, 49), GREEN);
    assert_eq!(px(&f, 41, 45), WHITE);
}

#[test]
fn inline_generated_box_paints_background_and_border() {
    let f = render(
        &page(
            "p{margin:0;font-size:20px}\
             p::before{content:'';display:inline-block;width:30px;height:12px;background:#f00}\
             p::after{content:'  ';padding:0 10px;background:#008000}",
            "<p></p>",
        ),
        200,
        60,
    );
    assert_eq!(px(&f, 5, 8), RED);
    // Whitespace-only inline content collapses to nothing but its padding paints a box.
    assert!(
        (30..60).any(|x| (0..24).any(|y| px(&f, x, y) == GREEN)),
        "green padding box after the red box"
    );
}

#[test]
fn unsupported_content_values_generate_nothing() {
    for content in [
        "counter(a, inherit)",
        "attr(id string)",
        "attr(id, 'x')",
        "url(x.png)",
        "none",
        "normal",
        "'x' attr(id string)",
    ] {
        let f = render(
            &page(
                &format!("p{{margin:0;font-size:32px}}p::before{{content:{content};color:#f00}}"),
                "<p id=a></p>",
            ),
            120,
            60,
        );
        assert_eq!(ink(&f, 0, 0, 120, 60), 0, "{content}");
    }
}

#[test]
fn display_none_pseudo_and_content_on_elements_have_no_effect() {
    let f = render(
        &page(
            "p{margin:0;font-size:32px;content:'X'}p::before{content:'X';display:none}",
            "<p></p>",
        ),
        120,
        60,
    );
    assert_eq!(ink(&f, 0, 0, 120, 60), 0);
}

#[test]
fn supports_selector_before_is_true() {
    let f = render(
        &page(
            "div{width:20px;height:20px;background:#f00}\
             @supports selector(::before){div{background:#008000}}\
             @supports selector(::selection){div{background:#00f}}",
            "<div></div>",
        ),
        60,
        40,
    );
    assert_eq!(px(&f, 5, 5), GREEN);
    let _ = RED;
}
