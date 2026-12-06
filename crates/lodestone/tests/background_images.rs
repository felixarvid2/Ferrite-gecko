//! End to end: `background-image: url()` through parse, loading (`data:` PNGs), sizing,
//! positioning, repeating, clipping and painting. Images are placed at whole pixels, so the
//! pixels checked are exact (a tolerance of 2 covers rounding).

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

const WHITE: [u8; 4] = [255, 255, 255, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];

fn px(f: &Frame, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * f.width + x) * 4) as usize;
    [f.rgba[i], f.rgba[i + 1], f.rgba[i + 2], f.rgba[i + 3]]
}

fn assert_px(f: &Frame, x: u32, y: u32, want: [u8; 4]) {
    let got = px(f, x, y);
    assert!(
        got.iter()
            .zip(want)
            .all(|(a, b)| (i32::from(*a) - i32::from(b)).abs() <= 2),
        "({x}, {y}) is {got:?}, want {want:?}"
    );
}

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

/// A CSS `url("data:...")` of the PNG.
fn url(png: &[u8]) -> String {
    format!("url(\"data:image/png;base64,{}\")", base64(png))
}

/// A solid PNG.
fn solid(w: u32, h: u32, c: [u8; 4]) -> String {
    url(&png(w, h, move |_, _| c))
}

/// A PNG whose left half is red and right half blue.
fn halves(w: u32, h: u32) -> String {
    url(&png(w, h, move |x, _| if x < w / 2 { RED } else { BLUE }))
}

fn view(w: u32, h: u32) -> (Engine, View) {
    let engine = Engine::new(EngineConfig::default());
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

/// A page with a 100x40 box at (10, 10) with `style`, on white; the viewport is 120x60.
fn page(style: &str) -> String {
    format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         div{{margin:10px;width:100px;height:40px;{style}}}</style><div></div>"
    )
}

fn render(style: &str) -> (View, Frame) {
    let (_e, mut v) = view(120, 60);
    v.load_html(&page(style), Url::parse("https://example.test/").unwrap());
    let f = v.render();
    (v, f)
}

#[test]
fn no_repeat_image_at_a_position() {
    let (_v, f) = render(&format!(
        "background: {} no-repeat 20px 10px",
        solid(10, 10, RED)
    ));
    // The box is at (10, 10); the image covers x 30..40, y 20..30.
    assert_px(&f, 30, 20, RED);
    assert_px(&f, 39, 29, RED);
    assert_px(&f, 29, 25, WHITE);
    assert_px(&f, 40, 25, WHITE);
    assert_px(&f, 35, 19, WHITE);
    assert_px(&f, 35, 30, WHITE);
    assert_px(&f, 12, 12, WHITE);
}

#[test]
fn percentage_position_and_origin_box() {
    let (_v, f) = render(&format!(
        "background: {} no-repeat 100% 100%; padding: 4px; border: 2px solid green;\
         box-sizing: content-box; background-origin: content-box; width: 92px; height: 32px",
        solid(10, 10, RED)
    ));
    // Border box 104 x 44 at (10, 10); content box at (16, 16) size 92 x 32; image bottom right.
    assert_px(&f, 98, 38, RED);
    assert_px(&f, 107, 47, RED);
    assert_px(&f, 97, 38, WHITE);
    assert_px(&f, 98, 37, WHITE);
}

#[test]
fn repeat_tiles_in_both_directions() {
    let (_v, f) = render(&format!("background-image: {}", halves(10, 10)));
    assert_px(&f, 10, 10, RED);
    assert_px(&f, 14, 10, RED);
    assert_px(&f, 15, 10, BLUE);
    assert_px(&f, 19, 10, BLUE);
    assert_px(&f, 20, 10, RED);
    assert_px(&f, 105, 49, BLUE);
    assert_px(&f, 102, 20, RED);
    // Outside the box.
    assert_px(&f, 9, 10, WHITE);
    assert_px(&f, 110, 10, WHITE);
    assert_px(&f, 20, 50, WHITE);
}

#[test]
fn repeat_x_and_repeat_y() {
    let (_v, f) = render(&format!("background: {} repeat-x", solid(10, 10, RED)));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 105, 12, RED);
    assert_px(&f, 12, 20, WHITE);
    let (_v, f) = render(&format!("background: {} repeat-y", solid(10, 10, RED)));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 12, 48, RED);
    assert_px(&f, 25, 12, WHITE);
}

#[test]
fn space_leaves_even_gaps() {
    let (_v, f) = render(&format!(
        "background: {} space no-repeat",
        solid(30, 10, RED)
    ));
    // Three 30 px images in 100 px: gaps of 5 px; at x 10..40, 45..75, 80..110 (box coords 0, 35, 70).
    assert_px(&f, 20, 12, RED);
    assert_px(&f, 42, 12, WHITE);
    assert_px(&f, 55, 12, RED);
    assert_px(&f, 77, 12, WHITE);
    assert_px(&f, 100, 12, RED);
    assert_px(&f, 20, 25, WHITE);
}

#[test]
fn round_rescales_to_a_whole_number_of_tiles() {
    let (_v, f) = render(&format!("background: {} round no-repeat", halves(30, 10)));
    // 100 / 30 rounds to 3 tiles of 33.33 px: red 0..16.7, blue 16.7..33.3, ...
    assert_px(&f, 15, 12, RED);
    assert_px(&f, 35, 12, BLUE);
    assert_px(&f, 45, 12, RED);
    assert_px(&f, 105, 12, BLUE);
}

#[test]
fn cover_scales_to_fill_and_crops() {
    // 20x10 -> cover in 100x40 is 100x50 (scale 5), top aligned by default.
    let (_v, f) = render(&format!(
        "background: {} no-repeat; background-size: cover",
        halves(20, 10)
    ));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 50, 48, RED);
    assert_px(&f, 70, 48, BLUE);
    assert_px(&f, 107, 12, BLUE);
    // Nothing below the box.
    assert_px(&f, 30, 51, WHITE);
    // Centred: the image is 10 px taller than the box, shown from y 5 to 45 of the image.
    let (_v, f) = render(&format!(
        "background: {} no-repeat center / cover",
        halves(20, 10)
    ));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 107, 47, BLUE);
}

#[test]
fn contain_scales_to_fit() {
    // 20x10 -> contain in 100x40 is 80x40 (scale 4) at the top left.
    let (_v, f) = render(&format!(
        "background: {} no-repeat; background-size: contain",
        halves(20, 10)
    ));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 40, 48, RED);
    assert_px(&f, 60, 48, BLUE);
    assert_px(&f, 85, 48, BLUE);
    assert_px(&f, 92, 30, WHITE);
    // With repeat, contain tiles: the second tile starts at x 80.
    let (_v, f) = render(&format!(
        "background: {}; background-size: contain",
        halves(20, 10)
    ));
    assert_px(&f, 92, 30, RED);
    assert_px(&f, 107, 30, RED);
}

#[test]
fn explicit_sizes() {
    // Both given.
    let (_v, f) = render(&format!(
        "background: {} no-repeat; background-size: 40px 20px",
        halves(4, 4)
    ));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 22, 28, RED);
    assert_px(&f, 38, 28, BLUE);
    assert_px(&f, 52, 28, WHITE);
    assert_px(&f, 30, 32, WHITE);
    // Width only: the height follows the 2:1 ratio (a 40x20 image), a percentage is of the area.
    let (_v, f) = render(&format!(
        "background: {} no-repeat; background-size: 50%",
        halves(40, 20)
    ));
    // 50 px wide, 25 px tall.
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 50, 12, BLUE);
    assert_px(&f, 50, 32, BLUE);
    assert_px(&f, 55, 36, WHITE);
    assert_px(&f, 62, 12, WHITE);
    // Height only: 20 px tall keeps the ratio, 40 px wide.
    let (_v, f) = render(&format!(
        "background: {} no-repeat; background-size: auto 20px",
        halves(40, 20)
    ));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 48, 12, BLUE);
    assert_px(&f, 52, 12, WHITE);
    assert_px(&f, 12, 32, WHITE);
    // Natural size by default.
    let (_v, f) = render(&format!("background: {} no-repeat", halves(40, 20)));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 48, 28, BLUE);
    assert_px(&f, 52, 12, WHITE);
}

#[test]
fn layers_stack_in_order() {
    // The image (first, on top) over a blue gradient; a second image below it.
    let (v, f) = render(&format!(
        "background-image: {}, {}, linear-gradient(blue, blue); \
         background-repeat: no-repeat; background-size: 20px 20px, 40px 40px, auto",
        solid(4, 4, RED),
        solid(4, 4, GREEN)
    ));
    assert_px(&f, 15, 15, RED);
    assert_px(&f, 35, 15, GREEN);
    assert_px(&f, 15, 35, GREEN);
    assert_px(&f, 70, 30, BLUE);
    assert_px(&f, 55, 35, BLUE);
    assert_eq!(v.image_stats().decoded, 2);
}

#[test]
fn image_over_background_colour() {
    let (_v, f) = render(&format!(
        "background: {} no-repeat, #0f0",
        solid(10, 10, RED)
    ));
    // The colour belongs to the last layer, as does the layer syntax: "red, #0f0" is two
    // layers, the second only a colour.
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 60, 30, GREEN);
}

#[test]
fn border_radius_clips_the_image() {
    let (_v, f) = render(&format!(
        "background: {}; border-radius: 20px",
        solid(10, 10, RED)
    ));
    assert_px(&f, 60, 30, RED);
    assert_px(&f, 10, 10, WHITE);
    assert_px(&f, 109, 10, WHITE);
    assert_px(&f, 10, 49, WHITE);
    assert_px(&f, 109, 49, WHITE);
    assert_px(&f, 30, 10, RED);
    assert_px(&f, 10, 30, RED);
}

#[test]
fn background_clip_content_box() {
    let (_v, f) = render(&format!(
        "background: {} content-box; padding: 10px; width: 80px; height: 20px",
        solid(10, 10, RED)
    ));
    // Border box at (10, 10) 100x40; content box (20, 20) 80x20.
    assert_px(&f, 25, 25, RED);
    assert_px(&f, 15, 15, WHITE);
    assert_px(&f, 25, 45, WHITE);
}

#[test]
fn broken_urls_paint_nothing_but_the_colour_and_other_layers() {
    // Not loadable (http has no transport), not an image, and not found.
    for src in [
        "url(\"https://example.test/a.png\")",
        "url(\"data:image/png;base64,AAAA\")",
        "url(\"data:text/plain,hello\")",
        "url(missing.png)",
    ] {
        let (v, f) = render(&format!("background: {src} #0f0"));
        assert_px(&f, 12, 12, GREEN);
        assert_px(&f, 60, 30, GREEN);
        assert_eq!(v.image_stats().decoded, 0, "{src}");
        // Another layer above and below still paints.
        let (_v, f) = render(&format!(
            "background: {src} no-repeat, {} 0 0 no-repeat, linear-gradient(blue, blue) #0f0",
            solid(10, 10, RED)
        ));
        assert_px(&f, 12, 12, RED);
        assert_px(&f, 60, 30, BLUE);
    }
}

#[test]
fn transparent_pixels_show_what_is_below() {
    let (_v, f) = render(&format!(
        "background: {} no-repeat, #0f0",
        url(&png(10, 10, |x, _| if x < 5 { RED } else { [0, 0, 0, 0] }))
    ));
    assert_px(&f, 12, 12, RED);
    assert_px(&f, 17, 12, GREEN);
}

#[test]
fn the_same_url_in_img_and_background_decodes_once() {
    let src = png(8, 8, |_, _| RED);
    let data = format!("data:image/png;base64,{}", base64(&src));
    let (_e, mut v) = view(120, 60);
    v.load_html(
        &format!(
            "<!DOCTYPE html><style>body{{margin:0}}\
             div{{margin:20px;width:50px;height:20px;background-image:url({data})}}</style>\
             <img src=\"{data}\" style=\"display:block\"><div></div><div style=\"background:url('{data}')\"></div>"
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    let f = v.render();
    assert_px(&f, 2, 2, RED);
    assert_px(&f, 30, 30, RED);
    let s = v.image_stats();
    assert_eq!((s.urls, s.decoded, s.failed), (1, 1, 0));
    assert_eq!(s.decoded_bytes, 8 * 8 * 4);
}

#[test]
fn each_document_loads_its_own_background_images() {
    let (_e, mut v) = view(120, 60);
    v.load_html(
        &page("background: #0f0"),
        Url::parse("https://example.test/").unwrap(),
    );
    assert_px(&v.render(), 12, 12, GREEN);
    // A second document with an image.
    v.load_html(
        &page(&format!("background: {}", solid(10, 10, RED))),
        Url::parse("https://example.test/").unwrap(),
    );
    assert_px(&v.render(), 12, 12, RED);
}

#[test]
fn images_inherit_through_the_inherit_keyword() {
    let (_e, mut v) = view(120, 60);
    v.load_html(
        &format!(
            "<!DOCTYPE html><style>body{{margin:0}}\
             #a{{width:100px;height:80px;background:{} no-repeat}}\
             #b{{width:100px;height:40px;background-image:inherit}}</style>\
             <div id=a><div id=b></div></div>",
            solid(10, 10, RED)
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    let f = v.render();
    // `#b` inherits the image only: its other properties are initial, so it repeats.
    assert_px(&f, 50, 20, RED);
    // `#a` is a single image at the top left.
    assert_px(&f, 50, 50, WHITE);
}

#[test]
fn many_tiny_tiles_do_not_hang() {
    // A 1x1 image tiled over a huge box and with `space`: bounded work.
    let (_e, mut v) = view(120, 60);
    v.load_html(
        &format!(
            "<!DOCTYPE html><style>body{{margin:0}}\
             div{{width:100000px;height:40px;background:{} space}}</style><div></div>",
            solid(1, 1, RED)
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    let f = v.render();
    assert_px(&f, 0, 0, RED);
    let (_e, mut v) = view(120, 60);
    v.load_html(
        &format!(
            "<!DOCTYPE html><style>body{{margin:0}}\
             div{{width:100000px;height:40px;background:{}}}</style><div></div>",
            solid(1, 1, RED)
        ),
        Url::parse("https://example.test/").unwrap(),
    );
    assert_px(&v.render(), 50, 20, RED);
}
