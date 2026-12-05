//! End to end: `linear-gradient()` backgrounds through parse, layout and paint.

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

/// Whether every channel of `a` is within `tol` of `b`.
fn near(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (i32::from(*x) - i32::from(y)).abs() <= tol)
}

/// A 100x40 box at (20, 20) with `style`; the page is white.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         div{{box-sizing:border-box;position:relative;left:20px;top:20px;width:100px;\
         height:40px;{style}}}</style><div></div>"
    )
}

fn assert_near(f: &Frame, x: u32, y: u32, want: [u8; 4], tol: i32) {
    let got = px(f, x, y);
    assert!(near(got, want, tol), "({x}, {y}) is {got:?}, want {want:?}");
}

#[test]
fn default_direction_runs_top_to_bottom() {
    let f = render(&page("background:linear-gradient(red,blue)"), 160, 90);
    // 40 px tall: pixel row y covers 5 + 2.5 * ... of the line; the top row is almost red,
    // the bottom row almost blue, the middle the purple in between.
    assert_near(&f, 70, 20, [251, 0, 4, 255], 4);
    assert_near(&f, 70, 59, [4, 0, 251, 255], 4);
    assert_near(&f, 70, 39, [128, 0, 127, 255], 8);
    // Constant along a row, outside the box nothing is painted.
    assert_eq!(px(&f, 21, 30), px(&f, 118, 30));
    assert_eq!(px(&f, 70, 19), WHITE);
    assert_eq!(px(&f, 70, 60), WHITE);
    assert_eq!(px(&f, 19, 30), WHITE);
    assert_eq!(px(&f, 120, 30), WHITE);
}

#[test]
fn to_right_and_to_left() {
    let f = render(
        &page("background:linear-gradient(to right,red,blue)"),
        160,
        90,
    );
    assert_near(&f, 20, 40, [253, 0, 2, 255], 4);
    assert_near(&f, 119, 40, [2, 0, 253, 255], 4);
    assert_near(&f, 70, 40, [128, 0, 127, 255], 6);
    assert_eq!(px(&f, 70, 22), px(&f, 70, 58), "constant down a column");
    let f = render(
        &page("background-image:linear-gradient(to left,red,blue)"),
        160,
        90,
    );
    assert_near(&f, 20, 40, [2, 0, 253, 255], 4);
    assert_near(&f, 119, 40, [253, 0, 2, 255], 4);
    let f = render(
        &page("background-image:linear-gradient(to top,red,blue)"),
        160,
        90,
    );
    assert_near(&f, 70, 59, [251, 0, 4, 255], 4);
    assert_near(&f, 70, 20, [4, 0, 251, 255], 4);
}

#[test]
fn angles_rotate_the_line() {
    // 90deg is `to right`; 270deg is `to left`; the turn units agree.
    let a = render(&page("background:linear-gradient(90deg,red,blue)"), 160, 90);
    let b = render(
        &page("background:linear-gradient(0.25turn,red,blue)"),
        160,
        90,
    );
    assert_eq!(a.rgba, b.rgba);
    // 45deg runs towards the top right: the bottom-left corner is the start, the top-right the
    // end, and the other two corners lie on the 50% line.
    let f = render(&page("background:linear-gradient(45deg,red,blue)"), 160, 90);
    assert_near(&f, 20, 59, [250, 0, 5, 255], 8);
    assert_near(&f, 119, 20, [5, 0, 250, 255], 8);
    // The other two corners lie on the 50% line only for a square; here (100x40) the line is
    // longer, so the top-left corner is before the middle and the bottom-right after it.
    assert!(px(&f, 20, 20)[0] > px(&f, 119, 59)[0]);
    // Colour is constant along lines perpendicular to the gradient line (the 45 degree
    // diagonals of the page).
    assert_near(&f, 80, 50, px(&f, 70, 40), 6);
}

#[test]
fn to_corner_uses_magic_corners() {
    // `to top right`: the top-left and bottom-right corners are on the 50% line, the bottom-left
    // is the start, the top-right the end.
    let f = render(
        &page("background:linear-gradient(to top right,red,blue)"),
        160,
        90,
    );
    assert_near(&f, 20, 59, [250, 0, 5, 255], 10);
    assert_near(&f, 119, 20, [5, 0, 250, 255], 10);
    assert_near(&f, 21, 21, [128, 0, 127, 255], 14);
    assert_near(&f, 118, 58, [128, 0, 127, 255], 14);
    // `to bottom left`: the opposite corners.
    let f = render(
        &page("background:linear-gradient(to bottom left,red,blue)"),
        160,
        90,
    );
    assert_near(&f, 119, 20, [250, 0, 5, 255], 10);
    assert_near(&f, 20, 59, [5, 0, 250, 255], 10);
    assert_near(&f, 21, 21, [128, 0, 127, 255], 14);
}

#[test]
fn stop_positions_and_hard_stops() {
    let f = render(
        &page("background:linear-gradient(to right,red 0,red 50%,blue 50%,blue 100%)"),
        160,
        90,
    );
    assert_eq!(px(&f, 30, 40), RED);
    assert_eq!(px(&f, 68, 40), RED);
    assert_eq!(px(&f, 72, 40), BLUE);
    assert_eq!(px(&f, 110, 40), BLUE);
    // Two positions make a hard-edged band: red up to 30px, blue from 60px, the lime band in
    // between via the two positions of the middle stop.
    let f = render(
        &page("background:linear-gradient(to right,red 30px,lime 30px 60px,blue 60px)"),
        160,
        90,
    );
    assert_eq!(px(&f, 25, 40), RED, "before the first stop: its colour");
    assert_eq!(px(&f, 65, 40), [0, 255, 0, 255]);
    assert_eq!(px(&f, 100, 40), BLUE, "after the last stop: its colour");
    // Stops that go backwards are raised to the previous position (a hard edge, no blend).
    let f = render(
        &page("background:linear-gradient(to right,red 60%,blue 20%)"),
        160,
        90,
    );
    assert_eq!(px(&f, 70, 40), RED);
    assert_eq!(px(&f, 90, 40), BLUE);
}

#[test]
fn unpositioned_stops_are_spread_evenly() {
    let f = render(
        &page("background:linear-gradient(to right,red,#00ff00,blue)"),
        160,
        90,
    );
    assert_near(&f, 70, 40, [0, 255, 0, 255], 12);
    assert_near(&f, 20, 40, [253, 2, 0, 255], 6);
}

#[test]
fn transition_hint_moves_the_midpoint() {
    let f = render(
        &page("background:linear-gradient(to right,#000,10%,#fff)"),
        160,
        90,
    );
    // The mid colour is reached at 10%, so the box is mostly light.
    assert_near(&f, 30, 40, [128, 128, 128, 255], 10);
    assert!(px(&f, 70, 40)[0] > 190);
}

#[test]
fn alpha_interpolates_premultiplied() {
    // transparent -> blue over white: with premultiplied interpolation the colour at the
    // middle is half-blue over white (128, 128, 255), not a grey-blue mix.
    let f = render(
        &page("background:linear-gradient(to right,transparent,blue)"),
        160,
        90,
    );
    assert_near(&f, 70, 40, [127, 127, 255, 255], 6);
    assert_near(&f, 20, 40, WHITE, 3);
    assert_near(&f, 119, 40, BLUE, 3);
}

#[test]
fn paints_over_the_background_colour_and_layers_stack() {
    let f = render(
        &page("background:linear-gradient(to right,rgba(255,0,0,0),#f00) , #00f"),
        160,
        90,
    );
    // Left edge: still the blue background colour; right edge: the red gradient.
    assert_near(&f, 20, 40, [0, 0, 253, 255], 6);
    assert_near(&f, 119, 40, [253, 0, 2, 255], 6);
    // The first layer is on top of the second.
    let f = render(
        &page("background-image:linear-gradient(red,red),linear-gradient(blue,blue)"),
        160,
        90,
    );
    assert_eq!(px(&f, 70, 40), RED);
}

#[test]
fn clipped_to_the_border_box_and_rounded_corners() {
    // A rounded box: the corner pixel stays white, the middle is the gradient.
    let f = render(
        &page("background:linear-gradient(red,blue);border-radius:20px"),
        160,
        90,
    );
    assert_eq!(px(&f, 20, 20), WHITE);
    assert_eq!(px(&f, 119, 59), WHITE);
    assert!(px(&f, 70, 40)[0] > 0);
    assert_ne!(px(&f, 70, 40), WHITE);
}

#[test]
fn sized_to_the_padding_box_and_repeated_under_a_translucent_border() {
    // 100x40 border box with 10px translucent borders: the padding box is 80x20 at (30, 30).
    // The image (red at its top, blue at its bottom) repeats into the border area, so the border
    // strip above the box shows the bottom of the previous tile (blue, tinted by the border).
    let f = render(
        &page("background:linear-gradient(red,blue);border:10px solid rgba(255,255,255,0.5)"),
        160,
        90,
    );
    // Padding box: red at its top row, blue at its bottom row.
    assert_near(&f, 70, 30, [251, 0, 4, 255], 6);
    assert_near(&f, 70, 49, [4, 0, 251, 255], 6);
    // Border above (last row): the repeated tile's bottom (blue) under half-white.
    assert_near(&f, 70, 29, [130, 130, 253, 255], 10);
    // Border below (first row): the next tile's top (red) under half-white.
    assert_near(&f, 70, 50, [253, 130, 130, 255], 10);
}

#[test]
fn invalid_gradients_paint_nothing() {
    for bad in [
        "linear-gradient(red)",
        "repeating-linear-gradient(red,blue)",
        "radial-gradient(red,blue)",
        "url(x.png)",
    ] {
        let f = render(&page(&format!("background-image:{bad}")), 160, 90);
        assert_eq!(px(&f, 70, 40), WHITE, "{bad}");
    }
    // The shorthand tolerates url() but paints no image; its colour still applies.
    let f = render(&page("background:url(x.png) #00f"), 160, 90);
    assert_eq!(px(&f, 70, 40), BLUE);
}

#[test]
fn scaled_output_keeps_the_gradient() {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 320,
            height: 180,
            scale_factor: 2.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        &page("background:linear-gradient(to right,red,blue)"),
        Url::parse("https://example.test/").unwrap(),
    );
    let f = view.render();
    assert_near(&f, 41, 80, [253, 0, 2, 255], 6);
    assert_near(&f, 238, 80, [2, 0, 253, 255], 6);
}

#[test]
fn hostile_values_do_not_panic() {
    for style in [
        "background:linear-gradient(1e308deg,red 1e38px,blue -1e38px)",
        "background:linear-gradient(1e38turn,red,blue 3e38in)",
        "background:linear-gradient(red -1e308%,blue 1e308%)",
        "background:linear-gradient(red,1e38px,blue)",
        "background:linear-gradient(to top left,red,blue);width:0;height:0",
        "background:linear-gradient(red,blue);border:30px solid transparent;width:0;height:0",
        "background:linear-gradient(red,blue);border:80px dashed rgba(0,0,0,.3);width:1px;height:1px",
    ] {
        let _ = render(&page(style), 160, 90);
    }
}
