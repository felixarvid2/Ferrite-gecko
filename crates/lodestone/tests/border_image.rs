//! End to end: `border-image` with gradient sources (CSS Backgrounds 3 §6) through parse, layout
//! and paint. Gradients with hard stops make every slice checkable by its colour.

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
const LIME: [u8; 4] = [0, 255, 0, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];

/// Left half red, right half blue.
const LR: &str = "linear-gradient(to right, red 50%, blue 50%)";
/// Top half red, bottom half blue.
const TB: &str = "linear-gradient(to bottom, red 50%, blue 50%)";

/// A 100x60 box at (20, 20) on a white page of 200x120 with `style`.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         div{{box-sizing:border-box;position:absolute;left:20px;top:20px;width:100px;\
         height:60px;{style}}}</style><div></div>"
    )
}

fn frame(style: &str) -> Frame {
    render(&page(style), 200, 120)
}

fn at(f: &Frame, x: u32, y: u32, want: [u8; 4]) {
    let got = px(f, x, y);
    assert_eq!(got, want, "({x}, {y}) is {got:?}, want {want:?}");
}

#[test]
fn identity_slices_show_the_gradient_in_the_ring_only() {
    // Slices as wide as the border: every part keeps its size, so the ring is the gradient.
    let f = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 / 20px"
    ));
    // Corners and edges: left of the image's centre (abs x 70) red, right of it blue.
    at(&f, 25, 25, RED);
    at(&f, 60, 25, RED);
    at(&f, 80, 25, BLUE);
    at(&f, 115, 25, BLUE);
    at(&f, 25, 50, RED);
    at(&f, 115, 50, BLUE);
    at(&f, 60, 75, RED);
    at(&f, 100, 75, BLUE);
    // The border style (green) is not painted, and without `fill` neither is the middle.
    at(&f, 70, 50, WHITE);
    at(&f, 50, 50, WHITE);
    // Nothing outside the border box.
    at(&f, 15, 50, WHITE);
    at(&f, 125, 50, WHITE);
}

#[test]
fn border_widths_still_lay_out_without_a_source() {
    let f = frame("border:20px solid green;border-image:none");
    at(&f, 25, 50, [0, 128, 0, 255]);
    let f = frame(&format!(
        "border:20px solid green;border-image-source:{LR};border-image-slice:20"
    ));
    at(&f, 25, 50, RED);
}

#[test]
fn stretch_scales_the_slices() {
    // Slice 10, width 20: corners double, the top edge (image x 10..90) is squeezed from 80 to
    // 60 px, so the colour change at image x 50 moves to 20 + 20 + 40 * 0.75 = abs x 70.
    let f = frame(&format!(
        "border:20px solid green;border-image:{LR} 10 / 20px"
    ));
    at(&f, 25, 25, RED);
    at(&f, 115, 25, BLUE);
    at(&f, 45, 25, RED);
    at(&f, 68, 25, RED);
    at(&f, 72, 25, BLUE);
    at(&f, 95, 25, BLUE);
    // Left and right edges are one colour each.
    at(&f, 25, 50, RED);
    at(&f, 115, 50, BLUE);
}

#[test]
fn vertical_stretch_follows_the_slices() {
    // Slice 10 of 60: the left edge is image y 10..50 squeezed onto 20 px.. 60: the change at
    // image y 30 maps to the middle of the edge.
    let f = frame(&format!(
        "border:20px solid green;border-image:{TB} 10 / 20px"
    ));
    at(&f, 25, 25, RED);
    at(&f, 25, 75, BLUE);
    at(&f, 25, 45, RED);
    at(&f, 25, 55, BLUE);
}

#[test]
fn fill_paints_the_middle_slice() {
    let no_fill = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 / 20px"
    ));
    at(&no_fill, 50, 50, WHITE);
    let fill = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 fill / 20px"
    ));
    // Identity middle: the same split at abs x 70.
    at(&fill, 50, 50, RED);
    at(&fill, 90, 50, BLUE);
    // `fill` may come first.
    let fill = frame(&format!(
        "border:20px solid green;border-image:{LR} fill 20 / 20px"
    ));
    at(&fill, 50, 50, RED);
    at(&fill, 90, 50, BLUE);
    // The middle is stretched to fit the area inside the widths.
    let f = frame(&format!(
        "border:10px solid green;border-image:{LR} 30 fill / 30px"
    ));
    // Widths 30 + 30 leave 40 x 0: no middle; the corners and edges cover the box.
    at(&f, 60, 50, RED);
}

#[test]
fn outset_paints_outside_the_border_box() {
    let f = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 / 20px / 10px"
    ));
    // The area is the border box grown by 10: abs x 10..130, y 10..90; the ring is 20 wide.
    at(&f, 12, 50, RED);
    at(&f, 127, 50, BLUE);
    at(&f, 60, 12, RED);
    at(&f, 60, 87, RED);
    // Further out nothing; the border box edge area (abs x 35.. is inside the ring's 10..30?) is
    // empty background again.
    at(&f, 8, 50, WHITE);
    at(&f, 132, 50, WHITE);
    at(&f, 60, 50, WHITE);
    at(&f, 33, 50, WHITE);
    // The numbers are multiples of the border width: 0.5 * 20 = 10 as well.
    let g = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 / 20px / 0.5"
    ));
    assert_eq!(f.rgba, g.rgba);
}

#[test]
fn width_percentages_numbers_and_auto() {
    // 10% of the 100 px wide area (and of its 60 px height) on the sides.
    let f = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 / 10% 10px"
    ));
    // Top: 6 px, left: 10 px.
    at(&f, 60, 24, RED);
    at(&f, 60, 27, WHITE);
    at(&f, 24, 50, RED);
    at(&f, 31, 50, WHITE);
    // `auto` is the border width of a gradient (no intrinsic size): 20 px.
    let a = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 / auto"
    ));
    let b = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 / 20px"
    ));
    assert_eq!(a.rgba, b.rgba);
    // A number multiplies the border width.
    let c = frame(&format!("border:10px solid green;border-image:{LR} 20 / 2"));
    let d = frame(&format!(
        "border:10px solid green;border-image:{LR} 20 / 20px"
    ));
    assert_eq!(c.rgba, d.rgba);
}

#[test]
fn widths_that_do_not_fit_are_scaled_down_together() {
    // 80 px wide sides on a 100 x 60 box: f = min(100 / 160, 60 / 160) = 0.375, so every side
    // is 30 px, the vertical ones fill the box and the whole box is covered.
    let f = frame(&format!(
        "border:10px solid green;border-image:{LR} 25% / 80px"
    ));
    for (x, y) in [
        (22, 22),
        (70, 22),
        (118, 22),
        (22, 50),
        (70, 50),
        (118, 78),
        (70, 78),
    ] {
        assert_ne!(px(&f, x, y), WHITE, "({x}, {y})");
    }
    // Corners are 30 x 30: abs x 20..50. At y = 25 the corner is the image's left quarter (red).
    at(&f, 25, 25, RED);
    at(&f, 115, 25, BLUE);
}

/// The top edge of a box whose left and right slices leave 34 px (image x 33..67) of the
/// gradient: red x 33..50, blue 50..67. The edge is 60 px wide at abs x 40..100, 10 px high.
fn top_edge(repeat: &str) -> Frame {
    frame(&format!(
        "border:10px solid green;border-image:{LR} 10 33 10 33 / 10px 20px {repeat}"
    ))
}

#[test]
fn repeat_tiles_are_centred_and_clipped() {
    let f = top_edge("repeat");
    // Tiles of 34 px, one centred at abs x 70: [53, 87] red 53..70, blue 70..87; the next tiles
    // end at 53 (blue 36..53 visible from 40) and start at 87 (red 87..104, to 100).
    at(&f, 45, 22, BLUE);
    at(&f, 60, 22, RED);
    at(&f, 80, 22, BLUE);
    at(&f, 95, 22, RED);
}

#[test]
fn round_rescales_to_a_whole_number_of_tiles() {
    let f = top_edge("round");
    // 60 / 34 rounds to 2 tiles of 30 px: red 40..55, blue 55..70, red 70..85, blue 85..100.
    at(&f, 45, 22, RED);
    at(&f, 62, 22, BLUE);
    at(&f, 77, 22, RED);
    at(&f, 95, 22, BLUE);
}

#[test]
fn space_distributes_the_gap_around_whole_tiles() {
    let f = top_edge("space");
    // One tile of 34 px fits: 13 px gaps on both sides, the tile at 53..87.
    at(&f, 45, 22, WHITE);
    at(&f, 60, 22, RED);
    at(&f, 80, 22, BLUE);
    at(&f, 95, 22, WHITE);
}

#[test]
fn stretch_is_the_default_and_axes_are_independent() {
    let f = top_edge("stretch");
    // The 34 px of the image stretch to 60: the change at image x 50 maps to abs x 70.
    at(&f, 45, 22, RED);
    at(&f, 66, 22, RED);
    at(&f, 75, 22, BLUE);
    at(&f, 95, 22, BLUE);
    // `space` horizontally but `stretch` vertically: the left edge (image y 10..50 of TB) is
    // stretched.
    let g = frame(&format!(
        "border:10px solid green;border-image:{TB} 10 / 10px stretch space"
    ));
    at(&g, 25, 30, RED);
    at(&g, 25, 70, BLUE);
}

#[test]
fn space_draws_nothing_when_no_tile_fits() {
    // The edge is 60 px wide, tiles would be 98 px.
    let f = frame(&format!(
        "border:10px solid green;border-image:{LR} 1 / 10px space"
    ));
    at(&f, 70, 22, WHITE);
    // The corners are still drawn.
    at(&f, 22, 22, RED);
    at(&f, 118, 22, BLUE);
}

#[test]
fn repeat_applies_to_the_middle_and_left_edges_with_fill() {
    // Image 100 x 60, slice 20: middle source 60 x 20. Widths 10: the tile scale is 0.5 on both
    // axes, so tiles are 30 x 10 inside the 80 x 40 middle.
    let f = frame(&format!(
        "border:10px solid green;border-image:{LR} 20 fill / 10px repeat"
    ));
    // The middle shows red / blue in 15 px halves of each tile; sample two tiles.
    let colours: Vec<[u8; 4]> = (30..120).step_by(1).map(|x| px(&f, x, 50)).collect();
    let changes = colours.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(changes >= 4, "{changes} colour changes along the middle");
}

#[test]
fn border_radius_does_not_clip_the_border_image() {
    let f = frame(&format!(
        "border:20px solid green;border-radius:40px;background:lime;\
         border-image:{LR} 20 / 20px"
    ));
    // The corner pixel is outside the rounded border box: the background does not reach it but
    // the border image does.
    at(&f, 21, 21, RED);
    at(&f, 118, 78, BLUE);
    // The background still follows the radius: inside the ring it is visible only where the
    // ring does not cover (the middle).
    at(&f, 70, 50, LIME);
}

#[test]
fn box_shadow_and_background_still_use_the_radius() {
    let f = frame(&format!(
        "border:20px solid green;border-radius:40px;background:lime;\
         box-shadow:0 0 0 6px #00f;border-image:{LR} 20 / 20px"
    ));
    // The shadow hugs the rounded corner: at the box corner pixel it is not painted (the
    // border image is), and outside the straight edge it is.
    at(&f, 70, 17, BLUE);
}

#[test]
fn conic_gradient_source() {
    let g = "conic-gradient(red 0 25%, blue 0 50%, lime 0 75%, yellow 0)";
    let f = frame(&format!(
        "border:20px solid green;border-image:{g} 20 / 20px"
    ));
    at(&f, 115, 25, RED);
    at(&f, 115, 75, BLUE);
    at(&f, 25, 75, LIME);
    at(&f, 25, 25, YELLOW);
    // Stretched slices keep the quadrants.
    let f = frame(&format!(
        "border:20px solid green;border-image:{g} 10 / 20px"
    ));
    at(&f, 115, 25, RED);
    at(&f, 25, 75, LIME);
}

#[test]
fn radial_and_repeating_sources() {
    let g = "radial-gradient(circle closest-side, red 0 50%, blue 50%)";
    let f = frame(&format!(
        "border:20px solid green;border-image:{g} 20 fill / 20px"
    ));
    at(&f, 70, 50, RED);
    at(&f, 25, 25, BLUE);
    // A repeating gradient: 20 px stripes across the 100 px area, red first.
    let g = "repeating-linear-gradient(to right, red 0 20px, blue 20px 40px)";
    let f = frame(&format!(
        "border:20px solid green;border-image:{g} 20 / 20px"
    ));
    at(&f, 30, 25, RED);
    at(&f, 50, 25, BLUE);
    at(&f, 70, 25, RED);
    at(&f, 90, 25, BLUE);
}

#[test]
fn opacity_applies_to_the_border_image() {
    let f = frame(&format!(
        "border:20px solid green;border-image:{LR} 20 / 20px;opacity:0.5"
    ));
    let p = px(&f, 25, 25);
    assert!(
        p[0] > 240 && p[1] > 100 && p[1] < 150 && p[2] > 100 && p[2] < 150,
        "{p:?}"
    );
}

#[test]
fn invalid_source_keeps_the_border_style() {
    // `url()` is invalid, so the green border stays.
    let f = frame("border:20px solid #0f0;border-image:url(a.png) 20");
    at(&f, 25, 50, LIME);
    let f = frame("border:20px solid #0f0;border-image-source:url(a.png)");
    at(&f, 25, 50, LIME);
    // The `border` shorthand after `border-image` resets it.
    let f = frame(&format!(
        "border-image:{LR} 20 / 20px;border:20px solid #0f0"
    ));
    at(&f, 25, 50, LIME);
}

#[test]
fn the_image_is_not_inherited() {
    let html = format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         div{{box-sizing:border-box;position:absolute;left:20px;top:20px;width:100px;height:80px;\
         border:20px solid #0f0;border-image:{LR} 20 / 20px}}\
         p{{box-sizing:border-box;margin:0;width:60px;height:40px;border:10px solid #00f}}</style>\
         <div><p></p></div>"
    );
    let f = render(&html, 200, 120);
    // The child keeps its own blue border: it does not inherit the image.
    at(&f, 50, 45, BLUE);
}

#[test]
fn hostile_inputs_finish() {
    let g = "linear-gradient(red, blue)";
    for style in [
        // Tiny slices on a huge box with every repeat mode.
        "width:100000px;height:100000px;border:10px solid red;border-image:{g} 1 fill / 1px / 0 repeat",
        "width:100000px;height:100000px;border:10px solid red;border-image:{g} 1 fill / 1px round",
        "width:100000px;height:100000px;border:10px solid red;border-image:{g} 1 fill / 1px space",
        "width:100000px;height:100000px;border:10px solid red;border-image:conic-gradient(red,blue) 1 fill / 1px repeat",
        "border:10px solid red;border-image:{g} 0 / 1e9px / 1e9px repeat",
        "border:10px solid red;border-image:{g} 1e9 fill / 1e9% 1e9 / 1e38px round",
        "border:10px solid red;border-image:{g} 0 fill / 0 / 0 round space",
        "border:1e9px solid red;border-image:{g} 50% fill / 1e9 / 3 repeat",
        "width:0;height:0;border:0 solid red;border-image:{g} 10 fill / 10px / 10px space",
        "border:10px solid red;border-image:conic-gradient(red,blue) 50% fill / auto / 1e7px round",
        "border:10px solid red;border-image:{g} 0.001 fill / 0.001px / 0 repeat",
        "border:10px solid red;border-image:{g} 1 fill / calc(1px + 1%) / calc(1e30px) repeat",
        "transform:rotate(30deg) scale(1e6);border:10px solid red;border-image:{g} 1 fill / 1px repeat",
    ] {
        let style = style.replace("{g}", g);
        let _ = render(&page(&style), 200, 120);
    }
}
