//! End to end: CSS Color 4/5 colour functions through parse, style, layout and paint.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 120,
            height: 40,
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

fn close(got: [u8; 4], want: [u8; 4], tol: i32) -> bool {
    got.iter()
        .zip(want)
        .all(|(g, w)| (i32::from(*g) - i32::from(w)).abs() <= tol)
}

/// Three 40x40 blocks side by side with the given backgrounds.
fn blocks(a: &str, b: &str, c: &str) -> Frame {
    render(&format!(
        "<!DOCTYPE html><style>body{{margin:0;display:flex}}div{{width:40px;height:40px}}\
         .a{{background:{a}}}.b{{background:{b}}}.c{{background:{c}}}</style>\
         <div class=a></div><div class=b></div><div class=c></div>"
    ))
}

#[test]
fn new_colour_functions_paint() {
    let f = blocks(
        "hwb(120 0% 0%)",
        "oklch(62.8% 0.2577 29.23)",
        "color-mix(in srgb, red 50%, blue)",
    );
    assert_eq!(px(&f, 20, 20), [0, 255, 0, 255]);
    assert!(
        close(px(&f, 60, 20), [255, 0, 0, 255], 2),
        "{:?}",
        px(&f, 60, 20)
    );
    assert_eq!(px(&f, 100, 20), [128, 0, 128, 255]);
}

#[test]
fn invalid_colour_functions_leave_the_page_background() {
    // Each declaration is invalid, so the blocks stay transparent over the white canvas.
    let f = blocks(
        "color-mix(in srgb, currentcolor, blue)",
        "lab(50%, 0, 0)",
        "color(srgb 1 0 0)",
    );
    for x in [20, 60, 100] {
        assert_eq!(px(&f, x, 20), [255, 255, 255, 255]);
    }
}

#[test]
fn colour_mix_with_transparency_blends_over_the_canvas() {
    let f = blocks(
        "color-mix(in srgb, blue, transparent)",
        "lab(50% 0 0 / 50%)",
        "hwb(0 0% 0% / 0)",
    );
    // Blue at half alpha over white.
    assert!(close(px(&f, 20, 20), [127, 127, 255, 255], 2));
    // Mid gray at half alpha over white.
    assert!(close(px(&f, 60, 20), [187, 187, 187, 255], 3));
    assert_eq!(px(&f, 100, 20), [255, 255, 255, 255]);
}
