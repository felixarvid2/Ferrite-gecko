//! End to end: the `::marker` pseudo-element through the HTML parser, the cascade, layout and
//! paint. Marker texts and sizes are read from the layout tree; colours from the rendered frame.

use lode_layout::{LayoutBox, ListMarker, Size};
use lodestone::{AllowAll, Engine, EngineConfig, Url, View, ViewConfig};

/// Marker (outside: text or bullet width) and line texts of the page, in tree order.
fn texts(css: &str, body: &str) -> Vec<String> {
    let tree = layout_tree(css, body);
    let mut out = Vec::new();
    if let Some(root) = &tree.root {
        collect(root, &mut out);
    }
    out
}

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

fn collect(b: &LayoutBox, out: &mut Vec<String>) {
    match &b.marker {
        Some(ListMarker::Text(f)) => out.push(format!("[{}]", f.text)),
        Some(ListMarker::Bullet { .. }) => out.push("[bullet]".into()),
        None => {}
    }
    for l in &b.lines {
        let s: String = l.fragments.iter().map(|f| f.text.as_str()).collect();
        out.push(s);
    }
    for c in &b.children {
        collect(c, out);
    }
}

/// The first marker of the page.
fn first_marker(css: &str, body: &str) -> Option<ListMarker> {
    fn find(b: &LayoutBox) -> Option<ListMarker> {
        b.marker
            .clone()
            .or_else(|| b.children.iter().find_map(find))
    }
    find(layout_tree(css, body).root.as_ref()?)
}

const PLAIN: &str = "ul,ol{margin:0;padding:0 0 0 100px}";

#[test]
fn string_content_replaces_the_marker_outside_and_inside() {
    let css = format!("{PLAIN}li::marker{{content:'>> '}}");
    assert_eq!(texts(&css, "<ul><li>a</li></ul>"), ["[>> ]", "a"]);
    let css = format!("{PLAIN}li{{list-style-position:inside}}li::marker{{content:'>> '}}");
    assert_eq!(texts(&css, "<ul><li>a</li></ul>"), [">> a"]);
}

#[test]
fn counter_content_uses_the_list_item_counter() {
    let css = format!("{PLAIN}li::marker{{content:'(' counter(list-item, upper-roman) ') '}}");
    assert_eq!(
        texts(&css, "<ol><li>a</li><li>b</li><li>c</li></ol>"),
        ["[(I) ]", "a", "[(II) ]", "b", "[(III) ]", "c"]
    );
    let css = format!("{PLAIN}li::marker{{content:counters(list-item,'.') ' '}}");
    assert_eq!(
        texts(&css, "<ol><li>a<ol><li>b</li></ol></li></ol>"),
        ["[1 ]", "a", "[1.1 ]", "b"]
    );
    // A counter that the item itself increments is seen after its own counter properties.
    let css = format!(
        "{PLAIN}ol{{counter-reset:n}}li{{counter-increment:n 5}}li::marker{{content:counter(n) ' '}}"
    );
    assert_eq!(
        texts(&css, "<ol><li>a</li><li>b</li></ol>"),
        ["[5 ]", "a", "[10 ]", "b"]
    );
}

#[test]
fn content_none_removes_the_marker_and_normal_keeps_it() {
    let css = format!("{PLAIN}li::marker{{content:none}}");
    assert_eq!(texts(&css, "<ul><li>a</li></ul>"), ["a"]);
    let css = format!("{PLAIN}li{{list-style-position:inside}}li::marker{{content:none}}");
    assert_eq!(texts(&css, "<ul><li>a</li></ul>"), ["a"]);
    let css = format!("{PLAIN}li::marker{{content:normal;color:red}}");
    assert_eq!(texts(&css, "<ol><li>a</li></ol>"), ["[1. ]", "a"]);
    // A marker rule only for some items.
    let css = format!("{PLAIN}li.n::marker{{content:none}}");
    assert_eq!(
        texts(&css, "<ol><li class=n>a</li><li>b</li></ol>"),
        ["a", "[2. ]", "b"]
    );
}

#[test]
fn display_list_item_on_other_elements_gets_a_styled_marker() {
    let css = "div{display:list-item;margin-left:50px}div::marker{content:'* '}";
    assert_eq!(texts(css, "<div>a</div>"), ["[* ]", "a"]);
}

#[test]
fn list_style_none_with_marker_content_still_shows_the_content() {
    let css = format!("{PLAIN}li{{list-style:none}}li::marker{{content:'- '}}");
    assert_eq!(texts(&css, "<ul><li>a</li></ul>"), ["[- ]", "a"]);
}

#[test]
fn font_size_changes_the_marker_width_and_bullet_size() {
    let width = |css: &str| match first_marker(css, "<ol><li>a</li></ol>") {
        Some(ListMarker::Text(f)) => f.width,
        other => panic!("{other:?}"),
    };
    let base = width(PLAIN);
    let big = width(&format!("{PLAIN}li::marker{{font-size:48px}}"));
    assert!(big > base * 2.0, "{big} vs {base}");
    // Only the marker changes: the item's text keeps its size.
    let size = |css: &str| match first_marker(css, "<ul><li>a</li></ul>") {
        Some(ListMarker::Bullet { rect, .. }) => rect.width,
        other => panic!("{other:?}"),
    };
    assert!(size(&format!("{PLAIN}li::marker{{font-size:60px}}")) > size(PLAIN) * 2.0);
}

#[test]
fn ignored_properties_do_not_change_the_marker() {
    let plain = first_marker(PLAIN, "<ol><li>a</li></ol>");
    let css = format!(
        "{PLAIN}li::marker{{background:red;margin-left:30px;padding:9px;width:200px;\
         position:absolute;display:none;text-align:right;opacity:0.1}}"
    );
    assert_eq!(first_marker(&css, "<ol><li>a</li></ol>"), plain);
}

#[test]
fn invalid_marker_selectors_drop_the_rule() {
    for sel in [
        "li:marker",
        "li::marker::before",
        "li::marker:hover",
        "li::marker b",
    ] {
        let css = format!("{PLAIN}{sel}{{content:none}}");
        assert_eq!(texts(&css, "<ol><li>a</li></ol>"), ["[1. ]", "a"], "{sel}");
    }
}

fn view(html: &str) -> View {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 300,
            height: 80,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view
}

/// x range of the pixels that are clearly red (`r` high, `g`/`b` low), if any.
fn red_span(f: &lodestone::Frame) -> Option<(u32, u32)> {
    let mut span: Option<(u32, u32)> = None;
    for y in 0..f.height {
        for x in 0..f.width {
            let i = ((y * f.width + x) * 4) as usize;
            let p = &f.rgba[i..i + 3];
            if p[0] > 200 && p[1] < 80 && p[2] < 80 {
                span = Some(span.map_or((x, x), |(a, b)| (a.min(x), b.max(x))));
            }
        }
    }
    span
}

const HEAD: &str = "<!DOCTYPE html><style>html,body{margin:0;background:#fff;color:#000}\
    ul,ol{margin:0;padding:0 0 0 100px;font-size:24px}";

#[test]
fn marker_color_paints_only_the_marker() {
    for (ty, extra) in [
        ("disc", ""),
        ("decimal", ""),
        ("disc", "li{list-style-position:inside}"),
    ] {
        let page = format!(
            "{HEAD}li{{list-style-type:{ty}}}li::marker{{color:#f00}}{extra}</style>\
             <ul><li>text</li></ul>"
        );
        let frame = view(&page).render();
        let (min, max) =
            red_span(&frame).unwrap_or_else(|| panic!("no red marker for {ty} {extra}"));
        if extra.is_empty() {
            // Outside: left of the content box (x = 100); the text stays black.
            assert!(max < 100, "{ty}: red up to {max}");
        } else {
            assert!(min >= 100, "{ty} inside: red from {min}");
        }
        // Without the rule nothing is red.
        let plain = view(&format!(
            "{HEAD}li{{list-style-type:{ty}}}{extra}</style><ul><li>text</li></ul>"
        ))
        .render();
        assert!(red_span(&plain).is_none());
    }
}

#[test]
fn marker_color_is_inherited_from_the_item_by_default() {
    let page = format!("{HEAD}li{{color:#f00}}</style><ul><li>text</li></ul>");
    let frame = view(&page).render();
    let (min, max) = red_span(&frame).expect("red item");
    assert!(
        min < 100 && max > 100,
        "marker and text are both red: {min}..{max}"
    );
}

#[test]
fn hostile_marker_content_is_bounded() {
    let big = "x".repeat(300_000);
    let items = "<li>a</li>".repeat(100);
    let page = format!("{HEAD}li::marker{{content:'{big}'}}</style><ul>{items}</ul>");
    let frame = view(&page).render();
    assert_eq!(frame.width, 300);
}
