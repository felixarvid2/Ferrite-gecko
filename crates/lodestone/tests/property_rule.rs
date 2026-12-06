//! End to end: `@property` registered custom properties through the HTML parser, the cascade,
//! layout and paint. A box's width comes from a registered property.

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

/// Asserts the red box covers x in 0..w (probing just inside and outside) at y = 5.
fn assert_width(f: &Frame, w: u32) {
    assert_eq!(px(f, w - 2, 5), RED, "inside the right edge");
    assert_eq!(px(f, w + 2, 5), WHITE, "right of the box");
}

fn page(css: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         .b{{background:red;height:10px;width:var(--w)}}{css}</style>{body}"
    )
}

const RULE: &str = "@property --w { syntax: '<length>'; inherits: false; initial-value: 60px }";

#[test]
fn width_from_the_initial_value() {
    assert_width(&render(&page(RULE, "<div class=b></div>")), 60);
}

#[test]
fn inherits_false_resets_the_child_to_the_initial_value() {
    let css = format!("{RULE} .outer{{--w:120px}}");
    let f = render(&page(&css, "<div class=outer><div class=b></div></div>"));
    assert_width(&f, 60);
    // Without the registration the child inherits the 120px.
    let f = render(&page(
        ".outer{--w:120px}",
        "<div class=outer><div class=b></div></div>",
    ));
    assert_width(&f, 120);
}

#[test]
fn set_on_the_box_itself_and_invalid_values() {
    let css = format!("{RULE} .set{{--w:90px}} .bad{{--w:red}}");
    assert_width(&render(&page(&css, "<div class='b set'></div>")), 90);
    assert_width(&render(&page(&css, "<div class='b bad'></div>")), 60);
    let css = format!("{RULE} .set{{font-size:10px;--w:5em}}");
    assert_width(&render(&page(&css, "<div class='b set'></div>")), 50);
}

#[test]
fn an_invalid_rule_registers_nothing() {
    // Missing `initial-value`: the width is `auto`, so the box fills the viewport.
    let css = "@property --w { syntax: '<length>'; inherits: false }";
    let f = render(&page(css, "<div class=b></div>"));
    assert_eq!(px(&f, 150, 5), RED);
}
