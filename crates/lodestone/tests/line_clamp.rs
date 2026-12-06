//! End to end: `line-clamp` / `-webkit-line-clamp` through the HTML parser, the cascade and
//! layout. Heights and fragments are read from the layout tree.

use lode_layout::{LayoutBox, Size};

/// Fixed-width text: 20px monospace is 12 px per character, lines are 20 px tall.
const BASE: &str = "body{margin:0}.c{width:120px;font:20px/20px monospace}";

fn layout(css: &str, body: &str) -> (lode_dom::Document, lode_layout::LayoutTree) {
    let doc = lode_html::parse(&format!("<!DOCTYPE html><body>{body}"));
    let author = lode_css::parse_stylesheet(&format!("{BASE}{css}"), lode_css::Origin::Author);
    let styles = lode_css::compute_styles(&doc, &[lode_css::user_agent_stylesheet(), &author]);
    let fonts = lode_text::FontContext::with_bundled_fonts();
    let tree = lode_layout::layout(
        &doc,
        &styles,
        &fonts,
        Size {
            width: 800.0,
            height: 600.0,
        },
    );
    (doc, tree)
}

fn find<'a>(doc: &lode_dom::Document, b: &'a LayoutBox, id: &str) -> Option<&'a LayoutBox> {
    if b.node
        .and_then(|n| doc.element(n))
        .is_some_and(|e| e.id() == Some(id))
    {
        return Some(b);
    }
    b.children.iter().find_map(|c| find(doc, c, id))
}

/// The border-box height of the element `id`.
fn height(css: &str, body: &str, id: &str) -> f32 {
    let (doc, tree) = layout(css, body);
    let b = find(&doc, tree.root.as_ref().unwrap(), id).unwrap();
    b.dimensions.border_box().height
}

/// The text of every line under the element `id`, in document order.
fn texts(css: &str, body: &str, id: &str) -> Vec<String> {
    fn walk(b: &LayoutBox, out: &mut Vec<String>) {
        for l in &b.lines {
            out.push(l.fragments.iter().map(|f| f.text.as_str()).collect());
        }
        for c in &b.children {
            walk(c, out);
        }
    }
    let (doc, tree) = layout(css, body);
    let mut out = Vec::new();
    walk(
        find(&doc, tree.root.as_ref().unwrap(), id).unwrap(),
        &mut out,
    );
    out
}

/// Ten 10-character words: one per 120 px line (10 characters), so ten lines.
fn words() -> String {
    (0..10)
        .map(|i| format!("word{i}abcde"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `line` is `prefix` (at least) followed by the ellipsis, which replaced the end of the line.
fn assert_ellipsized(line: &str, prefix: &str) {
    assert!(
        line.starts_with(prefix) && line.ends_with('\u{2026}') && line.chars().count() <= 10,
        "{line:?}"
    );
}

fn page(attr: &str) -> String {
    format!("<div class=c id=a style=\"{attr}\">{}</div>", words())
}

#[test]
fn unclamped_is_ten_lines() {
    assert_eq!(height("", &page(""), "a"), 200.0);
    assert_eq!(texts("", &page(""), "a").len(), 10);
}

#[test]
fn line_clamp_limits_lines_height_and_adds_an_ellipsis() {
    let lines = texts("", &page("line-clamp:3"), "a");
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0], "word0abcde");
    assert_eq!(lines[1], "word1abcde");
    // The last line is cut to make room for the ellipsis.
    assert_ellipsized(&lines[2], "word2abc");
    assert_eq!(height("", &page("line-clamp:3"), "a"), 60.0);
    assert_eq!(height("", &page("line-clamp:1"), "a"), 20.0);
}

#[test]
fn lines_after_the_clamp_take_no_space() {
    let body = format!(
        "{}<p id=after style=\"margin:0\">tail</p>",
        page("line-clamp:2")
    );
    let (doc, tree) = layout("", &body);
    let root = tree.root.as_ref().unwrap();
    let a = find(&doc, root, "a").unwrap();
    let after = find(&doc, root, "after").unwrap();
    assert_eq!(a.dimensions.border_box().height, 40.0);
    assert_eq!(after.dimensions.border_box().y, 40.0);
}

#[test]
fn clamp_larger_than_the_line_count_changes_nothing() {
    let plain = texts("", &page(""), "a");
    assert_eq!(texts("", &page("line-clamp:10"), "a"), plain);
    assert_eq!(texts("", &page("line-clamp:50"), "a"), plain);
    assert_eq!(height("", &page("line-clamp:50"), "a"), 200.0);
    // No ellipsis anywhere.
    assert!(
        texts("", &page("line-clamp:10"), "a")
            .iter()
            .all(|l| !l.contains('\u{2026}'))
    );
}

#[test]
fn short_last_line_gets_the_ellipsis_after_its_text() {
    // Clamped to 2 lines of a text whose second line is short: the ellipsis follows it.
    let body = "<div class=c id=a style=\"line-clamp:2\">aaaaaaaaaa bb cc dd ee</div>";
    let lines = texts("", body, "a");
    assert_eq!(lines[0], "aaaaaaaaaa");
    assert_eq!(lines[1], "bb cc dd\u{2026}");
    let body = "<div class=c id=a style=\"line-clamp:1\">aaaaaaaaaa bb</div>";
    let l = texts("", body, "a");
    assert_eq!(l.len(), 1);
    assert_ellipsized(&l[0], "aaaaaaaa");
}

#[test]
fn explicit_height_is_kept() {
    assert_eq!(height("", &page("line-clamp:2;height:100px"), "a"), 100.0);
    assert_eq!(texts("", &page("line-clamp:2;height:100px"), "a").len(), 2);
    // min-height still applies to the clamped content.
    assert_eq!(
        height("", &page("line-clamp:2;min-height:100px"), "a"),
        100.0
    );
}

#[test]
fn padding_and_border_stay_around_the_clamped_content() {
    assert_eq!(
        height("", &page("line-clamp:2;padding:5px;border:2px solid"), "a"),
        40.0 + 14.0
    );
}

#[test]
fn line_clamp_none_and_invalid_values_do_not_clamp() {
    assert_eq!(height("", &page("line-clamp:none"), "a"), 200.0);
    assert_eq!(height("", &page("line-clamp:0"), "a"), 200.0);
    assert_eq!(height("", &page("line-clamp:auto"), "a"), 200.0);
    assert_eq!(height("", &page("line-clamp:1.5"), "a"), 200.0);
    // A later invalid value keeps the earlier valid one.
    assert_eq!(height("", &page("line-clamp:2;line-clamp:-1"), "a"), 40.0);
}

#[test]
fn webkit_prefixed_form_needs_the_box_and_vertical_orient() {
    let full = "display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:3";
    assert_eq!(height("", &page(full), "a"), 60.0);
    assert_ellipsized(&texts("", &page(full), "a")[2], "word2abc");
    assert_eq!(
        height("", &page("-webkit-line-clamp:3"), "a"),
        200.0,
        "needs -webkit-box"
    );
    assert_eq!(
        height("", &page("display:-webkit-box;-webkit-line-clamp:3"), "a"),
        200.0,
        "needs a vertical orientation"
    );
    assert_eq!(
        height(
            "",
            &page("display:-webkit-box;-webkit-box-orient:horizontal;-webkit-line-clamp:3"),
            "a"
        ),
        200.0
    );
    // Applied through a stylesheet too.
    assert_eq!(
        height(
            ".k{display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2}",
            &format!("<div class=\"c k\" id=a>{}</div>", words()),
            "a"
        ),
        40.0
    );
}

#[test]
fn nested_blocks_count_lines_in_document_order() {
    // Three paragraphs of 3 lines each (each word is a line); clamp 5: all of the first, two
    // lines of the second, nothing of the third.
    let p =
        |id: &str| format!("<p id={id} style=\"margin:0\">aaaaaaaaaa bbbbbbbbbb cccccccccc</p>");
    let body = format!(
        "<div class=c id=a style=\"line-clamp:5\">{}{}{}</div>",
        p("p1"),
        p("p2"),
        p("p3")
    );
    let (doc, tree) = layout("", &body);
    let root = tree.root.as_ref().unwrap();
    let a = find(&doc, root, "a").unwrap();
    assert_eq!(a.dimensions.border_box().height, 100.0);
    assert_eq!(find(&doc, root, "p1").unwrap().lines.len(), 3);
    let p2 = find(&doc, root, "p2").unwrap();
    assert_eq!(p2.lines.len(), 2);
    assert_eq!(p2.dimensions.border_box().height, 40.0);
    // The ellipsis ends the last shown line, wherever it is; earlier lines have none.
    let last: String = p2.lines[1]
        .fragments
        .iter()
        .map(|f| f.text.as_str())
        .collect();
    assert_ellipsized(&last, "bbbbbbbb");
    assert!(
        find(&doc, root, "p1")
            .unwrap()
            .lines
            .iter()
            .all(|l| l.fragments.iter().all(|f| !f.text.contains('\u{2026}')))
    );
    assert!(
        find(&doc, root, "p3").is_none(),
        "content after line 5 is dropped"
    );
}

#[test]
fn nested_block_cut_loses_its_bottom_padding_and_border() {
    let body = "<div class=c id=a style=\"line-clamp:2\"><div id=b style=\"padding:4px;\
                border:3px solid;margin-bottom:9px\">aaaaaaaaaa bbbbbbbbbb cccccccccc</div></div>";
    let (doc, tree) = layout("", body);
    let root = tree.root.as_ref().unwrap();
    let b = find(&doc, root, "b").unwrap();
    assert_eq!(b.lines.len(), 2);
    // Top padding and border stay, the bottom ones go: 3 + 4 + 40.
    assert_eq!(b.dimensions.border_box().height, 47.0);
    assert_eq!(
        find(&doc, root, "a")
            .unwrap()
            .dimensions
            .border_box()
            .height,
        47.0
    );
}

#[test]
fn clamp_exactly_at_the_end_of_a_nested_block_with_more_content_after() {
    // Line 3 is the last line of the first paragraph and more content follows: it gets the
    // ellipsis and the second paragraph is dropped.
    let body = "<div class=c id=a style=\"line-clamp:3\"><p id=p1 style=\"margin:0\">aaaaaaaaaa \
                bbbbbbbbbb cccccccccc</p><p id=p2 style=\"margin:0\">dd</p></div>";
    let (doc, tree) = layout("", body);
    let root = tree.root.as_ref().unwrap();
    let p1 = find(&doc, root, "p1").unwrap();
    let text: String = p1.lines[2]
        .fragments
        .iter()
        .map(|f| f.text.as_str())
        .collect();
    assert_ellipsized(&text, "cccccccc");
    assert!(find(&doc, root, "p2").is_none());
    assert_eq!(
        find(&doc, root, "a")
            .unwrap()
            .dimensions
            .border_box()
            .height,
        60.0
    );
}

#[test]
fn exact_fit_has_no_ellipsis() {
    let body = "<div class=c id=a style=\"line-clamp:3\"><p style=\"margin:0\">aaaaaaaaaa \
                bbbbbbbbbb cccccccccc</p></div>";
    let lines = texts("", body, "a");
    assert_eq!(lines.len(), 3);
    assert!(lines.iter().all(|l| !l.contains('\u{2026}')));
}

#[test]
fn rtl_puts_the_ellipsis_at_the_left_end() {
    let body = format!(
        "<div class=c id=a dir=rtl style=\"line-clamp:2\">{}</div>",
        words()
    );
    let (doc, tree) = layout("", &body);
    let a = find(&doc, tree.root.as_ref().unwrap(), "a").unwrap();
    assert_eq!(a.lines.len(), 2);
    let last = &a.lines[1];
    let ell = last
        .fragments
        .iter()
        .find(|f| f.text == "\u{2026}")
        .expect("ellipsis fragment");
    let min_x = last
        .fragments
        .iter()
        .map(|f| f.origin.x)
        .fold(f32::MAX, f32::min);
    assert_eq!(ell.origin.x, min_x, "the ellipsis is the leftmost fragment");
    // The first line is untouched.
    assert!(a.lines[0].fragments.iter().all(|f| f.text != "\u{2026}"));
    assert_eq!(a.dimensions.border_box().height, 40.0);
}

#[test]
fn a_float_in_the_clamped_block_is_kept() {
    let body = format!(
        "<div class=c id=a style=\"line-clamp:2\"><div id=f style=\"float:left;width:12px;height:10px\">\
         </div>{}</div>",
        words()
    );
    let (doc, tree) = layout("", &body);
    let root = tree.root.as_ref().unwrap();
    assert!(find(&doc, root, "f").is_some());
    let a = find(&doc, root, "a").unwrap();
    let shown: usize = a.children.iter().map(|c| c.lines.len()).sum();
    assert_eq!(shown, 2);
}

#[test]
fn flex_container_is_not_clamped() {
    let body = format!(
        "<div class=c id=a style=\"display:flex;line-clamp:2\"><div>{}</div></div>",
        words()
    );
    assert_eq!(height("", &body, "a"), 200.0);
}
