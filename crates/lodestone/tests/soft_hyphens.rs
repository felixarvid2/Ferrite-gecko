//! End to end: `hyphens` and soft hyphens (`&shy;`) through the HTML parser, the cascade, layout
//! and paint. Line texts are read from the layout tree.

use lode_layout::{LayoutBox, Size};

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

/// The text of every line of the page, in tree order.
fn lines(css: &str, body: &str) -> Vec<String> {
    fn walk(b: &LayoutBox, out: &mut Vec<String>) {
        for l in &b.lines {
            out.push(l.fragments.iter().map(|f| f.text.as_str()).collect());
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

/// 20px monospace is about 12px per character: "extra" and its hyphen fit 100px, "extraordi"
/// does not, and "ordinary" fits.
const CSS: &str = "body{margin:0}div{width:100px;font:20px monospace}";

fn is_hyphen(c: char) -> bool {
    c == '-' || c == '\u{2010}'
}

#[test]
fn a_broken_line_ends_in_a_hyphen() {
    for shy in ["&shy;", "\u{AD}", "&#173;"] {
        let l = lines(CSS, &format!("<div>extra{shy}ordi{shy}nary</div>"));
        assert_eq!(l.len(), 2, "{l:?}");
        let first = l[0].strip_suffix(is_hyphen).expect("hyphen at the end");
        assert_eq!(first, "extra", "{shy}");
        assert_eq!(l[1], "ordinary", "{shy}");
    }
}

#[test]
fn hyphens_none_does_not_break_and_shows_nothing() {
    let l = lines(
        CSS,
        "<div style='hyphens:none'>extra&shy;ordi&shy;nary</div>",
    );
    assert_eq!(l, ["extraordinary"]);
    // Inherited from an ancestor.
    let l = lines(
        CSS,
        "<section style='hyphens:none'><div>extra&shy;ordi&shy;nary</div></section>",
    );
    assert_eq!(l, ["extraordinary"]);
}

#[test]
fn an_unbroken_soft_hyphen_is_invisible() {
    let l = lines(
        "body{margin:0}div{width:400px;font:20px monospace}",
        "<div>extra&shy;ordinary</div>",
    );
    assert_eq!(l, ["extraordinary"]);
}

#[test]
fn hyphens_auto_is_invalid_and_leaves_the_value_alone() {
    // `auto` is dropped, so the inherited `none` stays in effect.
    let l = lines(
        CSS,
        "<div style='hyphens:none'><p style='hyphens:auto'>extra&shy;ordi&shy;nary</p></div>",
    );
    assert_eq!(l, ["extraordinary"]);
}

#[test]
fn pre_does_not_break() {
    let l = lines(
        CSS,
        "<div style='white-space:pre'>extra&shy;ordi&shy;nary</div>",
    );
    assert_eq!(l, ["extraordinary"]);
}
