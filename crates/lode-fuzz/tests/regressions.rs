//! Reproducers and adversarial inputs for the engine, run through the same entry points the
//! fuzzer uses. No crash or hang was found by `lode-fuzz` so far (see docs/agent/BACKLOG.md),
//! so these are hand-picked inputs for the newer features (calc, var(), @media, selectors,
//! opacity layers, overflow clipping, border-radius, relative offsets, list markers). When
//! the fuzzer finds a failure, add its minimized input here.
//!
//! Each test asserts "no panic" (any panic fails the test) and completion within a budget.

use std::time::{Duration, Instant};

use lode_fuzz::{fuzz_css, fuzz_html, fuzz_pipeline, fuzz_style_attr};

/// Generous even for unoptimized test builds on a slow CI machine; a hang or quadratic blow-up
/// misses it by orders of magnitude.
const BUDGET: Duration = Duration::from_secs(60);

fn run_all(name: &str, html: &str) {
    let t = Instant::now();
    fuzz_html(html.as_bytes());
    // Pipeline input: 6 control bytes (resize + scroll), then the document.
    for ctl in [[0u8; 6], [1, 100, 100, 200, 255, 0]] {
        let mut v = ctl.to_vec();
        v.extend_from_slice(html.as_bytes());
        fuzz_pipeline(&v);
    }
    let elapsed = t.elapsed();
    assert!(elapsed < BUDGET, "{name}: took {elapsed:?}");
}

fn page(style: &str, body: &str) -> String {
    format!("<!DOCTYPE html><style>{style}</style><body>{body}")
}

fn nest(tag: &str, style: &str, depth: usize, leaf: &str) -> String {
    let open = format!("<{tag} style=\"{style}\">");
    let mut s = open.repeat(depth);
    s.push_str(leaf);
    s.push_str(&format!("</{tag}>").repeat(depth));
    s
}

#[test]
fn deep_calc_nesting() {
    for depth in [8usize, 16, 32, 64, 256, 2000] {
        let mut v = "1px".to_string();
        for _ in 0..depth {
            v = format!("calc({v} + 1px)");
        }
        let paren = format!("{}1px{}", "(".repeat(depth), ")".repeat(depth));
        let css = format!(
            "div{{width:{v};height:calc({paren});margin:min(1px,max(2px,clamp(1px,{v},9px)))}}"
        );
        run_all("deep calc", &page(&css, "<div>x</div>"));
        fuzz_css(css.as_bytes());
        fuzz_style_attr(css.as_bytes());
    }
}

#[test]
fn nan_and_infinite_calc() {
    let css = "div{width:calc(1px/0);height:calc(0px/0);margin:calc(1e308px*1e308) calc(-1e308px*10);\
               padding:calc(1px + calc(0/0)*1px);top:calc(1e30px*1e30);min-width:min(1px/0,2px);\
               max-height:clamp(calc(0px/0),1px,calc(1px/0));border-radius:calc(1px/0);opacity:calc(0/0);\
               position:relative;left:calc(1px/0);overflow:hidden}";
    run_all("nan calc", &page(css, "<div><p>text</p><div>y</div></div>"));
}

#[test]
fn var_cycles() {
    let css = ":root{--a:var(--b);--b:var(--a);--c:var(--c);--d:var(--e,var(--d))}\
               div{margin:var(--a);width:var(--c);height:var(--d, 3px);color:var(--nope)}";
    run_all("var cycle", &page(css, "<div>x</div>"));
}

#[test]
fn var_fallback_chains() {
    for depth in [8usize, 32, 64, 128, 1000] {
        let mut v = "5px".to_string();
        for i in 0..depth {
            v = format!("var(--u{i},{v})");
        }
        let css = format!("div{{margin:{v};width:calc({v} + 1px)}}");
        run_all("var fallback", &page(&css, "<div>x</div>"));
        // Long chains of custom properties each referencing the previous one twice.
        let n = depth.min(500);
        let mut css = String::from(":root{--p0:1px;");
        for i in 1..n {
            css.push_str(&format!("--p{i}:var(--p{}) var(--p{});", i - 1, i - 1));
        }
        css.push_str(&format!("}}div{{margin:var(--p{})}}", n - 1));
        run_all("var doubling", &page(&css, "<div>x</div>"));
    }
}

#[test]
fn nested_overflow_and_opacity() {
    for depth in [300, 3000] {
        let body = nest(
            "div",
            "overflow:hidden;opacity:.5;border-radius:3px;padding:1px",
            depth,
            "leaf text",
        );
        run_all("nested overflow+opacity", &page("", &body));
    }
}

#[test]
fn nested_relative_float_inline_block() {
    for style in [
        "position:relative;top:10px;left:-10px",
        "float:left;overflow:hidden;position:relative;opacity:.3",
        "display:inline-block;width:50%;vertical-align:middle;overflow:hidden",
        "display:list-item;list-style-type:upper-alpha",
    ] {
        run_all("nested div", &page("", &nest("div", style, 400, "x y z")));
        run_all("nested li", &page("", &nest("li", style, 400, "x y z")));
    }
}

#[test]
fn nested_wrapping_flex_measures_each_box_once() {
    // 150 nested wrapping flex containers around 600 nested flex spans: intrinsic sizing
    // re-measured every subtree once per nesting level before, so this page (179 DOM
    // nodes) took seconds; each box now memoizes its content measure.
    let spans = nest(
        "span",
        "display:flex;flex:1 1 0%;align-items:baseline;margin:auto",
        600,
        "x",
    );
    let body = nest(
        "div",
        "display:flex;flex-wrap:wrap;gap:1e30px 5%;align-content:space-evenly;height:1e7px",
        150,
        &spans,
    );
    let start = Instant::now();
    run_all("nested wrapping flex", &page("", &body));
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(10),
        "nested wrapping flex: took {elapsed:?} (intrinsic measures must be memoized)"
    );
}

#[test]
fn nested_stretched_grid_items_lay_out_once_per_level() {
    // A flex row whose text item makes the line taller than its other item, a chain of nested
    // grids with 1000 columns each (or flex containers, or both in turn): the line stretches
    // that item, so it is laid out again at a definite height, which stretches its own item,
    // and so on down. Each of those layouts measured its item's whole subtree at an auto height
    // again first, so the work grew with the square of the depth times the track count (CI
    // fuzz-smoke, pipeline seed 109: 3.3 s in a release build). Auto-height item measures are
    // memoized per layout pass now, and every level is laid out about twice: the stretched
    // chain costs a small multiple of the same chain without the text item (laid out once per
    // level), whatever the machine's speed. It was about ten times slower than that before.
    let grid = "display:grid;grid-template-columns:repeat(2147483647,1fr);gap:1e30px;width:1e30px";
    for styles in [&[grid][..], &["display:flex"], &["display:flex", grid]] {
        let chain: String = (0..220)
            .map(|i| format!("<div style=\"{}\">", styles[i % styles.len()]))
            .collect();
        let time = |text: &str| {
            let body = format!("<div style=\"display:flex\">{text}{chain}");
            let start = Instant::now();
            run_all("nested stretched grid items", &page("", &body));
            start.elapsed()
        };
        let plain = time("");
        let stretched = time("x");
        assert!(
            stretched < plain * 4 + Duration::from_millis(200),
            "nested stretched items {styles:?}: took {stretched:?}, {plain:?} unstretched \
             (item measures must be memoized)"
        );
    }
}

#[test]
fn huge_border_radius() {
    let css = "div{width:50px;height:50px;border:3px solid red;\
               border-radius:1e30px;background:#00f;overflow:hidden}\
               p{border-radius:50% 1e308px 0 -5px / 1e30px 1px;border:1px solid;opacity:.5;overflow:hidden}\
               span{border-top-left-radius:99999999999px;display:inline-block;width:10px;height:10px;background:red}";
    run_all(
        "border-radius",
        &page(
            css,
            "<div><p>x<span></span></p></div><div style=\"border-radius:-1e30px\"></div>",
        ),
    );
}

#[test]
fn extreme_position_offsets() {
    let css = "div{position:relative;top:1e30px;left:-1e30px;right:1e308px;bottom:-1e308px;width:10px;height:10px}\
               p{position:relative;top:calc(1e30px*1e30);left:50%;overflow:hidden;opacity:.5}";
    run_all(
        "offsets",
        &page(
            css,
            "<div><p>text</p></div><div style=\"top:1e999px;left:-1e999px\">y</div>",
        ),
    );
}

#[test]
fn huge_ol_start_and_markers() {
    let mut body = String::new();
    for start in [
        "2147483647",
        "-2147483648",
        "99999999999999999999",
        "-99999999999999999999",
        "0",
        "1e30",
        "",
        "x",
    ] {
        for ty in ["1", "a", "A", "i", "I", "x"] {
            body.push_str(&format!(
                "<ol start=\"{start}\" type={ty}><li>a<li value=2147483647>b<li>c<li value=-2147483648>d<li>e</ol>\
                 <ol reversed start=\"{start}\"><li>a<li>b<li>c</ol>"
            ));
        }
    }
    let css = "li{list-style-type:upper-alpha}li:nth-child(2n){list-style-type:lower-roman}\
               ol{list-style-type:lower-greek}ul{list-style-type:disc square}";
    run_all("ol start", &page(css, &body));
    run_all("ol start unstyled", &page("", &body));
}

#[test]
fn deep_nested_lists() {
    let body = format!(
        "{}<li>x{}",
        "<ol start=2147483647><li>".repeat(1000),
        "</ol>".repeat(1000)
    );
    run_all("nested ol", &page("", &body));
}

#[test]
fn selectors_at_the_limit() {
    let mut sel = String::from("b");
    for _ in 0..200 {
        sel = format!(":is({sel}, i):not(.zz)");
    }
    let mut chain = String::new();
    for _ in 0..500 {
        chain.push_str("div > p + b ~ i ");
    }
    let css = format!(
        "{sel}{{color:red}}{chain}x{{color:blue}}{}*{{margin:0}}",
        ":not(".repeat(2000)
    );
    run_all(
        "selectors",
        &page(&css, &nest("div", "", 100, "<b>x</b><i>y</i>")),
    );
    fuzz_css(css.as_bytes());
}

#[test]
fn nested_media_and_malformed_queries() {
    let mut css = String::new();
    for _ in 0..500 {
        css.push_str("@media (min-width: 1px) and (max-width: 1e30px) {");
    }
    css.push_str("p{color:red}");
    css.push_str(&"}".repeat(500));
    css.push_str(
        "@media (min-width: calc(1px/0)) {p{margin:0}}@media not (((((all {p{margin:1px}}\
         @media (min-width:1e999px),(max-width:-1e999px),print,,{p{margin:2px}}@media",
    );
    run_all("media", &page(&css, "<p>x</p>"));
    fuzz_css(css.as_bytes());
}

#[test]
fn font_shorthand_edge_cases() {
    let css = "p{font:italic small-caps bold 1e30px/1e30 'a', serif}\
               b{font:12px/calc(1px/0) x}i{font:var(--none) serif}u{font:}\
               div{font:99999999999999999999 12px a,b,c,d,e,f,g,h}";
    run_all(
        "font",
        &page(css, "<p>a</p><b>b</b><i>c</i><u>d</u><div>e</div>"),
    );
}

#[test]
fn style_attribute_mixed() {
    let decl = "width:calc(1px/0);margin:var(--a,var(--a));opacity:1e30;border-radius:1e30px;\
                position:relative;top:1e30px;overflow:hidden;display:inline-block;\
                list-style-type:upper-alpha";
    fuzz_style_attr(decl.as_bytes());
    run_all(
        "style attr",
        &page(
            "",
            &format!("<div style=\"{decl}\"><span style=\"{decl}\">x</span></div>"),
        ),
    );
}

#[test]
fn nested_flex_containers() {
    for style in [
        "display:flex;flex:1 1 0%;align-items:baseline;margin:auto",
        "display:flex;flex-direction:column;flex-grow:1e9;min-height:1e7px;height:50%",
        "display:inline-flex;flex-direction:row-reverse;justify-content:space-around;padding:1e7px",
        "display:flex;flex-direction:column-reverse;align-items:center;flex-shrink:1e9;margin:-1e7px auto",
        "display:flex;flex-wrap:wrap;gap:1e30px 5%;align-content:space-evenly;height:1e7px",
        "display:inline-flex;flex-flow:column wrap-reverse;row-gap:3px;column-gap:1e9px;max-height:50px",
        "display:flex;flex-wrap:wrap;order:-2147483648;flex:1 0 1e9px;align-content:center;padding:1e7px",
    ] {
        run_all("nested flex", &page("", &nest("div", style, 400, "x y z")));
        run_all(
            "nested flex li",
            &page("", &nest("li", style, 400, "x y z")),
        );
    }
}

#[test]
fn first_line_on_hostile_content() {
    // Every block has a rule, the first line is many blocks deep, spans and text are long, and
    // first-letter, floats, inline blocks and soft hyphens are mixed in.
    let css = "div::first-line,p::first-line,li::first-line{color:red;font-size:40px;line-height:3;\
               text-transform:uppercase;background:red}\
               div::first-letter{font-size:300%}p{width:50px}";
    let deep = nest(
        "div",
        "",
        300,
        "<span>a<b>b</b>&shy;c</span> text more text",
    );
    run_all("deep first line", &page(css, &deep));
    let long = format!("<p>{}</p>", "x".repeat(100_000));
    run_all("long first line", &page(css, &long));
    let spans = format!("<p>{}</p>", "<b>a</b> <i>b&shy;c</i> ".repeat(4_000));
    run_all("many spans", &page(css, &spans));
    let blocks = "<div>a b c</div>".repeat(4_000);
    run_all("many blocks", &page(css, &blocks));
    let mixed = "<div><span style='float:left'>f</span><span style='display:inline-block'>i</span>\
                 <p>one two three</p><br>after</div>"
        .repeat(200);
    run_all("mixed", &page(css, &mixed));
    fuzz_css(css.as_bytes());
}

#[test]
fn image_decode_survives_hostile_inputs() {
    use lode_fuzz::fuzz_image_decode;
    // Signatures with no or truncated content, and a PNG header claiming 100000 x 100000.
    let mut huge = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    huge.extend_from_slice(b"IHDR");
    huge.extend_from_slice(&100_000u32.to_be_bytes());
    huge.extend_from_slice(&100_000u32.to_be_bytes());
    huge.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    let inputs: [&[u8]; 8] = [
        b"",
        b"\x89PNG\r\n\x1a\n",
        b"GIF89a",
        b"GIF89a\xff\xff\xff\xff",
        b"RIFF\0\0\0\0WEBPVP8L",
        b"\xff\xd8\xff\xe0\0\x10JFIF\0",
        b"\xff\xd8\xff\xc0\0\x0b\x08\xff\xff\xff\xff\x01\x01\x11\0",
        &huge,
    ];
    for input in inputs {
        fuzz_image_decode(input);
    }
}
