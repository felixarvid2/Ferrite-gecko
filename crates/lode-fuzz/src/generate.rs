//! Grammar-aware generators and a byte mutator.

use crate::rng::Rng;

const TAGS: &[&str] = &[
    "html",
    "head",
    "body",
    "div",
    "span",
    "p",
    "a",
    "b",
    "i",
    "em",
    "strong",
    "u",
    "s",
    "code",
    "pre",
    "h1",
    "h2",
    "h3",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "table",
    "caption",
    "colgroup",
    "col",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "td",
    "th",
    "select",
    "option",
    "optgroup",
    "form",
    "input",
    "button",
    "textarea",
    "label",
    "br",
    "hr",
    "img",
    "center",
    "font",
    "nobr",
    "big",
    "small",
    "tt",
    "blockquote",
    "section",
    "article",
    "svg",
    "math",
    "template",
    "frameset",
    "noscript",
    "title",
    "base",
    "link",
    "meta",
    "script",
    "style",
    "iframe",
    "xmp",
    "plaintext",
    "noembed",
    "noframes",
    "unknown-el",
    "x",
];
const VOID: &[&str] = &["br", "hr", "img", "input", "col", "meta", "link", "base"];
const RAW: &[&str] = &["script", "style", "textarea", "title", "xmp", "iframe"];
const ATTRS: &[&str] = &[
    "class", "id", "style", "href", "src", "title", "lang", "dir", "hidden", "colspan", "rowspan",
    "span", "name", "value", "type", "onclick", "data-x", "xmlns", "width", "height", "align",
    "start", "reversed",
];
const ENTITIES: &[&str] = &[
    "&amp;",
    "&lt;",
    "&gt;",
    "&quot;",
    "&nbsp;",
    "&copy;",
    "&#65;",
    "&#x1F600;",
    "&#0;",
    "&#xD800;",
    "&#x110000;",
    "&#99999999999;",
    "&bogus;",
    "&amp",
    "&",
    "&#",
    "&#x",
    "&notit;",
    "&AElig;",
    "&ouml",
];
const WORDS: &[&str] = &[
    "hello",
    "world",
    "lorem",
    "ipsum",
    "dolor",
    "a",
    "Zażółć",
    "日本語",
    "😀",
    "x",
    "  ",
    "\n",
    "\t",
    "supercalifragilisticexpialidocious",
    "super\u{ad}cali\u{ad}fragi\u{ad}listic",
];

fn gen_text(rng: &mut Rng, out: &mut String) {
    for _ in 0..1 + rng.below(4) {
        if rng.chance(20) {
            out.push_str(rng.pick(ENTITIES));
        } else {
            out.push_str(rng.pick(WORDS));
        }
        out.push(' ');
    }
}

fn gen_attrs(rng: &mut Rng, out: &mut String) {
    for _ in 0..rng.below(4) {
        let name = rng.pick(ATTRS);
        out.push(' ');
        out.push_str(name);
        if rng.chance(80) {
            let q = *rng.pick(&["\"", "'", ""]);
            out.push('=');
            out.push_str(q);
            if *name == "style" {
                out.push_str(&declarations_str(rng, 3));
            } else if rng.chance(30) {
                out.push_str(rng.pick(ENTITIES));
            } else {
                out.push_str(rng.pick(&[
                    "a",
                    "b c",
                    "x y z",
                    "1",
                    "-5",
                    "2147483647",
                    "-2147483648",
                    "99999999999999999999",
                    "1e30",
                    "a",
                    "I",
                    "#frag",
                    "http://e.com/?a=1&b=2",
                ]));
            }
            if rng.chance(95) {
                out.push_str(q);
            }
        }
    }
    if rng.chance(3) {
        out.push_str(" / ");
    }
}

/// A processing instruction: valid targets, invalid targets and data that may
/// close the instruction early. Sometimes left unterminated.
fn gen_pi(rng: &mut Rng, out: &mut String) {
    out.push_str("<?");
    out.push_str(rng.pick(&["target", "_a-b1", "XML", "xml-stylesheet", "a!b", "?", ""]));
    if rng.chance(80) {
        out.push(' ');
        if rng.chance(40) {
            out.push_str(rng.pick(&["x", "a?b", "a??", "?>", "data ", "??>", "\0"]));
        } else {
            gen_text(rng, out);
        }
    }
    if rng.chance(80) {
        out.push_str("?>");
    }
}

/// A deep run of nested boxes sharing one style (overflow clipping, opacity layers, rounded
/// borders, relative offsets, list markers, inline-blocks), then a leaf. Left unclosed
/// sometimes so the depth limits are what ends it.
fn gen_nested(rng: &mut Rng, out: &mut String) {
    let style = *rng.pick(&[
        "overflow:hidden;opacity:.5",
        "overflow:hidden;border-radius:1e30px",
        "overflow:hidden;border-radius:30px 5% / 1e9px 2px;border:3px solid blue;padding:1px",
        "overflow:clip;border-radius:50%;border:1px dotted red;opacity:.99",
        "border:9px double red;border-radius:1e30px 3px;overflow:scroll",
        "border:2px dashed red dotted blue;border-radius:50%;overflow:auto;width:1e9px;height:40px",
        "position:relative;top:1e30px;left:-1e30px",
        "opacity:0.99;border-radius:50%;border:2px solid red;padding:1px",
        "box-shadow:1e30px 5px 1e9px 1e30px red,inset 0 0 99px -9px blue;border-radius:30px",
        "text-shadow:1e30px 5px 1e9px red,-1e30px 0 99px blue,0 0 3px;text-decoration:underline",
        "display:inline-block;width:50%;vertical-align:middle",
        "display:list-item;list-style-type:upper-alpha",
        "display:list-item;list-style-type:hebrew;counter-increment:list-item 2147483647",
        "--x:var(--x);margin:var(--x)",
        "width:calc(100% - 1px);height:calc(1px/0)",
        "float:left;overflow:hidden;position:relative;opacity:.3",
        "float:left;clear:left;height:1e30px",
        "float:right;float:left;clear:both;width:50%",
        "clear:left;margin:1e30px;padding:1e9px",
        "clear:both;margin-top:-1e30px;height:1e9px",
        "float:left;width:1e30px;clear:right;float:none",
        "clear:left;overflow:hidden;columns:2;height:20px",
        "float:right;width:1e30px;height:1e30px;margin:1e9px;padding:1e9px",
        "display:flex;flex:1 1 0%;align-items:baseline;margin:auto",
        "display:flex;flex-direction:column;flex-grow:1e9;min-height:1e7px",
        "display:inline-flex;flex-direction:row-reverse;justify-content:space-around",
        "display:table;border-spacing:1e30px 5px;width:1e30px;border:3px solid red",
        "display:table-cell;width:50%;padding:1e9px;height:1e30px",
        "display:inline-table;border-spacing:3px;position:relative;top:1e30px",
        "display:table-row;height:1e30px;opacity:.5",
        "display:table-row-group;overflow:hidden;position:absolute",
        "display:table-caption;width:1e30px",
        "display:flex;flex-wrap:wrap;gap:1e30px 5%;align-content:space-evenly;height:1e7px",
        "display:inline-flex;flex-flow:column wrap-reverse;row-gap:3px;column-gap:1e9px;max-height:50px",
        "display:flex;flex-wrap:wrap;order:-2147483648;flex:1 0 1e9px;align-content:center",
        "display:grid;grid-template-columns:repeat(2147483647,1fr);gap:1e30px;width:1e30px",
        "display:inline-grid;grid-template-columns:minmax(1e30px,1fr) auto min-content;grid-template-rows:repeat(99999999999,1px 2px)",
        "display:grid;grid-template-columns:50% 1fr;justify-items:center;align-items:end;height:1e7px",
        "display:grid;grid-column:99999999999 / span 99999999;grid-row:-99999999999;grid-auto-rows:1e30px",
        "display:grid;grid-template-columns:repeat(3,minmax(0,1fr));grid-auto-columns:auto;grid-auto-flow:row;gap:5%",
        "grid-column:span 1000;grid-row:2 / -2;justify-self:end;align-self:stretch;order:-5",
        "display:grid;grid-template-columns:repeat(auto-fill,1px);grid-template-rows:repeat(auto-fit,minmax(0.001px,1fr));height:1e7px;gap:0;justify-content:space-evenly",
        "display:grid;grid-template-columns:repeat(auto-fill,minmax(10px,1fr));grid-auto-flow:column dense;gap:1e30px 1px;align-content:space-around;height:300px",
        "display:grid;grid-template-columns:20px repeat(auto-fit,5%) 1e9px;column-gap:50%;justify-content:center;width:1e9px",
        "display:grid;grid-auto-flow:row dense;grid-template-columns:repeat(7,1fr);grid-auto-rows:3px;justify-content:end;align-content:center",
        "display:grid;grid-template-areas:'a a b' 'c . b' 'c d d';grid-template-columns:[x] 1fr [y] 2fr [z];justify-content:stretch",
        "display:grid;grid-template-areas:'a' 'b' 'a'",
        "grid-area:a / b / c / d;justify-self:end",
        "grid-area:main;order:3",
        "grid-column:span x 99999 / x -99999;grid-row:y 2 / span z 7",
        "grid-column:99999 foo / span 1000 bar;grid-row:foo",
        "grid-row:span a 1000 / b;grid-column:-9999 a",
        "transform:rotate(1deg) scale(1.01);overflow:hidden",
        "transform:matrix(1e30,0,0,1e-30,1e30,0);transform-origin:1e30px -1e30px",
        "transform:skew(89.9deg) translate(50%,-1e9px);opacity:.5",
        "filter:blur(1e9px) drop-shadow(red 1e9px -1e9px 1e9px) brightness(1e30)",
        "filter:blur(3px) grayscale(1) hue-rotate(1e30deg);overflow:hidden;opacity:.5",
        "aspect-ratio:1e30/1e-30;width:1e30px;padding:1e9px;box-sizing:border-box",
        "display:inline-block;aspect-ratio:auto 1e-30/1e30;height:1e30px;max-width:5px",
        "aspect-ratio:2;width:50%;min-height:1e30px;max-height:0",
        "width:min-content;max-width:max-content;padding:1e9px;box-sizing:border-box",
        "display:inline-block;width:fit-content(1e30px);min-width:max-content",
        "display:flex;width:fit-content;min-width:min-content;max-width:fit-content(-1%)",
        "clip-path:circle(1e30px at -1e30px 1e30%);opacity:.5;transform:rotate(3deg)",
        "clip-path:polygon(evenodd,0 0,1e30px 5px,-1e30% 1e9px,50% 50%) padding-box;filter:blur(2px)",
        "clip-path:inset(-1e9px 1e9% round 1e30px / 5px) content-box;overflow:hidden",
        "mask-image:linear-gradient(#000,transparent),radial-gradient(#fff,#000);mask-composite:subtract,intersect;opacity:.5",
        "mask:linear-gradient(to right,#000,transparent) 1e30px -1e30px / 1e-9px 1e30px repeat space content-box no-clip exclude luminance",
        "width:1e9px;height:1e9px;mask-image:linear-gradient(#000,#000);mask-size:1px 1px;mask-repeat:round;mask-clip:no-clip",
        "mask-image:url(a.svg#m),none;mask:conic-gradient(#000,#fff) intersect,repeating-linear-gradient(#000 0 1px,#0000 1px 2px) alpha;transform:rotate(7deg)",
        "column-count:99999999999;column-width:1e-9px;column-gap:1e30px;column-rule:1e9px dashed red",
        "columns:3 10px;column-fill:auto;height:20px;column-rule:5px double blue;column-gap:0",
        "columns:1e30px;column-gap:50%;column-rule-style:dotted;width:1e30px;padding:1e9px",
        "column-count:1000;column-width:0.001px;height:1px;column-fill:auto;overflow:hidden",
        "display:inline-block;columns:5;column-gap:normal;max-height:30px;border:3px solid red",
        "columns:2;column-rule:3px solid;float:left;transform:rotate(1deg);display:list-item",
        "display:flex;columns:auto 4;column-gap:1e9px;column-rule:thick groove #0f0",
    ]);
    let tag = *rng.pick(&["div", "span", "li", "ol", "ul", "p", "b", "blockquote", "a"]);
    let depth = *rng.pick(&[3u32, 40, 150, 300, 600]);
    for _ in 0..depth {
        out.push('<');
        out.push_str(tag);
        if tag == "ol" && rng.chance(50) {
            out.push_str(" start=");
            out.push_str(rng.pick(&["-2147483648", "2147483647", "99999999999", "0", "-1"]));
        }
        out.push_str(" style=\"");
        out.push_str(style);
        out.push_str("\">");
    }
    gen_text(rng, out);
    if rng.chance(70) {
        for _ in 0..depth {
            out.push_str("</");
            out.push_str(tag);
            out.push('>');
        }
    }
}

/// A table with hostile geometry: row and column counts around the layout caps (cells are
/// empty, so the document stays small), spacing, widths and heights at the extremes, stray
/// cells and rows outside groups, captions and header / footer groups in any order.
fn gen_table(rng: &mut Rng, out: &mut String) {
    let style = *rng.pick(&[
        "border-spacing:1e30px",
        "border-spacing:3px 0",
        "width:1px;border-spacing:2px",
        "width:1e30px;height:1e30px",
        "display:inline-table;width:50%",
        "border:5px solid red;padding:1e9px",
        "position:absolute;width:calc(100% - 1px)",
        "height:100px;table-layout:fixed;border-collapse:collapse",
        "border-collapse:collapse;border:1e30px solid red;width:1e30px",
        "border-collapse:collapse;border:5px double red;caption-side:bottom;height:1e30px",
        "border-collapse:collapse;border-spacing:1e30px;border-style:hidden dotted dashed",
        "caption-side:bottom;empty-cells:hide;height:300px",
        "table-layout:fixed;width:300px",
        "table-layout:fixed;width:1e30px;border-spacing:1e30px",
        "table-layout:fixed;width:50%;border-collapse:collapse",
        "table-layout:fixed;width:auto",
        "table-layout:fixed;width:-5px;border:1e9px solid red",
        "width:100px;background:red",
    ]);
    let cell = *rng.pick(&[
        "",
        " style=\"width:1e30px\"",
        " style=\"width:50%;padding:1e9px\"",
        " style=\"width:-30%\"",
        " style=\"width:1e30%\"",
        " style=\"width:40%;background:blue\"",
        " style=\"width:calc(50% + 10px)\"",
        " colspan=3 style=\"width:70%\"",
        " style=\"height:1e30px;border:1px solid\"",
        " style=\"display:block\"",
        " colspan=1000 rowspan=70000",
        " colspan=99999999999999999999 rowspan=0",
        " colspan=-1 rowspan=abc",
        " colspan=+3 rowspan=2x",
        " rowspan=0 style=\"vertical-align:bottom;border:3px hidden\"",
        " colspan=2 style=\"vertical-align:baseline;border:1e9px solid blue;padding:1e9px\"",
        " style=\"vertical-align:middle;border-left:2px dashed red;empty-cells:hide\"",
        " style=\"position:absolute;left:1px\"",
        " colspan=3 rowspan=3 style=\"visibility:collapse\"",
    ]);
    // Collapsed rows, row groups and columns (`visibility: collapse`).
    let row_style = *rng.pick(&[
        "",
        "",
        " style=\"visibility:collapse\"",
        " style=\"visibility:collapse;height:1e30px\"",
        " style=\"visibility:visible\"",
    ]);
    let group_style = *rng.pick(&["", "", " style=\"visibility:collapse\""]);
    let cols = *rng.pick(&[1u32, 4, 30, 1100]);
    // Keep the document small: many columns only with one row per group.
    let rows = if cols > 30 {
        1
    } else {
        *rng.pick(&[1u32, 3, 20])
    };
    out.push_str("<table style=\"");
    out.push_str(style);
    out.push_str("\">");
    if rng.chance(40) {
        out.push_str("<caption>c</caption>");
    }
    if rng.chance(60) {
        let cols = *rng.pick(&[
            "<col span=99999999999999999999 style=\"width:1e30px\">",
            "<col span=1000 style=\"width:10%\"><col span=0 style=\"width:-20%\">",
            "<colgroup span=3 style=\"width:30%;background:red\"></colgroup>",
            "<colgroup style=\"background:green;border:3px solid blue\"><col style=\"width:25%\">\
             <col span=2 style=\"width:60%;background:blue\"></colgroup>",
            "<col style=\"width:1e30%\"><col style=\"width:calc(1px + 5%)\">",
            "<colgroup><col span=1000><col span=1000></colgroup><col span=abc>",
            "<col style=\"border:1e9px solid red;background:red;visibility:collapse\">",
            "<colgroup style=\"visibility:collapse\"><col style=\"visibility:visible\"><col span=2></colgroup>",
            "<col span=3 style=\"visibility:collapse;width:40%\"><col>",
        ]);
        out.push_str(cols);
    }
    for part in ["tfoot", "thead", "tbody", ""] {
        if !part.is_empty() && rng.chance(40) {
            continue;
        }
        if !part.is_empty() {
            out.push('<');
            out.push_str(part);
            out.push_str(group_style);
            out.push('>');
        }
        for _ in 0..rows {
            out.push_str("<tr");
            out.push_str(row_style);
            out.push('>');
            for c in 0..cols {
                out.push_str("<td");
                out.push_str(cell);
                out.push('>');
                if c % 7 == 0 {
                    gen_text(rng, out);
                }
            }
            if rng.chance(50) {
                out.push_str("</tr>");
            }
        }
        if !part.is_empty() && rng.chance(60) {
            out.push_str("</");
            out.push_str(part);
            out.push('>');
        }
    }
    if rng.chance(70) {
        out.push_str("</table>");
    }
}

/// A random HTML document, roughly up to `max_len` bytes.
pub fn html(rng: &mut Rng, max_len: usize) -> Vec<u8> {
    let mut s = String::new();
    if rng.chance(50) {
        s.push_str(rng.pick(&[
            "<!DOCTYPE html>",
            "<!doctype html>",
            "<!DOCTYPE>",
            "<!DOCTYPE html PUBLIC \"-//W3C//DTD HTML 4.01//EN\" \"x\">",
            "<!DOCTYPE html SYSTEM",
        ]));
    }
    let mut stack: Vec<&str> = Vec::new();
    while s.len() < max_len {
        match rng.below(100) {
            0..=34 => {
                let t = *rng.pick(TAGS);
                s.push('<');
                s.push_str(t);
                gen_attrs(rng, &mut s);
                s.push('>');
                if RAW.contains(&t) && rng.chance(80) {
                    let body = if t == "style" {
                        String::from_utf8_lossy(&css(rng, 200)).into_owned()
                    } else {
                        let mut b = String::new();
                        gen_text(rng, &mut b);
                        if rng.chance(20) {
                            b.push_str("</sc");
                        }
                        b
                    };
                    s.push_str(&body);
                    if rng.chance(85) {
                        s.push_str("</");
                        s.push_str(t);
                        s.push('>');
                    }
                } else if !VOID.contains(&t) {
                    stack.push(t);
                }
            }
            35..=54 => {
                // Mostly a correct close; sometimes misnested or stray.
                let t = if !stack.is_empty() && rng.chance(70) {
                    stack.pop().unwrap_or("div")
                } else {
                    *rng.pick(TAGS)
                };
                s.push_str("</");
                s.push_str(t);
                if rng.chance(5) {
                    gen_attrs(rng, &mut s);
                }
                s.push('>');
            }
            55..=84 => gen_text(rng, &mut s),
            85..=90 => {
                s.push_str("<!--");
                s.push_str(rng.pick(&["c", "-", "--", "> x", "x --!", "<!--"]));
                if rng.chance(80) {
                    s.push_str("-->");
                }
            }
            91..=93 => {
                if rng.chance(40) {
                    gen_pi(rng, &mut s);
                } else {
                    s.push_str(rng.pick(&[
                        "<![CDATA[x]]>",
                        "<!",
                        "<",
                        "</",
                        "<>",
                        "</>",
                        "<a",
                        "<a b='",
                    ]));
                }
            }
            94..=95 => gen_nested(rng, &mut s),
            96..=97 => gen_table(rng, &mut s),
            _ => s.push(*rng.pick(&['\0', '\r', '\u{FFFD}', '<', '>', '&', '"', '\u{0B}'])),
        }
    }
    s.into_bytes()
}

const SELECTORS: &[&str] = &[
    "p",
    "div",
    "*",
    ".a",
    "#id",
    "a:hover",
    "p:first-child",
    ":root",
    "div > p",
    "div p",
    "div + p",
    "div ~ p",
    "[href]",
    "[type=text]",
    "[a~=b]",
    "[a|=b]",
    "[a^=b]",
    "[a$=b]",
    "[a*=b]",
    "p::before",
    "*::first-letter",
    "div::first-letter",
    "p::first-line",
    "*::first-line",
    "div:first-line",
    "li::first-line",
    "p::first-line span",
    "p::first-line:hover",
    "p::first-line::first-letter",
    ":is(p::first-line)",
    "li::marker",
    "::marker",
    "li:nth-child(2n+1)",
    "p:not(.a)",
    ":not(:not(:not(:is(a, :where(b, .c)))))",
    ":is(:is(:is(:is(div, p), span), a), li) > :not(.x) ~ b + i",
    "div > div > div > div > div > div > div > div",
    "li:nth-child(odd):not(:first-child)",
    "p:nth-child(-n+3)",
    "p:nth-last-child(2n)",
    "p:first-of-type:last-child",
    ":is(.a .b, ul > li)",
    ":not(div p)",
    "a:where(nav > *)",
    ":is(:is(:is(a b) c + d) e ~ f)",
    ":is(a >, > b, :hover, c d)",
    ":has(p)",
    ":has(> p)",
    ":has(+ p, ~ q)",
    "div:has(> ul li.active)",
    "a:not(:has(> b))",
    ":is(a, b):has(c d)",
    ":has(:has(a))",
    ":has(a::before)",
    ":has()",
    ":has(>)",
    ":has(> > a)",
    ":has(a,",
    ":not()",
    ":is()",
    ":not(,)",
    ":is(a,,b)",
    ":is(a, b)",
    ":where(p)",
    "a:visited",
    "html body",
    "ul li li li",
    "p, div, span",
    "::selection",
    ":",
    "[",
    ">",
    ".",
    "#",
    "p >",
    ", p",
    "p:nth-child(",
    "@",
    "&",
    "\\31 23",
    "a\\:b",
    "*|*",
    "ns|p",
];
const PROPS: &[&str] = &[
    "background",
    "background-color",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-color",
    "border-style",
    "border-width",
    "border-top-color",
    "border-top-style",
    "border-top-width",
    "color",
    "display",
    "border-spacing",
    "aspect-ratio",
    "clip-path",
    "mask",
    "mask-image",
    "mask-mode",
    "mask-repeat",
    "mask-position",
    "mask-size",
    "mask-origin",
    "mask-clip",
    "mask-composite",
    "border-collapse",
    "visibility",
    "table-layout",
    "caption-side",
    "empty-cells",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "height",
    "width",
    "line-height",
    "margin",
    "margin-top",
    "margin-left",
    "padding",
    "padding-bottom",
    "text-align",
    "white-space",
    "float",
    "clear",
    "position",
    "z-index",
    "overflow",
    "--custom",
    "--x",
    "--y",
    "unknown-prop",
    "border-radius",
    "box-shadow",
    "text-shadow",
    "border-top-left-radius",
    "border-bottom-right-radius",
    "opacity",
    "overflow",
    "overflow-x",
    "position",
    "top",
    "left",
    "right",
    "bottom",
    "list-style",
    "list-style-type",
    "content",
    "counter-reset",
    "counter-increment",
    "font",
    "min-width",
    "max-width",
    "min-height",
    "max-height",
    "text-indent",
    "text-transform",
    "letter-spacing",
    "word-spacing",
    "tab-size",
    "hyphens",
    "font-variant",
    "font-variant-caps",
    "text-underline-offset",
    "text-underline-position",
    "text-emphasis",
    "text-emphasis-style",
    "text-emphasis-color",
    "text-emphasis-position",
    "text-decoration-style",
    "text-decoration-thickness",
    "vertical-align",
    "flex",
    "flex-grow",
    "flex-shrink",
    "flex-basis",
    "flex-direction",
    "flex-wrap",
    "flex-flow",
    "align-content",
    "order",
    "gap",
    "row-gap",
    "column-gap",
    "column-count",
    "column-width",
    "columns",
    "column-rule",
    "column-rule-width",
    "column-rule-style",
    "column-rule-color",
    "column-fill",
    "column-span",
    "justify-content",
    "align-items",
    "align-self",
    "grid-template-columns",
    "grid-template-rows",
    "grid-auto-columns",
    "grid-auto-rows",
    "grid-auto-flow",
    "grid-template-areas",
    "grid-area",
    "grid-column",
    "grid-row",
    "grid-column-start",
    "grid-row-end",
    "justify-items",
    "justify-self",
    "transform",
    "transform-origin",
    "filter",
    "border-image",
    "border-image-source",
    "border-image-slice",
    "border-image-width",
    "border-image-outset",
    "border-image-repeat",
];
const VALUES: &[&str] = &[
    "balance",
    "linear-gradient(#000,transparent)",
    "linear-gradient(to right,#fff 50%,#0000 50%),none",
    "radial-gradient(#000,#fff) luminance",
    "url(a.png)",
    "no-clip",
    "content-box no-clip",
    "intersect",
    "exclude, subtract, add",
    "luminance, alpha, match-source",
    "linear-gradient(#000,#000) 10px 20px / 5px no-repeat intersect",
    "99999999999",
    "3 100px",
    "2px dashed red",
    "red",
    "#fff",
    "#12345678",
    "#f",
    "rgb(1,2,3)",
    "rgba(255 0 0 / 50%)",
    "hsl(120, 50%, 50%)",
    "hwb(120 0% 0% / 50%)",
    "lab(50% 40 -20)",
    "lch(50% 80 none)",
    "oklab(0.6 0.1 -0.1 / none)",
    "oklch(62.8% 0.2577 29.23deg)",
    "color-mix(in srgb, red 30%, blue)",
    "color-mix(in oklch longer hue, hwb(0 0% 0%), 10% lab(1e308 1e308 1e308))",
    "color-mix(in srgb, color-mix(in lab, red, blue), currentcolor)",
    "color(srgb 1 0 0)",
    "oklch(from red l c h)",
    "transparent",
    "currentcolor",
    "inherit",
    "initial",
    "unset",
    "0",
    "-1px",
    "1e3px",
    "10em",
    "2.5rem",
    "50%",
    "auto",
    "manual",
    "under",
    "wavy",
    "from-font",
    "none",
    "block",
    "inline",
    "inline-block",
    "list-item",
    "table",
    "inline-table",
    "table-cell",
    "table-row",
    "table-row-group",
    "table-header-group",
    "table-caption",
    "collapse",
    "separate",
    "min-content",
    "max-content",
    "fit-content",
    "fit-content(10px)",
    "bottom",
    "show",
    "hide",
    "middle",
    "3px double hidden",
    "2px 3px",
    "flex",
    "inline-flex",
    "grid",
    "inline-grid",
    "1fr",
    "minmax(1px, 1fr)",
    "repeat(3, 1fr)",
    "repeat(99999999999, 1px)",
    "span 2",
    "span 99999999",
    "10000",
    "99999999999",
    "1 / -1",
    "auto / span 3",
    "center",
    "column-reverse",
    "wrap",
    "wrap-reverse",
    "column wrap-reverse",
    "normal 1e30px",
    "-2147483648",
    "space-evenly",
    "baseline",
    "1 1 0%",
    "1e30 1e30 1e30px",
    "left",
    "justify",
    "bold",
    "900",
    "italic",
    "oblique 10deg",
    "serif",
    "monospace",
    "'Arial', sans-serif",
    "nowrap",
    "pre",
    "pre-wrap",
    "solid",
    "dashed",
    "1px solid red",
    "2px dotted #00f",
    "1px 2px 3px 4px",
    "1px 2px 3px 4px 5px",
    "calc(1px + 2em)",
    "var(--x)",
    "url(x.png)",
    "999999999999999999999999px",
    "-999999999999999999999999",
    "1e999",
    "1e-999",
    "NaN",
    "infinity",
    "0.0000000000000001px",
    "10000000px",
    "red !important",
    "!important",
    "\\72 ed",
    "\"unterminated",
    "url(",
    "(((",
    ")))",
    "{}",
    "[",
    ";;",
    "1px/2px",
    "x-large",
    "larger",
    "120%",
    "1.5",
    "0 auto",
    "inherit !important",
    "calc(1px/0)",
    "calc(0px/0)",
    "calc(1e30px * 1e30)",
    "calc(100% - 2em)",
    "calc(calc(calc(calc(1px + 2px) * 2) + 3px) - 1px)",
    "calc((((((((((1px))))))))))",
    "rotate(45deg) translate(10px, 5%) scale(1.5)",
    "matrix(1,0,0,1,1e30,1e-30)",
    "skewX(90deg)",
    "scale(0)",
    "translate3d(1px,2px,3px)",
    "left top 1px",
    "calc(1px +)",
    "calc(",
    "calc()",
    "min(1px, 2em, 50%)",
    "max(10px, calc(1px + 1em))",
    "clamp(1px, 5%, 10px)",
    "clamp(1px)",
    "min()",
    "var(--x)",
    "var(--x, 5px)",
    "var(--x, var(--y, var(--x)))",
    "var(--y, calc(var(--x) * 2))",
    "var(",
    "var(--)",
    "var(x)",
    "var(--x,)",
    "var(--x) var(--y) var(--x)",
    "10px var(--x)",
    "1e30px",
    "-1e30px",
    "1e308px",
    "50% 50% 50% 50% / 1e30px",
    "1e30px / 5px",
    "9999px",
    "relative",
    "absolute",
    "fixed",
    "sticky",
    "hidden",
    "scroll",
    "clip",
    "visible",
    "decimal",
    "lower-roman",
    "upper-alpha",
    "lower-greek",
    "counter(c, hebrew) '.' counters(c, '-', my-style)",
    "c 2147483647",
    "armenian",
    "hebrew",
    "cjk-decimal",
    "hiragana",
    "'str'",
    "my-style",
    "none inside",
    "disc square",
    "inside",
    "0.5",
    "-3",
    "2",
    "1e30",
    "bold 12px/1.5 serif",
    "italic small-caps 700 1e30px/1e30 'x', serif",
    "uppercase",
    "small-caps",
    "all-small-caps",
    "petite-caps",
    "normal small-caps",
    "capitalize",
    "1em",
    "-1e30px",
    "5em 1e30px",
    "linear-gradient(red, blue) 30 / 10px / 5px round stretch",
    "conic-gradient(red, blue) 1 fill / 1px / 0 repeat",
    "repeating-radial-gradient(red, blue 3px) 50% 10% 1e9 0 / 1e9 auto 10% 1px / 1e30px round space",
    "url(a.png) 30",
    "linear-gradient(red, blue) 10 / / 5px",
    "linear-gradient(red, blue) fill 10 fill",
    "30 / 10px / 5px / 1px",
    "10 20 30 40 50",
    "1 fill",
    "fill 25%",
    "round space",
    "stretch repeat round",
    "1 / auto 2 10% 3px",
    "// 5px",
    "0 0 0 0",
    "calc(1px + 1%) calc(2px)",
    "linear-gradient(to right, red 50%, blue 50%) 0.5 fill / 2 / 0.5 space round",
];

fn declarations_str(rng: &mut Rng, n: u32) -> String {
    let mut s = String::new();
    for _ in 0..rng.below(n + 1) {
        s.push_str(rng.pick(PROPS));
        if rng.chance(95) {
            s.push_str(rng.pick(&[":", " : ", ":"]));
        }
        s.push_str(rng.pick(VALUES));
        if rng.chance(90) {
            s.push(';');
        }
    }
    if rng.chance(5) {
        s.push_str(rng.pick(&["}", "{", "/*", "\\", "\"", "'x"]));
    }
    s
}

/// A random declaration list (the content of a `style` attribute).
pub fn declarations(rng: &mut Rng, n: u32) -> Vec<u8> {
    declarations_str(rng, n).into_bytes()
}

/// A random stylesheet, roughly up to `max_len` bytes.
pub fn css(rng: &mut Rng, max_len: usize) -> Vec<u8> {
    let mut s = String::new();
    while s.len() < max_len {
        match rng.below(100) {
            0..=69 => {
                s.push_str(rng.pick(SELECTORS));
                if rng.chance(30) {
                    s.push(' ');
                    s.push_str(rng.pick(SELECTORS));
                }
                s.push_str(" { ");
                s.push_str(&declarations_str(rng, 5));
                if rng.chance(95) {
                    s.push_str(" }");
                }
                s.push('\n');
            }
            70..=79 => {
                s.push_str(rng.pick(&[
                    "@media screen { p { color: red } }",
                    "@media (min-width: 10px) and (max-width: 1e30px) { div { opacity: .5 } }",
                    "@media not all and (min-width: 1px), print { p { color: red } }",
                    "@media (min-width: calc(1px + 1px)) { p { color: red } }",
                    "@media (min-width: 0) { @media (max-width: 1e9px) { p { margin: 0 } } }",
                    "@media screen and (min-width: 1e30px) { * { overflow: hidden } }",
                    ":root { --x: 1px; --y: var(--x) var(--x); --z: var(--z) }",
                    "div { --x: var(--y); --y: var(--x) }",
                    "* { --a: var(--b); --b: var(--c); --c: var(--a, 1px); margin: var(--a) }",
                    "@media (min-width: 100px) {",
                    "@import url(x.css);",
                    "@charset \"utf-8\";",
                    "@font-face { font-family: x; src: url(y) }",
                    "@keyframes k { from { top: 0 } to { top: 1px } }",
                    "@supports (display: grid) { div { display: grid } }",
                    "@page { margin: 1in }",
                    "@counter-style c { system: cyclic; symbols: 'a' 'b'; suffix: ') ' }",
                    "@counter-style c { system: additive; additive-symbols: 1e30 x, 1 y; pad: 99999 z }",
                    "@counter-style c { system: extends d } @counter-style d { system: extends c }",
                    "@counter-style c { system: fixed -2147483648; symbols: a b c; range: infinite -5 }",
                    "@counter-style decimal { system: cyclic; symbols: x }",
                    "@counter-style c { system: numeric; symbols: url(x) a; negative: '-' '-' '-' }",
                    "@counter-style c { system: symbolic; symbols: '' ; fallback: c; range: 0 infinite }",
                    "@counter-style",
                    "@counter-style c {",
                    "@unknown foo bar;",
                    "@",
                    "@media",
                ]));
                s.push('\n');
            }
            80..=89 => s.push_str(rng.pick(&[
                "/* c */", "/*", "<!--", "-->", "\\", "\"", "'", "}", "{", ")", "]", "(", "[", ";",
                "\u{0}", "\\\n",
            ])),
            _ => {
                // Deep or unbalanced nesting and long runs.
                let ch = *rng.pick(&["(", "[", "{", ")", "}", "]", "a", "1"]);
                for _ in 0..rng.below(300) {
                    s.push_str(ch);
                }
            }
        }
    }
    s.into_bytes()
}

/// Applies a few random byte-level edits (flip, insert, delete, splice, repeat).
pub fn mutate(rng: &mut Rng, seed: &[u8], max_len: usize) -> Vec<u8> {
    let mut v = seed.to_vec();
    for _ in 0..1 + rng.below(8) {
        if v.is_empty() {
            v.push(rng.next_u32() as u8);
            continue;
        }
        let i = rng.below(v.len() as u32) as usize;
        match rng.below(7) {
            0 => v[i] ^= 1 << rng.below(8),
            1 => v[i] = rng.next_u32() as u8,
            2 => v.insert(i, *rng.pick(b"<>&\"'/;:{}()[]\\!-=#% \n\0")),
            3 => {
                v.remove(i);
            }
            4 => {
                let end = (i + rng.below(64) as usize).min(v.len());
                v.drain(i..end);
            }
            5 => {
                let end = (i + 1 + rng.below(64) as usize).min(v.len());
                let chunk = v[i..end].to_vec();
                let at = rng.below(v.len() as u32 + 1) as usize;
                v.splice(at..at, chunk);
            }
            _ => {
                let end = (i + 1 + rng.below(16) as usize).min(v.len());
                let chunk = v[i..end].to_vec();
                for _ in 0..rng.below(200) {
                    if v.len() >= max_len {
                        break;
                    }
                    v.splice(i..i, chunk.iter().copied());
                }
            }
        }
    }
    v.truncate(max_len);
    v
}
