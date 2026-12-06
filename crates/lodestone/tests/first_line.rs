//! End to end: `::first-line` through the HTML parser, the cascade, layout and paint. Fragments
//! are read from the layout tree (per line), colours from the rendered frame.

use lode_css::Color;
use lode_layout::{LayoutBox, Size};
use lodestone::{AllowAll, Engine, EngineConfig, Frame, Url, ViewConfig};

const RED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};
const BLACK: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 255,
};
const GREEN: Color = Color {
    r: 0,
    g: 128,
    b: 0,
    a: 255,
};
const BLUE: Color = Color {
    r: 0,
    g: 0,
    b: 255,
    a: 255,
};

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

#[derive(Debug, Clone, PartialEq)]
struct Frag {
    text: String,
    size: f32,
    color: Color,
    x: f32,
    width: f32,
    underlined: bool,
}

/// The fragments of every line of the page, line by line in tree order.
fn lines(css: &str, body: &str) -> Vec<Vec<Frag>> {
    fn walk(b: &LayoutBox, out: &mut Vec<Vec<Frag>>) {
        for l in &b.lines {
            for a in &l.atomics {
                walk(&a.layout, out);
            }
            out.push(
                l.fragments
                    .iter()
                    .map(|f| Frag {
                        text: f.text.clone(),
                        size: f.font_size,
                        color: f.color,
                        x: f.origin.x,
                        width: f.width,
                        underlined: !f.decorations.is_empty(),
                    })
                    .collect(),
            );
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

fn line_text(l: &[Frag]) -> String {
    l.iter().map(|f| f.text.as_str()).collect()
}

/// The text of every line, trimmed.
fn texts(css: &str, body: &str) -> Vec<String> {
    lines(css, body)
        .iter()
        .map(|l| line_text(l).trim().to_string())
        .collect()
}

/// Line heights from the layout tree.
fn line_heights(css: &str, body: &str) -> Vec<f32> {
    fn walk(b: &LayoutBox, out: &mut Vec<f32>) {
        for l in &b.lines {
            out.push(l.rect.height);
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

const BASE: &str = "body{margin:0}p,div{margin:0}";
const TEXT: &str = "aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm nnn ooo ppp";

fn narrow(extra: &str) -> String {
    format!("{BASE}p{{width:200px}}{extra}")
}

// ---- Which line, which style

#[test]
fn only_the_first_line_gets_the_style() {
    let css = narrow("p::first-line{color:red;font-weight:700}");
    let l = lines(&css, &format!("<p>{TEXT}</p>"));
    assert!(l.len() >= 3, "{l:?}");
    assert!(l[0].iter().all(|f| f.color == RED), "{:?}", l[0]);
    for rest in &l[1..] {
        assert!(rest.iter().all(|f| f.color == BLACK), "{rest:?}");
    }
    // Bold is wider than regular: the first line holds fewer words than a regular one.
    let plain = lines(&narrow(""), &format!("<p>{TEXT}</p>"));
    assert!(line_text(&l[0]).len() <= line_text(&plain[0]).len());
}

#[test]
fn the_legacy_single_colon_form_works() {
    let l = lines(
        &narrow("p:first-line{color:red}"),
        &format!("<p>{TEXT}</p>"),
    );
    assert!(l[0].iter().all(|f| f.color == RED));
    assert!(l[1].iter().all(|f| f.color == BLACK));
}

#[test]
fn a_bigger_first_line_font_changes_where_the_line_breaks() {
    let plain = texts(&narrow(""), &format!("<p>{TEXT}</p>"));
    let big_css = narrow("p::first-line{font-size:32px}");
    let big = texts(&big_css, &format!("<p>{TEXT}</p>"));
    assert!(
        big[0].len() < plain[0].len(),
        "fewer words fit: {:?} vs {:?}",
        big[0],
        plain[0]
    );
    // The rest is laid out with the normal font: its lines hold as much as normal lines.
    let l = lines(&big_css, &format!("<p>{TEXT}</p>"));
    assert!(l[0].iter().all(|f| f.size == 32.0), "{:?}", l[0]);
    for rest in &l[1..] {
        assert!(rest.iter().all(|f| f.size == 16.0), "{rest:?}");
    }
    // Nothing is lost or repeated.
    let all: Vec<&str> = big.iter().flat_map(|l| l.split(' ')).collect();
    let want: Vec<&str> = TEXT.split(' ').collect();
    assert_eq!(all, want);
    // The first line fits its box.
    let first_w: f32 = l[0].iter().map(|f| f.width).sum();
    assert!(first_w <= 200.5, "{first_w}");
}

#[test]
fn a_smaller_first_line_font_fits_more() {
    let plain = texts(&narrow(""), &format!("<p>{TEXT}</p>"));
    let small = texts(
        &narrow("p::first-line{font-size:8px}"),
        &format!("<p>{TEXT}</p>"),
    );
    assert!(small[0].len() > plain[0].len(), "{small:?}");
}

#[test]
fn a_single_line_block_is_all_first_line() {
    let l = lines(&narrow("p::first-line{color:red}"), "<p>aaa bbb</p>");
    assert_eq!(l.len(), 1);
    assert!(l[0].iter().all(|f| f.color == RED));
}

#[test]
fn a_forced_break_ends_the_first_line() {
    let l = lines(
        &narrow("p::first-line{color:red}"),
        "<p>aaa bbb<br>ccc ddd</p>",
    );
    assert_eq!(l.len(), 2);
    assert!(l[0].iter().all(|f| f.color == RED), "{:?}", l[0]);
    assert!(l[1].iter().all(|f| f.color == BLACK), "{:?}", l[1]);
    // Also with preserved line feeds.
    let l = lines(
        &narrow("p{white-space:pre}p::first-line{color:red}"),
        "<p>aaa bbb\nccc ddd</p>",
    );
    assert_eq!(l.len(), 2);
    assert!(l[0].iter().all(|f| f.color == RED), "{:?}", l[0]);
    assert!(l[1].iter().all(|f| f.color == BLACK), "{:?}", l[1]);
}

#[test]
fn a_run_of_spaces_at_the_break_is_not_lost_or_repeated() {
    let css = narrow("p::first-line{font-size:32px}");
    let t = texts(
        &css,
        "<p>aaa      bbb      ccc      ddd      eee fff ggg hhh</p>",
    );
    let joined = t.join(" ");
    let words: Vec<&str> = joined.split_whitespace().collect();
    assert_eq!(
        words,
        ["aaa", "bbb", "ccc", "ddd", "eee", "fff", "ggg", "hhh"]
    );
}

// ---- Inline elements

#[test]
fn elements_with_their_own_colour_keep_it() {
    let css = narrow("p::first-line{color:red} span{color:green}");
    let l = lines(&css, "<p>aaa <span>bbb</span> ccc</p>");
    assert_eq!(l.len(), 1);
    let by_text = |t: &str| l[0].iter().find(|f| f.text.contains(t)).unwrap().color;
    assert_eq!(by_text("aaa"), RED);
    assert_eq!(by_text("bbb"), GREEN);
    assert_eq!(by_text("ccc"), RED);
}

#[test]
fn an_element_that_declares_the_initial_colour_keeps_it() {
    // Own declarations win even when the value equals the one the element would inherit.
    let css = narrow("p::first-line{color:red} span{color:#000}");
    let l = lines(&css, "<p>aaa <span>bbb</span></p>");
    let c = |t: &str| l[0].iter().find(|f| f.text.contains(t)).unwrap().color;
    assert_eq!(c("aaa"), RED);
    assert_eq!(c("bbb"), BLACK);
}

#[test]
fn elements_inherit_the_first_line_style() {
    let css = narrow("p::first-line{color:red;font-size:24px}");
    let l = lines(&css, "<p>aaa <b>bbb</b> <i>ccc</i></p>");
    for f in &l[0] {
        assert_eq!((f.color, f.size), (RED, 24.0), "{f:?}");
    }
}

#[test]
fn relative_font_sizes_of_elements_follow_the_first_line() {
    let css = narrow("p::first-line{font-size:20px} span{font-size:2em}");
    let l = lines(&css, "<p>aaa <span>bbb</span></p>");
    let sz = |t: &str| l[0].iter().find(|f| f.text.contains(t)).unwrap().size;
    assert_eq!(sz("aaa"), 20.0);
    assert_eq!(sz("bbb"), 40.0);
    // Off the first line the span is relative to the paragraph.
    let l = lines(
        &format!("{}p{{width:30px}}", css),
        "<p>aaa <span>bbb ccc ddd</span></p>",
    );
    assert!(l.len() > 1);
    let last = l.last().unwrap();
    assert!(last.iter().any(|f| f.size == 32.0), "{last:?}");
}

#[test]
fn an_element_spanning_the_end_of_the_first_line_changes_style_at_the_break() {
    let css = narrow("p::first-line{color:red;font-size:24px}");
    let l = lines(
        &css,
        "<p>aaa bbb <b>ccc ddd eee fff ggg hhh iii jjj kkk</b> lll</p>",
    );
    assert!(l.len() >= 2);
    let last_first = l[0].last().unwrap();
    assert_eq!(last_first.color, RED);
    let first_second = &l[1][0];
    assert_eq!(first_second.color, BLACK);
    assert_eq!(first_second.size, 16.0);
    assert!(l[1].iter().all(|f| f.color == BLACK));
}

#[test]
fn inline_element_boxes_on_the_first_line_follow_the_first_line_font() {
    // The padding of a span is sized in its own (first-line) font: 1em = the first-line size.
    let css = narrow("p::first-line{font-size:30px} span{padding:0 1em}");
    let l = lines(&css, "<p><span>a</span>b</p>");
    let a = &l[0][0];
    let b = &l[0][1];
    assert!((b.x - a.x - a.width - 30.0).abs() < 1.0, "{a:?} {b:?}");
    // Without the rule: 16px of padding.
    let l = lines(&narrow("span{padding:0 1em}"), "<p><span>a</span>b</p>");
    let (a, b) = (&l[0][0], &l[0][1]);
    assert!((b.x - a.x - a.width - 16.0).abs() < 1.0, "{a:?} {b:?}");
}

#[test]
fn generated_content_on_the_first_line_is_styled() {
    let css = narrow("p::first-line{color:red}p::before{content:'Q '}p::after{content:' Z'}");
    let l = lines(&css, "<p>aaa</p>");
    assert!(l[0].iter().all(|f| f.color == RED), "{:?}", l[0]);
    assert_eq!(texts(&css, "<p>aaa</p>"), ["Q aaa Z"]);
}

// ---- Which blocks

#[test]
fn it_applies_to_list_items_table_cells_inline_blocks_and_flow_roots() {
    let css = format!(
        "{BASE}li::first-line,td::first-line,.ib::first-line,.fr::first-line{{color:red}}.ib{{display:inline-block;width:100px}}.fr{{display:flow-root}}"
    );
    for body in [
        "<ul><li>aaa bbb</li></ul>",
        "<table><tr><td>aaa bbb</table>",
        "<div class=ib>aaa bbb</div>",
        "<div class=fr>aaa bbb</div>",
    ] {
        let l = lines(&css, body);
        assert!(l.iter().flatten().any(|f| f.color == RED), "{body}: {l:?}");
    }
}

#[test]
fn it_does_not_apply_to_inline_elements() {
    let l = lines(
        &narrow("span::first-line{color:red}"),
        "<p><span>aaa bbb</span></p>",
    );
    assert!(l[0].iter().all(|f| f.color == BLACK));
}

#[test]
fn it_goes_into_the_first_block_child() {
    let css = format!("{BASE}div{{width:200px}}#o::first-line{{color:red}}");
    let l = lines(
        &css,
        &format!("<div id=o><div><div>{TEXT}</div></div><div>second block</div></div>"),
    );
    assert!(l.len() >= 3, "{l:?}");
    assert!(l[0].iter().all(|f| f.color == RED), "{:?}", l[0]);
    assert!(l[1].iter().all(|f| f.color == BLACK), "{:?}", l[1]);
    let last = l.last().unwrap();
    assert_eq!(line_text(last), "second block");
    assert!(last.iter().all(|f| f.color == BLACK));
}

#[test]
fn it_skips_empty_blocks_and_floats_on_the_way() {
    let css = format!("{BASE}#o::first-line{{color:red}}");
    let l = lines(
        &css,
        "<div id=o><div></div><div style='float:left'>fl</div><div>  </div><div>real text</div></div>",
    );
    let real = l.iter().flatten().find(|f| f.text == "real text").unwrap();
    assert_eq!(real.color, RED);
    let fl = l.iter().flatten().find(|f| f.text == "fl").unwrap();
    assert_eq!(fl.color, BLACK);
}

#[test]
fn an_inner_block_with_its_own_rule_wins() {
    let css = format!("{BASE}#o::first-line{{color:red}}#i::first-line{{color:blue}}");
    let l = lines(&css, "<div id=o><div id=i>text</div></div>");
    assert!(l[0].iter().all(|f| f.color == BLUE), "{:?}", l[0]);
}

#[test]
fn it_does_not_reach_into_inline_blocks_tables_floats_or_positioned_boxes() {
    let css = format!("{BASE}#o::first-line{{color:red}}");
    let l = lines(
        &css,
        "<div id=o><span style='display:inline-block'>in</span> out</div>",
    );
    let c = |t: &str| {
        l.iter()
            .flatten()
            .find(|f| f.text.contains(t))
            .unwrap()
            .color
    };
    assert_eq!(c("in"), BLACK);
    assert_eq!(c("out"), RED);
    // A table first: the first line is the table's, not the block's.
    let l = lines(&css, "<div id=o><table><tr><td>cell</table>after</div>");
    assert!(
        l.iter().flatten().all(|f| f.color == BLACK),
        "no first line: {l:?}"
    );
    // A flex container, a list or an absolutely positioned child before the text.
    let l = lines(
        &css,
        "<div id=o><div style='position:absolute'>abs</div>text</div>",
    );
    let c = |t: &str| {
        l.iter()
            .flatten()
            .find(|f| f.text.contains(t))
            .unwrap()
            .color
    };
    assert_eq!(c("abs"), BLACK);
    assert_eq!(c("text"), RED);
}

// ---- Properties

#[test]
fn properties_that_do_not_apply_are_ignored() {
    let plain = lines(&narrow(""), &format!("<p>{TEXT}</p>"));
    let css = narrow(
        "p::first-line{margin-left:50px;padding:10px;border:3px solid red;width:50px;height:80px;display:block;float:right;position:absolute;white-space:nowrap;text-align:right;text-indent:40px;vertical-align:top}",
    );
    let l = lines(&css, &format!("<p>{TEXT}</p>"));
    assert_eq!(l, plain);
    assert_eq!(
        line_heights(&css, &format!("<p>{TEXT}</p>")),
        line_heights(&narrow(""), &format!("<p>{TEXT}</p>"))
    );
}

#[test]
fn text_transform_and_decoration_apply_to_the_first_line_only() {
    let css = narrow("p::first-line{text-transform:uppercase;text-decoration:underline}");
    let t = texts(&css, &format!("<p>{TEXT}</p>"));
    assert_eq!(t[0], t[0].to_uppercase());
    assert!(t[1].chars().all(|c| !c.is_uppercase()), "{t:?}");
    let l = lines(&css, &format!("<p>{TEXT}</p>"));
    assert!(l[0].iter().all(|f| f.underlined));
    assert!(l[1].iter().all(|f| !f.underlined));
    // Nothing is lost: the same words in the same order.
    let all: Vec<String> = t
        .iter()
        .flat_map(|l| l.split(' '))
        .map(|w| w.to_lowercase())
        .collect();
    assert_eq!(all.join(" "), TEXT);
}

#[test]
fn letter_and_word_spacing_apply_to_the_first_line() {
    let css = narrow("p::first-line{letter-spacing:5px}");
    let plain = lines(&narrow(""), "<p>aaa bbb</p>");
    let spaced = lines(&css, "<p>aaa bbb</p>");
    let w = |l: &Vec<Vec<Frag>>| l[0].iter().map(|f| f.width).sum::<f32>();
    assert!(
        w(&spaced) > w(&plain) + 20.0,
        "{} vs {}",
        w(&spaced),
        w(&plain)
    );
}

#[test]
fn line_height_changes_the_first_line_box_only() {
    let css = narrow("p::first-line{line-height:60px}");
    let h = line_heights(&css, &format!("<p>{TEXT}</p>"));
    let plain = line_heights(&narrow(""), &format!("<p>{TEXT}</p>"));
    assert_eq!(h[0], 60.0, "{h:?}");
    assert_eq!(h[1], plain[1]);
    assert!(h.len() >= 2);
}

#[test]
fn a_bigger_font_makes_a_taller_first_line() {
    let css = narrow("p::first-line{font-size:40px}");
    let h = line_heights(&css, &format!("<p>{TEXT}</p>"));
    let plain = line_heights(&narrow(""), &format!("<p>{TEXT}</p>"));
    assert!(h[0] > plain[0] * 2.0, "{h:?} vs {plain:?}");
    assert_eq!(h[1], plain[1]);
}

#[test]
fn custom_properties_work_in_first_line_rules() {
    let css = narrow("p{--c:red}p::first-line{color:var(--c)}");
    let l = lines(&css, "<p>aaa</p>");
    assert_eq!(l[0][0].color, RED);
}

#[test]
fn the_first_line_is_justified_like_any_wrapped_line() {
    let css = narrow("p{text-align:justify}p::first-line{color:red}");
    let l = lines(&css, &format!("<p>{TEXT}</p>"));
    let last = l[0].last().unwrap();
    let right = last.x + last.width;
    assert!(
        (right - 200.0).abs() < 1.5,
        "first line reaches the right edge: {right}"
    );
    let plain = lines(&narrow("p{text-align:justify}"), &format!("<p>{TEXT}</p>"));
    let plast = plain[0].last().unwrap();
    assert!((plast.x + plast.width - right).abs() < 1.5);
}

#[test]
fn text_indent_still_applies_to_the_first_line() {
    let l = lines(
        &narrow("p{text-indent:30px}p::first-line{color:red}"),
        &format!("<p>{TEXT}</p>"),
    );
    assert!((l[0][0].x - 30.0).abs() < 0.5, "{}", l[0][0].x);
    assert!(l[1][0].x < 1.0);
}

// ---- With ::first-letter

#[test]
fn the_first_letter_wins_over_the_first_line_for_the_letter() {
    let css =
        narrow("p::first-line{color:blue;font-size:20px}p::first-letter{color:red;font-size:200%}");
    let l = lines(&css, &format!("<p>{TEXT}</p>"));
    let letter = &l[0][0];
    assert_eq!(letter.text, "a");
    assert_eq!(letter.color, RED);
    // 200% of the first-line size (the letter inherits from the first line), not of the block.
    assert_eq!(letter.size, 40.0);
    let rest = &l[0][1];
    assert_eq!((rest.color, rest.size), (BLUE, 20.0));
    assert!(l[1].iter().all(|f| f.color == BLACK && f.size == 16.0));
}

#[test]
fn the_first_letter_inherits_what_it_does_not_set_from_the_first_line() {
    let css = narrow("p::first-line{color:blue}p::first-letter{font-size:30px}");
    let l = lines(&css, "<p>abc</p>");
    assert_eq!((l[0][0].color, l[0][0].size), (BLUE, 30.0));
}

#[test]
fn the_first_letter_alone_without_first_line_is_unchanged() {
    let l = lines(&narrow("p::first-letter{color:red}"), "<p>abc</p>");
    assert_eq!(l[0][0].color, RED);
    assert_eq!(l[0][1].color, BLACK);
}

// ---- Paint

fn render(css: &str, body: &str) -> Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 300,
            height: 120,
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

/// Rows (y) that have a strongly red pixel.
fn red_rows(f: &Frame) -> Vec<u32> {
    (0..f.height)
        .filter(|&y| {
            (0..f.width).any(|x| {
                let i = ((y * f.width + x) * 4) as usize;
                f.rgba[i] > 200 && f.rgba[i + 1] < 60 && f.rgba[i + 2] < 60
            })
        })
        .collect()
}

fn ink_rows(f: &Frame) -> Vec<u32> {
    (0..f.height)
        .filter(|&y| {
            (0..f.width).any(|x| {
                let i = ((y * f.width + x) * 4) as usize;
                f.rgba[i] < 200 || f.rgba[i + 1] < 200 || f.rgba[i + 2] < 200
            })
        })
        .collect()
}

const PIXEL_CSS: &str = "p{margin:0;width:150px;font-size:20px;line-height:24px;color:#000}";

#[test]
fn only_the_first_line_is_painted_red() {
    let f = render(
        &format!("{PIXEL_CSS}p::first-line{{color:red}}"),
        "<p>HH HH HH HH HH HH</p>",
    );
    let red = red_rows(&f);
    let ink = ink_rows(&f);
    assert!(!red.is_empty());
    assert!(red.iter().all(|&y| y < 24), "red only on line 1: {red:?}");
    assert!(ink.iter().any(|&y| y >= 24), "more lines exist: {ink:?}");
    let none = render(PIXEL_CSS, "<p>HH HH HH HH HH HH</p>");
    assert!(red_rows(&none).is_empty());
}

#[test]
fn the_first_line_background_covers_the_first_line_only() {
    let f = render(
        &format!("{PIXEL_CSS}p::first-line{{background:red}}"),
        "<p>HH HH HH HH HH HH</p>",
    );
    let red = red_rows(&f);
    assert!(red.len() > 15, "{red:?}");
    assert!(red.iter().all(|&y| y < 24), "{red:?}");
    // It spans the text of the line, not the box.
    let row = red[red.len() / 2];
    let cols: Vec<u32> = (0..f.width)
        .filter(|&x| {
            let i = ((row * f.width + x) * 4) as usize;
            f.rgba[i] > 200 && f.rgba[i + 1] < 60
        })
        .collect();
    assert!(cols.first().is_some_and(|&c| c < 3), "{cols:?}");
    assert!(cols.last().is_some_and(|&c| c > 100), "{cols:?}");
}

#[test]
fn the_first_line_background_follows_the_wrapper_not_the_block() {
    // `background` on the block is not on the first line only.
    let f = render(
        &format!("{PIXEL_CSS}p{{background:red}}p::first-line{{background:#fff}}"),
        "<p>HH HH HH HH HH HH</p>",
    );
    let red = red_rows(&f);
    assert!(red.iter().any(|&y| y >= 24), "{red:?}");
}

#[test]
fn a_bigger_first_line_paints_bigger_glyphs() {
    let plain = render(PIXEL_CSS, "<p>HH</p>");
    let big = render(
        &format!("{PIXEL_CSS}p::first-line{{font-size:40px}}"),
        "<p>HH</p>",
    );
    let h = |f: &Frame| {
        let r = ink_rows(f);
        r.last().unwrap() - r.first().unwrap()
    };
    assert!(h(&big) > h(&plain) + 8, "{} vs {}", h(&big), h(&plain));
}

// ---- Limits

#[test]
fn a_hundred_thousand_character_unbreakable_first_line_is_bounded() {
    let word = "x".repeat(100_000);
    let css = narrow("p::first-line{color:red;font-size:20px}");
    let start = std::time::Instant::now();
    let l = lines(&css, &format!("<p>{word} tail text</p>"));
    assert!(!l.is_empty());
    assert!(l[0].iter().all(|f| f.color == RED));
    assert!(start.elapsed().as_secs() < 20, "took {:?}", start.elapsed());
}

#[test]
fn a_long_first_line_of_many_words_is_bounded() {
    let text = "ab ".repeat(30_000);
    let css = "body{margin:0}p{margin:0;white-space:nowrap}p::first-line{color:red}";
    let start = std::time::Instant::now();
    let l = lines(css, &format!("<p>{text}</p>"));
    assert_eq!(l.len(), 1);
    assert!(start.elapsed().as_secs() < 20, "took {:?}", start.elapsed());
}

#[test]
fn deeply_nested_first_blocks_are_bounded() {
    let depth = 200;
    let body = format!("{}text{}", "<div>".repeat(depth), "</div>".repeat(depth));
    let css = "body{margin:0}div{margin:0}div::first-line{color:red}";
    let l = lines(css, &body);
    assert_eq!(l.len(), 1);
    // The innermost block with rules wins; whatever the depth cap does, nothing panics and the
    // text is there.
    assert_eq!(line_text(&l[0]), "text");
}

#[test]
fn many_inline_elements_on_the_first_line_are_bounded() {
    let body = format!("<p>{}</p>", "<b>a</b> ".repeat(5_000));
    let css = "p{margin:0}p::first-line{color:red}b{font-weight:700}";
    let l = lines(css, &body);
    assert!(!l.is_empty());
    // Beyond the cap on first-line styles the elements keep their normal style, but the first
    // elements of the line have the first-line colour.
    assert_eq!(l[0][0].color, RED);
}

#[test]
fn many_blocks_with_rules_are_bounded() {
    let body = "<div>one two three</div>".repeat(3_000);
    let css = "div::first-line{color:red}";
    let l = lines(css, &body);
    assert_eq!(l.len(), 3_000);
    assert_eq!(l[0][0].color, RED);
}

#[test]
fn soft_hyphens_at_the_end_of_the_first_line_still_show_the_hyphen() {
    let css = "body{margin:0}p{margin:0;width:90px;hyphens:manual}p::first-line{color:red}";
    let l = lines(css, "<p>extra&shy;ordinary&shy;words follow here</p>");
    assert!(l.len() >= 2, "{l:?}");
    let first = line_text(&l[0]);
    assert!(first.ends_with('\u{2010}'), "{first:?}");
    assert!(l[0].iter().all(|f| f.color == RED));
}
