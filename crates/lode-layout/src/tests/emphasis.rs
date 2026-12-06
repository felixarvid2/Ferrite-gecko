//! `text-emphasis` marks: the room they take on the line box and where they sit. The fake text
//! system has ascent 0.8 em, descent 0.2 em, line gap 0.2 em and 0.5 em wide characters, so a
//! 16px line is 19.2px tall (above the baseline 14.4, below 4.8) and a mark (half size, 8px) is
//! 6.4 above + 1.6 below its baseline, 8px tall.

use super::*;
use lode_css::{EmphasisShape, TextEmphasisPosition, TextEmphasisStyle};

fn dots() -> TextEmphasisStyle {
    TextEmphasisStyle::Shape {
        filled: true,
        shape: EmphasisShape::Dot,
    }
}

fn page(text: &str, f: impl FnOnce(&mut ComputedStyle)) -> (Doc, NodeId) {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", text_block(400.0, f));
    d.text(p, text);
    (d, p)
}

fn line(d: &Doc, p: NodeId) -> crate::LineBox {
    let t = layout_with(&d.doc, &d.styles, &FakeText, VIEWPORT, None);
    get(&t, p).lines[0].clone()
}

fn approx(a: f32, b: f32) {
    assert!((a - b).abs() < 0.01, "{a} vs {b}");
}

#[test]
fn no_marks_by_default() {
    let (d, p) = page("abc", |_| {});
    let l = line(&d, p);
    approx(l.rect.height, 19.2);
    assert!(l.fragments[0].emphasis.is_none());
}

#[test]
fn over_marks_raise_the_ascent() {
    let (d, p) = page("abc", |s| s.text_emphasis_style = dots());
    let l = line(&d, p);
    // above = ascent 12.8 + mark height 8; below unchanged.
    approx(l.rect.height, 20.8 + 4.8);
    approx(l.baseline - l.rect.y, 20.8);
    let m = l.fragments[0].emphasis.as_ref().expect("marks");
    // The mark's baseline puts its descent against the top of the text's ascent.
    approx(m.origin.y, l.baseline - 12.8 - 1.6);
    assert!(m.origin.y - 6.4 >= l.rect.y - 0.01, "inside the line box");
    assert_eq!(m.count, 3);
    assert_eq!(m.font_size, 8.0);
}

#[test]
fn under_marks_extend_the_descent() {
    let (d, p) = page("abc", |s| {
        s.text_emphasis_style = dots();
        s.text_emphasis_position = TextEmphasisPosition {
            under: true,
            left: false,
        };
    });
    let l = line(&d, p);
    // below = descent 3.2 + mark height 8; above unchanged.
    approx(l.rect.height, 14.4 + 11.2);
    approx(l.baseline - l.rect.y, 14.4);
    let m = l.fragments[0].emphasis.as_ref().expect("marks");
    approx(m.origin.y, l.baseline + 3.2 + 6.4);
    assert!(
        m.origin.y + 1.6 <= l.rect.y + l.rect.height + 0.01,
        "inside the line box"
    );
}

#[test]
fn leading_that_has_room_keeps_the_line_height() {
    // line-height 40px: half-leading 12px each side, so 12.8 + 12 = 24.8 above already fits.
    let (d, p) = page("abc", |s| {
        s.line_height = lode_css::LineHeight::Px(40.0);
        s.text_emphasis_style = dots();
    });
    approx(line(&d, p).rect.height, 40.0);
}

#[test]
fn adjacent_lines_do_not_overlap_the_marks() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(
        body,
        "p",
        text_block(40.0, |s| s.text_emphasis_style = dots()),
    );
    d.text(p, "aaaa bbbb");
    let t = layout_with(&d.doc, &d.styles, &FakeText, VIEWPORT, None);
    let lines = &get(&t, p).lines;
    assert_eq!(lines.len(), 2);
    let m0 = lines[0].fragments[0].emphasis.as_ref().unwrap();
    assert!(m0.origin.y + 1.6 <= lines[0].rect.y + lines[0].rect.height);
    let m1 = lines[1].fragments[0].emphasis.as_ref().unwrap();
    // The second line's marks sit below the first line's box.
    assert!(m1.origin.y - 6.4 >= lines[0].rect.y + lines[0].rect.height - 0.01);
    approx(lines[1].rect.y, lines[0].rect.y + lines[0].rect.height);
}

#[test]
fn spaces_punctuation_and_controls_get_no_mark() {
    let (d, p) = page("a b,c.d-", |s| s.text_emphasis_style = dots());
    // a, b, c, d only.
    assert_eq!(line(&d, p).fragments[0].emphasis.as_ref().unwrap().count, 4);
    let (d, p) = page(" , ", |s| s.text_emphasis_style = dots());
    assert!(line(&d, p).fragments.iter().all(|f| f.emphasis.is_none()));
}

#[test]
fn marks_are_centred_on_their_characters() {
    let (d, p) = page("ab", |s| s.text_emphasis_style = dots());
    let l = line(&d, p);
    let f = &l.fragments[0];
    let m = f.emphasis.as_ref().unwrap();
    // 8px per character; the mark is 4px wide and centred on x = 4 and x = 12.
    approx(m.origin.x, f.origin.x + 4.0 - 2.0);
    approx(m.glyphs[0].x_advance, 8.0);
    approx(m.glyphs[1].x_advance, 4.0);
}

#[test]
fn colour_is_currentcolor_unless_set() {
    let (d, p) = page("ab", |s| {
        s.text_emphasis_style = TextEmphasisStyle::Text("x".into());
        s.text_emphasis_color = Some(Color::rgb(1, 2, 3));
        s.color = Color::rgb(9, 9, 9);
    });
    assert_eq!(
        line(&d, p).fragments[0].emphasis.as_ref().unwrap().color,
        Color::rgb(1, 2, 3)
    );
    let (d, p) = page("ab", |s| {
        s.text_emphasis_style = dots();
        s.color = Color::rgb(9, 9, 9);
    });
    assert_eq!(
        line(&d, p).fragments[0].emphasis.as_ref().unwrap().color,
        Color::rgb(9, 9, 9)
    );
}

#[test]
fn the_mark_count_is_capped() {
    let text = "a".repeat(crate::MAX_EMPHASIS_MARKS + 100);
    let (d, p) = page(&text, |s| {
        s.width = LPA::Px(1e7);
        s.text_emphasis_style = dots();
    });
    let m = line(&d, p).fragments[0].emphasis.clone().unwrap();
    assert_eq!(m.count, crate::MAX_EMPHASIS_MARKS);
}

#[test]
fn unmarked_characters() {
    use crate::emphasis::is_unmarked;
    for c in [
        ' ', '\t', '\n', '\u{A0}', '\u{3000}', ',', '.', '-', '_', '(', '\u{2014}', '\u{3002}',
        '\u{FF0C}', '\u{0}',
    ] {
        assert!(is_unmarked(c), "{c:?}");
    }
    for c in [
        'a', 'Z', '5', '$', '+', '=', '\u{4E00}', '\u{E9}', '\u{2044}',
    ] {
        assert!(!is_unmarked(c), "{c:?}");
    }
}
