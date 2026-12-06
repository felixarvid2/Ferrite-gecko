//! Fuzzing entry points for Lodestone, shared by the libFuzzer targets in `fuzz/` and the
//! stable-toolchain driver (`cargo run --release -p lode-fuzz`).
//!
//! Each `fuzz_*` function must never panic, whatever the input.

pub mod generate;
pub mod rng;

use lode_css::Origin;
use lodestone::{AllowAll, Engine, EngineConfig, InputEvent, Url, ViewConfig};

/// A fuzz target: bytes in, must not panic.
pub type FuzzFn = fn(&[u8]);

/// The fuzz targets, by name.
pub const TARGETS: &[(&str, FuzzFn)] = &[
    ("html", fuzz_html),
    ("css", fuzz_css),
    ("style_attr", fuzz_style_attr),
    ("pipeline", fuzz_pipeline),
    ("decode", fuzz_decode),
    ("data_url", fuzz_data_url),
    ("image_decode", fuzz_image_decode),
];

/// Looks a target up by name.
pub fn target(name: &str) -> Option<FuzzFn> {
    TARGETS.iter().find(|(n, _)| *n == name).map(|(_, f)| *f)
}

pub fn fuzz_html(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let _ = lode_html::parse_document(&text);
    // The scripting flag changes how `noscript` is parsed: fuzz that path too.
    let _ =
        lode_html::parse_document_with_options(&text, lode_html::ParserOptions { scripting: true });
}

/// Encoding sniffing and decoding: arbitrary bytes, with the prescan and the three decoders
/// also run directly so each is exercised whatever the first bytes say.
pub fn fuzz_decode(data: &[u8]) {
    let (text, _) = lode_html::decode(data);
    // Output is at most 3 bytes per input byte (U+FFFD for a bad byte).
    assert!(text.len() <= data.len().saturating_mul(3));
    let _ =
        lode_html::encoding::prescan(&data[..data.len().min(lode_html::encoding::PRESCAN_LIMIT)]);
    let _ = lode_html::encoding::decode_utf8(data);
    let _ = lode_html::encoding::decode_utf16(data, false);
    let _ = lode_html::encoding::decode_utf16(data, true);
    let _ = lode_html::encoding::decode_windows_1252(data);
    // Every multi-byte decoder, and every encoding the label list knows, on the same bytes.
    // The first byte picks the single-byte decoder; the others run unconditionally.
    for f in [
        lode_html::encoding::decode_gb18030,
        lode_html::encoding::decode_big5,
        lode_html::encoding::decode_euc_jp,
        lode_html::encoding::decode_iso_2022_jp,
        lode_html::encoding::decode_shift_jis,
        lode_html::encoding::decode_euc_kr,
        lode_html::encoding::decode_replacement,
        lode_html::encoding::decode_x_user_defined,
    ] {
        assert!(f(data).len() <= data.len().saturating_mul(3));
    }
    let _ = lode_html::Encoding::from_label(&String::from_utf8_lossy(data));
}

/// `data:` URL decoding: the processor on a parsed URL, the MIME type parser and the
/// forgiving-base64 decoder directly. The decoded body never exceeds the limit.
pub fn fuzz_data_url(data: &[u8]) {
    use lode_net::data_url::parse_mime_type;
    use lode_net::data_url::{decode_data_url, decode_data_url_input, forgiving_base64_decode};
    let text = String::from_utf8_lossy(data);
    for limit in [0u64, 7, 4096] {
        if let Ok(url) = Url::parse(&format!("data:{text}"))
            && let Ok(d) = decode_data_url(&url, limit)
        {
            assert!(d.body.len() as u64 <= limit);
            // The serialization of a parsed MIME type parses back to itself.
            let again = parse_mime_type(&d.mime.to_string());
            assert_eq!(again.as_ref(), Some(&d.mime));
        }
        if let Ok(d) = decode_data_url_input(&text, limit) {
            assert!(d.body.len() as u64 <= limit);
        }
        if let Ok(b) = forgiving_base64_decode(data, limit) {
            assert!(b.len() as u64 <= limit);
        }
    }
    let _ = parse_mime_type(&text);
}

/// Image decoding (PNG, JPEG, GIF, WebP) under small limits, so that an input with a huge
/// declared size is rejected from its header and the run stays cheap: success gives a bitmap of
/// exactly the probed size within the limits, with premultiplied pixels (no channel above alpha).
pub fn fuzz_image_decode(data: &[u8]) {
    let limits = lode_image::ImageLimits {
        max_encoded_bytes: 1 << 20,
        max_side: 2048,
        max_pixels: 1 << 18,
        max_alloc: 64 << 20,
    };
    let probed = lode_image::probe(data, &limits);
    if let Ok(img) = lode_image::decode(data, &limits) {
        assert!(img.width() <= limits.max_side && img.height() <= limits.max_side);
        assert!(u64::from(img.width()) * u64::from(img.height()) <= limits.max_pixels);
        assert_eq!(img.rgba().len() as u64, img.byte_len());
        assert_eq!(
            img.byte_len(),
            u64::from(img.width()) * u64::from(img.height()) * 4
        );
        assert_eq!(probed, Ok((img.width(), img.height())));
        assert!(
            img.rgba()
                .chunks_exact(4)
                .all(|p| p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3])
        );
    }
}

pub fn fuzz_css(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let _ = lode_css::parse_stylesheet(&text, Origin::Author);
}

pub fn fuzz_style_attr(data: &[u8]) {
    let text = String::from_utf8_lossy(data);
    let _ = lode_css::parse_declaration_list(&text);
}

/// Whole pipeline: load, resize, scroll, render, with cheap invariant checks.
/// The first bytes pick the resize and scroll; the rest is the document.
pub fn fuzz_pipeline(data: &[u8]) {
    let (ctl, rest) = data.split_at(data.len().min(6));
    let byte = |i: usize| ctl.get(i).copied().unwrap_or(0);
    let html = String::from_utf8_lossy(rest);

    let (w, h) = (64u32, 64u32);
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(&html, Url::parse("https://fuzz.test/").expect("static url"));
    let _ = view.drain_events();

    let (mut w, mut h) = (w, h);
    if byte(0) & 1 == 1 {
        w = 16 + u32::from(byte(1)) % 112;
        h = 16 + u32::from(byte(2)) % 112;
        view.resize(ViewConfig {
            width: w,
            height: h,
            scale_factor: 1.0,
        });
    }
    // Delta spans well past both ends of any document.
    let delta = (f32::from(byte(3)) - 96.0) * (1.0 + f32::from(byte(4)) * 8.0);
    view.send_input(InputEvent::Wheel { delta_y: delta });
    // A wheel over the page scrolls scroll containers, with chaining.
    view.send_input(InputEvent::WheelAt {
        x: f32::from(byte(5)) % w as f32,
        y: f32::from(byte(6)) % h as f32,
        delta_x: -delta,
        delta_y: delta / 3.0,
    });

    let frame = view.render();
    assert_eq!(
        (frame.width, frame.height),
        (w, h),
        "frame size != viewport"
    );
    assert_eq!(frame.rgba.len(), (w * h * 4) as usize, "frame buffer size");
    assert!(
        frame.rgba.chunks_exact(4).all(|p| p[3] == 255),
        "frame not fully opaque"
    );
    let doc_h = view.document_height();
    assert!(doc_h.is_finite() && doc_h >= 0.0, "document_height {doc_h}");
    let sy = view.scroll_y();
    assert!(sy.is_finite() && sy >= 0.0, "scroll_y {sy}");
    assert!(
        sy <= (doc_h - h as f32).max(0.0) + 1.0,
        "scroll_y {sy} beyond document_height {doc_h} (viewport {h})"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::Rng;

    #[test]
    fn targets_survive_generated_inputs() {
        for (name, f) in TARGETS {
            let mut rng = Rng::new(0x5eed);
            for _ in 0..300 {
                let input = match *name {
                    "css" => generate::css(&mut rng, 2000),
                    "style_attr" => generate::declarations(&mut rng, 8),
                    "pipeline" => {
                        let mut v: Vec<u8> = (0..6).map(|_| rng.next_u32() as u8).collect();
                        v.extend(generate::html(&mut rng, 2000));
                        v
                    }
                    _ => generate::html(&mut rng, 2000),
                };
                f(&input);
            }
        }
    }

    #[test]
    fn targets_survive_random_bytes() {
        for (_, f) in TARGETS {
            let mut rng = Rng::new(7);
            for _ in 0..200 {
                let len = rng.below(300) as usize;
                let v: Vec<u8> = (0..len).map(|_| rng.next_u32() as u8).collect();
                f(&v);
            }
        }
    }

    #[test]
    fn mutation_keeps_working() {
        let mut rng = Rng::new(3);
        let seed = b"<p class=a>hello <b>world</p><style>p{color:red}</style>".to_vec();
        for _ in 0..200 {
            let m = generate::mutate(&mut rng, &seed, 4096);
            fuzz_pipeline(&m);
        }
    }
}
