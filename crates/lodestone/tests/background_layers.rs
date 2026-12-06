//! End to end: `background-size`, `-position`, `-repeat`, `-origin`, `-clip` (and the
//! `background` shorthand) on gradient layers through parse, layout and paint.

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
const BLUE: [u8; 4] = [0, 0, 255, 255];

/// Solid colours as gradients (the image of the tests).
const R: &str = "linear-gradient(red,red)";
const B: &str = "linear-gradient(blue,blue)";
/// Red left half, blue right half of each tile.
const RB: &str = "linear-gradient(to right,red 50%,blue 50%)";

/// A 100x40 box at (20, 20) with `style`; the page is white.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         div{{box-sizing:border-box;position:relative;left:20px;top:20px;width:100px;\
         height:40px;{style}}}</style><div></div>"
    )
}

fn frame(style: &str) -> Frame {
    render(&page(style), 160, 90)
}

/// Number of red runs on row `y` between columns `x0` and `x1`.
fn red_runs(f: &Frame, y: u32, x0: u32, x1: u32) -> usize {
    let mut n = 0;
    let mut prev = false;
    for x in x0..x1 {
        let red = px(f, x, y) == RED;
        if red && !prev {
            n += 1;
        }
        prev = red;
    }
    n
}

#[test]
fn no_repeat_at_a_position_with_a_size() {
    let f = frame(&format!("background:{R} 10px 5px/20px 10px no-repeat"));
    // The tile covers x 30..50, y 25..35.
    assert_eq!(px(&f, 30, 25), RED);
    assert_eq!(px(&f, 49, 34), RED);
    assert_eq!(px(&f, 29, 30), WHITE);
    assert_eq!(px(&f, 50, 30), WHITE);
    assert_eq!(px(&f, 40, 24), WHITE);
    assert_eq!(px(&f, 40, 35), WHITE);
    // Not repeated anywhere else in the box.
    assert_eq!(px(&f, 80, 30), WHITE);
    assert_eq!(px(&f, 30, 50), WHITE);
}

#[test]
fn repeat_x_and_repeat_y() {
    let f = frame(&format!("background:{RB} 0 0/20px 10px repeat-x"));
    // Tiles at x 20, 40, 60, 80, 100: red then blue in each.
    assert_eq!(px(&f, 22, 22), RED);
    assert_eq!(px(&f, 32, 22), BLUE);
    assert_eq!(px(&f, 42, 22), RED);
    assert_eq!(px(&f, 112, 22), BLUE);
    assert_eq!(red_runs(&f, 22, 20, 120), 5);
    // One row of tiles only.
    assert_eq!(px(&f, 22, 31), WHITE);
    let f = frame(&format!("background:{RB} 0 0/20px 10px repeat-y"));
    assert_eq!(px(&f, 22, 22), RED);
    assert_eq!(px(&f, 22, 32), RED);
    assert_eq!(px(&f, 22, 52), RED);
    assert_eq!(px(&f, 42, 22), WHITE);
    assert_eq!(px(&f, 32, 52), BLUE);
}

#[test]
fn sizes_in_percent_and_keywords() {
    let f = frame(&format!(
        "background-image:{R};background-repeat:no-repeat;background-size:50% 50%"
    ));
    // 50 x 20 at the top left of the padding box.
    assert_eq!(px(&f, 20, 20), RED);
    assert_eq!(px(&f, 69, 39), RED);
    assert_eq!(px(&f, 70, 30), WHITE);
    assert_eq!(px(&f, 30, 40), WHITE);
    // `auto` on one axis and a length on the other: gradients have no ratio, so auto is the area.
    let f = frame(&format!(
        "background-image:{R};background-repeat:no-repeat;background-size:30px auto"
    ));
    assert_eq!(px(&f, 49, 59), RED);
    assert_eq!(px(&f, 50, 40), WHITE);
    for kw in ["cover", "contain"] {
        let f = frame(&format!(
            "background-image:{R};background-repeat:no-repeat;background-size:{kw}"
        ));
        assert_eq!(px(&f, 20, 20), RED, "{kw}");
        assert_eq!(px(&f, 119, 59), RED, "{kw}");
    }
}

#[test]
fn position_keywords_and_offsets() {
    let f = frame(&format!(
        "background-image:{R};background-repeat:no-repeat;background-size:20px 10px;\
         background-position:right 5px bottom 3px"
    ));
    // x: 100 - 20 - 5 = 75 -> 95..115; y: 40 - 10 - 3 = 27 -> 47..57.
    assert_eq!(px(&f, 95, 47), RED);
    assert_eq!(px(&f, 114, 56), RED);
    assert_eq!(px(&f, 94, 50), WHITE);
    assert_eq!(px(&f, 115, 50), WHITE);
    let f = frame(&format!(
        "background-image:{R};background-repeat:no-repeat;background-size:20px 10px;\
         background-position-x:50%;background-position-y:100%"
    ));
    assert_eq!(px(&f, 60, 50), RED);
    assert_eq!(px(&f, 79, 59), RED);
    assert_eq!(px(&f, 59, 55), WHITE);
}

#[test]
fn space_and_round_tile_counts() {
    // 100 wide, 30 px tiles: space fits 3 with 5 px gaps.
    let f = frame(&format!(
        "background-image:{R};background-size:30px 10px;background-repeat:space no-repeat"
    ));
    assert_eq!(red_runs(&f, 22, 20, 120), 3);
    assert_eq!(px(&f, 20, 22), RED);
    assert_eq!(px(&f, 49, 22), RED);
    assert_eq!(px(&f, 52, 22), WHITE);
    assert_eq!(px(&f, 119, 22), RED);
    // Round: 100 / 30 rounds to 3 tiles of 33.3 px, no gaps.
    let f = frame(&format!(
        "background-image:{RB};background-size:30px 10px;background-repeat:round no-repeat"
    ));
    assert_eq!(red_runs(&f, 22, 20, 120), 3);
    assert_ne!(px(&f, 119, 22), WHITE);
    assert_eq!(px(&f, 22, 22), RED);
    assert_eq!(px(&f, 40, 22), BLUE);
    assert_eq!(px(&f, 45, 22), BLUE);
    assert_eq!(px(&f, 60, 22), RED);
    // Round also stretches vertically: 40 / 30 rounds to one 40 px tile.
    let f = frame(&format!(
        "background-image:{R};background-size:30px 30px;background-repeat:no-repeat round"
    ));
    assert_eq!(px(&f, 25, 59), RED);
}

#[test]
fn content_box_origin_and_clip() {
    let style = |extra: &str| {
        format!(
            "background-image:{R};background-repeat:no-repeat;background-size:20px 10px;\
             padding:10px;border:5px solid #0a0;{extra}"
        )
    };
    // Default: the padding box origin (the tile starts inside the border).
    let f = frame(&style(""));
    assert_eq!(px(&f, 25, 25), RED);
    assert_eq!(px(&f, 24, 25), [0, 170, 0, 255]);
    // Content box origin: 15 px (border and padding) in from the border box.
    let f = frame(&style("background-origin:content-box"));
    assert_eq!(px(&f, 25, 25), WHITE);
    assert_eq!(px(&f, 35, 35), RED);
    assert_eq!(px(&f, 54, 44), RED);
    assert_eq!(px(&f, 34, 40), WHITE);
    // Border box origin: the tile starts under the border, which paints over it.
    let f = frame(&style("background-origin:border-box"));
    assert_eq!(px(&f, 22, 28), [0, 170, 0, 255]);
    assert_eq!(px(&f, 25, 25), RED);
    assert_eq!(px(&f, 39, 29), RED);
}

#[test]
fn padding_box_clip_of_the_colour_with_rounded_corners() {
    let f = frame(
        "background-color:#f00;background-clip:padding-box;border:10px solid #00f;\
         border-radius:20px",
    );
    // The border paints blue over the edge; the colour does not show through where the
    // padding box's rounded inner corner is cut away.
    assert_eq!(px(&f, 70, 40), RED);
    assert_eq!(px(&f, 25, 40), BLUE);
    // Inner radius is 10: the padding box corner at (30, 30) is rounded off, so the border
    // colour shows at the very corner pixel and red does not.
    assert_ne!(px(&f, 30, 30), RED);
    // With a transparent border the clip leaves the border area white.
    let f = frame(
        "background-color:#f00;background-clip:padding-box;border:10px solid transparent;\
         border-radius:20px",
    );
    assert_eq!(px(&f, 70, 40), RED);
    assert_eq!(px(&f, 25, 40), WHITE);
    assert_eq!(px(&f, 70, 24), WHITE);
    assert_eq!(px(&f, 31, 31), WHITE, "rounded inner corner");
    assert_eq!(px(&f, 36, 36), RED);
    // Border box clip (the default) fills the border area.
    let f = frame("background-color:#f00;border:10px solid transparent;border-radius:20px");
    assert_eq!(px(&f, 25, 40), RED);
    // A content box clip removes the padding too.
    let f = frame(
        "background-color:#f00;background-clip:content-box;padding:10px;border:5px solid transparent",
    );
    assert_eq!(px(&f, 30, 40), WHITE);
    assert_eq!(px(&f, 40, 40), RED);
}

#[test]
fn gradient_layers_clip_to_their_own_box() {
    let f = frame(&format!(
        "background-image:{R};background-clip:content-box;padding:10px;border:5px solid transparent"
    ));
    assert_eq!(px(&f, 22, 40), WHITE);
    assert_eq!(px(&f, 34, 40), WHITE);
    assert_eq!(px(&f, 36, 40), RED);
    // Shorthand with two box keywords: origin padding-box, clip content-box.
    let f = frame(&format!(
        "background:{R} padding-box content-box;padding:10px;border:5px solid transparent"
    ));
    assert_eq!(px(&f, 34, 40), WHITE);
    assert_eq!(px(&f, 36, 40), RED);
}

#[test]
fn multiple_layers_each_with_their_own_geometry() {
    let f = frame(&format!(
        "background:{R} 0 0/10px 10px no-repeat,{B} 0 0/50% 100% no-repeat,#0f0"
    ));
    // The first layer is on top.
    assert_eq!(px(&f, 25, 25), RED);
    assert_eq!(px(&f, 45, 40), BLUE);
    assert_eq!(px(&f, 100, 40), [0, 255, 0, 255]);
    // Longhand lists: the size list repeats over the layers.
    let f = frame(&format!(
        "background-image:{R},{B};background-repeat:no-repeat;background-size:10px 10px;\
         background-position:0 0,50% 50%"
    ));
    assert_eq!(px(&f, 25, 25), RED);
    assert_eq!(px(&f, 65, 40), BLUE);
    assert_eq!(px(&f, 65, 30), WHITE);
}

#[test]
fn canvas_background_propagation_keeps_working() {
    let html = format!(
        "<!DOCTYPE html><style>html{{background:#00f}}\
         body{{margin:0;height:50px;background:{R} 0 0/10px 10px no-repeat}}</style><body></body>"
    );
    let f = render(&html, 60, 60);
    assert_eq!(px(&f, 55, 55), BLUE, "canvas colour from html");
    assert_eq!(px(&f, 5, 5), RED);
    assert_eq!(px(&f, 15, 5), BLUE, "body paints nothing but its tile");
    // The root's colour still fills the canvas when it has a size and a clip.
    let html = "<!DOCTYPE html><style>html{background:#f00 content-box;padding:20px}\
                body{margin:0}</style><body></body>";
    let f = render(html, 60, 60);
    assert_eq!(px(&f, 2, 2), RED);
    assert_eq!(px(&f, 58, 58), RED);
}

#[test]
fn supports_reports_the_new_properties() {
    let html = |q: &str| {
        format!(
            "<!DOCTYPE html><style>body{{margin:0;background:#00f}}\
             @supports {q} {{body{{background:#f00}}}}</style><body></body>"
        )
    };
    for q in [
        "(background-size:cover)",
        "(background-position:10px 20px)",
        "(background-position-x:left)",
        "(background-position-y:top)",
        "(background-repeat:space)",
        "(background-origin:content-box)",
        "(background-clip:content-box)",
    ] {
        assert_eq!(px(&render(&html(q), 20, 20), 5, 5), RED, "{q}");
    }
    assert_eq!(
        px(&render(&html("(background-size:-1px)"), 20, 20), 5, 5),
        BLUE
    );
}

#[test]
fn zero_sizes_paint_nothing() {
    for style in [
        "background-size:0 0",
        "background-size:0px 10px",
        "background-size:10px 0",
        "background-size:0%",
    ] {
        let f = frame(&format!("background-image:{R};{style}"));
        assert_eq!(px(&f, 70, 40), WHITE, "{style}");
    }
}

#[test]
fn hostile_values_do_not_panic_or_hang() {
    for style in [
        // Tiny sizes would be millions of tiles.
        "background-size:1px 1px",
        "background-size:0.0001px 0.0001px",
        "background-size:1e-30px",
        "background-size:0.001% 0.001%",
        "background-size:1px 1px;background-repeat:space",
        "background-size:1px 1px;background-repeat:round",
        "background-size:1e-30px;background-repeat:round",
        "background-size:1e-30px;background-repeat:space",
        // Huge sizes and offsets.
        "background-size:1e30px 1e30px",
        "background-size:1e30% 1e30%",
        "background-size:1e30px;background-repeat:round",
        "background-size:1e30px;background-repeat:space",
        "background-size:1e30px;background-position:1e30px -1e30px",
        "background-size:1px;background-position:1e308% 1e308%",
        "background-position:1e38px 1e38px;background-size:10px",
        "background-size:10px;background-position:-1e38px -1e38px",
        // Sizes against an empty area.
        "width:0;height:0;background-size:10px;background-repeat:space",
        "width:0;height:0;background-size:10px;background-repeat:round",
        "padding:0;background-origin:content-box;background-size:50%;background-repeat:round",
        // Large boxes with tiny conic and repeating tiles.
        "background-image:conic-gradient(red,blue);background-size:1px 1px;width:100000px;height:100000px",
        "background-image:repeating-radial-gradient(red,blue 1px);background-size:3px;border-radius:1e9px",
        "background-image:conic-gradient(red,blue);background-size:7px 3px;background-repeat:round;border:50px solid transparent;background-clip:content-box;border-radius:30px",
    ] {
        let _ = render(&page(style), 160, 90);
        let html = format!(
            "<!DOCTYPE html><style>div{{background-image:{R};{style}}}</style><div style=\"width:2000px;height:2000px\"></div>"
        );
        let _ = render(&html, 160, 90);
    }
    // 16 layers each with tiny tiles.
    let layers = vec![R; 16].join(",");
    let _ = frame(&format!(
        "background-image:{layers};background-size:1px;background-repeat:round"
    ));
}
