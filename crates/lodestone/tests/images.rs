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
