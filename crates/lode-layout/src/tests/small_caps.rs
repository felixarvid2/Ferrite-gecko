//! `font-variant-caps: small-caps | all-small-caps`, synthesized (see `whitespace.rs`).
//!
//! The fake text system makes every character `0.5 * size` wide, so at 16px a full size letter is
//! 8px and a small capital (0.7 of the size, 11.2px) is 5.6px.

use super::*;
use lode_css::FontVariantCaps;

const FULL: f32 = 16.0;
const SMALL: f32 = 11.2;

fn caps_block(
    width: f32,
    caps: FontVariantCaps,
    f: impl FnOnce(&mut ComputedStyle),
) -> ComputedStyle {
    text_block(width, |s| {
        s.font_variant_caps = caps;
        f(s);
    })
}

/// `(text, font size)` of every fragment of the first line of `text` in a block.
fn fragments_of(
    text: &str,
    caps: FontVariantCaps,
    f: impl FnOnce(&mut ComputedStyle),
) -> Vec<(String, f32)> {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", caps_block(400.0, caps, f));
    d.text(p, text);
    let t = d.layout();
    get(&t, p).lines[0]
        .fragments
        .iter()
        .map(|f| (f.text.clone(), f.font_size))
        .collect()
}

fn frag(t: &str, size: f32) -> (String, f32) {
    (t.to_string(), size)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn lowercase_text_becomes_small_capitals() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(
        body,
        "p",
        caps_block(400.0, FontVariantCaps::SmallCaps, |_| {}),
    );
    d.text(p, "abc");
    let upper = d.el(
        body,
        "p",
        text_block(400.0, |s| s.text_transform = TextTransform::Uppercase),
    );
    d.text(upper, "abc");
    let t = d.layout();
    let f = &get(&t, p).lines[0].fragments;
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].text, "ABC");
    assert!(near(f[0].font_size, SMALL));
    // Narrower than full size uppercase, and the glyph advances match the small size.
    assert!(near(f[0].width, 3.0 * 5.6), "{}", f[0].width);
    assert!(f[0].width < get(&t, upper).lines[0].fragments[0].width);
    assert!(near(f[0].glyphs[0].x_advance, 5.6));
}

#[test]
fn mixed_case_shares_one_baseline_and_one_word() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(
        body,
        "p",
        caps_block(20.0, FontVariantCaps::SmallCaps, |_| {}),
    );
    d.text(p, "Hello wOrld");
    let t = d.layout();
    let lines = &get(&t, p).lines;
    // No break between the small and the full size parts of a word: "Hello" (30.4px) overflows
    // the 20px line instead of being split.
    assert_eq!(line_texts(get(&t, p)), ["HELLO", "WORLD"]);
    let first = &lines[0].fragments;
    assert_eq!(
        first
            .iter()
            .map(|f| (f.text.as_str(), f.font_size))
            .collect::<Vec<_>>(),
        [("H", FULL), ("ELLO", SMALL)]
    );
    assert_eq!(first[0].origin.y, first[1].origin.y, "one baseline");
    assert!(near(first[1].origin.x, 8.0));
    assert!(near(first[0].width + first[1].width, 8.0 + 4.0 * 5.6));
    let second = &lines[1].fragments;
    assert_eq!(
        second
            .iter()
            .map(|f| (f.text.as_str(), f.font_size))
            .collect::<Vec<_>>(),
        [("W", SMALL), ("O", FULL), ("RLD", SMALL)]
    );
}

#[test]
fn all_small_caps_shrinks_uppercase_too() {
    assert_eq!(
        fragments_of("Hello", FontVariantCaps::AllSmallCaps, |_| {}),
        [frag("HELLO", SMALL)]
    );
    assert_eq!(
        fragments_of("Hello", FontVariantCaps::SmallCaps, |_| {}),
        [frag("H", FULL), frag("ELLO", SMALL)]
    );
}

#[test]
fn non_letters_keep_their_size() {
    assert_eq!(
        fragments_of("a1b-c d", FontVariantCaps::SmallCaps, |_| {}),
        [
            frag("A", SMALL),
            frag("1", FULL),
            frag("B", SMALL),
            frag("-", FULL),
            frag("C", SMALL),
            frag(" ", FULL),
            frag("D", SMALL),
        ]
    );
    // Even with all-small-caps digits, punctuation and spaces stay.
    assert_eq!(
        fragments_of("A1 b", FontVariantCaps::AllSmallCaps, |_| {}),
        [frag("A", SMALL), frag("1 ", FULL), frag("B", SMALL)]
    );
}

#[test]
fn normal_is_untouched() {
    assert_eq!(
        fragments_of("Hello", FontVariantCaps::Normal, |_| {}),
        [frag("Hello", FULL)]
    );
}

#[test]
fn text_transform_applies_first() {
    // lowercase + small-caps: everything is a small capital.
    assert_eq!(
        fragments_of("HeLLo", FontVariantCaps::SmallCaps, |s| {
            s.text_transform = TextTransform::Lowercase;
        }),
        [frag("HELLO", SMALL)]
    );
    // uppercase + small-caps: no lowercase letters are left.
    assert_eq!(
        fragments_of("hello", FontVariantCaps::SmallCaps, |s| {
            s.text_transform = TextTransform::Uppercase;
        }),
        [frag("HELLO", FULL)]
    );
    // capitalize + small-caps: the first letter of each word is full size.
    assert_eq!(
        fragments_of("hello world", FontVariantCaps::SmallCaps, |s| {
            s.text_transform = TextTransform::Capitalize;
        }),
        [
            frag("H", FULL),
            frag("ELLO", SMALL),
            frag(" W", FULL),
            frag("ORLD", SMALL),
        ]
    );
    // The sharp s uppercases to two small capitals.
    assert_eq!(
        fragments_of("stra\u{df}e", FontVariantCaps::SmallCaps, |_| {}),
        [frag("STRASSE", SMALL)]
    );
}

#[test]
fn a_nested_element_keeps_its_own_caps() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(
        body,
        "p",
        caps_block(400.0, FontVariantCaps::SmallCaps, |_| {}),
    );
    d.text(p, "ab");
    let span = d.el(
        p,
        "span",
        ComputedStyle {
            font_variant_caps: FontVariantCaps::Normal,
            ..inline()
        },
    );
    d.text(span, "cd");
    d.text(p, "ef");
    let t = d.layout();
    let f = &get(&t, p).lines[0].fragments;
    let got: Vec<_> = f.iter().map(|f| (f.text.as_str(), f.font_size)).collect();
    assert_eq!(got, [("AB", SMALL), ("cd", FULL), ("EF", SMALL)]);
}

#[test]
fn small_caps_count_in_intrinsic_width() {
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(body, "p", text_block(400.0, |_| {}));
    d.text(p, "x");
    let ib_box = d.el(
        p,
        "span",
        ib_with(|s| s.font_variant_caps = FontVariantCaps::SmallCaps),
    );
    d.text(ib_box, "Hello");
    let t = d.layout();
    let w = find_any(get(&t, p), ib_box)
        .unwrap()
        .dimensions
        .content
        .width;
    assert!(near(w, 8.0 + 4.0 * 5.6), "{w}");
}

#[test]
fn small_caps_in_pre_and_with_letter_spacing() {
    assert_eq!(
        fragments_of("a b", FontVariantCaps::SmallCaps, |s| {
            s.white_space_collapse = WhiteSpace::Pre.collapse();
        }),
        [frag("A", SMALL), frag(" ", FULL), frag("B", SMALL)]
    );
    let mut d = Doc::new();
    let (_, body) = d.html_body();
    let p = d.el(
        body,
        "p",
        caps_block(400.0, FontVariantCaps::SmallCaps, |s| {
            s.letter_spacing = 2.0
        }),
    );
    d.text(p, "ab");
    let t = d.layout();
    assert!(near(
        get(&t, p).lines[0].fragments[0].width,
        2.0 * (5.6 + 2.0)
    ));
}
