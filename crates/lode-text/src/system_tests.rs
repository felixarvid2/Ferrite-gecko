//! Tests of the opt-in system fonts. They build their own font directory from the bundled
//! faces, so they do not depend on what the machine has installed; the one test that uses the
//! real system fonts says so and passes when there are none.

use super::*;
use std::path::Path;

fn q(weight: u16, italic: bool) -> FontQuery {
    FontQuery {
        family: Family::SansSerif,
        weight,
        italic,
    }
}

/// A fresh directory with the bundled DejaVu files copied in (unique per test).
fn font_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("lode-text-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts");
    for name in [
        "DejaVuSans.ttf",
        "DejaVuSans-Bold.ttf",
        "DejaVuSerif.ttf",
        "DejaVuSansMono.ttf",
    ] {
        std::fs::copy(fonts.join(name), dir.join(name)).unwrap();
    }
    dir
}

fn ctx(dir: &Path, max_faces: usize, max_bytes: u64) -> FontContext {
    FontContext::with_font_paths(&[dir.to_path_buf()], max_faces, max_bytes)
}

#[test]
fn caps_are_what_the_security_model_says() {
    assert_eq!(MAX_SYSTEM_FACES, 64);
    assert_eq!(MAX_FONT_FILE_BYTES, 32 * 1024 * 1024);
}

#[test]
fn bundled_only_ignores_names() {
    let c = FontContext::with_bundled_fonts();
    assert!(!c.has_system_fonts());
    for names in [&["DejaVu Serif"][..], &["Arial", "Liberation Serif"], &[]] {
        assert_eq!(
            c.select_named(&q(400, false), names),
            c.select(&q(400, false))
        );
        assert_eq!(
            c.select_named(&q(700, true), names),
            c.select(&q(700, true))
        );
    }
    assert_eq!(c.system_faces_loaded(), 0);
    // Ids past the bundled faces fall back to face 0 as before.
    let run = c.shape(FontId(9), 16.0, "a");
    assert_eq!(run.glyphs[0].font, FontId(9));
}

#[test]
fn a_named_family_is_matched_by_name_weight_and_style() {
    let dir = font_dir("named");
    let c = ctx(&dir, 64, MAX_FONT_FILE_BYTES);
    assert!(c.has_system_fonts());
    assert_eq!(c.system_faces_loaded(), 0, "faces load lazily");

    let serif = c.select_named(&q(400, false), &["DejaVu Serif"]);
    assert!(!c.is_bundled(serif), "{serif:?}");
    assert_eq!(c.system_faces_loaded(), 1);
    // Case-insensitive, and the same face is not loaded twice.
    assert_eq!(c.select_named(&q(400, false), &["dejavu SERIF"]), serif);
    assert_eq!(c.system_faces_loaded(), 1);

    // Weight picks the bold file of the family; italic has no italic file and keeps the regular.
    let regular = c.select_named(&q(400, false), &["DejaVu Sans"]);
    let bold = c.select_named(&q(700, false), &["DejaVu Sans"]);
    assert!(!c.is_bundled(regular) && !c.is_bundled(bold));
    assert_ne!(regular, bold);
    assert_eq!(c.select_named(&q(400, true), &["DejaVu Sans"]), regular);

    // The first name the collection has wins; unknown names are skipped.
    assert_eq!(
        c.select_named(
            &q(400, false),
            &["No Such Font", "DejaVu Serif", "DejaVu Sans"]
        ),
        serif
    );
    // With no known name, the generic bundled face is used.
    assert_eq!(c.select_named(&q(700, false), &["No Such Font"]), FontId(1));
    assert_eq!(c.select_named::<&str>(&q(400, false), &[]), FontId(0));

    // The face works: shaping and outlines use it.
    let run = c.shape(serif, 16.0, "Hello");
    assert!(run.width > 0.0);
    assert!(run.glyphs.iter().all(|g| g.font == serif));
    assert!(
        c.glyph_outline(serif, run.glyphs[0].glyph_id, 16.0)
            .is_some()
    );
    assert!(c.metrics(serif, 16.0).ascent > 0.0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn fallback_order_is_requested_then_named_system_then_bundled() {
    let dir = font_dir("order");
    let c = ctx(&dir, 64, MAX_FONT_FILE_BYTES);
    let serif = c.select_named(&q(400, false), &["DejaVu Serif"]);
    // The system serif face has Latin and Greek: all of it stays on the requested face.
    let run = c.shape(serif, 16.0, "a\u{3b2}c");
    assert!(run.glyphs.iter().all(|g| g.font == serif));
    // A bundled request for text it covers keeps the bundled face.
    let run = c.shape(FontId(0), 16.0, "a\u{3b2}c");
    assert!(run.glyphs.iter().all(|g| g.font == FontId(0)));
    // A character the monospace face lacks but the system serif has goes to the system serif
    // face (matched by name) before the other bundled faces.
    let lacks = ['\u{0531}', '\u{05D0}', '\u{0E01}']
        .into_iter()
        .find(|&ch| {
            let m = c.shape(FontId(3), 16.0, &ch.to_string());
            let s = c.shape(serif, 16.0, &ch.to_string());
            m.glyphs[0].glyph_id == 0 && s.glyphs[0].glyph_id != 0
        });
    if let Some(ch) = lacks {
        let run = c.shape(FontId(3), 16.0, &format!("a{ch}"));
        assert_eq!(run.glyphs[1].font, serif, "named system face first");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_face_cap_is_enforced() {
    let dir = font_dir("facecap");
    let c = ctx(&dir, 2, MAX_FONT_FILE_BYTES);
    let a = c.select_named(&q(400, false), &["DejaVu Serif"]);
    let b = c.select_named(&q(400, false), &["DejaVu Sans"]);
    assert!(!c.is_bundled(a) && !c.is_bundled(b));
    assert_eq!(c.system_faces_loaded(), 2);
    // A third family does not load; the lookup ends on the bundled generic face.
    assert_eq!(
        c.select_named(&q(400, false), &["DejaVu Sans Mono"]),
        FontId(0)
    );
    assert_eq!(c.system_faces_loaded(), 2);
    // Already loaded faces stay available.
    assert_eq!(c.select_named(&q(400, false), &["DejaVu Serif"]), a);
    // The built-in cap cannot be raised by the caller.
    let c = ctx(&dir, usize::MAX, u64::MAX);
    for name in ["DejaVu Serif", "DejaVu Sans", "DejaVu Sans Mono"] {
        c.select_named(&q(400, false), &[name]);
    }
    assert!(c.system_faces_loaded() <= MAX_SYSTEM_FACES);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_file_over_the_size_cap_is_skipped() {
    let dir = font_dir("sizecap");
    let size = std::fs::metadata(dir.join("DejaVuSerif.ttf"))
        .unwrap()
        .len();
    let c = ctx(&dir, 64, size - 1);
    assert_eq!(c.select_named(&q(400, false), &["DejaVu Serif"]), FontId(0));
    assert_eq!(c.system_faces_loaded(), 0);
    // The same file is accepted at exactly its size.
    let c = ctx(&dir, 64, size);
    assert!(!c.is_bundled(c.select_named(&q(400, false), &["DejaVu Serif"])));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn corrupt_font_files_are_skipped() {
    let dir = font_dir("corrupt");
    std::fs::write(dir.join("junk.ttf"), b"this is not a font at all").unwrap();
    std::fs::write(dir.join("empty.otf"), b"").unwrap();
    // A real font cut off after its table directory.
    let real = std::fs::read(dir.join("DejaVuSans.ttf")).unwrap();
    std::fs::write(dir.join("truncated.ttf"), &real[..200]).unwrap();
    let c = ctx(&dir, 64, MAX_FONT_FILE_BYTES);
    // The intact fonts still work; nothing panics for the broken ones.
    assert!(!c.is_bundled(c.select_named(&q(400, false), &["DejaVu Serif"])));
    assert_eq!(
        c.select_named(&q(400, false), &["junk", "truncated"]),
        FontId(0)
    );
    let _ = c.shape(FontId(0), 16.0, "a\u{05D0}\u{4E00}");
    // And the parser itself refuses garbage and truncated data.
    assert!(Face::from_source(b"not a font".to_vec(), 0).is_none());
    assert!(Face::from_source(Vec::<u8>::new(), 0).is_none());
    // A truncated font may open (tables are read lazily); using it must not panic.
    if let Some(face) = Face::from_source(real[..200].to_vec(), 0) {
        let _ = face.covers('a');
    }
    assert!(
        Face::from_source(real, 7).is_none(),
        "no such face in the file"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_missing_font_directory_is_not_an_error() {
    let c = FontContext::with_font_paths(
        &[PathBuf::from("/nonexistent/lode-fonts")],
        64,
        MAX_FONT_FILE_BYTES,
    );
    assert_eq!(c.select_named(&q(400, false), &["Anything"]), FontId(0));
}

#[test]
fn the_machines_system_fonts_when_it_has_any() {
    let c = FontContext::with_system_fonts();
    assert!(c.has_system_fonts());
    let candidates = [
        "DejaVu Sans",
        "Liberation Serif",
        "Liberation Sans",
        "Arial",
        "Noto Sans",
        "Helvetica",
        "Times New Roman",
        "Segoe UI",
    ];
    let hit = candidates.iter().find_map(|name| {
        let id = c.select_named(&q(400, false), &[name]);
        (!c.is_bundled(id)).then_some((name, id))
    });
    match hit {
        Some((name, id)) => {
            assert!(c.shape(id, 16.0, "Hello").width > 0.0, "{name}");
            assert!(c.system_faces_loaded() >= 1);
        }
        None => eprintln!("no known system font family on this machine: matching not exercised"),
    }
    // Script fallback never panics or exceeds the cap, whatever the machine has.
    let run = c.shape(FontId(0), 16.0, "a\u{05D0}\u{0E01}\u{4E00}\u{1F600}b");
    assert!(!run.glyphs.is_empty());
    assert!(c.system_faces_loaded() <= MAX_SYSTEM_FACES);
}

#[test]
fn synthetic_bold_and_system_ids_do_not_collide() {
    let dir = font_dir("synthetic");
    let c = ctx(&dir, 64, MAX_FONT_FILE_BYTES);
    let serif_bold = FontQuery {
        family: Family::Serif,
        weight: 700,
        italic: false,
    };
    // No name matches: the bundled rules, including the synthetic bold, apply.
    assert_eq!(
        c.select_named_with(&serif_bold, &["No Such Font"], true),
        SYNTHETIC_BOLD_SERIF
    );
    assert_eq!(
        c.select_named_with(&serif_bold, &["No Such Font"], false),
        FontId(2)
    );
    // A matched system family answers with a real system face, past the built-in ids.
    let id = c.select_named_with(&serif_bold, &["DejaVu Sans"], true);
    assert!(!c.is_bundled(id));
    assert!(id.0 > SYNTHETIC_BOLD_MONO.0);
    // A synthetic bold request keeps its id in the fallback order.
    let run = c.shape(SYNTHETIC_BOLD_SERIF, 16.0, "ab");
    assert!(run.glyphs.iter().all(|g| g.font == SYNTHETIC_BOLD_SERIF));
    let _ = std::fs::remove_dir_all(dir);
}
