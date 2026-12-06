//! End to end: `aspect-ratio` sizes block and inline-block boxes (CSS Box Sizing 4 §7), checked
//! on painted pixels and hit testing-free geometry through the public API.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 200,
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

fn page(body: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         .b{{background:red}}</style>{body}"
    )
}

/// Asserts the red box covers exactly x in 0..w and y in 0..h (probing just inside and outside).
fn assert_box(f: &Frame, w: u32, h: u32) {
    assert_eq!(px(f, w - 2, h - 2), RED, "inside the corner");
    assert_eq!(px(f, 1, 1), RED, "inside the origin");
    assert_eq!(px(f, w + 2, 1), WHITE, "right of the box");
    assert_eq!(px(f, 1, h + 2), WHITE, "below the box");
}

#[test]
fn width_gives_the_height() {
    let f = render(&page(
        "<div class=b style='width:100px;aspect-ratio:2'></div>",
    ));
    assert_box(&f, 100, 50);
    let f = render(&page(
        "<div class=b style='width:80px;aspect-ratio:16/9'></div>",
    ));
    assert_box(&f, 80, 45);
    let f = render(&page(
        "<div class=b style='width:60px;aspect-ratio:auto 1'></div>",
    ));
    assert_box(&f, 60, 60);
}

#[test]
fn inline_block_height_gives_the_width() {
    let f = render(&page(
        "<span class=b style='display:inline-block;height:40px;aspect-ratio:2.5'></span>",
    ));
    // The inline-block sits on the baseline, so find its top row first.
    let row = |y| (0..200).filter(|&x| px(&f, x, y) == RED).count();
    let top = (0..200).find(|&y| row(y) > 0).expect("painted");
    assert_eq!(row(top + 5), 100, "width = 40 * 2.5");
    let rows = (0..200).filter(|&y| row(y) > 0).count();
    assert_eq!(rows, 40);
}

#[test]
fn invalid_ratio_is_ignored_and_clamps_apply() {
    // Invalid: the box keeps its auto (zero) height.
    let f = render(&page(
        "<div class=b style='width:100px;aspect-ratio:-1'></div>",
    ));
    assert_eq!(px(&f, 50, 10), WHITE);
    // max-height clamps the derived height.
    let f = render(&page(
        "<div class=b style='width:100px;aspect-ratio:1;max-height:30px'></div>",
    ));
    assert_eq!(px(&f, 50, 28), RED);
    assert_eq!(px(&f, 50, 33), WHITE);
}

#[test]
fn tall_content_grows_the_box_unless_overflow_is_hidden() {
    let content = "<div style='height:150px;background:blue'></div>";
    let grown = render(&page(&format!(
        "<div class=b style='width:50px;aspect-ratio:1'>{content}</div>"
    )));
    assert_eq!(px(&grown, 25, 140), [0, 0, 255, 255], "box grew to 150px");
    let clipped = render(&page(&format!(
        "<div class=b style='width:50px;aspect-ratio:1;overflow:hidden'>{content}</div>"
    )));
    assert_eq!(px(&clipped, 25, 40), [0, 0, 255, 255]);
    assert_eq!(px(&clipped, 25, 60), WHITE, "clipped at 50px");
}

#[test]
fn hostile_ratios_render_without_panicking() {
    for v in [
        "1e30 / 1e-30",
        "1e-30 / 1e30",
        "0 / 0",
        "1e300",
        "auto 1e-300",
    ] {
        let f = render(&page(&format!(
            "<div class=b style='width:1e30px;aspect-ratio:{v}'></div>\
             <span class=b style='display:inline-block;height:1e30px;aspect-ratio:{v}'></span>"
        )));
        assert_eq!((f.width, f.height), (200, 200));
    }
}
