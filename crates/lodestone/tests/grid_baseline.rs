//! End to end: grid baseline alignment (`align-items: baseline`) through parse, cascade, layout
//! and paint.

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
             <style>.r{{background:#f00}}.g{{background:#0f0}}</style>{body}"
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    view.render()
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2]]
}

/// The (min y, max y) of the pixels of `rgb` in the columns `x0..x1`.
fn rows(f: &Frame, rgb: [u8; 3], x0: u32, x1: u32) -> Option<(u32, u32)> {
    let mut out: Option<(u32, u32)> = None;
    for y in 0..f.height {
        if (x0..x1).any(|x| px(f, x, y) == rgb) {
            out = Some(out.map_or((y, y), |(a, _)| (a, y)));
        }
    }
    out
}

#[test]
fn boxes_without_text_sit_on_their_bottom_edges() {
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 100px;align-items:baseline'>\
         <div class=r style='height:20px'></div><div class=g style='height:50px'></div></div>",
    );
    let red = rows(&f, [255, 0, 0], 0, 100).unwrap();
    let green = rows(&f, [0, 255, 0], 100, 200).unwrap();
    assert_eq!(green, (0, 49), "the taller box stays at the top");
    assert_eq!(
        red,
        (30, 49),
        "the shorter box is shifted down to the shared baseline"
    );
}

#[test]
fn text_of_different_sizes_shares_a_baseline() {
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 100px;align-items:baseline'>\
         <div style='font-size:20px'>x</div><div style='font-size:60px'>x</div></div>",
    );
    let ink = |x0, x1| {
        let mut out: Option<(u32, u32)> = None;
        for y in 0..f.height {
            if (x0..x1).any(|x| px(&f, x, y)[0] < 100) {
                out = Some(out.map_or((y, y), |(a, _)| (a, y)));
            }
        }
        out.unwrap()
    };
    let small = ink(0, 100);
    let big = ink(100, 200);
    assert_eq!(small.1, big.1, "glyph bottoms line up: {small:?} {big:?}");
    assert!(
        small.0 > big.0 + 10,
        "small text starts lower: {small:?} {big:?}"
    );
}

#[test]
fn start_alignment_leaves_the_boxes_at_the_top() {
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 100px;align-items:start'>\
         <div class=r style='height:20px'></div><div class=g style='height:50px'></div></div>",
    );
    assert_eq!(rows(&f, [255, 0, 0], 0, 100), Some((0, 19)));
}

#[test]
fn last_baseline_is_invalid_and_ignored() {
    let f = render(
        "<div style='display:grid;grid-template-columns:100px 100px;align-items:last baseline'>\
         <div class=r style='height:20px'></div><div class=g style='height:50px'></div></div>",
    );
    assert_eq!(rows(&f, [255, 0, 0], 0, 100), Some((0, 19)));
}
