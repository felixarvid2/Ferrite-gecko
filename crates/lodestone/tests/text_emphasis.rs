//! End to end: `text-emphasis-*` through parse, style, layout and paint with the bundled faces.
//! The text is white on white and the marks red, so only marks show.

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn render(html: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 400,
            height: 160,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

fn is_red(f: &Frame, x: u32, y: u32) -> bool {
    let i = ((y * f.width + x) * 4) as usize;
    f.rgba[i] > 200 && f.rgba[i + 1] < 170 && f.rgba[i + 2] < 170
}

/// The bounding box `(x0, y0, x1, y1)` of the red pixels, if any.
fn red_box(f: &Frame) -> Option<(u32, u32, u32, u32)> {
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in 0..f.height {
        for x in 0..f.width {
            if is_red(f, x, y) {
                b = Some(match b {
                    None => (x, y, x, y),
                    Some((a, c, d, e)) => (a.min(x), c.min(y), d.max(x), e.max(y)),
                });
            }
        }
    }
    b
}

fn red_in(f: &Frame, x0: u32, x1: u32) -> bool {
    (0..f.height).any(|y| (x0..x1.min(f.width)).any(|x| is_red(f, x, y)))
}

fn page(decl: &str, text: &str) -> Frame {
    render(&format!(
        "<!DOCTYPE html><style>body{{margin:0;background:#fff}}\
         p{{margin:40px 20px;font-size:32px;color:#fff;font-family:sans-serif;\
         text-emphasis-color:red;{decl}}}</style><p>{text}</p>"
    ))
}

/// The text is at y 40 .. ~80; the first baseline is about 40 + 30.
const TEXT_TOP: u32 = 40;

#[test]
fn no_marks_without_a_style() {
    assert_eq!(red_box(&page("", "HHH HHH")), None);
}

#[test]
fn over_marks_sit_above_the_text_and_under_marks_below() {
    let over = red_box(&page("text-emphasis-style: filled circle", "HHH")).expect("over marks");
    let under = red_box(&page(
        "text-emphasis-style: filled circle; text-emphasis-position: under",
        "HHH",
    ))
    .expect("under marks");
    // The line box is taller than 1.2 * 32 on the marked side, so the p keeps the text where the
    // marks are not: over marks start at the top of the paragraph (inside the box), under marks
    // end below the plain text's descent.
    let plain_bottom = TEXT_TOP + 38;
    assert!(
        over.1 >= TEXT_TOP && over.3 < TEXT_TOP + 20,
        "over {over:?}"
    );
    assert!(under.3 > plain_bottom, "under {under:?}");
    assert!(under.1 > over.3, "under marks are lower than over marks");
    // Three marks across the three letters: about three letter widths wide, not one.
    assert!(over.2 - over.0 > 30, "{over:?}");
}

#[test]
fn marks_are_not_drawn_over_spaces_or_punctuation() {
    // "II  II": with a wide gap of spaces and a comma between the words, no mark over it.
    let f = page(
        "text-emphasis-style: filled circle; white-space: pre",
        "HH          HH",
    );
    let b = red_box(&f).expect("marks");
    // Marks over the two words but none in the middle of the gap.
    let mid = (b.0 + b.2) / 2;
    assert!(!red_in(&f, mid - 20, mid + 20), "gap has marks: {b:?}");
    assert!(red_in(&f, b.0, b.0 + 10) && red_in(&f, b.2 - 10, b.2 + 1));
    let punct = page("text-emphasis-style: filled circle", ". , ; :");
    assert_eq!(red_box(&punct), None, "punctuation and spaces only");
}

#[test]
fn the_marks_grow_the_line_so_lines_do_not_overlap() {
    let plain = page("", "HH<br>HH");
    let marked = page("text-emphasis-style: filled dot", "HH<br>HH");
    assert_eq!(red_box(&plain), None);
    let b = red_box(&marked).expect("marks");
    // Two lines of marks, far enough apart that they are separate bands.
    let mid = (b.1 + b.3) / 2;
    let band = |y0: u32, y1: u32| (y0..y1).any(|y| (0..400).any(|x| is_red(&marked, x, y)));
    assert!(band(b.1, b.1 + 2) && band(b.3 - 1, b.3 + 1));
    assert!(!(mid..mid + 1).all(|y| (0..400).any(|x| is_red(&marked, x, y))));
}

#[test]
fn colour_defaults_to_currentcolor_and_is_inherited() {
    // currentcolor is resolved per element: the span's marks are red, the first letter's white.
    let f = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         p{margin:40px 20px;font-size:32px;color:#fff;font-family:sans-serif;\
         text-emphasis:filled circle}\
         span{color:#f00}</style><p>H<span>H</span></p>",
    );
    let b = red_box(&f).expect("red marks over the span");
    assert!(b.0 > 20 + 15, "only over the second letter: {b:?}");
    assert!(b.2 - b.0 < 20, "one mark: {b:?}");
    let g = render(
        "<!DOCTYPE html><style>body{margin:0;background:#fff}\
         p{margin:40px 20px;font-size:32px;color:#fff;font-family:sans-serif;\
         text-emphasis:triangle red}</style><p>H<span>H</span><b>H</b></p>",
    );
    let b = red_box(&g).expect("inherited by the span and b");
    assert!(b.2 - b.0 > 40, "marks over all three letters: {b:?}");
}

#[test]
fn every_shape_and_a_string_paint() {
    // Which of the ten shapes the bundled faces (and the fallback) can draw.
    for style in [
        "filled dot",
        "open dot",
        "filled circle",
        "open circle",
        "filled double-circle",
        "open double-circle",
        "filled triangle",
        "open triangle",
        "'*'",
    ] {
        let f = page(&format!("text-emphasis-style: {style}"), "HH");
        assert!(red_box(&f).is_some(), "{style} paints nothing");
    }
}

#[test]
fn sesame_marks_are_not_drawn_without_a_glyph() {
    // U+FE45 / U+FE46 are not in any bundled face: no mark is drawn (never the "missing glyph"
    // box), but the line still makes room for it.
    for v in ["filled sesame", "open sesame"] {
        let f = page(&format!("text-emphasis-style: {v}"), "HH");
        assert_eq!(red_box(&f), None, "{v}");
    }
}

#[test]
fn hostile_text_is_bounded() {
    let text = "H".repeat(20000);
    let f = page("text-emphasis-style: filled circle", &text);
    assert!(red_box(&f).is_some());
}
