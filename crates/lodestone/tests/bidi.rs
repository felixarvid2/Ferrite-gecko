//! End to end: bidirectional text (`direction`, `unicode-bidi`, the `dir` attribute, `<bdo>`,
//! `<bdi>`) through parse, cascade, layout and paint. Glyph order is checked by the position of
//! coloured words.

use std::time::Instant;

use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, View, ViewConfig};

fn render(html: &str, w: u32, h: u32) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view: View = engine.create_view(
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

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const GREEN: [u8; 3] = [0, 160, 0];

/// Whether `p` is (an anti-aliased edge of) the pure colour `c`: its own channels clearly
/// exceed the others (white and black text never do).
fn is_color(p: [u8; 4], c: [u8; 3]) -> bool {
    let v = |i: usize| i32::from(p[i]);
    let own = (0..3).filter(|&i| c[i] > 0).collect::<Vec<_>>();
    let other = (0..3).filter(|&i| c[i] == 0).collect::<Vec<_>>();
    own.iter().all(|&i| other.iter().all(|&j| v(i) > v(j) + 40))
}

/// Leftmost and rightmost x with a pixel of colour `c`.
fn extent(f: &Frame, c: [u8; 3]) -> Option<(u32, u32)> {
    let hit = |x: u32| (0..f.height).any(|y| is_color(px(f, x, y), c));
    let lo = (0..f.width).find(|&x| hit(x))?;
    let hi = (0..f.width).rev().find(|&x| hit(x))?;
    Some((lo, hi))
}

/// Leftmost and rightmost x of any inked (not nearly white) pixel.
fn ink(f: &Frame) -> Option<(u32, u32)> {
    let dark = |x: u32| {
        (0..f.height).any(|y| {
            let p = px(f, x, y);
            p[0].min(p[1]).min(p[2]) < 128
        })
    };
    let lo = (0..f.width).find(|&x| dark(x))?;
    let hi = (0..f.width).rev().find(|&x| dark(x))?;
    Some((lo, hi))
}

const HEB1: &str = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}"; // shalom
const HEB2: &str = "\u{5e2}\u{5d5}\u{5dc}\u{5dd}"; // olam
const ARA: &str = "\u{645}\u{631}\u{62d}\u{628}\u{627}"; // marhaba

fn page(body_attrs: &str, css: &str, body: &str) -> String {
    format!(
        "<!DOCTYPE html><meta charset=utf-8><style>body{{margin:0;font-size:28px}}\
         p{{margin:0;width:400px}}{css}</style><body {body_attrs}>{body}</body>"
    )
}

#[test]
fn rtl_paragraph_is_right_aligned_and_words_run_right_to_left() {
    // Logical order red, blue, green: visually green, blue, red from left to right.
    let html = page(
        "",
        "p{direction:rtl}.r{color:#f00}.b{color:#00f}.g{color:#00a000}",
        &format!(
            "<p><span class=r>{HEB1}</span> <span class=b>{HEB2}</span> <span class=g>{ARA}</span></p>"
        ),
    );
    let f = render(&html, 400, 60);
    let (r, b, g) = (
        extent(&f, RED).unwrap(),
        extent(&f, BLUE).unwrap(),
        extent(&f, GREEN).unwrap(),
    );
    assert!(g.1 < b.0 && b.1 < r.0, "g {g:?} b {b:?} r {r:?}");
    // `text-align: start` is the right edge in a right-to-left block.
    let (_, right) = ink(&f).unwrap();
    assert!((385..400).contains(&right), "right ink {right}");
}

#[test]
fn ltr_paragraph_with_hebrew_keeps_word_order_and_left_alignment() {
    let html = page(
        "",
        ".r{color:#f00}.b{color:#00f}",
        &format!("<p><span class=r>{HEB1}</span> <span class=b>{HEB2}</span></p>"),
    );
    let f = render(&html, 400, 60);
    // Two Hebrew words in an LTR paragraph read right to left as a run: blue is left of red.
    let (r, b) = (extent(&f, RED).unwrap(), extent(&f, BLUE).unwrap());
    assert!(b.1 < r.0, "b {b:?} r {r:?}");
    let (left, _) = ink(&f).unwrap();
    assert!(left < 8, "left ink {left}");
}

#[test]
fn embedded_latin_word_keeps_its_letter_order_in_an_rtl_paragraph() {
    // A red and a blue letter form one left-to-right word inside the Hebrew text.
    let html = page(
        "",
        "p{direction:rtl}.r{color:#f00}.b{color:#00f}.g{color:#00a000}",
        &format!(
            "<p><span class=g>{HEB1}</span> <span class=r>HH</span><span class=b>HH</span> {HEB2}</p>"
        ),
    );
    let f = render(&html, 400, 60);
    let (r, b, g) = (
        extent(&f, RED).unwrap(),
        extent(&f, BLUE).unwrap(),
        extent(&f, GREEN).unwrap(),
    );
    // Red before blue within the word, and the word is left of the first Hebrew word.
    assert!(r.1 < b.0, "r {r:?} b {b:?}");
    assert!(b.1 < g.0, "b {b:?} g {g:?}");
}

#[test]
fn text_align_start_and_end_follow_direction() {
    let css = ".r{color:#f00}";
    let ltr_start = render(
        &page(
            "",
            &format!("{css}p{{text-align:start}}"),
            "<p class=r>HH</p>",
        ),
        400,
        60,
    );
    let ltr_end = render(
        &page(
            "",
            &format!("{css}p{{text-align:end}}"),
            "<p class=r>HH</p>",
        ),
        400,
        60,
    );
    let rtl_start = render(
        &page(
            "",
            &format!("{css}p{{direction:rtl;text-align:start}}"),
            "<p class=r>HH</p>",
        ),
        400,
        60,
    );
    let rtl_end = render(
        &page(
            "",
            &format!("{css}p{{direction:rtl;text-align:end}}"),
            "<p class=r>HH</p>",
        ),
        400,
        60,
    );
    assert!(extent(&ltr_start, RED).unwrap().0 < 8);
    assert!(extent(&ltr_end, RED).unwrap().1 > 385);
    assert!(extent(&rtl_start, RED).unwrap().1 > 385);
    assert!(extent(&rtl_end, RED).unwrap().0 < 8);
    // An explicit `left` stays on the left in a right-to-left block.
    let rtl_left = render(
        &page(
            "",
            &format!("{css}p{{direction:rtl;text-align:left}}"),
            "<p class=r>HH</p>",
        ),
        400,
        60,
    );
    assert!(extent(&rtl_left, RED).unwrap().0 < 8);
}

#[test]
fn dir_attribute_and_dir_auto() {
    let css = ".r{color:#f00}";
    let rtl = render(&page("", css, "<p dir=rtl class=r>HH</p>"), 400, 60);
    assert!(
        extent(&rtl, RED).unwrap().1 > 385,
        "dir=rtl is right aligned"
    );
    let auto_heb = render(
        &page("", css, &format!("<p dir=auto class=r>{HEB1}</p>")),
        400,
        60,
    );
    assert!(extent(&auto_heb, RED).unwrap().1 > 385, "auto + Hebrew");
    let auto_lat = render(&page("", css, "<p dir=auto class=r>HH</p>"), 400, 60);
    assert!(extent(&auto_lat, RED).unwrap().0 < 8, "auto + Latin");
    // The first strong character decides, not the first character.
    let auto_digits = render(
        &page("", css, &format!("<p dir=auto class=r>123 {HEB1}</p>")),
        400,
        60,
    );
    assert!(
        extent(&auto_digits, RED).unwrap().1 > 385,
        "auto skips digits"
    );
    let none = render(&page("", css, "<p dir=auto class=r>123</p>"), 400, 60);
    assert!(
        extent(&none, RED).unwrap().0 < 8,
        "auto without strong text is ltr"
    );
}

#[test]
fn bdo_overrides_the_order_of_latin_letters() {
    let css = ".r{color:#f00}.b{color:#00f}";
    let plain = render(
        &page(
            "",
            css,
            "<p><span class=r>H</span><span class=b>H</span></p>",
        ),
        400,
        60,
    );
    let (r, b) = (extent(&plain, RED).unwrap(), extent(&plain, BLUE).unwrap());
    assert!(r.1 < b.0, "plain: red then blue");
    let bdo = render(
        &page(
            "",
            css,
            "<p><bdo dir=rtl><span class=r>H</span><span class=b>H</span></bdo></p>",
        ),
        400,
        60,
    );
    let (r, b) = (extent(&bdo, RED).unwrap(), extent(&bdo, BLUE).unwrap());
    assert!(b.1 < r.0, "bdo rtl: blue then red; r {r:?} b {b:?}");
    // `unicode-bidi: bidi-override` on a plain span does the same.
    let span = render(
        &page(
            "",
            css,
            "<p><span style='direction:rtl;unicode-bidi:bidi-override'><span class=r>H</span><span class=b>H</span></span></p>",
        ),
        400,
        60,
    );
    let (r, b) = (extent(&span, RED).unwrap(), extent(&span, BLUE).unwrap());
    assert!(b.1 < r.0, "override span; r {r:?} b {b:?}");
}

#[test]
fn bdi_isolates_its_content_from_the_surrounding_text() {
    // In an RTL paragraph, user-supplied Latin text in a bdi keeps its direction (left to
    // right, red before blue) without disturbing the order of the words around it.
    let css = "p{direction:rtl}.r{color:#f00}.b{color:#00f}.g{color:#00a000}";
    let html = page(
        "",
        css,
        &format!(
            "<p><span class=g>{HEB1}</span> <bdi><span class=r>HH</span><span class=b>HH</span></bdi> <span class=g>{HEB2}</span></p>"
        ),
    );
    let f = render(&html, 400, 60);
    let (r, b) = (extent(&f, RED).unwrap(), extent(&f, BLUE).unwrap());
    assert!(r.1 < b.0);
}

#[test]
fn rtl_paragraph_wraps_in_logical_order_and_each_line_is_aligned_right() {
    // Words overflow one line: the first logical words are on the first line, at the right.
    let words: Vec<String> = (0..6).map(|_| HEB1.to_string()).collect();
    let html = page(
        "",
        "p{direction:rtl;width:200px}",
        &format!("<p>{}</p>", words.join(" ")),
    );
    let f = render(&html, 200, 200);
    let (_, right) = ink(&f).unwrap();
    assert!(right > 190, "{right}");
    // More than one line: ink below the first line.
    let second = (40..80).any(|y| (0..200).any(|x| px(&f, x, y)[0] < 128));
    assert!(second, "the text wraps");
}

#[test]
fn rtl_text_indent_is_at_the_right_edge() {
    let css = "p{direction:rtl;text-indent:60px}.r{color:#f00}";
    let f = render(&page("", css, "<p class=r>HH</p>"), 400, 60);
    let (_, right) = extent(&f, RED).unwrap();
    assert!(
        (320..345).contains(&right),
        "indent keeps the text 60px from the right edge: {right}"
    );
}

#[test]
fn list_marker_is_on_the_right_in_an_rtl_list() {
    let html = page(
        "",
        "ul{margin:0;padding:0 40px 0 0;list-style:disc}li{color:#f00;direction:rtl;width:300px}",
        "<ul dir=rtl><li>HH</li></ul>",
    );
    let f = render(&html, 400, 60);
    let (_, right) = extent(&f, RED).unwrap();
    // The li is 300px wide: its text ends at 300 and the bullet sits right of that.
    assert!(right > 305, "bullet right of the content: {right}");
}

#[test]
fn inline_box_background_follows_an_rtl_run() {
    // A background span inside RTL text: the red box spans the span's glyphs, not the line start.
    let html = page(
        "",
        "p{direction:rtl}span{background:#f00;color:#fff}",
        &format!("<p>{HEB1} <span>{HEB2}</span> {HEB1}</p>"),
    );
    let f = render(&html, 400, 60);
    let (lo, hi) = extent(&f, RED).unwrap();
    assert!(hi - lo > 40 && hi - lo < 120, "box width {}", hi - lo);
    assert!(lo > 100 && hi < 395, "box {lo}..{hi}");
}

#[test]
fn plaintext_block_takes_its_direction_from_its_first_strong_character() {
    let css = ".r{color:#f00}.b{color:#00f}";
    let body = format!(
        "<p style='unicode-bidi:plaintext'><span class=r>{HEB1}</span> <span class=b>HH</span></p>"
    );
    let f = render(&page("", css, &body), 400, 60);
    let (r, b) = (extent(&f, RED).unwrap(), extent(&f, BLUE).unwrap());
    // The paragraph is right to left (Hebrew first): the Latin word is left of the Hebrew one.
    assert!(b.1 < r.0, "plaintext rtl: r {r:?} b {b:?}");
    let body = format!("<p><span class=r>{HEB1}</span> <span class=b>HH</span></p>");
    let f = render(&page("", css, &body), 400, 60);
    let (r, b) = (extent(&f, RED).unwrap(), extent(&f, BLUE).unwrap());
    assert!(r.1 < b.0, "ltr: r {r:?} b {b:?}");
}

#[test]
fn hostile_deep_nesting_and_long_mixed_lines_finish_quickly() {
    let start = Instant::now();
    // 5000 nested <bdo>/<span dir> and a long mixed line.
    let mut s = String::new();
    for i in 0..5000 {
        s.push_str(if i % 2 == 0 {
            "<bdo dir=rtl>"
        } else {
            "<span dir=ltr>"
        });
        s.push('a');
    }
    s.push_str(HEB1);
    for i in (0..5000).rev() {
        s.push_str(if i % 2 == 0 { "</bdo>" } else { "</span>" });
    }
    let nested = page("", "p{width:300px}", &format!("<p>{s}</p>"));
    let _ = render(&nested, 300, 200);
    let mut long = String::new();
    for i in 0..20000 {
        long.push_str(if i % 2 == 0 { "abc " } else { HEB1 });
        long.push(' ');
    }
    let mixed = page(
        "",
        "p{width:300px;direction:rtl}",
        &format!("<p>{long}</p>"),
    );
    let _ = render(&mixed, 300, 200);
    let mut runs = String::new();
    for _ in 0..3000 {
        runs.push_str("<b>a</b><i>\u{5d0}</i>");
    }
    let many = page(
        "",
        "p{width:3000px;white-space:nowrap}",
        &format!("<p>{runs}</p>"),
    );
    let _ = render(&many, 300, 100);
    assert!(
        start.elapsed().as_secs() < 60,
        "hostile bidi input took {:?}",
        start.elapsed()
    );
}
