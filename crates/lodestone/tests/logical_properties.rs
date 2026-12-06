//! End to end: logical properties (mapped by `direction`) and the `place-*` shorthands.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(body: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 400,
            height: 300,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        &format!(
            "<!DOCTYPE html><body style='margin:0;background:#fff'>\
             <style>.r{{background:#f00}}.g{{background:#0f0}}.b{{background:#00f}}</style>{body}"
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

/// The (min x, max x, min y, max y) of the pixels of `rgb`.
fn bounds(f: &Frame, rgb: [u8; 3]) -> Option<(u32, u32, u32, u32)> {
    let mut out: Option<(u32, u32, u32, u32)> = None;
    for y in 0..f.height {
        for x in 0..f.width {
            if px(f, x, y)[..3] == rgb {
                let (x0, x1, y0, y1) = out.unwrap_or((x, x, y, y));
                out = Some((x0.min(x), x1.max(x), y0.min(y), y1.max(y)));
            }
        }
    }
    out
}

#[test]
fn grid_place_items_centers_and_place_self_overrides() {
    // Two 100x100 cells; `place-items: center` centres the 20x20 items on both axes, and
    // `place-self: end start` puts the second one at the end of the block axis and the start of the
    // inline axis of its cell.
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 100px;grid-template-rows:100px;\
         place-items:center'>\
         <div class=r style='width:20px;height:20px'></div>\
         <div class=b style='width:20px;height:20px;place-self:end start'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((40, 59, 40, 59)));
    assert_eq!(bounds(&f, [0, 0, 255]), Some((100, 119, 80, 99)));
}

#[test]
fn grid_place_content_distributes_tracks() {
    // 400x200 grid with two 50px tracks per axis: `place-content: end` packs them to the
    // bottom-right corner; `place-content: center end` centres the rows (align-content) and
    // packs the columns at the end (justify-content).
    let f = render(
        "<div style='display:grid;grid-template-columns:50px 50px;grid-template-rows:50px 50px;\
         width:400px;height:200px;place-content:end'>\
         <div class=r></div><div class=g></div><div class=g></div><div class=b></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((300, 349, 100, 149)));
    assert_eq!(bounds(&f, [0, 0, 255]), Some((350, 399, 150, 199)));
    let f = render(
        "<div style='display:grid;grid-template-columns:50px 50px;grid-template-rows:50px 50px;\
         width:400px;height:200px;place-content:center end'>\
         <div class=r></div><div class=g></div><div class=g></div><div class=b></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((300, 349, 50, 99)));
}

#[test]
fn invalid_place_items_keeps_the_previous_alignment() {
    let f = render(
        "<div style='display:grid;grid-template-columns:100px;grid-template-rows:100px;\
         place-items:end;place-items:auto'>\
         <div class=r style='width:20px;height:20px'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((80, 99, 80, 99)));
}

#[test]
fn margin_inline_start_follows_direction() {
    // An auto-width block fills what the margins leave. Layout of over-constrained blocks in rtl
    // is outside this test: only the margin side matters here.
    let item = "<div class=r style='height:20px;margin-inline-start:50px'></div>";
    let f = render(&format!("<div>{item}</div>"));
    assert_eq!(bounds(&f, [255, 0, 0]), Some((50, 399, 0, 19)));
    // In rtl the start side is the right one.
    let f = render(&format!("<div dir=rtl>{item}</div>"));
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 349, 0, 19)));
    // `direction` inherits.
    let f = render(&format!(
        "<div style='direction:rtl'><section>{item}</section></div>"
    ));
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 349, 0, 19)));
    // A later physical declaration wins, an earlier one loses.
    let f = render(
        "<div dir=rtl><div class=r style='height:20px;\
         margin-inline-start:50px;margin-right:10px'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 389, 0, 19)));
    let f = render(
        "<div dir=rtl><div class=r style='height:20px;\
         margin-right:10px;margin-inline-start:50px'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 349, 0, 19)));
}

#[test]
fn padding_inline_and_block_size_in_layout() {
    // `inline-size` / `block-size` are the width and height; padding-inline pads both sides.
    let f = render(
        "<div class=g style='inline-size:100px;block-size:40px;padding-inline:10px 30px'>\
         <div class=r style='height:10px'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((10, 109, 0, 9)));
    assert_eq!(bounds(&f, [0, 255, 0]), Some((0, 139, 0, 39)));
    // padding-inline-start is the right side in rtl (auto-width box, so it fills the line).
    let f = render(
        "<div dir=rtl class=g style='block-size:40px;padding-inline-start:30px'>\
         <div class=r style='height:10px'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((0, 369, 0, 9)));
    let f = render(
        "<div class=g style='block-size:40px;padding-inline-start:30px'>\
         <div class=r style='height:10px'></div></div>",
    );
    assert_eq!(bounds(&f, [255, 0, 0]), Some((30, 399, 0, 9)));
}

#[test]
fn ua_list_padding_follows_direction() {
    // A red block in the first item shows where the list's content box is.
    let li = "<li><div class=r style='height:10px'></div></li>";
    let f = render(&format!("<ul>{li}</ul>"));
    assert_eq!(bounds(&f, [255, 0, 0]).map(|b| (b.0, b.1)), Some((40, 399)));
    let f = render(&format!("<ul dir=rtl>{li}</ul>"));
    assert_eq!(bounds(&f, [255, 0, 0]).map(|b| (b.0, b.1)), Some((0, 359)));
    // A list inside an rtl container (not itself `dir=rtl`) is padded on the right too.
    let f = render(&format!("<div dir=rtl><ul>{li}</ul></div>"));
    assert_eq!(bounds(&f, [255, 0, 0]).map(|b| (b.0, b.1)), Some((0, 359)));
}
