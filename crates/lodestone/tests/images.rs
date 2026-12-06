//! End to end: `<img>` through loading (`data:` and `file:`; `http:` is not loaded), decoding,
//! replaced layout and painting. Pixel colours of solid images are exact where the image is not
//! scaled or the pixel is far from an edge of the scaled image.

use std::path::PathBuf;

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn view_with(config: EngineConfig, w: u32, h: u32) -> (Engine, View) {
    let engine = Engine::new(config);
    let view = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    (engine, view)
}

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 128, 0, 255];

fn near(a: [u8; 4], b: [u8; 4], tol: i32) -> bool {
    a.iter()
        .zip(b)
        .all(|(x, y)| (i32::from(*x) - i32::from(y)).abs() <= tol)
}

fn assert_px(f: &Frame, x: u32, y: u32, want: [u8; 4]) {
    let got = px(f, x, y);
    assert!(near(got, want, 2), "({x}, {y}) is {got:?}, want {want:?}");
}

/// An RGBA PNG of `w` x `h` where `color(x, y)` gives each pixel.
fn png(w: u32, h: u32, color: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let mut data = Vec::new();
        for y in 0..h {
            for x in 0..w {
                data.extend_from_slice(&color(x, y));
            }
        }
        writer.write_image_data(&data).unwrap();
    }
    out
}

fn solid(w: u32, h: u32, c: [u8; 4]) -> Vec<u8> {
    png(w, h, move |_, _| c)
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                s.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

fn data_url(png: &[u8]) -> String {
    format!("data:image/png;base64,{}", base64(png))
}

const RESET: &str = "<!DOCTYPE html><style>body{margin:0;background:#fff}</style>";

fn render_html(body: &str, w: u32, h: u32) -> (View, Frame) {
    let (_engine, mut view) = view_with(EngineConfig::default(), w, h);
    view.load_html(
        &format!("{RESET}{body}"),
        Url::parse("https://example.test/").unwrap(),
    );
    let f = view.render();
    (view, f)
}

#[test]
fn data_png_draws_its_colours_at_natural_size() {
    // 4 x 30: taller than the line's strut, so the image fills the line from the top and sits
    // on its baseline at the bottom.
    let img = png(4, 30, |x, _| if x < 2 { RED } else { BLUE });
    let (view, f) = render_html(&format!("<img src=\"{}\">", data_url(&img)), 40, 40);
    assert_px(&f, 0, 0, RED);
    assert_px(&f, 1, 29, RED);
    assert_px(&f, 2, 0, BLUE);
    assert_px(&f, 3, 29, BLUE);
    assert_px(&f, 4, 0, WHITE);
    assert_px(&f, 0, 35, WHITE);
    let s = view.image_stats();
    assert_eq!(
        (s.elements, s.urls, s.decoded, s.failed, s.decoded_bytes),
        (1, 1, 1, 0, 4 * 30 * 4)
    );
}

#[test]
fn attributes_scale_the_image_with_the_presentational_hints() {
    // Four quadrants, scaled from 2x2 to 40x40.
    let img = png(2, 2, |x, y| match (x, y) {
        (0, 0) => RED,
        (1, 0) => BLUE,
        (0, 1) => GREEN,
        _ => [255, 255, 0, 255],
    });
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{}\" width=\"40\" height=\"40\" style=\"display:block\">",
            data_url(&img)
        ),
        60,
        60,
    );
    assert_px(&f, 2, 2, RED);
    assert_px(&f, 37, 2, BLUE);
    assert_px(&f, 2, 37, GREEN);
    assert_px(&f, 37, 37, [255, 255, 0, 255]);
    // Bilinear filtering blends across the boundary: the pixels next to the middle are neither.
    let mid = px(&f, 19, 2);
    assert!(mid[0] > 20 && mid[2] > 20 && mid[0] < 250, "{mid:?}");
    assert_px(&f, 41, 10, WHITE);
    assert_px(&f, 10, 41, WHITE);
}

#[test]
fn css_size_wins_over_the_attributes() {
    let img = solid(2, 2, RED);
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{}\" width=\"40\" height=\"40\" style=\"display:block;width:10px;height:6px\">",
            data_url(&img)
        ),
        60,
        60,
    );
    assert_px(&f, 5, 3, RED);
    assert_px(&f, 12, 3, WHITE);
    assert_px(&f, 5, 8, WHITE);
}

#[test]
fn rounded_overflow_hidden_box_clips_the_image() {
    let img = solid(40, 40, RED);
    let (_v, f) = render_html(
        &format!(
            "<div style=\"width:40px;height:40px;border-radius:20px;overflow:hidden\">\
             <img src=\"{}\" style=\"display:block\"></div>",
            data_url(&img)
        ),
        60,
        60,
    );
    assert_px(&f, 20, 20, RED);
    assert_px(&f, 20, 1, RED);
    // The corners are clipped away.
    assert_px(&f, 1, 1, WHITE);
    assert_px(&f, 38, 38, WHITE);
}

#[test]
fn border_radius_on_the_image_rounds_it() {
    let img = solid(40, 40, BLUE);
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{}\" style=\"display:block;border-radius:20px\">",
            data_url(&img)
        ),
        60,
        60,
    );
    assert_px(&f, 20, 20, BLUE);
    assert_px(&f, 1, 1, WHITE);
    assert_px(&f, 38, 1, WHITE);
}

#[test]
fn display_block_images_stack_without_a_baseline_gap() {
    let img = solid(10, 10, RED);
    let src = data_url(&img);
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{src}\" style=\"display:block\"><img src=\"{src}\" style=\"display:block\">"
        ),
        30,
        30,
    );
    // Back to back: rows 0..20 are all red, row 20 is the page.
    assert_px(&f, 5, 9, RED);
    assert_px(&f, 5, 10, RED);
    assert_px(&f, 5, 19, RED);
    assert_px(&f, 5, 20, WHITE);
    assert_px(&f, 12, 5, WHITE);
}

#[test]
fn inline_images_flow_side_by_side() {
    let red = data_url(&solid(10, 30, RED));
    let blue = data_url(&solid(10, 30, BLUE));
    let (_v, f) = render_html(&format!("<img src=\"{red}\"><img src=\"{blue}\">"), 40, 40);
    assert_px(&f, 5, 2, RED);
    assert_px(&f, 15, 2, BLUE);
    assert_px(&f, 25, 2, WHITE);
}

#[test]
fn opacity_and_transform_apply_to_the_image() {
    let img = solid(20, 20, RED);
    let src = data_url(&img);
    let (_v, f) = render_html(
        &format!("<img src=\"{src}\" style=\"display:block;opacity:0.5\">"),
        60,
        60,
    );
    assert!(
        near(px(&f, 10, 10), [255, 128, 128, 255], 3),
        "{:?}",
        px(&f, 10, 10)
    );
    let (_v, f) = render_html(
        &format!("<img src=\"{src}\" style=\"display:block;transform:translate(30px,0)\">"),
        60,
        60,
    );
    assert_px(&f, 10, 10, WHITE);
    assert_px(&f, 40, 10, RED);
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{src}\" style=\"display:block;transform:scale(2);transform-origin:0 0\">"
        ),
        60,
        60,
    );
    assert_px(&f, 35, 35, RED);
    assert_px(&f, 45, 10, WHITE);
}

#[test]
fn transparent_pixels_show_the_background() {
    let img = png(2, 1, |x, _| if x == 0 { [0, 0, 0, 0] } else { RED });
    let (_v, f) = render_html(
        &format!(
            "<body style=\"background:#00f\"><img src=\"{}\" style=\"display:block\">",
            data_url(&img)
        ),
        20,
        20,
    );
    assert_px(&f, 0, 0, BLUE);
    assert_px(&f, 1, 0, RED);
}

#[test]
fn broken_image_paints_nothing_and_keeps_its_size() {
    let (v, f) = render_html(
        "<img src=\"data:image/png;base64,AAAA\" alt=\"logo\" width=\"30\" height=\"20\" \
         style=\"display:block\"><div style=\"height:5px;background:#f00\"></div>",
        60,
        60,
    );
    assert_px(&f, 5, 5, WHITE);
    assert_px(&f, 29, 19, WHITE);
    // The red bar starts under the 20 px the image keeps.
    assert_px(&f, 5, 21, RED);
    assert_px(&f, 5, 19, WHITE);
    assert_eq!(v.image_stats().failed, 1);
    // Without a size it takes no room at all.
    let (_v, f) = render_html(
        "<img src=\"nope.png\" style=\"display:block\"><div style=\"height:5px;background:#f00\"></div>",
        60,
        60,
    );
    assert_px(&f, 5, 0, RED);
}

#[test]
fn img_without_src_or_with_garbage_is_broken_not_fatal() {
    let (v, f) = render_html(
        "<img width=\"4\" height=\"4\" style=\"display:block\"><img src=\"  \"><img src=\"data:text/plain,hello\" width=\"4\" height=\"4\">x",
        30,
        30,
    );
    assert_px(&f, 1, 1, WHITE);
    // The empty `src` is not looked up; the attribute-less img is not an element with a `src`.
    assert_eq!(v.image_stats().elements, 2);
}

#[test]
fn the_same_url_decodes_once() {
    let src = data_url(&solid(8, 30, RED));
    let (v, f) = render_html(
        &format!("<img src=\"{src}\"><img src=\"{src}\"><img src=\"{src}#frag\">"),
        60,
        40,
    );
    assert_px(&f, 4, 2, RED);
    assert_px(&f, 12, 2, RED);
    assert_px(&f, 20, 2, RED);
    let s = v.image_stats();
    assert_eq!((s.elements, s.urls, s.decoded), (3, 1, 1));
    assert_eq!(s.decoded_bytes, 8 * 30 * 4);
}

#[test]
fn http_images_are_not_loaded() {
    let (v, f) = render_html(
        "<img src=\"http://example.test/a.png\" width=\"10\" height=\"10\" style=\"display:block\">\
         <img src=\"https://example.test/b.png\" width=\"10\" height=\"10\" style=\"display:block\">\
         <img src=\"//example.test/c.png\" width=\"10\" height=\"10\" style=\"display:block\">",
        30,
        40,
    );
    assert_px(&f, 5, 5, WHITE);
    assert_px(&f, 5, 15, WHITE);
    let s = v.image_stats();
    assert_eq!((s.elements, s.urls, s.decoded, s.failed), (3, 3, 0, 3));
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lodestone-images-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn file_image_next_to_a_file_document() {
    let dir = temp_dir("file");
    std::fs::write(dir.join("red.png"), solid(6, 6, RED)).unwrap();
    std::fs::write(dir.join("page.html"), format!(
        "{RESET}<img src=\"red.png\" style=\"display:block\"><img src=\"missing.png\" width=\"6\" height=\"6\">"
    ))
    .unwrap();
    let config = EngineConfig {
        allow_file_urls: true,
        ..EngineConfig::default()
    };
    let (_engine, mut view) = view_with(config, 30, 30);
    view.load_url(Url::from_file_path(dir.join("page.html")).unwrap().as_str());
    let f = view.render();
    assert_px(&f, 3, 3, RED);
    assert_px(&f, 8, 3, WHITE);
    let s = view.image_stats();
    assert_eq!((s.elements, s.decoded, s.failed), (2, 1, 1));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn file_images_need_a_file_document_and_enabled_file_access() {
    let dir = temp_dir("gate");
    std::fs::write(dir.join("red.png"), solid(6, 6, RED)).unwrap();
    let file_url = Url::from_file_path(dir.join("red.png")).unwrap();
    let html =
        format!("{RESET}<img src=\"{file_url}\" width=\"6\" height=\"6\" style=\"display:block\">");
    // A web document may not read local files through an image.
    let config = EngineConfig {
        allow_file_urls: true,
        ..EngineConfig::default()
    };
    let (_e, mut view) = view_with(config, 30, 30);
    view.load_html(&html, Url::parse("https://example.test/").unwrap());
    assert_px(&view.render(), 3, 3, WHITE);
    assert_eq!(view.image_stats().decoded, 0);
    // A `file:` base URL does not help when file access is off.
    let (_e, mut view) = view_with(EngineConfig::default(), 30, 30);
    view.load_html(&html, Url::from_file_path(dir.join("page.html")).unwrap());
    assert_px(&view.render(), 3, 3, WHITE);
    assert_eq!(view.image_stats().decoded, 0);
    // With both, it loads.
    let config = EngineConfig {
        allow_file_urls: true,
        ..EngineConfig::default()
    };
    let (_e, mut view) = view_with(config, 30, 30);
    view.load_html(&html, Url::from_file_path(dir.join("page.html")).unwrap());
    assert_px(&view.render(), 3, 3, RED);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_huge_declared_image_is_rejected_without_decoding() {
    // A PNG header (valid CRC) claiming 100000 x 100000 pixels, no data.
    let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = b"IHDR".to_vec();
    chunk.extend_from_slice(&100_000u32.to_be_bytes());
    chunk.extend_from_slice(&100_000u32.to_be_bytes());
    chunk.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut c = 0xFFFF_FFFFu32;
    for &b in &chunk {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    v.extend_from_slice(&13u32.to_be_bytes());
    v.extend_from_slice(&chunk);
    v.extend_from_slice(&(!c).to_be_bytes());
    let (view, f) = render_html(
        &format!(
            "<img src=\"{}\" width=\"10\" height=\"10\" style=\"display:block\">",
            data_url(&v)
        ),
        30,
        30,
    );
    assert_px(&f, 5, 5, WHITE);
    let s = view.image_stats();
    assert_eq!((s.decoded, s.failed, s.decoded_bytes), (0, 1, 0));
}

#[test]
fn resize_keeps_the_images() {
    let src = data_url(&solid(10, 10, RED));
    let (_engine, mut view) = view_with(EngineConfig::default(), 40, 40);
    view.load_html(
        &format!("{RESET}<img src=\"{src}\" style=\"display:block\">"),
        Url::parse("https://example.test/").unwrap(),
    );
    view.resize(ViewConfig {
        width: 80,
        height: 60,
        scale_factor: 1.0,
    });
    assert_px(&view.render(), 5, 5, RED);
}

#[test]
fn flex_and_float_images_get_their_size() {
    let src = data_url(&solid(10, 10, RED));
    let (_v, f) = render_html(
        &format!(
            "<div style=\"display:flex\"><img src=\"{src}\"><img src=\"{src}\" width=\"20\"></div>"
        ),
        60,
        40,
    );
    assert_px(&f, 5, 5, RED);
    assert_px(&f, 15, 5, RED);
    assert_px(&f, 25, 15, RED);
    assert_px(&f, 35, 5, WHITE);
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{src}\" style=\"float:left\"><img src=\"{src}\" style=\"float:left\">"
        ),
        60,
        40,
    );
    assert_px(&f, 5, 5, RED);
    assert_px(&f, 15, 5, RED);
    assert_px(&f, 25, 5, WHITE);
}

// ---- object-fit, object-position, image-rendering ----

const YELLOW: [u8; 4] = [255, 255, 0, 255];
const LIME: [u8; 4] = [0, 255, 0, 255];

/// 20 x 10, four 5 px columns: red, lime, blue, yellow.
fn columns() -> String {
    let img = png(20, 10, |x, _| match x / 5 {
        0 => RED,
        1 => LIME,
        2 => BLUE,
        _ => YELLOW,
    });
    data_url(&img)
}

fn fit_page(style: &str, size: u32) -> Frame {
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{}\" style=\"display:block;width:{size}px;height:{size}px;{style}\">",
            columns()
        ),
        60,
        60,
    );
    f
}

#[test]
fn object_fit_fill_stretches() {
    let f = fit_page("", 40);
    assert_px(&f, 5, 3, RED);
    assert_px(&f, 15, 38, LIME);
    assert_px(&f, 25, 20, BLUE);
    assert_px(&f, 35, 3, YELLOW);
    let f = fit_page("object-fit:fill", 40);
    assert_px(&f, 5, 3, RED);
}

#[test]
fn object_fit_contain_letterboxes_and_centres() {
    // 20 x 10 into 40 x 40: 40 x 20 at y 10..30, columns 10 px wide.
    let f = fit_page("object-fit:contain", 40);
    assert_px(&f, 5, 20, RED);
    assert_px(&f, 15, 12, LIME);
    assert_px(&f, 25, 28, BLUE);
    assert_px(&f, 35, 20, YELLOW);
    assert_px(&f, 5, 5, WHITE);
    assert_px(&f, 35, 35, WHITE);
}

#[test]
fn object_fit_cover_fills_and_clips() {
    // 80 x 40 at x -20..60, columns 20 px wide: the box shows lime then blue.
    let f = fit_page("object-fit:cover", 40);
    assert_px(&f, 5, 5, LIME);
    assert_px(&f, 15, 35, LIME);
    assert_px(&f, 25, 5, BLUE);
    assert_px(&f, 35, 35, BLUE);
    // Nothing is painted outside the box.
    assert_px(&f, 45, 20, WHITE);
    assert_px(&f, 20, 45, WHITE);
}

#[test]
fn object_fit_none_keeps_the_natural_size() {
    // 20 x 10 centred in 40 x 40: x 10..30, y 15..25, columns 5 px wide.
    let f = fit_page("object-fit:none", 40);
    assert_px(&f, 12, 20, RED);
    assert_px(&f, 17, 20, LIME);
    assert_px(&f, 22, 20, BLUE);
    assert_px(&f, 27, 20, YELLOW);
    assert_px(&f, 12, 12, WHITE);
    assert_px(&f, 5, 20, WHITE);
}

#[test]
fn object_fit_none_crops_a_large_image_to_the_box() {
    // 20 x 10 natural in a 10 x 10 box: the middle 10 px (lime and blue columns).
    let f = fit_page("object-fit:none", 10);
    assert_px(&f, 2, 5, LIME);
    assert_px(&f, 7, 5, BLUE);
    assert_px(&f, 12, 5, WHITE);
}

#[test]
fn object_fit_scale_down_is_the_smaller_of_none_and_contain() {
    // Box 40: none (20 x 10) is smaller than contain (40 x 20): natural size.
    let f = fit_page("object-fit:scale-down", 40);
    assert_px(&f, 12, 20, RED);
    assert_px(&f, 27, 20, YELLOW);
    assert_px(&f, 5, 20, WHITE);
    // Box 10: contain (10 x 5, y 2.5..7.5) is smaller.
    let f = fit_page("object-fit:scale-down", 10);
    assert_px(&f, 1, 5, RED);
    assert_px(&f, 3, 5, LIME);
    assert_px(&f, 6, 5, BLUE);
    assert_px(&f, 8, 5, YELLOW);
    assert_px(&f, 5, 0, WHITE);
    assert_px(&f, 5, 9, WHITE);
}

#[test]
fn object_position_keywords_percentages_and_lengths() {
    // object-fit:none, 20 x 10 in 40 x 40.
    let f = fit_page("object-fit:none;object-position:left top", 40);
    assert_px(&f, 2, 2, RED);
    assert_px(&f, 17, 7, YELLOW);
    assert_px(&f, 25, 25, WHITE);
    let f = fit_page("object-fit:none;object-position:right bottom", 40);
    assert_px(&f, 22, 32, RED);
    assert_px(&f, 37, 37, YELLOW);
    assert_px(&f, 5, 5, WHITE);
    // 25% 75%: x = 0.25 * 20 = 5, y = 0.75 * 30 = 22.5.
    let f = fit_page("object-fit:none;object-position:25% 75%", 40);
    assert_px(&f, 7, 25, RED);
    assert_px(&f, 22, 25, YELLOW);
    assert_px(&f, 7, 20, WHITE);
    // Lengths: x 10, y 5 (from the top-left corner).
    let f = fit_page("object-fit:none;object-position:10px 5px", 40);
    assert_px(&f, 12, 7, RED);
    assert_px(&f, 27, 12, YELLOW);
    assert_px(&f, 8, 7, WHITE);
    // Edge offsets: 5px from the right and bottom edges.
    let f = fit_page("object-fit:none;object-position:right 5px bottom 5px", 40);
    assert_px(&f, 17, 27, RED);
    assert_px(&f, 32, 32, YELLOW);
    // Positions move a covering image too: `right` shows its right end.
    let f = fit_page("object-fit:cover;object-position:right", 40);
    assert_px(&f, 5, 5, BLUE);
    assert_px(&f, 35, 35, YELLOW);
}

#[test]
fn invalid_object_fit_and_position_are_ignored() {
    let f = fit_page("object-fit:stretch;object-position:wrong", 40);
    assert_px(&f, 5, 3, RED);
    assert_px(&f, 35, 38, YELLOW);
    let f = fit_page("object-fit:contain;object-position:1px 2px 3px", 40);
    assert_px(&f, 5, 20, RED);
    assert_px(&f, 5, 5, WHITE);
}

#[test]
fn rounded_corners_still_clip_a_fitted_image() {
    let img = data_url(&solid(10, 10, RED));
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{img}\" style=\"display:block;width:40px;height:40px;\
             border-radius:20px;object-fit:cover\">"
        ),
        60,
        60,
    );
    assert_px(&f, 20, 20, RED);
    assert_px(&f, 1, 1, WHITE);
    assert_px(&f, 38, 38, WHITE);
    // `contain` of a wide image: the rounded clip and the letterbox both apply.
    let wide = data_url(&solid(20, 10, BLUE));
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{wide}\" style=\"display:block;width:40px;height:40px;\
             border-radius:20px;object-fit:contain\">"
        ),
        60,
        60,
    );
    assert_px(&f, 20, 20, BLUE);
    assert_px(&f, 20, 5, WHITE);
    assert_px(&f, 0, 11, WHITE);
}

fn quadrants() -> String {
    data_url(&png(2, 2, |x, _| if x == 0 { RED } else { BLUE }))
}

#[test]
fn image_rendering_pixelated_gives_hard_edges() {
    let q = quadrants();
    let page = |style: &str| {
        render_html(
            &format!("<img src=\"{q}\" style=\"display:block;width:40px;height:40px;{style}\">"),
            60,
            60,
        )
        .1
    };
    let smooth = page("");
    let mid = px(&smooth, 19, 5);
    assert!(mid[2] > 20 && mid[0] > 20, "bilinear blends: {mid:?}");
    for style in ["image-rendering:pixelated", "image-rendering:crisp-edges"] {
        let f = page(style);
        for y in [0, 5, 39] {
            assert_px(&f, 19, y, RED);
            assert_px(&f, 20, y, BLUE);
        }
        // Exactly two colours, nothing in between.
        for x in 0..40 {
            let p = px(&f, x, 10);
            assert!(p == RED || p == BLUE, "{x}: {p:?}");
        }
    }
    // `smooth` is the default smoothing; an invalid value changes nothing.
    assert_eq!(page("image-rendering:smooth"), smooth);
    assert_eq!(page("image-rendering:sharp"), smooth);
}

#[test]
fn image_rendering_is_inherited() {
    let q = quadrants();
    let (_v, f) = render_html(
        &format!(
            "<div style=\"image-rendering:pixelated\"><img src=\"{q}\" \
             style=\"display:block;width:40px;height:40px\"></div>"
        ),
        60,
        60,
    );
    assert_px(&f, 19, 5, RED);
    assert_px(&f, 20, 5, BLUE);
}

#[test]
fn a_big_shrink_is_averaged_not_aliased() {
    // A 64 x 64 one-pixel checkerboard shown at 8 x 8 is mid grey, not black or white.
    let board = data_url(&png(64, 64, |x, y| {
        if (x + y) % 2 == 0 {
            [0, 0, 0, 255]
        } else {
            WHITE
        }
    }));
    let (_v, f) = render_html(
        &format!("<img src=\"{board}\" style=\"display:block;width:8px;height:8px\">"),
        20,
        20,
    );
    for (x, y) in [(1, 1), (3, 4), (6, 6)] {
        let p = px(&f, x, y);
        assert!(near(p, [128, 128, 128, 255], 12), "({x}, {y}) {p:?}");
    }
    // Nearest neighbour keeps the aliasing: it picks single pixels.
    let (_v, f) = render_html(
        &format!(
            "<img src=\"{board}\" style=\"display:block;width:8px;height:8px;\
             image-rendering:pixelated\">"
        ),
        20,
        20,
    );
    let p = px(&f, 3, 4);
    assert!(p[0] < 30 || p[0] > 225, "{p:?}");
}

// ---- images added or changed by mutation ----

fn flat(c: [u8; 4]) -> String {
    data_url(&solid(20, 20, c))
}

fn body_of(d: &mut lodestone::DomEditor<'_>) -> lodestone::NodeHandle {
    d.elements_by_tag("body")[0]
}

fn page_view(body: &str) -> (Engine, View) {
    let (engine, mut view) = view_with(EngineConfig::default(), 60, 60);
    view.load_html(
        &format!("{RESET}{body}"),
        Url::parse("https://example.test/").unwrap(),
    );
    (engine, view)
}

#[test]
fn an_inserted_img_appears_after_the_flush() {
    let (_e, mut v) = page_view("<div style=\"height:5px\"></div>");
    assert_px(&v.render(), 5, 10, WHITE);
    assert_eq!(v.image_stats().elements, 0);
    let src = flat(RED);
    v.mutate(|d| {
        let img = d.create_element("img");
        d.set_attribute(img, "src", &src);
        d.set_attribute(img, "style", "display:block");
        let b = body_of(d);
        d.append_child(b, img);
    });
    let f = v.render();
    assert_px(&f, 5, 10, RED);
    assert_px(&f, 5, 30, WHITE);
    let s = v.image_stats();
    assert_eq!((s.elements, s.urls, s.decoded, s.failed), (1, 1, 1, 0));
}

#[test]
fn an_img_inserted_without_a_src_loads_when_the_src_is_set() {
    let (_e, mut v) = page_view("");
    let img = v
        .mutate(|d| {
            let img = d.create_element("img");
            d.set_attribute(img, "style", "display:block;width:20px;height:20px");
            let b = body_of(d);
            d.append_child(b, img);
            img
        })
        .unwrap();
    assert_px(&v.render(), 5, 5, WHITE);
    let src = flat(BLUE);
    v.mutate(|d| d.set_attribute(img, "src", &src));
    assert_px(&v.render(), 5, 5, BLUE);
}

#[test]
fn a_src_change_swaps_the_image() {
    let red = flat(RED);
    let blue = flat(BLUE);
    let (_e, mut v) = page_view(&format!("<img id=i src=\"{red}\" style=\"display:block\">"));
    assert_px(&v.render(), 5, 5, RED);
    v.mutate(|d| {
        let i = d.element_by_id("i").unwrap();
        d.set_attribute(i, "src", &blue);
    });
    assert_px(&v.render(), 5, 5, BLUE);
    assert_eq!(v.image_stats().urls, 2);
    // Back to the first URL: nothing is decoded again.
    v.mutate(|d| {
        let i = d.element_by_id("i").unwrap();
        d.set_attribute(i, "src", &red);
    });
    assert_px(&v.render(), 5, 5, RED);
    let s = v.image_stats();
    assert_eq!((s.urls, s.decoded), (2, 2));
    // A broken src leaves a broken image.
    v.mutate(|d| {
        let i = d.element_by_id("i").unwrap();
        d.set_attribute(i, "src", "data:image/png;base64,AAAA");
    });
    assert_px(&v.render(), 5, 5, WHITE);
}

#[test]
fn removing_the_src_or_the_node_drops_the_image() {
    let red = flat(RED);
    let (_e, mut v) = page_view(&format!(
        "<img id=a src=\"{red}\" style=\"display:block;width:20px;height:20px\">\
         <img id=b src=\"{red}\" style=\"display:block;width:20px;height:20px\">"
    ));
    let f = v.render();
    assert_px(&f, 5, 5, RED);
    assert_px(&f, 5, 25, RED);
    assert_eq!(v.image_stats().elements, 2);
    v.mutate(|d| {
        let a = d.element_by_id("a").unwrap();
        d.remove_attribute(a, "src");
    });
    let f = v.render();
    // `a` has no src: it paints nothing, `b` stays below it.
    assert_px(&f, 5, 5, WHITE);
    assert_px(&f, 5, 25, RED);
    assert_eq!(v.image_stats().elements, 1);
    v.mutate(|d| {
        let b = d.element_by_id("b").unwrap();
        d.detach(b);
    });
    let f = v.render();
    assert_px(&f, 5, 5, WHITE);
    assert_px(&f, 5, 25, WHITE);
    assert_eq!(v.image_stats().elements, 0);
}

#[test]
fn page_caps_hold_across_mutations() {
    let (_e, mut v) = page_view("");
    // Each URL is distinct: a 1 x 1 PNG per colour.
    let urls: Vec<String> = (0..1030u32)
        .map(|i| data_url(&solid(1, 1, [(i % 256) as u8, (i / 256) as u8, 9, 255])))
        .collect();
    for chunk in urls.chunks(400) {
        v.mutate(|d| {
            let b = body_of(d);
            for u in chunk {
                let img = d.create_element("img");
                d.set_attribute(img, "src", u);
                d.append_child(b, img);
            }
        });
        v.render();
    }
    let s = v.image_stats();
    assert_eq!(s.elements, 1030);
    assert_eq!(s.decoded, 1024, "no more than the request cap decodes");
    assert_eq!(s.failed, 6);
    // Removing images frees nothing: the budget is for the life of the page.
    v.mutate(|d| {
        for img in d.elements_by_tag("img") {
            d.detach(img);
        }
    });
    v.render();
    let s = v.image_stats();
    assert_eq!((s.elements, s.decoded), (0, 1024));
}

#[test]
fn a_mutated_page_looks_like_the_loaded_one() {
    let red = flat(RED);
    let style = "display:block;object-fit:contain;width:30px;height:20px";
    let (_e, mut fresh) = page_view(&format!("<img src=\"{red}\" style=\"{style}\">"));
    let want = fresh.render();
    let (_e, mut v) = page_view("");
    v.mutate(|d| {
        let img = d.create_element("img");
        d.set_attribute(img, "src", &red);
        d.set_attribute(img, "style", style);
        let b = body_of(d);
        d.append_child(b, img);
    });
    assert_eq!(v.render(), want);
}
