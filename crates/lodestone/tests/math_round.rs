//! End to end: `round()`, `mod()`, `rem()` and `abs()` in lengths whose percentage basis is only
//! known at layout (CSS Values 4 section 10).

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
        ViewConfig {
            width: 400,
            height: 100,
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

const BLUE: [u8; 4] = [0, 0, 255, 255];

/// The painted width of a blue `height: 10px` block with `width: {w}` in a 400px body.
fn painted_width(w: &str) -> u32 {
    let f = render(&format!(
        "<!DOCTYPE html><style>body{{margin:0}}div{{height:10px;background:blue;width:{w}}}</style><div></div>"
    ));
    (0..f.width).filter(|&x| px(&f, x, 5) == BLUE).count() as u32
}

#[test]
fn round_of_a_percentage_uses_the_containing_block_width() {
    // 33% of 400px is 132px.
    assert_eq!(painted_width("round(up, 33%, 10px)"), 140);
    assert_eq!(painted_width("round(down, 33%, 10px)"), 130);
    assert_eq!(painted_width("round(33%, 10px)"), 130);
    assert_eq!(painted_width("round(to-zero, 33%, 50px)"), 100);
}

#[test]
fn mod_rem_and_abs_resolve_at_layout() {
    assert_eq!(painted_width("mod(50%, 60px)"), 20);
    assert_eq!(painted_width("rem(50%, 60px)"), 20);
    assert_eq!(painted_width("mod(10px - 50%, 60px)"), 50);
    assert_eq!(painted_width("abs(10px - 50%)"), 190);
    assert_eq!(painted_width("calc(round(up, 33%, 10px) / 2 + 10px)"), 80);
}

#[test]
fn invalid_or_degenerate_values() {
    // A zero step is NaN, which is 0 where a length is used.
    assert_eq!(painted_width("round(50%, 0px)"), 0);
    // Invalid declarations are dropped: the block keeps its auto width.
    assert_eq!(painted_width("round(up, 33%, 10)"), 400);
    assert_eq!(painted_width("round(up, min(33%, 5px), 10px)"), 400);
    assert_eq!(painted_width("calc(abs(5% - 1px) + abs(5% - 1px))"), 400);
}
