//! End to end: CSS counters, `attr()` and quotes in `content`, through the HTML parser, the
//! cascade (with the user-agent sheet), box generation and layout. The text is read back from
//! the layout tree (list markers and line fragments, in document order) and, in one test,
//! compared pixel for pixel with the same page written out literally.

use lode_layout::{LayoutBox, ListMarker, Size};
use lodestone::{AllowAll, Engine, EngineConfig, Url, ViewConfig};

/// Marker and line texts of the page, in tree order (one entry per line or marker).
fn texts(css: &str, body: &str) -> Vec<String> {
    let doc = lode_html::parse(&format!("<!DOCTYPE html><body>{body}"));
    let author = lode_css::parse_stylesheet(css, lode_css::Origin::Author);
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
    let mut out = Vec::new();
    if let Some(root) = &tree.root {
        collect(root, &mut out);
    }
    out
}

fn collect(b: &LayoutBox, out: &mut Vec<String>) {
    if let Some(ListMarker::Text(f)) = &b.marker {
        out.push(f.text.trim().to_string());
    }
    for l in &b.lines {
        let s: String = l.fragments.iter().map(|f| f.text.as_str()).collect();
        out.push(s.trim().to_string());
    }
    for c in &b.children {
        collect(c, out);
    }
}

/// Plain blocks for the list-like structures, no UA margins, no markers.
const PLAIN: &str = "ol,ul{list-style:none;margin:0;padding:0}li{display:block}";

#[test]
fn nested_counters_number_outlines() {
    let t = texts(
        &format!(
            "{PLAIN}ol{{counter-reset:item}}li{{counter-increment:item}}\
             li::before{{content:counters(item,'.') ' '}}"
        ),
        "<ol><li>a<ol><li>b</li><li>c<ol><li>d</li></ol></li></ol></li><li>e</li></ol>",
    );
    assert_eq!(t, ["1 a", "1.1 b", "1.2 c", "1.2.1 d", "2 e"]);
}

#[test]
fn counters_with_styles_and_separators() {
    let t = texts(
        &format!(
            "{PLAIN}ol{{counter-reset:n}}li{{counter-increment:n}}\
             li::before{{content:counters(n,'/',upper-roman) '|' counter(n,lower-alpha) '|' \
             counter(n,decimal-leading-zero) '|' counter(n, disc) counter(n, none)}}"
        ),
        "<ol><li>x<ol><li>y</li></ol></li></ol>",
    );
    assert_eq!(t, ["I|a|01|\u{2022}x", "I/I|a|01|\u{2022}y"]);
}

#[test]
fn sibling_reset_restarts_numbering() {
    let t = texts(
        "h1{counter-reset:sub;counter-increment:chap;margin:0}h2{counter-increment:sub;margin:0}\
         h1::before{content:counter(chap) '. '}h2::before{content:counter(chap) '.' counter(sub) ' '}",
        "<h1>A</h1><h2>x</h2><h2>y</h2><h1>B</h1><h2>z</h2>",
    );
    assert_eq!(t, ["1. A", "1.1 x", "1.2 y", "2. B", "2.1 z"]);
}

#[test]
fn reset_on_a_sibling_replaces_and_a_nested_reset_nests() {
    // Two resets of `c` by siblings do not nest: the second replaces the first.
    let t = texts(
        "div,span{display:block}.r{counter-reset:c 10}.i{counter-increment:c}\
         .i::before{content:counters(c,'-') ' '}",
        "<div class=r></div><div class=r></div><div class=i>a</div>",
    );
    assert_eq!(t, ["11 a"]);
    // A reset in a descendant nests.
    let t = texts(
        "div{display:block}.r{counter-reset:c 10}.i{counter-increment:c}\
         .i::before{content:counters(c,'-') ' '}",
        "<div class=r><div class=r><div class=i>a</div></div></div>",
    );
    assert_eq!(t, ["10-11 a"]);
    // A counter does not outlive the parent of the element that created it.
    let t = texts(
        "div{display:block}.r{counter-reset:c 5}.u::before{content:counter(c) ' '}",
        "<div><div class=r></div><div class=u>in</div></div><div class=u>out</div>",
    );
    assert_eq!(t, ["5 in", "0 out"]);
}

#[test]
fn counter_set_and_increment_order() {
    // reset, then increment, then set; `counter-set` creates a missing counter.
    let t = texts(
        "div{display:block}.a{counter-reset:c 5;counter-increment:c 2;counter-set:c 40;\
         counter-increment:c 2}.a::before{content:counter(c) ' '}\
         .b{counter-set:d 7}.b::before{content:counter(d) ' '}\
         .c{counter-increment:d 3;counter-set:d 100}.c::before{content:counter(d) ' '}",
        "<div class=a>a</div><div class=b>b</div><div class=c>c</div>",
    );
    assert_eq!(t, ["40 a", "7 b", "100 c"]);
    // Within one element: reset 5, +2 = 7, set 40 (the second increment overrode the first).
    let t = texts(
        "div{display:block}.a{counter-reset:c 5;counter-increment:c 2;counter-set:c 40}\
         .a::before{content:counter(c) ' '}",
        "<div class=a>a</div>",
    );
    assert_eq!(t, ["40 a"]);
    // A counter-set does not instantiate over an existing one.
    let t = texts(
        "div{display:block}.r{counter-reset:c 1}.s{counter-set:c 9}.u::before{content:counter(c) ' '}",
        "<div class=r></div><div class=s></div><div class=u>u</div>",
    );
    assert_eq!(t, ["9 u"]);
}

#[test]
fn negative_and_huge_increments_saturate() {
    let t = texts(
        "div{display:block}.r{counter-reset:c 2147483000}.big{counter-increment:c 2147483647}\
         .neg{counter-increment:c -2147483648}.show::before{content:counter(c) ' '}",
        "<div class=r></div><div class=big></div><div class='show'>a</div>\
         <div class=big></div><div class=show>b</div>\
         <div class=neg></div><div class=neg></div><div class=neg></div><div class=show>c</div>",
    );
    assert_eq!(t, ["2147483647 a", "2147483647 b", "-2147483648 c"]);
    let t = texts(
        "div{display:block}.r{counter-reset:c -3}.show::before{content:counter(c) ' ' \
         counter(c,lower-roman) ' ' counter(c,upper-alpha) ' '}",
        "<div class='r show'>a</div>",
    );
    // Negative values fall back to decimal in the alphabetic and roman styles.
    assert_eq!(t, ["-3 -3 -3 a"]);
}

#[test]
fn display_none_neither_increments_nor_generates() {
    let t = texts(
        "div{display:block}.r{counter-reset:c}.i{counter-increment:c}.n{display:none}\
         .show::before{content:counter(c) ' '}",
        "<div class=r></div><div class=i>x</div>\
         <div class='n i'><div class='i'>hidden</div></div>\
         <div class='n i show'>hidden pseudo</div>\
         <div class='i show'>y</div>",
    );
    // The hidden elements and their pseudo-elements take no part: the second counted item is 2.
    assert_eq!(t, ["x", "2 y"]);
    // A display:none element does not reset either.
    let t = texts(
        "div{display:block}.n{display:none;counter-reset:c 50}.show::before{content:counter(c) ' '}",
        "<div class=n></div><div class=show>a</div>",
    );
    assert_eq!(t, ["0 a"]);
    // A pseudo-element with display:none neither increments.
    let t = texts(
        "div{display:block}p{display:block;margin:0}p::before{content:'';display:none;counter-increment:c}\
         .show::before{content:counter(c) ' '}",
        "<p></p><div class=show>a</div>",
    );
    assert_eq!(t, ["0 a"]);
}

#[test]
fn counter_properties_on_pseudo_elements() {
    let t = texts(
        "body{counter-reset:c}div{display:block}div::before{content:counter(c) ' ';counter-increment:c}\
         div::after{content:counter(c);counter-increment:c 10}",
        "<div>a</div><div>b</div>",
    );
    assert_eq!(t, ["1 a11", "12 b22"]);
}

#[test]
fn attr_reads_the_originating_element_and_missing_is_empty() {
    let t = texts(
        "a{display:block}a::after{content:'[' attr(href) '|' attr(data-x) '|' attr(TITLE) ']'}",
        "<a href='/x?a=1&amp;b=2' title='T'>l</a>",
    );
    assert_eq!(t, ["l[/x?a=1&b=2||T]"]);
    let t = texts(
        "p{margin:0}p::before{content:attr(nothing)}p::after{content:'<' attr(nothing) '>'}",
        "<p>m</p>",
    );
    assert_eq!(t, ["m<>"]);
    // An attribute with an empty value is also empty, and attr() does not read the text.
    let t = texts(
        "p{margin:0}p::before{content:'(' attr(id) ')'}",
        "<p id=''>m</p>",
    );
    assert_eq!(t, ["()m"]);
}

#[test]
fn quotes_nest_and_close_at_depth_zero_is_empty() {
    let t = texts("p{margin:0}", "<p>a <q>b <q>c <q>d</q></q> e</q> f</p>");
    // “ ‘ then the last pair again for the third level.
    assert_eq!(
        t,
        ["a \u{201C}b \u{2018}c \u{2018}d\u{2019}\u{2019} e\u{201D} f"]
    );
    let t = texts(
        "p{margin:0}p::before{content:close-quote 'x' close-quote open-quote 'y' close-quote}",
        "<p></p>",
    );
    assert_eq!(t, ["x\u{201C}y\u{201D}"]);
}

#[test]
fn quotes_property_overrides_and_none() {
    let t = texts(
        "p{margin:0;quotes:'<' '>' '[' ']'}",
        "<p><q>a<q>b<q>c</q></q></q></p>",
    );
    assert_eq!(t, ["<a[b[c]]>"]);
    // `none` generates no marks but the nesting is still counted.
    let t = texts(
        "p{margin:0}.n{quotes:none}p::before{content:open-quote 'x'}p::after{content:close-quote}",
        "<p class=n></p><p>a</p>",
    );
    assert_eq!(t, ["x", "\u{201C}xa\u{201D}"]);
    // no-open-quote / no-close-quote only move the depth.
    let t = texts(
        "p{margin:0}p::before{content:no-open-quote open-quote 'x' close-quote no-close-quote}",
        "<p></p>",
    );
    assert_eq!(t, ["\u{2018}x\u{2019}"]);
}

#[test]
fn list_markers_use_the_list_item_counter() {
    let t = texts(
        "",
        "<ol start=5><li>a</li><li value=20>b</li><li>c</li></ol>\
         <ol reversed><li>x</li><li>y</li><li>z</li></ol>",
    );
    assert_eq!(
        t,
        [
            "5.", "a", "20.", "b", "21.", "c", "3.", "x", "2.", "y", "1.", "z"
        ]
    );
    // Nested lists do not continue the outer numbering, and siblings restart.
    let t = texts(
        "",
        "<ol><li>a<ol><li>b</li><li>c</li></ol></li><li>d</li></ol><ol><li>e</li></ol>",
    );
    assert_eq!(t, ["1.", "a", "1.", "b", "2.", "c", "2.", "d", "1.", "e"]);
}

#[test]
fn list_item_counter_can_be_read_and_reset() {
    let t = texts(
        "li::after{content:' ' counter(list-item) '/' counters(list-item,'.')}",
        "<ol><li>a</li><li>b<ol><li>c</li></ol></li></ol>",
    );
    // The `list-item` counter of the nested `ol` is still in scope for the `::after` of the
    // outer `li` (a following sibling of that `ol`), as CSS Lists 3 §4.4 defines scopes.
    assert_eq!(t, ["1.", "a 1/1", "2.", "b", "1.", "c 1/2.1", "1/2.1"]);
    // `counter-reset: list-item` on the list wins over `start`, `counter-increment: list-item`
    // changes the step.
    let t = texts(
        "ol{counter-reset:list-item 9}li{counter-increment:list-item 10}",
        "<ol start=1><li>a</li><li>b</li></ol>",
    );
    assert_eq!(t, ["19.", "a", "29.", "b"]);
    // Not an `ol`/`ul` container: items of a plain `div` share one counter, and a reset on
    // the `div` starts it.
    let t = texts(
        "div{counter-reset:list-item 41;list-style:decimal}",
        "<div><li>a</li><li>b</li></div>",
    );
    assert_eq!(t, ["42.", "a", "43.", "b"]);
}

#[test]
fn hostile_nesting_is_bounded() {
    // Deep nesting of elements that each reset and increment 64 counters.
    let names: String = (0..64).map(|i| format!("c{i} ")).collect();
    let css = format!(
        "div{{display:block;counter-reset:{names};counter-increment:{names}}}\
         .t::before{{content:counters(c0,'.') counters(c63,'.')}}"
    );
    let body = format!(
        "{}<div class=t>x</div>{}",
        "<div>".repeat(2000),
        "</div>".repeat(2000)
    );
    let t = texts(&css, &body);
    // Nesting past the depth limit is not descended into: nothing is generated, nothing panics.
    assert!(t.iter().all(|l| l.len() < 100_000), "{}", t.len());
}

#[test]
fn long_counters_output_is_cut() {
    // 200 nested levels of the same counter, a 256-byte separator each: the string is capped.
    let sep = "s".repeat(250);
    let css = format!(
        "div{{display:block;counter-reset:c;counter-increment:c}}\
         .t::before{{content:counters(c,'{sep}')}}"
    );
    let body = format!(
        "{}<div class=t>x</div>{}",
        "<div>".repeat(200),
        "</div>".repeat(200)
    );
    let t = texts(&css, &body);
    let total: usize = t.iter().map(|l| l.len()).sum();
    assert!(total <= lode_css::MAX_CONTENT_BYTES + 8, "{total}");
}

fn render(html: &str) -> lodestone::Frame {
    let engine = Engine::new(EngineConfig::default());
    let mut view = engine.create_view(
        ViewConfig {
            width: 400,
            height: 200,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    );
    view.load_html(html, Url::parse("https://example.test/").unwrap());
    view.render()
}

/// Number of pixels that differ between two frames.
fn diff(a: &lodestone::Frame, b: &lodestone::Frame) -> usize {
    a.rgba
        .chunks(4)
        .zip(b.rgba.chunks(4))
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
fn pixels_match_the_literal_text() {
    let head = "<!DOCTYPE html><style>html,body{margin:0;background:#fff}\
                div,ol{font-size:24px}ol{margin:0;padding:0;list-style:none;counter-reset:n}\
                li{counter-increment:n}";
    // Counters, nested.
    let dynamic = render(&format!(
        "{head}li::before{{content:counters(n,'.') ') '}}</style>\
         <ol><li>one<ol><li>two</li></ol></li><li>three</li></ol>"
    ));
    let literal = render(&format!(
        "{head}</style><ol><li>1) one<ol><li>1.1) two</li></ol></li><li>2) three</li></ol>"
    ));
    assert_eq!(diff(&dynamic, &literal), 0, "counters");
    assert!(
        dynamic.rgba.chunks(4).any(|p| p != [255, 255, 255, 255]),
        "something is drawn"
    );
    // Quotes.
    let dynamic = render(&format!("{head}</style><div>a <q>q</q> b</div>"));
    let literal = render(&format!("{head}</style><div>a \u{201C}q\u{201D} b</div>"));
    assert_eq!(diff(&dynamic, &literal), 0, "quotes");
    // attr().
    let dynamic = render(&format!(
        "{head}span::after{{content:'<' attr(title) '>'}}</style><div><span title='u'>l</span></div>"
    ));
    let literal = render(&format!(
        "{head}</style><div><span title='u'>l&lt;u&gt;</span></div>"
    ));
    assert_eq!(diff(&dynamic, &literal), 0, "attr");
}
