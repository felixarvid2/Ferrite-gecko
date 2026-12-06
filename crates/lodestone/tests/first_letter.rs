//! End to end: `::first-letter` through the HTML parser, the cascade, layout and paint. Fragment
//! texts and sizes are read from the layout tree; colours from the rendered frame.

use lode_layout::{LayoutBox, Size};
use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

fn layout_tree(css: &str, body: &str) -> lode_layout::LayoutTree {
    let doc = lode_html::parse(&format!("<!DOCTYPE html><body>{body}"));
    let author = lode_css::parse_stylesheet(css, lode_css::Origin::Author);
    let styles = lode_css::compute_styles(&doc, &[lode_css::user_agent_stylesheet(), &author]);
    let fonts = lode_text::FontContext::with_bundled_fonts();
    lode_layout::layout(
        &doc,
        &styles,
        &fonts,
        Size {
            width: 800.0,
            height: 600.0,
        },
    )
}

/// `(text, font size, width)` of every fragment of the page, in tree order.
fn frags(css: &str, body: &str) -> Vec<(String, f32, f32)> {
    fn walk(b: &LayoutBox, out: &mut Vec<(String, f32, f32)>) {
        for l in &b.lines {
            for f in &l.fragments {
                out.push((f.text.clone(), f.font_size, f.width));
            }
        }
        for c in &b.children {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    if let Some(r) = &layout_tree(css, body).root {
        walk(r, &mut out);
    }
    out
}

fn texts(css: &str, body: &str) -> Vec<String> {
    frags(css, body).into_iter().map(|f| f.0).collect()
}

/// `(text, font size)` pairs.
fn sized(css: &str, body: &str) -> Vec<(String, f32)> {
    frags(css, body).into_iter().map(|f| (f.0, f.1)).collect()
}

const BIG: &str = "body{margin:0}p{margin:0}p::first-letter{font-size:40px}";

#[test]
fn the_first_letter_is_its_own_larger_fragment() {
    let f = frags(BIG, "<p>Hello world</p>");
    assert_eq!(f.len(), 2, "{f:?}");
    assert_eq!((f[0].0.as_str(), f[0].1), ("H", 40.0));
    assert_eq!((f[1].0.as_str(), f[1].1), ("ello world", 16.0));
    // The letter is wider than the same letter at 16px.
    let plain = frags("body{margin:0}p{margin:0}", "<p>H</p>");
    assert!(f[0].2 > plain[0].2 * 2.0, "{} vs {}", f[0].2, plain[0].2);
}

#[test]
fn the_legacy_single_colon_form_works() {
    let f = frags("p:first-letter{font-size:40px}", "<p>Hello</p>");
    assert_eq!((f[0].0.as_str(), f[0].1), ("H", 40.0));
}

#[test]
fn no_rule_no_split() {
    assert_eq!(texts("", "<p>Hello</p>"), ["Hello"]);
}

#[test]
fn punctuation_goes_with_the_letter() {
    assert_eq!(texts(BIG, "<p>\"Hello\"</p>"), ["\"H", "ello\""]);
    assert_eq!(texts(BIG, "<p>A. B</p>"), ["A.", " B"]);
    assert_eq!(
        texts(BIG, "<p>\u{201C}\u{BF}Hi</p>"),
        ["\u{201C}\u{BF}H", "i"]
    );
    // Digits count as the letter.
    assert_eq!(texts(BIG, "<p>1984</p>"), ["1", "984"]);
}

#[test]
fn preceding_white_space_is_skipped() {
    assert_eq!(texts(BIG, "<p>\n   Hello</p>"), ["H", "ello"]);
    assert_eq!(texts(BIG, "<p> <b>Hello</b></p>"), ["H", "ello"]);
}

#[test]
fn punctuation_alone_has_no_first_letter() {
    assert_eq!(texts(BIG, "<p>\" Hello</p>"), ["\" Hello"]);
    assert_eq!(texts(BIG, "<p>...</p>"), ["..."]);
}

#[test]
fn before_content_counts() {
    let css = format!("{BIG}p::before{{content:'Q'}}");
    let f = sized(&css, "<p>Hello</p>");
    assert_eq!((f[0].0.as_str(), f[0].1), ("Q", 40.0));
    assert_eq!(f[1].0, "Hello");
    // Leading punctuation in ::before continues into the text that follows.
    let css = format!("{BIG}p::before{{content:'\u{201C}'}}");
    let f = sized(&css, "<p>Hello</p>");
    assert_eq!(
        f.iter().map(|x| (x.0.as_str(), x.1)).collect::<Vec<_>>(),
        [("\u{201C}", 40.0), ("H", 40.0), ("ello", 16.0)]
    );
}

#[test]
fn it_descends_into_inline_elements_and_inherits_from_them() {
    let css = format!("{BIG}b{{font-weight:700}}");
    let f = frags(&css, "<p><b>Hello</b> there</p>");
    assert_eq!(f[0].0, "H");
    assert_eq!(f[1].0, "ello");
    // The letter is bold (inherited from <b>): wider than a regular one of the same size.
    let plain = frags(BIG, "<p>Hello there</p>");
    assert!(f[0].2 > plain[0].2, "{} vs {}", f[0].2, plain[0].2);
}

#[test]
fn it_descends_into_the_first_block_child() {
    let css = "body{margin:0}div{margin:0}#o::first-letter{font-size:40px}";
    let f = sized(
        css,
        "<div id=o><div><div>Hello</div></div><div>World</div></div>",
    );
    assert_eq!(
        f.iter().map(|x| (x.0.as_str(), x.1)).collect::<Vec<_>>(),
        [("H", 40.0), ("ello", 16.0), ("World", 16.0)]
    );
    // Empty blocks and white space are skipped.
    let f = sized(css, "<div id=o><div></div> <div>  Hello</div></div>");
    assert_eq!((f[0].0.as_str(), f[0].1), ("H", 40.0));
}

#[test]
fn it_does_not_descend_into_inline_blocks_tables_or_flex() {
    let css = "body{margin:0}#o::first-letter{font-size:40px}";
    for body in [
        "<div id=o><span style='display:inline-block'>Hello</span> world</div>",
        "<div id=o><table><tr><td>Hello</table></div>",
        "<div id=o><div style='display:flex'><div>Hello</div></div></div>",
        "<div id=o><br>Hello</div>",
        "<div id=o><ul><li>Hello</li></ul></div>",
    ] {
        let f = sized(css, body);
        assert!(!f.is_empty(), "{body}");
        assert!(
            f.iter().all(|f| f.1 == 16.0),
            "no big letter in {body}: {f:?}"
        );
    }
}

#[test]
fn an_empty_block_has_no_first_letter() {
    assert!(frags(BIG, "<p></p>").is_empty());
    assert!(sized(BIG, "<p>   </p>").iter().all(|f| f.1 == 16.0));
}

#[test]
fn the_inherited_properties_stay_inherited() {
    let css = "body{margin:0}p{margin:0;font-size:20px}p::first-letter{color:red}";
    let f = sized(css, "<p>Hello</p>");
    assert_eq!((f[0].0.as_str(), f[0].1), ("H", 20.0));
}

#[test]
fn text_transform_applies_to_the_letter_only() {
    let css = "p::first-letter{text-transform:uppercase}";
    assert_eq!(texts(css, "<p>hello</p>"), ["H", "ello"]);
}

#[test]
fn properties_that_do_not_apply_are_ignored() {
    // `width` and `display` do not apply to ::first-letter: the letter stays inline text.
    let f = frags("p::first-letter{width:300px;display:block}", "<p>Hello</p>");
    assert_eq!(f[0].0, "H");
    assert!(f[0].2 < 100.0);
    assert_eq!(f.len(), 2);
}

fn render(css: &str, body: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 300,
            height: 100,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(
        &format!("<!DOCTYPE html><style>body{{margin:0;background:#fff}}{css}</style>{body}"),
        Url::parse("https://example.test/").unwrap(),
    );
    view.render()
}

fn red_columns(f: &Frame) -> Option<(u32, u32)> {
    let mut min = u32::MAX;
    let mut max = 0;
    for y in 0..f.height {
        for x in 0..f.width {
            let i = ((y * f.width + x) * 4) as usize;
            if f.rgba[i] > 200 && f.rgba[i + 1] < 60 && f.rgba[i + 2] < 60 {
                min = min.min(x);
                max = max.max(x);
            }
        }
    }
    (min != u32::MAX).then_some((min, max))
}

#[test]
fn only_the_letter_is_red() {
    let f = render(
        "p{margin:0;font-size:40px;color:#000}p::first-letter{color:red}",
        "<p>HHHH</p>",
    );
    let (a, b) = red_columns(&f).expect("a red letter");
    // One 40px "H" is about 29px wide; four of them would be four times as wide.
    assert!(a < 5 && b - a < 45, "{a}..{b}");
    let none = render("p{margin:0;font-size:40px;color:#000}", "<p>HHHH</p>");
    assert!(red_columns(&none).is_none());
}

#[test]
fn background_and_padding_make_a_box_around_the_letter() {
    let f = render(
        "p{margin:0;font-size:20px;color:#000}p::first-letter{background:red;padding:0 10px}",
        "<p>HHHH</p>",
    );
    let (a, b) = red_columns(&f).expect("a red box");
    // The box is the letter plus 10px of padding on both sides.
    assert!(a == 0 && (30..60).contains(&b), "{a}..{b}");
}

#[test]
fn first_letter_underline_offset_applies_to_its_own_underline() {
    // The letter's own underline takes the offset from the `::first-letter` rule.
    let css = "p { font-size: 40px; color: black }
               p::first-letter { text-decoration: underline red; text-underline-offset: 12px }";
    let shifted = layout_tree(css, "<p>Abc</p>");
    let plain = layout_tree(
        "p { font-size: 40px; color: black }
         p::first-letter { text-decoration: underline red }",
        "<p>Abc</p>",
    );
    fn first_underline(b: &LayoutBox) -> Option<f32> {
        for l in &b.lines {
            for f in &l.fragments {
                if let Some(d) = f.decorations.first() {
                    return Some(d.y);
                }
            }
        }
        b.children.iter().find_map(first_underline)
    }
    let a = first_underline(shifted.root.as_ref().unwrap()).expect("underline");
    let b = first_underline(plain.root.as_ref().unwrap()).expect("underline");
    assert!(
        a > b,
        "offset underline {a} should sit below the default {b}"
    );
}
