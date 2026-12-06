//! End to end: `overflow`, `overflow-x` and `overflow-y` clip each axis independently.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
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

/// A 50x50 container at (50, 50) holding a red 150x150 child at its top-left corner.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #c{{position:relative;left:50px;top:50px;width:50px;height:50px;{style}}}\
         #k{{width:150px;height:150px;background:red}}</style><div id=c><div id=k></div></div>"
    )
}

/// Samples inside the box, to its right, below it, and diagonally outside.
fn samples(f: &Frame) -> [[u8; 4]; 4] {
    [
        px(f, 75, 75),
        px(f, 150, 75),
        px(f, 75, 150),
        px(f, 150, 150),
    ]
}

#[test]
fn visible_clips_nothing() {
    assert_eq!(samples(&render(&page(""))), [RED; 4]);
    assert_eq!(samples(&render(&page("overflow:visible"))), [RED; 4]);
}

#[test]
fn both_axes_clip_to_the_box() {
    for v in [
        "hidden",
        "clip",
        "scroll",
        "auto",
        "hidden hidden",
        "clip scroll",
    ] {
        assert_eq!(
            samples(&render(&page(&format!("overflow:{v}")))),
            [RED, WHITE, WHITE, WHITE],
            "{v}"
        );
    }
}

#[test]
fn overflow_x_alone_clips_only_horizontally() {
    // `visible` next to `hidden`/`scroll` computes to `auto`, so the other axis clips too.
    for v in ["overflow-x:hidden", "overflow-x:scroll"] {
        assert_eq!(
            samples(&render(&page(v))),
            [RED, WHITE, WHITE, WHITE],
            "{v} (y computes to auto and clips too)"
        );
    }
    // With `clip`, `visible` stays visible: a genuine one-axis clip.
    assert_eq!(
        samples(&render(&page("overflow-x:clip"))),
        [RED, WHITE, RED, WHITE]
    );
    assert_eq!(
        samples(&render(&page("overflow:clip visible"))),
        [RED, WHITE, RED, WHITE]
    );
}

#[test]
fn overflow_y_alone_clips_only_vertically() {
    assert_eq!(
        samples(&render(&page("overflow-y:clip"))),
        [RED, RED, WHITE, WHITE]
    );
    assert_eq!(
        samples(&render(&page("overflow:visible clip"))),
        [RED, RED, WHITE, WHITE]
    );
}

#[test]
fn clip_against_hidden_computes_to_hidden() {
    assert_eq!(
        samples(&render(&page("overflow-x:clip;overflow-y:hidden"))),
        [RED, WHITE, WHITE, WHITE]
    );
}

#[test]
fn invalid_overflow_values_are_ignored() {
    assert_eq!(
        samples(&render(&page("overflow:hidden;overflow:bogus"))),
        [RED, WHITE, WHITE, WHITE]
    );
    assert_eq!(
        samples(&render(&page("overflow-x:clip;overflow-y:overlay"))),
        [RED, WHITE, RED, WHITE]
    );
}

/// A 40px red box with 30px margins inside `#p` (green). Without a block formatting context the
/// margins collapse through `#p`, which is then only the 40px box (y 30..70); with one `#p`
/// encloses the margins (y 0..100).
fn bfc_page(parent_style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         #p{{background:#0f0;{parent_style}}}\
         #k{{margin:30px 0;height:40px;background:red}}</style><div id=p><div id=k></div></div>"
    )
}

#[test]
fn block_formatting_contexts_contain_child_margins() {
    const GREEN: [u8; 4] = [0, 255, 0, 255];
    for style in [
        "",
        "overflow:visible",
        "overflow:clip",
        "transform:translate(0,0)",
    ] {
        let f = render(&bfc_page(style));
        assert_eq!(px(&f, 10, 10), WHITE, "{style}: nothing above the child");
        assert_eq!(px(&f, 10, 50), RED, "{style}");
        assert_eq!(px(&f, 10, 90), WHITE, "{style}");
    }
    for style in [
        "overflow:hidden",
        "overflow:auto",
        "overflow:scroll",
        "display:flow-root",
    ] {
        let f = render(&bfc_page(style));
        assert_eq!(px(&f, 10, 10), GREEN, "{style}");
        assert_eq!(px(&f, 10, 50), RED, "{style}");
        assert_eq!(px(&f, 10, 90), GREEN, "{style}");
        assert_eq!(px(&f, 10, 110), WHITE, "{style}");
    }
}
