//! End to end: counter styles (`@counter-style` and the predefined styles of CSS Counter Styles
//! 3) in list markers and in `counter()` / `counters()`, through the HTML parser, the cascade,
//! layout and paint. Marker text is read from the layout tree; one test checks pixels.

use lode_layout::{LayoutBox, ListMarker, Size};
use lodestone::{AllowAll, Engine, EngineConfig, Url, View, ViewConfig};

/// Marker (as is) and line texts of the page, in tree order.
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

fn items(n: usize) -> String {
    let lis: String = (0..n).map(|_| "<li>x</li>").collect();
    format!("<ol>{lis}</ol>")
}

/// The markers of `n` list items with `list-style-type: ty` (and the author's `css`).
fn markers(css: &str, ty: &str, n: usize) -> Vec<String> {
    texts(&format!("{css}ol{{list-style-type:{ty}}}"), &items(n))
        .into_iter()
        .filter(|t| t.starts_with('['))
        .collect()
}

#[test]
fn predefined_styles_in_markers() {
    assert_eq!(markers("", "lower-greek", 3), ["[α. ]", "[β. ]", "[γ. ]"]);
    assert_eq!(
        markers("", "upper-roman", 4),
        ["[I. ]", "[II. ]", "[III. ]", "[IV. ]"]
    );
    assert_eq!(markers("", "armenian", 2), ["[Ա. ]", "[Բ. ]"]);
    assert_eq!(markers("", "hebrew", 2), ["[א. ]", "[ב. ]"]);
    assert_eq!(markers("", "hiragana", 2), ["[あ\u{3001}]", "[い\u{3001}]"]);
    assert_eq!(markers("", "decimal-leading-zero", 2), ["[01. ]", "[02. ]"]);
    assert_eq!(markers("", "thai", 1), ["[๑. ]"]);
    assert_eq!(markers("", "disclosure-closed", 1), ["[\u{25B8} ]"]);
    // Unknown names, and the §7 styles that are not implemented, are decimal.
    assert_eq!(markers("", "japanese-informal", 2), ["[1. ]", "[2. ]"]);
    assert_eq!(markers("", "no-such-style", 1), ["[1. ]"]);
    // Strings are the marker as is.
    assert_eq!(markers("", "'→ '", 2), ["[→ ]", "[→ ]"]);
    // The shorthand takes the same values.
    let t = texts("ol{list-style:lower-greek inside}", &items(2));
    assert_eq!(t, ["α. x", "β. x"]);
}

#[test]
fn counter_style_rules_in_markers() {
    let css = "@counter-style thumbs { system: cyclic; symbols: 'A' 'B'; suffix: ' / '; }\
               @counter-style neg { system: symbolic; symbols: 'o'; range: 1 infinite; \
               prefix: '<'; suffix: '>' }";
    assert_eq!(markers(css, "thumbs", 3), ["[A / ]", "[B / ]", "[A / ]"]);
    assert_eq!(markers(css, "neg", 3), ["[<o>]", "[<oo>]", "[<ooo>]"]);
    // The fallback is used when a value is out of range; the prefix and suffix stay the
    // style's own.
    let css = "@counter-style two { system: cyclic; symbols: 'Z'; range: 1 2; \
               fallback: upper-roman; prefix: '(' ; suffix: ') ' }";
    assert_eq!(
        markers(css, "two", 4),
        ["[(Z) ]", "[(Z) ]", "[(III) ]", "[(IV) ]"]
    );
    // Redefining a protected name is ignored; a later rule wins; inside `inside` markers too.
    let css = "@counter-style decimal { system: cyclic; symbols: 'Q' }\
               @counter-style lower-roman { system: cyclic; symbols: 'r' }\
               @counter-style lower-roman { system: cyclic; symbols: 's' }";
    assert_eq!(markers(css, "decimal", 2), ["[1. ]", "[2. ]"]);
    assert_eq!(markers(css, "lower-roman", 2), ["[s. ]", "[s. ]"]);
    let t = texts(
        &format!("{css}ol{{list-style:lower-roman inside}}"),
        &items(2),
    );
    assert_eq!(t, ["s. x", "s. x"]);
}

#[test]
fn counter_functions_use_counter_styles() {
    let t = texts(
        "p{counter-reset:c 6}p::before{display:block;content:counter(c,lower-greek) '|' counter(c,upper-alpha) '|' \
         counters(c,'.',lower-roman) '|' counter(c,hebrew)}",
        "<p>x</p>",
    );
    assert_eq!(t, ["ζ|F|vi|ו", "x"], "{t:?}");
    let t = texts(
        "@counter-style bin { system: numeric; symbols: '0' '1'; negative: '(' ')' }\
         p{counter-reset:c -5}p::before{display:block;content:counter(c,bin) ' ' counter(c,no-such) ' ' counter(c,none) '.'}",
        "<p>x</p>",
    );
    assert_eq!(t, ["(101) -5 .", "x"], "{t:?}");
    // `counter()` has no prefix or suffix: only the representation.
    let t = texts(
        "@counter-style fancy { system: cyclic; symbols: 'F'; prefix: '<'; suffix: '>' }\
         p{counter-reset:c 3}p::before{display:block;content:counter(c,fancy)}",
        "<p>x</p>",
    );
    assert_eq!(t, ["F", "x"], "{t:?}");
    // `::marker` content with a counter style.
    let t = texts(
        "li::marker{content:counter(list-item,lower-greek) ') '}ol{margin:0;padding:0}",
        &items(2),
    );
    assert_eq!(t, ["[α) ]", "x", "[β) ]", "x"], "{t:?}");
}

#[test]
fn hostile_counter_styles_are_bounded() {
    // Cycles, deep chains and enormous values terminate with decimal output.
    let mut css = String::from(
        "@counter-style a { system: extends b } @counter-style b { system: extends a }\
         @counter-style s { system: symbolic; symbols: 'x'; range: infinite infinite; fallback: s }",
    );
    for i in 0..300 {
        css.push_str(&format!("@counter-style c{i}{{system:extends c{}}}", i + 1));
    }
    let big = "ol{counter-reset:list-item 2147483640}";
    for ty in ["a", "b", "s", "c0", "lower-roman", "hebrew"] {
        let m = markers(&format!("{css}{big}"), ty, 3);
        assert_eq!(m.len(), 3, "{ty}");
        for t in &m {
            assert!(t.len() < 100, "{ty}: {t}");
        }
    }
    assert_eq!(markers(&css, "a", 1), ["[1. ]"]);
    assert_eq!(markers(&css, "s", 2), ["[x. ]", "[xx. ]"]);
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

/// x range of the pixels that are clearly red, if any.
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

#[test]
fn a_custom_counter_style_paints_its_marker() {
    let head = "<!DOCTYPE html><style>html,body{margin:0;background:#fff;color:#000}\
        ol{margin:0;padding:0 0 0 100px;font-size:24px}\
        @counter-style wide{system:cyclic;symbols:'WWWW';suffix:' '}\
        li::marker{color:#f00}";
    let with = view(&format!(
        "{head}ol{{list-style-type:wide}}</style><ol><li>text</li></ol>"
    ))
    .render();
    let (min, max) = red_span(&with).expect("a red marker");
    // Outside the content box (x = 100), and four wide capitals wide.
    assert!(max < 100, "marker ends at {max}");
    assert!(max - min > 40, "marker is {} px wide", max - min + 1);
    // The same page with a one-letter symbol is clearly narrower.
    let short_head = head.replace("WWWW", "W");
    let short = view(&format!(
        "{short_head}ol{{list-style-type:wide}}</style><ol><li>text</li></ol>"
    ))
    .render();
    let (smin, smax) = red_span(&short).expect("a red marker");
    assert!(smax - smin < max - min);
    // An unknown name is the decimal marker: narrower than four capitals.
    let unknown = view(&format!(
        "{head}ol{{list-style-type:nope}}</style><ol><li>text</li></ol>"
    ))
    .render();
    let (umin, umax) = red_span(&unknown).expect("a red marker");
    assert!(umax - umin < max - min);
}
