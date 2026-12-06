//! Web fonts: registration, matching, `unicode-range`, WOFF 1.0 and bad data.

use crate::*;
use std::io::Write;

const SERIF: &[u8] = include_bytes!("../fonts/DejaVuSerif.ttf");
const MONO: &[u8] = include_bytes!("../fonts/DejaVuSansMono.ttf");
const SANS_BOLD: &[u8] = include_bytes!("../fonts/DejaVuSans-Bold.ttf");

fn q(weight: u16, italic: bool) -> FontQuery {
    FontQuery {
        family: Family::SansSerif,
        weight,
        italic,
    }
}

fn desc(family: &str, weight: (u16, u16), style: WebStyle, ranges: &[(u32, u32)]) -> WebFaceDesc {
    WebFaceDesc {
        family: family.into(),
        weight,
        style,
        unicode_ranges: ranges.to_vec(),
        order: 0,
    }
}

fn font(data: &[u8]) -> WebFont {
    WebFont::parse(data.to_vec()).expect("a bundled font parses")
}

/// A WOFF 1.0 file for an `sfnt`: every table zlib compressed when that is smaller.
fn to_woff(sfnt: &[u8]) -> Vec<u8> {
    let n = u16::from_be_bytes([sfnt[4], sfnt[5]]) as usize;
    let mut tables: Vec<([u8; 4], u32, Vec<u8>, usize)> = Vec::new();
    for i in 0..n {
        let e = 12 + i * 16;
        let tag: [u8; 4] = sfnt[e..e + 4].try_into().unwrap();
        let sum = u32::from_be_bytes(sfnt[e + 4..e + 8].try_into().unwrap());
        let off = u32::from_be_bytes(sfnt[e + 8..e + 12].try_into().unwrap()) as usize;
        let len = u32::from_be_bytes(sfnt[e + 12..e + 16].try_into().unwrap()) as usize;
        let raw = &sfnt[off..off + len];
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(raw).unwrap();
        let packed = z.finish().unwrap();
        let data = if packed.len() < raw.len() {
            packed
        } else {
            raw.to_vec()
        };
        tables.push((tag, sum, data, len));
    }
    let mut out = vec![0u8; 44 + 20 * n];
    let mut dir = Vec::new();
    for (tag, sum, data, orig) in &tables {
        let off = out.len();
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(4) * 4, 0);
        dir.push((*tag, off, data.len(), *orig, *sum));
    }
    out[..4].copy_from_slice(b"wOFF");
    out[4..8].copy_from_slice(&sfnt[..4]);
    let total = out.len() as u32;
    out[8..12].copy_from_slice(&total.to_be_bytes());
    out[12..14].copy_from_slice(&(n as u16).to_be_bytes());
    out[16..20].copy_from_slice(&(sfnt.len() as u32).to_be_bytes());
    for (i, (tag, off, comp, orig, sum)) in dir.iter().enumerate() {
        let e = 44 + i * 20;
        out[e..e + 4].copy_from_slice(tag);
        out[e + 4..e + 8].copy_from_slice(&(*off as u32).to_be_bytes());
        out[e + 8..e + 12].copy_from_slice(&(*comp as u32).to_be_bytes());
        out[e + 12..e + 16].copy_from_slice(&(*orig as u32).to_be_bytes());
        out[e + 16..e + 20].copy_from_slice(&sum.to_be_bytes());
    }
    out
}

#[test]
fn a_web_face_wins_over_the_bundled_ones_for_its_family() {
    let ctx = FontContext::with_bundled_fonts();
    let plain = ctx.select_named(&q(400, false), &["Webby"]);
    assert_eq!(plain, ctx.select(&q(400, false)));
    let sans_width = ctx.shape(plain, 20.0, "Hamburgefonts").width;

    ctx.add_web_face(
        desc("Webby", (400, 400), WebStyle::Normal, &[]),
        &font(SERIF),
    )
    .unwrap();
    assert!(ctx.has_web_family("WEBBY"));
    let web = ctx.select_named(&q(400, false), &["webby"]);
    assert!(ctx.is_web(web) && !ctx.is_bundled(web));
    let web_width = ctx.shape(web, 20.0, "Hamburgefonts").width;
    assert!(
        (web_width - sans_width).abs() > 1.0,
        "{web_width} vs {sans_width}"
    );
    // The same text through the serif bundled face is the same width: the face is DejaVu Serif.
    let serif = ctx.select(&FontQuery {
        family: Family::Serif,
        weight: 400,
        italic: false,
    });
    assert!((ctx.shape(serif, 20.0, "Hamburgefonts").width - web_width).abs() < 0.01);
    // Metrics and outlines work for a web id.
    assert!(ctx.metrics(web, 20.0).ascent > 0.0);
    let g = ctx.shape(web, 20.0, "H").glyphs[0].glyph_id;
    assert!(ctx.glyph_outline(web, g, 20.0).is_some());
    // Other names in the list still reach the bundled faces.
    assert_eq!(ctx.select_named(&q(400, false), &["Nope"]), plain);
}

#[test]
fn a_fork_has_its_own_web_faces() {
    let ctx = FontContext::with_bundled_fonts();
    let page = ctx.fork();
    page.add_web_face(
        desc("Webby", (400, 400), WebStyle::Normal, &[]),
        &font(SERIF),
    )
    .unwrap();
    assert_eq!(page.web_faces_loaded(), 1);
    assert_eq!(ctx.web_faces_loaded(), 0);
    assert!(!ctx.has_web_family("webby"));
    // Bundled faces are shared.
    assert_eq!(
        page.shape(FontId(0), 12.0, "x").width,
        ctx.shape(FontId(0), 12.0, "x").width
    );
}

#[test]
fn weight_and_style_matching_within_a_family() {
    let ctx = FontContext::with_bundled_fonts();
    let add = |w: (u16, u16), s: WebStyle, data: &[u8]| {
        ctx.add_web_face(desc("Fam", w, s, &[]), &font(data))
            .unwrap();
    };
    add((400, 400), WebStyle::Normal, SERIF); // 0x4000
    add((700, 700), WebStyle::Normal, SANS_BOLD); // 0x4001
    add((400, 400), WebStyle::Italic, MONO); // 0x4002
    let pick = |w, i| ctx.select_named(&q(w, i), &["Fam"]).0 - 0x4000;
    assert_eq!(pick(400, false), 0);
    assert_eq!(pick(700, false), 1);
    assert_eq!(pick(600, false), 1);
    assert_eq!(pick(300, false), 0);
    assert_eq!(pick(500, false), 0);
    assert_eq!(pick(400, true), 2);
    // Italic requested, the only italic face has weight 400: style outranks weight.
    assert_eq!(pick(700, true), 2);
    // A later face with the same descriptors wins.
    add((400, 400), WebStyle::Normal, SANS_BOLD); // 3
    assert_eq!(pick(400, false), 3);
    // A weight range is matched by containment.
    add((100, 900), WebStyle::Normal, MONO); // 4
    assert_eq!(pick(250, false), 4);
}

#[test]
fn unicode_range_selects_the_face_only_for_matching_characters() {
    let ctx = FontContext::with_bundled_fonts();
    // Serif only for the digits; the rest of the text falls back to the bundled faces.
    ctx.add_web_face(
        desc("Digits", (400, 400), WebStyle::Normal, &[(0x30, 0x39)]),
        &font(SERIF),
    )
    .unwrap();
    let id = ctx.select_named(&q(400, false), &["Digits"]);
    assert!(ctx.is_web(id));
    let run = ctx.shape(id, 20.0, "a1b2");
    let fonts: Vec<bool> = run.glyphs.iter().map(|g| ctx.is_web(g.font)).collect();
    assert_eq!(fonts, [false, true, false, true]);
    // Pure ASCII text outside the range also leaves the face (the fast path is not taken).
    let run = ctx.shape(id, 20.0, "abc");
    assert!(run.glyphs.iter().all(|g| !ctx.is_web(g.font)));
    // Two subsets of one family: each character picks the subset that has it.
    ctx.add_web_face(
        desc("Split", (400, 400), WebStyle::Normal, &[(0x61, 0x6D)]),
        &font(SERIF),
    )
    .unwrap();
    ctx.add_web_face(
        desc("Split", (400, 400), WebStyle::Normal, &[(0x6E, 0x7A)]),
        &font(MONO),
    )
    .unwrap();
    let id = ctx.select_named(&q(400, false), &["Split"]);
    let run = ctx.shape(id, 20.0, "amnz");
    let ids: Vec<u16> = run.glyphs.iter().map(|g| g.font.0).collect();
    assert_eq!(ids[0], ids[1]);
    assert_eq!(ids[2], ids[3]);
    assert_ne!(ids[0], ids[2]);
}

#[test]
fn woff1_is_unpacked() {
    let woff = to_woff(SERIF);
    assert!(woff.len() < SERIF.len());
    let ctx = FontContext::with_bundled_fonts();
    ctx.add_web_face(
        desc("Packed", (400, 400), WebStyle::Normal, &[]),
        &WebFont::parse(woff).expect("valid WOFF"),
    )
    .unwrap();
    let id = ctx.select_named(&q(400, false), &["Packed"]);
    let serif = ctx.select(&FontQuery {
        family: Family::Serif,
        weight: 400,
        italic: false,
    });
    assert!(
        (ctx.shape(id, 16.0, "Hello").width - ctx.shape(serif, 16.0, "Hello").width).abs() < 0.01
    );
}

#[test]
fn bad_woff_and_fonts_fail_cleanly() {
    let woff = to_woff(MONO);
    // Truncated at every kind of place.
    for cut in [0, 3, 10, 43, 44, 60, woff.len() / 2, woff.len() - 1] {
        assert!(WebFont::parse(woff[..cut].to_vec()).is_err(), "cut {cut}");
    }
    // A table whose size lies.
    let mut bad = woff.clone();
    bad[44 + 12..44 + 16].copy_from_slice(&1u32.to_be_bytes());
    assert!(WebFont::parse(bad).is_err());
    // Too many tables, and an absurd size.
    let mut bad = woff.clone();
    bad[12..14].copy_from_slice(&1000u16.to_be_bytes());
    assert_eq!(WebFont::parse(bad).unwrap_err(), WebFontError::BadContainer);
    let mut bad = woff.clone();
    bad[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(WebFont::parse(bad).unwrap_err(), WebFontError::TooLarge);
    // A truncated or corrupted sfnt.
    assert!(WebFont::parse(MONO[..200].to_vec()).is_err());
    let mut corrupt = MONO.to_vec();
    for b in corrupt.iter_mut().take(400).skip(4) {
        *b = 0xFF;
    }
    assert!(WebFont::parse(corrupt).is_err());
    assert_eq!(
        WebFont::parse(b"wOF2\0\0\0\0".to_vec()).unwrap_err(),
        WebFontError::UnsupportedFormat
    );
}

#[test]
fn the_face_cap_holds() {
    let ctx = FontContext::with_bundled_fonts();
    let f = font(SERIF);
    for i in 0..MAX_WEB_FACES {
        ctx.add_web_face(
            desc(&format!("f{i}"), (400, 400), WebStyle::Normal, &[]),
            &f,
        )
        .unwrap();
    }
    assert_eq!(
        ctx.add_web_face(desc("more", (400, 400), WebStyle::Normal, &[]), &f),
        Err(WebFontError::TooMany)
    );
    assert_eq!(ctx.web_faces_loaded(), MAX_WEB_FACES);
}
