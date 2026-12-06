use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

/// html > (head > style, body). Returns (doc, html, head, body).
fn skeleton(css: &str) -> (Document, NodeId, NodeId, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let head = el(&mut d, html, "head", &[]);
    let style = el(&mut d, head, "style", &[]);
    d.append_text(style, css);
    let body = el(&mut d, html, "body", &[]);
    (d, html, head, body)
}

fn styled(d: &Document) -> StyledDocument {
    let author = author_stylesheets(d);
    let mut sheets: Vec<&Stylesheet> = vec![user_agent_stylesheet()];
    sheets.extend(author.iter());
    compute_styles(d, &sheets)
}

fn author(css: &str) -> Stylesheet {
    parse_stylesheet(css, Origin::Author)
}

/// Computes styles with only the given author sheet (no UA) over `d`.
fn only(d: &Document, css: &str) -> StyledDocument {
    let s = author(css);
    compute_styles(d, &[&s])
}

fn px(v: f32) -> LengthPercentageAuto {
    LengthPercentageAuto::Px(v)
}

// ---------- parser ----------

#[test]
fn bad_declarations_are_dropped_up_to_semicolon() {
    let s = author("p { color: red; width: ; bogus: 1; margin-top: 3px 4px; padding-top: 2px }");
    assert_eq!(s.rule_count(), 1);
    assert_eq!(s.diagnostics().len(), 3, "{:?}", s.diagnostics());
    let (d, _, _, body) = skeleton("");
    let mut d = d;
    let p = el(&mut d, body, "p", &[]);
    let st = only(
        &d,
        "p { color: red; width: ; bogus: 1; margin-top: 3px 4px; padding-top: 2px }",
    );
    let s = st.get(p).unwrap();
    assert_eq!(s.color, Color::rgb(255, 0, 0));
    assert_eq!(s.width, LengthPercentageAuto::Auto);
    assert_eq!(s.margin.top, px(0.0));
    assert_eq!(s.padding.top, LengthPercentage::Px(2.0));
}

#[test]
fn unknown_at_rules_and_blocks_are_skipped() {
    let css = "@import url(x.css); @font-feature-values Font One { @styleset { nice-style: 12; } } \
               @font-face { font-family: x; } @charset \"utf-8\"; p { color: blue }";
    let s = author(css);
    assert_eq!(s.rule_count(), 1);
    // `@import` (valid here, recorded) and `@charset` (no effect) are no longer "unsupported".
    assert_eq!(s.diagnostics().len(), 2);
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[]);
    assert_eq!(only(&d, css).get(p).unwrap().color, Color::rgb(0, 0, 255));
}

#[test]
fn unclosed_blocks_still_yield_rule() {
    let css = "p { color: red; margin-left: 5px";
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[]);
    let st = only(&d, css);
    assert_eq!(st.get(p).unwrap().color, Color::rgb(255, 0, 0));
    assert_eq!(st.get(p).unwrap().margin.left, px(5.0));
}

#[test]
fn rule_after_garbage_survives() {
    let s = author("}} p { color: red } @media x { ( } p { color: green }");
    // `}}` start a (bad) qualified rule that never gets a block ... then everything is prelude.
    assert!(s.rule_count() <= 1);
    let s = author("p { color: red } \n <!-- --> q { color: blue } r { color: red");
    assert_eq!(s.rule_count(), 3);
}

#[test]
fn important_and_declaration_list() {
    let b =
        parse_declaration_list("color: red !important; margin: 1px; bogus; width: 5px ! IMPORTANT");
    assert_eq!(b.declarations.len(), 1 + 4 + 1);
    assert_eq!(b.diagnostics.len(), 1);
}

#[test]
fn pathological_input_does_not_panic() {
    let deep = "{".repeat(100_000);
    let s = author(&deep);
    assert_eq!(s.rule_count(), 0);
    let mixed = "a{".to_string() + &"{[(".repeat(50_000);
    let _ = author(&mixed);
    let _ = author(&"(".repeat(100_000));
    let _ = author(&"a { color: red; ".repeat(10_000));
    let list = vec!["div.a > p"; 20_000].join(",") + "{color:red}";
    let s = author(&list);
    assert_eq!(s.rule_count(), 1);
    let long = vec!["a"; 5_000].join(" ") + "{color:red}";
    let s = author(&long);
    assert_eq!(s.rule_count(), 0, "overly complex selector is dropped");
    assert!(!s.diagnostics().is_empty());
    let _ = parse_declaration_list(&"{".repeat(100_000));
}

#[test]
fn deep_tree_with_descendant_selectors_is_fast() {
    let (mut d, _, _, body) = skeleton("");
    let mut cur = body;
    for _ in 0..2000 {
        cur = el(&mut d, cur, "a", &[]);
    }
    let st = only(&d, "a a a a a a a a a a a a a a a a b { color: red }");
    assert!(st.get(cur).is_some());
}

#[test]
fn duplicate_classes_are_matched_once() {
    // 20 000 copies of one class: before, every token re-added the `.a` bucket and every
    // candidate rescanned the whole list (quadratic).
    let (mut d, _, _, body) = skeleton("");
    let classes = "a ".repeat(20_000) + "b";
    let n = el(&mut d, body, "div", &[("class", &classes)]);
    let child = el(&mut d, n, "span", &[]);
    let st = only(
        &d,
        ".a.zz { color: red } .a.b { width: 5px } .a .zz span { height: 1px } .a.b > span { height: 2px }",
    );
    let s = st.get(n).unwrap();
    assert_eq!(s.color, Color::BLACK, "`.a.zz` must not match");
    assert_eq!(s.width, px(5.0));
    assert_eq!(st.get(child).unwrap().height, px(2.0));
}

#[test]
fn many_descendant_rules_over_deep_nesting_and_many_siblings() {
    // 1000 rules `zN div`, 500 nested divs, 2000 sibling divs at the bottom: the ancestor
    // Bloom filter rejects every `zN div` without walking the 500 ancestors.
    let mut css: String = (0..1000)
        .map(|i| format!("z{i} div {{ color: red }}"))
        .collect();
    css.push_str(
        "body div div { width: 3px } body > div > div { height: 4px } div span { height: 5px }",
    );
    let (mut d, _, _, body) = skeleton("");
    let mut cur = body;
    let mut outer = Vec::new();
    for _ in 0..500 {
        cur = el(&mut d, cur, "div", &[]);
        outer.push(cur);
    }
    let sibs: Vec<NodeId> = (0..2000).map(|_| el(&mut d, cur, "div", &[])).collect();
    let st = only(&d, &css);
    for &n in sibs.iter().chain(&outer[1..]) {
        let s = st.get(n).unwrap();
        assert_eq!(s.color, Color::BLACK);
        assert_eq!(s.width, px(3.0));
    }
    assert_eq!(st.get(outer[0]).unwrap().width, LengthPercentageAuto::Auto);
    assert_eq!(st.get(outer[1]).unwrap().height, px(4.0));
    assert_eq!(st.get(outer[2]).unwrap().height, LengthPercentageAuto::Auto);
    assert_eq!(st.get(sibs[0]).unwrap().height, LengthPercentageAuto::Auto);
}

#[test]
fn hundred_thousand_deep_tree_is_styled() {
    let (mut d, _, _, body) = skeleton("");
    let mut cur = body;
    for i in 0..100_000 {
        let class = if i == 10 { "mid" } else { "" };
        cur = el(&mut d, cur, "div", &[("class", class)]);
    }
    let leaf = el(&mut d, cur, "p", &[]);
    let st = only(
        &d,
        "div p { color: red } q div p { width: 1px } p div { height: 1px } .mid div p { margin-top: 2px } div > .mid p { margin-left: 3px }",
    );
    let s = st.get(leaf).unwrap();
    assert_eq!(s.color, Color::rgb(255, 0, 0));
    assert_eq!(s.width, LengthPercentageAuto::Auto);
    assert_eq!(s.margin.top, px(2.0));
    assert_eq!(s.margin.left, px(3.0));
    assert_eq!(st.get(cur).unwrap().height, LengthPercentageAuto::Auto);
}

#[test]
fn too_many_selectors_are_dropped_with_a_diagnostic() {
    let css: String = (0..70_000).map(|i| format!(".c{i}{{color:red}}")).collect();
    let s = author(&css);
    assert_eq!(s.rule_count(), 65_536);
    assert!(s.diagnostics().iter().any(|d| d.contains("65536")));
}

// ---------- selectors ----------

fn tree() -> (Document, NodeId, NodeId, NodeId, NodeId) {
    let (mut d, _, _, body) = skeleton("");
    let div = el(
        &mut d,
        body,
        "div",
        &[("id", "main"), ("class", "box wide"), ("data-x", "a b")],
    );
    let p = el(&mut d, div, "p", &[("class", "t")]);
    let span = el(&mut d, p, "span", &[]);
    (d, div, p, span, body)
}

#[test]
fn descendant_vs_child() {
    let (d, _, p, span, _) = tree();
    let st = only(
        &d,
        "div span { color: red } div > span { width: 1px } div > p { height: 2px }",
    );
    assert_eq!(st.get(span).unwrap().color, Color::rgb(255, 0, 0));
    assert_eq!(st.get(span).unwrap().width, LengthPercentageAuto::Auto);
    assert_eq!(st.get(p).unwrap().height, px(2.0));
}

#[test]
fn ancestor_ids_and_classes_on_intermediate_elements() {
    // div#main.box.wide > p.t > span
    let (d, div, p, span, _) = tree();
    let css = "#main .t span { color: red } \
               .box > p > span { width: 1px } \
               .wide p span { height: 2px } \
               .box .nope span { margin-top: 9px } \
               div.t span { margin-right: 9px } \
               p .box span { margin-bottom: 9px } \
               #main > span { margin-left: 9px } \
               body > #main > .t { padding-top: 3px } \
               body > .t { padding-left: 9px } \
               [data-x] span { padding-right: 4px } \
               [nope] span { padding-bottom: 9px }";
    let st = only(&d, css);
    let s = st.get(span).unwrap();
    assert_eq!(s.color, Color::rgb(255, 0, 0));
    assert_eq!(s.width, px(1.0));
    assert_eq!(s.height, px(2.0));
    // Features present on the path but not in the required arrangement: the filter says
    // "maybe" and the full match rejects.
    assert_eq!(s.margin, Edges::all(px(0.0)));
    assert_eq!(s.padding.right, LengthPercentage::Px(4.0));
    assert_eq!(s.padding.bottom, LengthPercentage::Px(0.0));
    assert_eq!(st.get(p).unwrap().padding.top, LengthPercentage::Px(3.0));
    assert_eq!(st.get(p).unwrap().padding.left, LengthPercentage::Px(0.0));
    assert_eq!(st.get(div).unwrap().color, Color::BLACK);
}

#[test]
fn ancestor_filter_forgets_finished_subtrees() {
    // body > (section.x > div, div > span): `.x span` must not leak into the second subtree.
    let (mut d, _, _, body) = skeleton("");
    let sec = el(&mut d, body, "section", &[("class", "x")]);
    let a = el(&mut d, sec, "span", &[]);
    let div = el(&mut d, body, "div", &[]);
    let b = el(&mut d, div, "span", &[]);
    let st = only(&d, ".x span { color: red } section span { width: 1px }");
    assert_eq!(st.get(a).unwrap().color, Color::rgb(255, 0, 0));
    assert_eq!(st.get(a).unwrap().width, px(1.0));
    assert_eq!(st.get(b).unwrap().color, Color::BLACK);
    assert_eq!(st.get(b).unwrap().width, LengthPercentageAuto::Auto);
}

#[test]
fn compound_attribute_and_case() {
    let (d, div, p, _, _) = tree();
    let css = "DIV#main.box.wide { width: 1px } .box.nope { height: 1px } \
               [data-x~=b] { margin-top: 2px } [data-x=\"a b\"] { margin-bottom: 3px } \
               [data-x=a] { margin-left: 4px } [class] { padding-top: 5px } p.t[class=t] { padding-left: 6px }";
    let st = only(&d, css);
    let s = st.get(div).unwrap();
    assert_eq!(s.width, px(1.0));
    assert_eq!(s.height, LengthPercentageAuto::Auto);
    assert_eq!(s.margin.top, px(2.0));
    assert_eq!(s.margin.bottom, px(3.0));
    assert_eq!(s.margin.left, px(0.0));
    assert_eq!(s.padding.top, LengthPercentage::Px(5.0));
    assert_eq!(st.get(p).unwrap().padding.left, LengthPercentage::Px(6.0));
}

#[test]
fn attribute_operators_and_nth_child_of_in_rules() {
    let (mut d, div, _, _, body) = tree();
    let div2 = el(&mut d, body, "div", &[("class", "other")]);
    let css = "[class^=box] { width: 1px } [class$=WIDE i] { height: 2px } \
               [class*=\"x w\"] { margin-top: 3px } [class|=box] { margin-left: 4px } \
               [class^=\"\"] { margin-right: 5px } \
               div:nth-child(1 of .box) { padding-top: 6px } \
               div:nth-child(1 of .other) { padding-left: 7px }";
    let st = only(&d, css);
    let s = st.get(div).unwrap();
    assert_eq!(s.width, px(1.0));
    assert_eq!(s.height, px(2.0));
    assert_eq!(s.margin.top, px(3.0));
    assert_eq!(s.margin.left, px(0.0)); // "box wide" is neither "box" nor "box-..."
    assert_eq!(s.margin.right, px(0.0)); // an empty value never matches ^=
    assert_eq!(s.padding.top, LengthPercentage::Px(6.0));
    assert_eq!(s.padding.left, LengthPercentage::Px(0.0));
    let s2 = st.get(div2).unwrap();
    assert_eq!(s2.width, LengthPercentageAuto::Auto);
    assert_eq!(s2.padding.left, LengthPercentage::Px(7.0));
    assert_eq!(s2.padding.top, LengthPercentage::Px(0.0));
}

#[test]
fn root_and_first_child() {
    let (mut d, div, p, _, body) = tree();
    let div2 = el(&mut d, body, "div", &[]);
    let st = only(
        &d,
        ":root { width: 9px } div:first-child { height: 7px } * > p:first-child { margin-top: 1px }",
    );
    let html = d.document_element().unwrap();
    assert_eq!(st.get(html).unwrap().width, px(9.0));
    assert_eq!(st.get(body).unwrap().width, LengthPercentageAuto::Auto);
    assert_eq!(st.get(div).unwrap().height, px(7.0));
    assert_eq!(st.get(div2).unwrap().height, LengthPercentageAuto::Auto);
    assert_eq!(st.get(p).unwrap().margin.top, px(1.0));
}

#[test]
fn invalid_selector_drops_whole_rule() {
    for bad in [
        "p, a:visited { color: red }",
        "p::selection { color: red }",
        "p + { color: red }",
        "p ~ { color: red }",
        "+ p { color: red }",
        "a:not(p >) { color: red }",
        "a:not(p q, :visited) { color: red }",
        "a:not() { color: red }",
        "li:nth-child(2 of .x >) { color: red }",
        "li:nth-child(2 of .x > p, :visited) { color: red }",
        "li:nth-child(2n+) { color: red }",
        "a:has(:has(b)) { color: red }",
        "p, { color: red }",
        "> p { color: red }",
        "p > { color: red }",
        "[a^=b x] { color: red }",
        "#1a { color: red }",
        "p..x { color: red }",
    ] {
        let s = author(bad);
        assert_eq!(s.rule_count(), 0, "{bad}");
        assert_eq!(s.diagnostics().len(), 1, "{bad}");
    }
    assert_eq!(author("p, a { color: red }").rule_count(), 1);
    // Complex arguments are valid inside the logical pseudo-classes.
    assert_eq!(author("a:not(p q) { color: red }").rule_count(), 1);
    assert_eq!(author("a:is(p q, :visited) { color: red }").rule_count(), 1);
    assert_eq!(author("a:has(> b) { color: red }").rule_count(), 1);
    assert_eq!(
        author("li:nth-child(2 of .x > p) { color: red }").rule_count(),
        1
    );
}

#[test]
fn specificity_ordering() {
    let (d, div, _, _, _) = tree();
    // id beats class beats type, regardless of source order.
    let st = only(
        &d,
        "#main { color: #010101 } .box { color: #020202 } div { color: #030303 }",
    );
    assert_eq!(st.get(div).unwrap().color, Color::rgb(1, 1, 1));
    let st = only(
        &d,
        "div.box { color: #020202 } .box.wide { color: #030303 } div { color: #040404 }",
    );
    assert_eq!(st.get(div).unwrap().color, Color::rgb(3, 3, 3)); // (0,2,0) beats (0,1,1) and (0,0,1)
    // Equal specificity: later wins.
    let st = only(&d, ".box { color: #020202 } .wide { color: #030303 }");
    assert_eq!(st.get(div).unwrap().color, Color::rgb(3, 3, 3));
    // A selector list uses the matching selector's specificity.
    let st = only(
        &d,
        "#nomatch, div { color: #010101 } .box { color: #020202 }",
    );
    assert_eq!(st.get(div).unwrap().color, Color::rgb(2, 2, 2));
}

// ---------- cascade ----------

#[test]
fn origins_and_important() {
    let (mut d, _, _, body) = skeleton("p { margin-top: 20px; color: red !important } ");
    let p = el(&mut d, body, "p", &[]);
    let st = styled(&d);
    // UA says p margin 1em; author wins.
    assert_eq!(st.get(p).unwrap().margin.top, px(20.0));
    assert_eq!(st.get(p).unwrap().margin.bottom, px(16.0));
    // UA !important beats author !important, author !important beats UA normal.
    let ua = parse_stylesheet(
        "p { color: green !important; width: 1px !important; height: 1px }",
        Origin::UserAgent,
    );
    let au = parse_stylesheet(
        "p { color: red !important; width: 9px !important; height: 9px }",
        Origin::Author,
    );
    let st = compute_styles(&d, &[&ua, &au]);
    let s = st.get(p).unwrap();
    assert_eq!(s.color, Color::rgb(0, 128, 0));
    assert_eq!(s.width, px(1.0));
    assert_eq!(s.height, px(9.0));
}

#[test]
fn important_beats_specificity_and_order() {
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[("id", "x")]);
    let st = only(
        &d,
        "p { color: #010101 !important } #x { color: #020202 } p { color: #030303 }",
    );
    assert_eq!(st.get(p).unwrap().color, Color::rgb(1, 1, 1));
}

#[test]
fn style_attribute_beats_rules_but_not_important_rules() {
    let (mut d, _, _, body) = skeleton("");
    let p = el(
        &mut d,
        body,
        "p",
        &[
            ("id", "x"),
            (
                "style",
                "color: #0a0a0a; width: 3px; height: 3px !important",
            ),
        ],
    );
    let st = only(
        &d,
        "#x { color: #010101; width: 1px !important; height: 1px }",
    );
    let s = st.get(p).unwrap();
    assert_eq!(s.color, Color::rgb(10, 10, 10));
    assert_eq!(s.width, px(1.0)); // important rule beats normal style attribute
    assert_eq!(s.height, px(3.0)); // important style attribute beats important? same level: style wins
}

#[test]
fn source_order_across_sheets() {
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[]);
    let a = author("p { color: #010101 }");
    let b = author("p { color: #020202 }");
    assert_eq!(
        compute_styles(&d, &[&a, &b]).get(p).unwrap().color,
        Color::rgb(2, 2, 2)
    );
    assert_eq!(
        compute_styles(&d, &[&b, &a]).get(p).unwrap().color,
        Color::rgb(1, 1, 1)
    );
}

#[test]
fn author_stylesheets_in_tree_order() {
    let (mut d, _, head, body) = skeleton("p { color: #010101 }");
    let s2 = el(&mut d, head, "style", &[]);
    d.append_text(s2, "p { color: #020202 }");
    let p = el(&mut d, body, "p", &[]);
    assert_eq!(author_stylesheets(&d).len(), 2);
    assert_eq!(styled(&d).get(p).unwrap().color, Color::rgb(2, 2, 2));
}

#[test]
fn style_inside_template_contents_is_inert() {
    let (mut d, _, head, body) = skeleton("p { color: #010101 }");
    let t = el(&mut d, head, "template", &[]);
    let contents = d.create_template_contents();
    d.append_child(t, contents).unwrap();
    let inert = el(&mut d, contents, "style", &[]);
    d.append_text(inert, "p { color: #ff0000 }");
    let p = el(&mut d, body, "p", &[]);
    assert_eq!(author_stylesheets(&d).len(), 1);
    assert_eq!(styled(&d).get(p).unwrap().color, Color::rgb(1, 1, 1));
}

// ---------- inheritance & keywords ----------

#[test]
fn inheritance_vs_non_inheritance() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[]);
    let inner = el(&mut d, outer, "span", &[]);
    let st = only(
        &d,
        "div { color: red; font-size: 20px; margin-top: 5px; background-color: blue; font-weight: bold; text-align: center }",
    );
    let s = st.get(inner).unwrap();
    assert_eq!(s.color, Color::rgb(255, 0, 0));
    assert_eq!(s.font_size, 20.0);
    assert_eq!(s.font_weight, 700);
    assert_eq!(s.text_align, TextAlign::Center);
    assert_eq!(s.margin.top, px(0.0));
    assert!(s.background_color.is_transparent());
}

#[test]
fn css_wide_keywords() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[]);
    let a = el(&mut d, outer, "p", &[("id", "a")]);
    let b = el(&mut d, outer, "p", &[("id", "b")]);
    let c = el(&mut d, outer, "p", &[("id", "c")]);
    let st = only(
        &d,
        "div { color: red; margin-top: 7px; font-size: 20px } \
         #a { color: blue; margin-top: inherit; font-size: initial } \
         #b { color: initial; margin-top: unset; font-size: unset } \
         #c { color: unset; margin: inherit }",
    );
    let (sa, sb, sc) = (st.get(a).unwrap(), st.get(b).unwrap(), st.get(c).unwrap());
    assert_eq!(sa.margin.top, px(7.0));
    assert_eq!(sa.font_size, 16.0);
    assert_eq!(sb.color, Color::BLACK);
    assert_eq!(sb.margin.top, px(0.0));
    assert_eq!(sb.font_size, 20.0);
    assert_eq!(sc.color, Color::rgb(255, 0, 0));
    assert_eq!(sc.margin.top, px(7.0));
}

// ---------- values ----------

fn one(css_decl: &str) -> ComputedStyle {
    let (mut d, _, _, body) = skeleton("");
    let n = el(&mut d, body, "div", &[("style", css_decl)]);
    styled_only_style(&d).get(n).unwrap().clone()
}

fn styled_only_style(d: &Document) -> StyledDocument {
    compute_styles(d, &[])
}

#[test]
fn em_rem_percent_resolution() {
    let (mut d, html, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "font-size: 20px")]);
    let inner = el(
        &mut d,
        outer,
        "div",
        &[(
            "style",
            "font-size: 50%; margin-left: 2em; padding-top: 1rem; width: 10%; line-height: 1.5",
        )],
    );
    let st = only(&d, "html { font-size: 10px }");
    assert_eq!(st.get(html).unwrap().font_size, 10.0);
    let s = st.get(inner).unwrap();
    assert_eq!(s.font_size, 10.0);
    assert_eq!(s.margin.left, px(20.0));
    assert_eq!(s.padding.top, LengthPercentage::Px(10.0));
    assert_eq!(s.width, LengthPercentageAuto::Percent(10.0));
    assert_eq!(s.line_height, LineHeight::Px(15.0));
    // em font-size relative to the parent's.
    let s = one("font-size: 2em");
    assert_eq!(s.font_size, 32.0);
    let s = one("font-size: 1.5em; margin-top: 1em");
    assert_eq!(s.margin.top, px(24.0));
}

#[test]
fn huge_lengths_are_clamped() {
    let s = one("margin-top: 3e38px; height: 3e38px; padding: 3e38px; font-size: 1e30px");
    assert_eq!(s.margin.top, px(1e7));
    assert_eq!(s.height, px(1e7));
    assert_eq!(s.padding, Edges::all(LengthPercentage::Px(1e7)));
    assert_eq!(s.font_size, 10_000.0);

    let s = one(
        "margin-left: -1e999px; margin-right: 1e999in; width: 1e999%; margin-bottom: -1e999%; \
         border: 3e38in solid; line-height: 1e999px",
    );
    assert_eq!(s.margin.left, px(-1e7));
    assert_eq!(s.margin.right, px(1e7));
    assert_eq!(s.margin.bottom, LengthPercentageAuto::Percent(-1e7));
    assert_eq!(s.width, LengthPercentageAuto::Percent(1e7));
    assert_eq!(s.border_width, Edges::all(1e7));
    assert_eq!(s.line_height, LineHeight::Px(1e7));

    // em/rem/number multiplication overflowing f32.
    let s = one("font-size: 1e999em; margin-top: 3e38em; padding-left: 3e38rem; line-height: 3e38");
    assert_eq!(s.font_size, 10_000.0);
    assert_eq!(s.margin.top, px(1e7));
    assert_eq!(s.padding.left, LengthPercentage::Px(1e7));
    assert_eq!(s.line_height, LineHeight::Px(1e7));
    let s = one("font-size: 1e999%; border-width: 3e38em; border-style: solid");
    assert_eq!(s.font_size, 10_000.0);
    assert_eq!(s.border_width, Edges::all(1e7));
    let s = one("font-size: 0px; margin-top: 3e38em; line-height: 3e38");
    assert_eq!(s.margin.top, px(0.0));
    assert_eq!(s.line_height, LineHeight::Px(0.0));

    // Inherited values stay clamped (line-height inherits as a clamped number).
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "line-height: 1e30; font-size: 1e30px")],
    );
    let inner = el(
        &mut d,
        outer,
        "div",
        &[("style", "font-size: 1e30em; width: inherit")],
    );
    let st = styled_only_style(&d);
    let s = st.get(inner).unwrap();
    assert_eq!(s.font_size, 10_000.0);
    assert_eq!(s.line_height, LineHeight::Px(1e7));
}

#[test]
fn line_height_number_inherits_as_number() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "line-height: 2; font-size: 10px")],
    );
    let inner = el(&mut d, outer, "div", &[("style", "font-size: 20px")]);
    let st = compute_styles(&d, &[]);
    assert_eq!(st.get(outer).unwrap().line_height, LineHeight::Px(20.0));
    assert_eq!(st.get(inner).unwrap().line_height, LineHeight::Px(40.0));
    assert_eq!(one("line-height: normal").line_height, LineHeight::Normal);
    assert_eq!(one("line-height: 150%").line_height, LineHeight::Px(24.0));
    assert_eq!(one("line-height: 30px").line_height, LineHeight::Px(30.0));
}

#[test]
fn units() {
    let s = one("margin: 12pt 1in 2pc 25.4mm");
    assert_eq!(s.margin.top, px(16.0));
    assert_eq!(s.margin.right, px(96.0));
    assert_eq!(s.margin.bottom, px(32.0));
    assert_eq!(s.margin.left, px(96.0));
    let s = one("width: 2.54cm; height: 101.6q");
    assert_eq!(s.width, px(96.0));
    assert_eq!(s.height, px(96.0));
    // Invalid: the declaration is dropped, so the initial value remains.
    for bad in [
        "width: 5",
        "padding-top: -1px",
        "border-width: -2px",
        "width: -1px",
    ] {
        assert_eq!(one(bad).width, LengthPercentageAuto::Auto, "{bad}");
    }
    assert_eq!(
        one("padding-top: -1px").padding.top,
        LengthPercentage::Px(0.0)
    );
    assert_eq!(one("margin-top: -4px").margin.top, px(-4.0));
    assert_eq!(one("width: 0").width, px(0.0));
}

#[test]
fn colours() {
    let c = |v: &str| one(&format!("color: {v}")).color;
    assert_eq!(c("red"), Color::rgb(255, 0, 0));
    assert_eq!(c("RebeccaPurple"), Color::rgb(0x66, 0x33, 0x99));
    assert_eq!(c("#abc"), Color::rgb(0xaa, 0xbb, 0xcc));
    assert_eq!(
        c("#abcd"),
        Color {
            r: 0xaa,
            g: 0xbb,
            b: 0xcc,
            a: 0xdd
        }
    );
    assert_eq!(c("#112233"), Color::rgb(0x11, 0x22, 0x33));
    assert_eq!(
        c("#11223344"),
        Color {
            r: 0x11,
            g: 0x22,
            b: 0x33,
            a: 0x44
        }
    );
    assert_eq!(c("rgb(1, 2, 3)"), Color::rgb(1, 2, 3));
    assert_eq!(c("rgb(1 2 3)"), Color::rgb(1, 2, 3));
    assert_eq!(c("rgb(100% 0% 50%)"), Color::rgb(255, 0, 128));
    assert_eq!(
        c("rgba(1, 2, 3, 0.5)"),
        Color {
            r: 1,
            g: 2,
            b: 3,
            a: 128
        }
    );
    assert_eq!(
        c("rgb(1 2 3 / 50%)"),
        Color {
            r: 1,
            g: 2,
            b: 3,
            a: 128
        }
    );
    assert_eq!(c("rgb(300, -4, 3)"), Color::rgb(255, 0, 3));
    assert_eq!(c("hsl(120, 100%, 50%)"), Color::rgb(0, 255, 0));
    assert_eq!(c("hsl(0deg 100% 25%)"), Color::rgb(128, 0, 0));
    assert_eq!(
        c("hsla(240, 100%, 50%, 0.5)"),
        Color {
            r: 0,
            g: 0,
            b: 255,
            a: 128
        }
    );
    assert_eq!(c("transparent"), Color::TRANSPARENT);
    // Invalid colours leave the initial value.
    for bad in [
        "#12",
        "#ggg",
        "rgb(1,2)",
        "rgb(1, 2%, 3)",
        "nonsense",
        "rgb(calc(1) 2 3)",
        "rgb(1,2,3,4,5)",
    ] {
        assert_eq!(c(bad), Color::BLACK, "{bad}");
    }
}

#[test]
fn all_148_named_colours_parse() {
    assert_eq!(lode_css_named_color_count(), 148);
}

fn lode_css_named_color_count() -> usize {
    // Distinct names covered by the table, probed through the public API.
    let names = include_str!("named_colors.txt");
    let mut n = 0;
    for name in names.split_whitespace() {
        let s = one(&format!("background-color: {name}"));
        assert!(
            !s.background_color.is_transparent() || name == "transparent",
            "{name}"
        );
        n += 1;
    }
    n
}

#[test]
fn currentcolor_and_border_color_default() {
    let (mut d, _, _, body) = skeleton("");
    let a = el(
        &mut d,
        body,
        "div",
        &[("style", "color: red; border: 2px solid")],
    );
    let b = el(
        &mut d,
        body,
        "div",
        &[(
            "style",
            "color: red; border: 2px solid blue; border-left-color: currentcolor; background-color: currentColor",
        )],
    );
    let c = el(
        &mut d,
        a,
        "div",
        &[(
            "style",
            "color: green; border-style: solid; border-width: inherit; border-color: inherit",
        )],
    );
    let st = compute_styles(&d, &[]);
    let sa = st.get(a).unwrap();
    assert_eq!(sa.border_color.top, Color::rgb(255, 0, 0));
    assert_eq!(sa.border_width, Edges::all(2.0));
    let sb = st.get(b).unwrap();
    assert_eq!(sb.border_color.top, Color::rgb(0, 0, 255));
    assert_eq!(sb.border_color.left, Color::rgb(255, 0, 0));
    assert_eq!(sb.background_color, Color::rgb(255, 0, 0));
    // `border-color: inherit` of a currentcolor parent resolves against the child's colour.
    let sc = st.get(c).unwrap();
    assert_eq!(sc.border_color.top, Color::rgb(0, 128, 0));
    assert_eq!(sc.border_width.top, 2.0);
    // Without any border declaration the colour still tracks `color`.
    let s = one("color: #123456");
    assert_eq!(s.border_color, Edges::all(Color::rgb(0x12, 0x34, 0x56)));
}

#[test]
fn border_shorthands() {
    let s = one("border: solid 1px red");
    assert_eq!(s.border_width, Edges::all(1.0));
    assert_eq!(s.border_style, Edges::all(BorderStyle::Solid));
    assert_eq!(s.border_color, Edges::all(Color::rgb(255, 0, 0)));
    let s = one("border: thick dashed");
    assert_eq!(s.border_width.top, 5.0);
    assert_eq!(s.border_style.top, BorderStyle::Dashed);
    let s = one("border-width: thin; border-style: dotted; border-top: none");
    assert_eq!(s.border_width.top, 0.0);
    assert_eq!(s.border_width.left, 1.0);
    let s = one("border-width: 1px 2px 3px 4px; border-style: solid hidden");
    assert_eq!(
        s.border_width,
        Edges {
            top: 1.0,
            right: 0.0,
            bottom: 3.0,
            left: 0.0
        }
    );
    let s = one("border: 3px");
    assert_eq!(s.border_width, Edges::all(0.0)); // style none => 0
    let s = one("border: 1px solid red blue");
    assert_eq!(s.border_style, Edges::all(BorderStyle::None));
    let s = one("border-bottom: 2px solid; border-bottom-color: #010203");
    assert_eq!(s.border_width.bottom, 2.0);
    assert_eq!(s.border_color.bottom, Color::rgb(1, 2, 3));
}

#[test]
fn box_shorthands() {
    let s = one("margin: 1px 2px 3px 4px");
    assert_eq!(
        s.margin,
        Edges {
            top: px(1.0),
            right: px(2.0),
            bottom: px(3.0),
            left: px(4.0)
        }
    );
    let s = one("margin: 1px 2px 3px");
    assert_eq!(
        s.margin,
        Edges {
            top: px(1.0),
            right: px(2.0),
            bottom: px(3.0),
            left: px(2.0)
        }
    );
    let s = one("margin: auto 10%");
    assert_eq!(s.margin.top, LengthPercentageAuto::Auto);
    assert_eq!(s.margin.left, LengthPercentageAuto::Percent(10.0));
    let s = one("padding: 5px 6px; padding-left: 1px");
    assert_eq!(s.padding.right, LengthPercentage::Px(6.0));
    assert_eq!(s.padding.left, LengthPercentage::Px(1.0));
    // 5 values are invalid.
    assert_eq!(
        one("margin: 1px 1px 1px 1px 1px").margin,
        Edges::all(px(0.0))
    );
}

#[test]
fn background_shorthand() {
    assert_eq!(
        one("background: red").background_color,
        Color::rgb(255, 0, 0)
    );
    assert_eq!(
        one("background: url(a.png) no-repeat center #00ff00").background_color,
        Color::rgb(0, 255, 0)
    );
    assert_eq!(
        one("background: linear-gradient(red, blue) 0 0 / cover").background_color,
        Color::TRANSPARENT
    );
    assert_eq!(
        one("background-color: blue; background: none").background_color,
        Color::TRANSPARENT
    );
    // Unparseable component invalidates the whole declaration.
    assert_eq!(
        one("background-color: blue; background: red banana").background_color,
        Color::rgb(0, 0, 255)
    );
    // A colour is only allowed in the final layer of a multi-layer background.
    assert_eq!(
        one("background-color: blue; background: red, url(x.png)").background_color,
        Color::rgb(0, 0, 255)
    );
}

fn gradients(decl: &str) -> Vec<Gradient> {
    one(decl).background_image
}

fn stop(color: Color, position: Option<GradientPosition>) -> GradientItem {
    GradientItem::Stop { color, position }
}

const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

#[test]
fn linear_gradient_default_direction_and_stops() {
    let g = gradients("background-image: linear-gradient(red, blue)");
    assert_eq!(
        g,
        vec![Gradient {
            kind: GradientKind::Linear(GradientDirection::Angle(180.0)),
            repeating: false,
            items: vec![stop(RED, None), stop(BLUE, None)],
        }]
    );
    // The shorthand sets the image too, and resets it when absent.
    assert_eq!(gradients("background: linear-gradient(red, blue)"), g);
    assert!(gradients("background-image: linear-gradient(red, blue); background: red").is_empty());
    assert!(
        gradients("background-image: linear-gradient(red, blue); background-image: none")
            .is_empty()
    );
    // Not inherited, but `inherit` copies.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "background-image: linear-gradient(red, blue)")],
    );
    let inner = el(&mut d, outer, "div", &[]);
    let inh = el(
        &mut d,
        outer,
        "div",
        &[("style", "background-image: inherit")],
    );
    let st = styled(&d);
    assert!(st.get(inner).unwrap().background_image.is_empty());
    assert_eq!(st.get(inh).unwrap().background_image, g);
}

#[test]
fn linear_gradient_directions() {
    let dir = |css: &str| {
        gradients(&format!(
            "background-image: linear-gradient({css}, red, blue)"
        ))
        .first()
        .map(|g| match g.kind {
            GradientKind::Linear(d) => d,
            k => panic!("{k:?}"),
        })
    };
    let a = |v: f32| Some(GradientDirection::Angle(v));
    assert_eq!(dir("45deg"), a(45.0));
    assert_eq!(dir("-90deg"), a(-90.0));
    assert_eq!(dir("0.25turn"), a(90.0));
    assert_eq!(dir("100grad"), a(90.0));
    let Some(GradientDirection::Angle(rad)) = dir("3.14159265rad") else {
        panic!("rad");
    };
    assert!((rad - 180.0).abs() < 1e-3);
    assert_eq!(dir("0"), a(0.0));
    assert_eq!(dir("to top"), a(0.0));
    assert_eq!(dir("to right"), a(90.0));
    assert_eq!(dir("to bottom"), a(180.0));
    assert_eq!(dir("to left"), a(270.0));
    let c = |right, bottom| Some(GradientDirection::Corner { right, bottom });
    assert_eq!(dir("to top right"), c(true, false));
    assert_eq!(dir("to right top"), c(true, false));
    assert_eq!(dir("TO BOTTOM LEFT"), c(false, true));
    assert_eq!(dir("to left bottom"), c(false, true));
    // Invalid directions.
    for bad in [
        "to",
        "to top bottom",
        "to left right",
        "to center",
        "to top top",
        "to top right left",
        "45",
        "45px",
        "to 45deg",
        "up",
    ] {
        assert_eq!(dir(bad), None, "{bad}");
    }
}

#[test]
fn linear_gradient_stops_and_hints() {
    use GradientPosition::{Percent, Px};
    let g = gradients(
        "font-size: 10px; background-image: linear-gradient(red 10%, rgb(0 0 255 / 50%) 2em 30px, 25%, transparent, currentcolor 100%)",
    );
    let half_blue = Color {
        r: 0,
        g: 0,
        b: 255,
        a: 128,
    };
    assert_eq!(
        g[0].items.as_slice(),
        &[
            stop(RED, Some(Percent(10.0))),
            stop(half_blue, Some(Px(20.0))),
            stop(half_blue, Some(Px(30.0))),
            GradientItem::Hint(Percent(25.0)),
            stop(Color::TRANSPARENT, None),
            stop(Color::BLACK, Some(Percent(100.0))),
        ]
    );
    // currentcolor is the element's own colour.
    let g = gradients("color: lime; background-image: linear-gradient(currentcolor, blue)");
    assert_eq!(g[0].items[0], stop(Color::rgb(0, 255, 0), None));
    // A hint of 0 is fine.
    assert!(!gradients("background-image: linear-gradient(red, 0, blue)").is_empty());
}

#[test]
fn linear_gradient_invalid() {
    for bad in [
        "linear-gradient()",
        "linear-gradient(red)",
        "linear-gradient(red,)",
        "linear-gradient(,red,blue)",
        "linear-gradient(red blue)",
        "linear-gradient(to right)",
        "linear-gradient(to right, red)",
        "linear-gradient(90deg)",
        "linear-gradient(red 10% 20% 30%, blue)",
        "linear-gradient(red 5, blue)",
        "linear-gradient(red calc(10% + 5px), blue)",
        "linear-gradient(red, 50%)",
        "linear-gradient(50%, red, blue)",
        "linear-gradient(red, 20%, 30%, blue)",
        "linear-gradient(red, banana)",
        "linear-gradient(red, blue) red",
        // `url()` is a valid image now (see background_layers.rs); a malformed one is not.
        "linear-gradient(red, blue), none, url()",
        "url()",
        "linear-gradient(red, blue) linear-gradient(red, blue)",
        "red",
        "none none",
    ] {
        assert!(
            gradients(&format!("background-image: {bad}")).is_empty(),
            "{bad} must be invalid"
        );
        // An invalid declaration leaves an earlier valid one in place.
        let g = gradients(&format!(
            "background-image: linear-gradient(blue, red); background-image: {bad}"
        ));
        assert_eq!(g.len(), 1, "{bad} must be invalid");
    }
}

fn kind_of(value: &str) -> Option<GradientKind> {
    gradients(&format!("background-image: {value}"))
        .first()
        .map(|g| g.kind)
}

fn radial(value: &str) -> Option<(RadialSize, GradientPoint)> {
    match kind_of(value)? {
        GradientKind::Radial { size, center } => Some((size, center)),
        k => panic!("{k:?}"),
    }
}

fn point(x_percent: f32, x_px: f32, y_percent: f32, y_px: f32) -> GradientPoint {
    GradientPoint {
        x_percent,
        x_px,
        y_percent,
        y_px,
    }
}

#[test]
fn radial_gradient_shape_size_and_position() {
    use RadialExtent::*;
    let ext = |circle, extent| RadialSize::Extent { circle, extent };
    let c = GradientPoint::CENTER;
    // Defaults: an ellipse reaching the farthest corner, centred.
    assert_eq!(
        radial("radial-gradient(red, blue)"),
        Some((ext(false, FarthestCorner), c))
    );
    assert_eq!(
        radial("radial-gradient(circle, red, blue)"),
        Some((ext(true, FarthestCorner), c))
    );
    assert_eq!(
        radial("radial-gradient(ellipse, red, blue)"),
        Some((ext(false, FarthestCorner), c))
    );
    for (kw, e) in [
        ("closest-side", ClosestSide),
        ("farthest-side", FarthestSide),
        ("closest-corner", ClosestCorner),
        ("farthest-corner", FarthestCorner),
    ] {
        assert_eq!(
            radial(&format!("radial-gradient({kw}, red, blue)")),
            Some((ext(false, e), c))
        );
        // Shape and size in either order, any case.
        for css in [
            format!("radial-gradient(circle {kw}, red, blue)"),
            format!("radial-gradient({kw} CIRCLE, red, blue)"),
        ] {
            assert_eq!(radial(&css), Some((ext(true, e), c)), "{css}");
        }
        assert_eq!(
            radial(&format!("radial-gradient(ellipse {kw}, red, blue)")),
            Some((ext(false, e), c))
        );
    }
    // Explicit sizes: a circle takes one length, an ellipse two lengths or percentages.
    assert_eq!(
        radial("radial-gradient(30px, red, blue)").map(|r| r.0),
        Some(RadialSize::Circle(30.0))
    );
    assert_eq!(
        radial("radial-gradient(circle 2em, red, blue)").map(|r| r.0),
        Some(RadialSize::Circle(32.0))
    );
    assert_eq!(
        radial("radial-gradient(0, red, blue)").map(|r| r.0),
        Some(RadialSize::Circle(0.0))
    );
    use GradientPosition::{Percent, Px};
    assert_eq!(
        radial("radial-gradient(20px 50%, red, blue)").map(|r| r.0),
        Some(RadialSize::Ellipse(Px(20.0), Percent(50.0)))
    );
    assert_eq!(
        radial("radial-gradient(ellipse 10% 20%, red, blue)").map(|r| r.0),
        Some(RadialSize::Ellipse(Percent(10.0), Percent(20.0)))
    );
    assert_eq!(
        radial("radial-gradient(10px 5px ellipse, red, blue)").map(|r| r.0),
        Some(RadialSize::Ellipse(Px(10.0), Px(5.0)))
    );
    // Positions: all the forms.
    let at = |p: &str| radial(&format!("radial-gradient(at {p}, red, blue)")).map(|r| r.1);
    assert_eq!(at("center"), Some(c));
    assert_eq!(at("left"), Some(point(0.0, 0.0, 50.0, 0.0)));
    assert_eq!(at("right"), Some(point(100.0, 0.0, 50.0, 0.0)));
    assert_eq!(at("top"), Some(point(50.0, 0.0, 0.0, 0.0)));
    assert_eq!(at("bottom"), Some(point(50.0, 0.0, 100.0, 0.0)));
    assert_eq!(at("20px"), Some(point(0.0, 20.0, 50.0, 0.0)));
    assert_eq!(at("25%"), Some(point(25.0, 0.0, 50.0, 0.0)));
    assert_eq!(at("10px 30%"), Some(point(0.0, 10.0, 30.0, 0.0)));
    assert_eq!(at("left top"), Some(point(0.0, 0.0, 0.0, 0.0)));
    assert_eq!(at("top left"), Some(point(0.0, 0.0, 0.0, 0.0)));
    assert_eq!(at("bottom right"), Some(point(100.0, 0.0, 100.0, 0.0)));
    assert_eq!(at("left 10px"), Some(point(0.0, 0.0, 0.0, 10.0)));
    assert_eq!(at("center 25%"), Some(point(50.0, 0.0, 25.0, 0.0)));
    assert_eq!(
        at("right 10px bottom 20px"),
        Some(point(100.0, -10.0, 100.0, -20.0))
    );
    assert_eq!(
        at("bottom 20px right 10px"),
        Some(point(100.0, -10.0, 100.0, -20.0))
    );
    assert_eq!(at("left 5px top 7px"), Some(point(0.0, 5.0, 0.0, 7.0)));
    assert_eq!(at("right 10% top"), Some(point(90.0, 0.0, 0.0, 0.0)));
    assert_eq!(at("center top 4px"), Some(point(50.0, 0.0, 0.0, 4.0)));
    // Shape, size and position together.
    assert_eq!(
        radial("radial-gradient(circle closest-side at 10px 20px, red, blue)"),
        Some((ext(true, ClosestSide), point(0.0, 10.0, 0.0, 20.0)))
    );
    assert_eq!(
        radial("radial-gradient(40px at left bottom, red, blue)"),
        Some((RadialSize::Circle(40.0), point(0.0, 0.0, 100.0, 0.0)))
    );
    // Stops work as in linear gradients, and `repeating-` marks the gradient.
    let g = gradients(
        "background-image: repeating-radial-gradient(circle at 10px 10px, red 10px, 20px, blue 30%)",
    );
    assert!(g[0].repeating);
    assert_eq!(g[0].items.len(), 3);
    assert!(!gradients("background-image: radial-gradient(red, blue)")[0].repeating);
}

#[test]
fn radial_gradient_invalid() {
    for bad in [
        "radial-gradient()",
        "radial-gradient(red)",
        "radial-gradient(circle)",
        "radial-gradient(circle, red)",
        "radial-gradient(at center, red)",
        "radial-gradient(circle circle, red, blue)",
        "radial-gradient(circle ellipse, red, blue)",
        "radial-gradient(closest-side farthest-side, red, blue)",
        "radial-gradient(closest-side 10px, red, blue)",
        "radial-gradient(10px closest-side, red, blue)",
        "radial-gradient(circle 10px 20px, red, blue)",
        "radial-gradient(circle 10%, red, blue)",
        "radial-gradient(ellipse 10px, red, blue)",
        "radial-gradient(10% 20% 30%, red, blue)",
        "radial-gradient(-10px, red, blue)",
        "radial-gradient(10px -5px, red, blue)",
        "radial-gradient(-5% 10%, red, blue)",
        "radial-gradient(ellipse 10px circle, red, blue)",
        "radial-gradient(ellipse 10px closest-side, red, blue)",
        "radial-gradient(bogus, red, blue)",
        "radial-gradient(at, red, blue)",
        "radial-gradient(at left left, red, blue)",
        "radial-gradient(at top bottom, red, blue)",
        "radial-gradient(at 10px 10px 10px, red, blue)",
        "radial-gradient(at left 10px right, red, blue)",
        "radial-gradient(at center 10px top, red, blue)",
        "radial-gradient(at left 10px 20px, red, blue)",
        "radial-gradient(at 10px left, red, blue)",
        "radial-gradient(at right 10px bottom 20px extra, red, blue)",
        "radial-gradient(circle at 10px, 20px, red, blue)",
        "radial-gradient(circle red, blue)",
        "radial-gradient(circle, red 10px 20px 30px, blue)",
        "radial-gradient(circle, 10px, red, blue)",
        "radial-gradient(circle, red, 50%)",
        "radial-gradient(circle, red calc(1px + 2%), blue)",
        "radial-gradient(circle, 45deg, red, blue)",
        "repeating-radial-gradient(red)",
        "repeating-radial-gradient(circle farthest, red, blue)",
        "radial-gradient(red, blue) radial-gradient(red, blue)",
    ] {
        assert!(
            gradients(&format!("background-image: {bad}")).is_empty(),
            "{bad} must be invalid"
        );
    }
}

#[test]
fn repeating_linear_gradient_parses() {
    let g = gradients("background-image: repeating-linear-gradient(45deg, red 0, blue 10px)");
    assert_eq!(g.len(), 1);
    assert!(g[0].repeating);
    assert_eq!(
        g[0].kind,
        GradientKind::Linear(GradientDirection::Angle(45.0))
    );
    assert_eq!(
        gradients("background: REPEATING-LINEAR-GRADIENT(red, blue 20px)").len(),
        1
    );
    for bad in [
        "repeating-linear-gradient(red)",
        "repeating-linear-gradient(red 10%)",
        "repeating-linear-gradient(to nowhere, red, blue)",
        "repeating-linear-gradient(circle, red, blue)",
    ] {
        assert!(
            gradients(&format!("background-image: {bad}")).is_empty(),
            "{bad} must be invalid"
        );
    }
}

fn conic(value: &str) -> Option<(f32, GradientPoint)> {
    match kind_of(value)? {
        GradientKind::Conic { from, center } => Some((from, center)),
        k => panic!("{k:?}"),
    }
}

#[test]
fn conic_gradient_parses() {
    use GradientPosition::Percent;
    assert_eq!(
        conic("conic-gradient(red, blue)"),
        Some((0.0, GradientPoint::CENTER))
    );
    assert_eq!(
        conic("conic-gradient(from 90deg, red, blue)").map(|c| c.0),
        Some(90.0)
    );
    assert_eq!(
        conic("conic-gradient(from 0.25turn, red, blue)").map(|c| c.0),
        Some(90.0)
    );
    assert_eq!(
        conic("conic-gradient(from 0, red, blue)").map(|c| c.0),
        Some(0.0)
    );
    assert_eq!(
        conic("conic-gradient(from -45deg at 10px 20%, red, blue)"),
        Some((-45.0, point(0.0, 10.0, 20.0, 0.0)))
    );
    assert_eq!(
        conic("conic-gradient(at right bottom, red, blue)"),
        Some((0.0, point(100.0, 0.0, 100.0, 0.0)))
    );
    // Angles and percentages are both fractions of a turn; hints too.
    let g = gradients(
        "background-image: conic-gradient(red 0deg, yellow 90deg 25%, 30%, lime 0.5turn, blue 100%)",
    );
    let pos = |i: usize| match g[0].items[i] {
        GradientItem::Stop {
            position: Some(GradientPosition::Percent(p)),
            ..
        } => p,
        GradientItem::Hint(Percent(p)) => p,
        ref i => panic!("{i:?}"),
    };
    assert_eq!(
        (0..6).map(pos).collect::<Vec<_>>(),
        vec![0.0, 25.0, 25.0, 30.0, 50.0, 100.0]
    );
    assert!(!gradients("background-image: conic-gradient(red, blue)")[0].repeating);
    assert!(
        gradients("background-image: repeating-conic-gradient(red 0 10%, blue 10% 20%)")[0]
            .repeating
    );
    for bad in [
        "conic-gradient()",
        "conic-gradient(red)",
        "conic-gradient(from, red, blue)",
        "conic-gradient(from 10px, red, blue)",
        "conic-gradient(from 10, red, blue)",
        "conic-gradient(from 10deg 20deg, red, blue)",
        "conic-gradient(at, red, blue)",
        "conic-gradient(at 10px 10px 10px, red, blue)",
        "conic-gradient(circle, red, blue)",
        "conic-gradient(closest-side, red, blue)",
        "conic-gradient(red 10px, blue)",
        "conic-gradient(red, blue 5)",
        "conic-gradient(red, 10px, blue)",
        "conic-gradient(red, 90deg)",
        "conic-gradient(90deg, red, blue)",
        "conic-gradient(red 1deg 2deg 3deg, blue)",
        "conic-gradient(at left, from 90deg, red, blue)",
        "conic-gradient(at left from 90deg, red, blue)",
        "repeating-conic-gradient(red)",
    ] {
        assert!(
            gradients(&format!("background-image: {bad}")).is_empty(),
            "{bad} must be invalid"
        );
    }
    // Lengths are not allowed in linear/radial stops as angles, and vice versa.
    assert!(gradients("background-image: linear-gradient(red 90deg, blue)").is_empty());
    assert!(gradients("background-image: radial-gradient(red 90deg, blue)").is_empty());
}

#[test]
fn gradient_kinds_mix_in_layers_and_the_shorthand() {
    let g = gradients(
        "background-image: radial-gradient(red, blue), conic-gradient(red, blue), repeating-linear-gradient(red, blue 10px), linear-gradient(red, blue)",
    );
    assert_eq!(g.len(), 4);
    assert!(matches!(g[0].kind, GradientKind::Radial { .. }));
    assert!(matches!(g[1].kind, GradientKind::Conic { .. }));
    assert!(g[2].repeating);
    assert!(matches!(g[3].kind, GradientKind::Linear(_)));
    let s = one(
        "background: radial-gradient(circle at 10px 10px, red, blue) 0 0 / 50px no-repeat, conic-gradient(red, lime), url(x.png), #00f",
    );
    assert_eq!(s.background_image.len(), 2);
    assert_eq!(s.background_color, BLUE);
    // One image per layer in the shorthand.
    assert!(
        one("background: red; background: radial-gradient(red, blue) conic-gradient(red, blue)")
            .background_image
            .is_empty()
    );
    // currentcolor and custom properties work in the new kinds.
    let g = gradients("color: lime; background-image: radial-gradient(currentcolor, blue)");
    assert_eq!(g[0].items[0], stop(Color::rgb(0, 255, 0), None));
    let g = gradients("--a: 20px; background-image: radial-gradient(circle var(--a), red, blue)");
    assert_eq!(
        g[0].kind,
        GradientKind::Radial {
            size: RadialSize::Circle(20.0),
            center: GradientPoint::CENTER
        }
    );
    // Stop caps apply to every kind.
    let stops = |n: usize| vec!["red"; n].join(",");
    for f in [
        "radial-gradient",
        "conic-gradient",
        "repeating-linear-gradient",
    ] {
        assert_eq!(
            gradients(&format!("background-image: {f}({})", stops(256))).len(),
            1,
            "{f}"
        );
        assert!(
            gradients(&format!("background-image: {f}({})", stops(257))).is_empty(),
            "{f}"
        );
    }
}

#[test]
fn gradient_functions_are_reported_by_supports() {
    let v = vp(800.0, 600.0);
    let red = |q: &str| {
        p_color(
            &format!("p {{ color: blue }} @supports {q} {{ p {{ color: red }} }}"),
            v,
        ) == RED
    };
    for f in [
        "linear-gradient(red, blue)",
        "radial-gradient(circle at top, red, blue)",
        "conic-gradient(from 10deg, red, blue)",
        "repeating-linear-gradient(red, blue 10px)",
        "repeating-radial-gradient(red, blue 10px)",
        "repeating-conic-gradient(red, blue 10%)",
    ] {
        assert!(red(&format!("(background-image: {f})")), "{f}");
        assert!(red(&format!("(background: {f})")), "{f}");
    }
    assert!(!red("(background-image: radial-gradient(red))"));
    assert!(!red(
        "(background-image: conic-gradient(circle, red, blue))"
    ));
}

#[test]
fn background_image_layers_and_caps() {
    let g = gradients(
        "background-image: linear-gradient(red, blue), none, linear-gradient(to right, blue, red)",
    );
    assert_eq!(g.len(), 2);
    assert_eq!(
        g[0].kind,
        GradientKind::Linear(GradientDirection::Angle(180.0))
    );
    assert_eq!(
        g[1].kind,
        GradientKind::Linear(GradientDirection::Angle(90.0))
    );
    // Shorthand with a colour in the last layer and other components.
    let s = one("background: linear-gradient(to right, red, blue) 0 0 / cover no-repeat, #00ff00");
    assert_eq!(s.background_color, Color::rgb(0, 255, 0));
    assert_eq!(s.background_image.len(), 1);
    // A url() layer in the shorthand is tolerated but paints no image.
    let s = one("background: linear-gradient(red, blue), url(a.png) red");
    assert_eq!(s.background_image.len(), 1);
    assert_eq!(s.background_color, RED);
    // Caps: 256 stops are fine, 257 are invalid; 16 layers are fine, 17 invalid.
    let stops = |n: usize| vec!["red"; n].join(",");
    assert_eq!(
        gradients(&format!(
            "background-image: linear-gradient({})",
            stops(256)
        ))
        .len(),
        1
    );
    assert!(
        gradients(&format!(
            "background-image: linear-gradient({})",
            stops(257)
        ))
        .is_empty()
    );
    assert!(gradients(&format!("background: linear-gradient({})", stops(257))).is_empty());
    let layers = |n: usize| vec!["linear-gradient(red,blue)"; n].join(",");
    assert_eq!(
        gradients(&format!("background-image: {}", layers(16))).len(),
        16
    );
    assert!(gradients(&format!("background-image: {}", layers(17))).is_empty());
}

#[test]
fn background_image_with_var() {
    let g = gradients("--a: red; background-image: linear-gradient(to right, var(--a), blue)");
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].items[0], stop(RED, None));
}

#[test]
fn font_properties() {
    assert_eq!(one("font-size: medium").font_size, 16.0);
    assert_eq!(one("font-size: xx-small").font_size, 9.0);
    assert_eq!(one("font-size: xxx-large").font_size, 48.0);
    assert_eq!(one("font-size: 12pt").font_size, 16.0);
    assert!((one("font-size: larger").font_size - 19.2).abs() < 1e-4);
    assert!((one("font-size: smaller").font_size - 16.0 / 1.2).abs() < 1e-4);
    assert_eq!(one("font-size: -1px").font_size, 16.0);

    assert_eq!(one("font-weight: bold").font_weight, 700);
    assert_eq!(one("font-weight: bolder").font_weight, 700);
    assert_eq!(one("font-weight: lighter").font_weight, 100);
    assert_eq!(one("font-weight: 1").font_weight, 100);
    assert_eq!(one("font-weight: 1000").font_weight, 900);
    assert_eq!(one("font-weight: 650").font_weight, 650);
    assert_eq!(one("font-weight: 1001").font_weight, 400);
    let (mut d, _, _, body) = skeleton("");
    let a = el(&mut d, body, "div", &[("style", "font-weight: 600")]);
    let b = el(&mut d, a, "div", &[("style", "font-weight: bolder")]);
    let c = el(&mut d, a, "div", &[("style", "font-weight: lighter")]);
    let st = compute_styles(&d, &[]);
    assert_eq!(st.get(b).unwrap().font_weight, 900);
    assert_eq!(st.get(c).unwrap().font_weight, 400);

    assert_eq!(one("font-style: oblique").font_style, FontStyle::Italic);
    assert_eq!(one("font-style: italic").font_style, FontStyle::Italic);

    assert_eq!(one("font-family: serif").font_family, GenericFamily::Serif);
    assert_eq!(
        one("font-family: 'Courier New', serif").font_family,
        GenericFamily::Monospace
    );
    assert_eq!(
        one("font-family: Foo Bar, Times New Roman, monospace").font_family,
        GenericFamily::Serif
    );
    assert_eq!(
        one("font-family: Arial, Helvetica").font_family,
        GenericFamily::SansSerif
    );
    assert_eq!(
        one("font-family: DejaVu Sans Mono").font_family,
        GenericFamily::Monospace
    );
    assert_eq!(
        one("font-family: Georgia, serif").font_family,
        GenericFamily::Serif
    );
    assert_eq!(
        one("font-family: serif,").font_family,
        GenericFamily::SansSerif
    );

    assert_eq!(one("text-align: center").text_align, TextAlign::Center);
    assert_eq!(one("text-align: end").text_align, TextAlign::End);
    assert_eq!(one("text-align: start").text_align, TextAlign::Start);
    assert_eq!(one("text-align: justify").text_align, TextAlign::Justify);
    // `match-parent` on a root-level element matches the initial value of the parent.
    assert_eq!(one("text-align: match-parent").text_align, TextAlign::Start);
    assert_eq!(
        one("text-align-last: auto").text_align_last,
        TextAlignLast::Auto
    );
    assert_eq!(
        one("text-align-last: justify").text_align_last,
        TextAlignLast::Justify
    );
    assert_eq!(
        one("text-align-last: end").text_align_last,
        TextAlignLast::End
    );
    assert_eq!(
        one("text-align-last: start").text_align_last,
        TextAlignLast::Start
    );
    assert_eq!(
        one("text-align-last: center").text_align_last,
        TextAlignLast::Center
    );
    assert_eq!(
        one("text-align-last: bogus").text_align_last,
        TextAlignLast::Auto
    );
    assert_eq!(
        one("white-space: pre-wrap").white_space_collapse,
        WhiteSpace::PreWrap.collapse()
    );
    assert_eq!(
        one("white-space: pre-line").white_space_collapse,
        WhiteSpace::PreLine.collapse()
    );
    assert_eq!(
        one("white-space: break-spaces").white_space_collapse,
        WhiteSpace::BreakSpaces.collapse()
    );
    assert_eq!(
        one("white-space: pre").white_space_collapse,
        WhiteSpace::Pre.collapse()
    );
    assert_eq!(
        one("white-space: normal").white_space_collapse,
        WhiteSpace::Normal.collapse()
    );
    assert_eq!(
        one("white-space: nowrap").white_space_collapse,
        WhiteSpace::Nowrap.collapse()
    );
}

#[test]
fn display_values() {
    assert_eq!(one("display: none").display, Display::None);
    assert_eq!(one("display: list-item").display, Display::ListItem);
    assert_eq!(one("display: flex").display, Display::Flex);
    for (css, d) in [
        ("table", Display::Table),
        ("inline-table", Display::InlineTable),
        ("table-row-group", Display::TableRowGroup),
        ("table-header-group", Display::TableHeaderGroup),
        ("table-footer-group", Display::TableFooterGroup),
        ("table-row", Display::TableRow),
        ("table-column-group", Display::TableColumnGroup),
        ("table-column", Display::TableColumn),
        ("table-cell", Display::TableCell),
        ("table-caption", Display::TableCaption),
    ] {
        assert_eq!(one(&format!("display: {css}")).display, d, "{css}");
    }
    // Out-of-flow boxes are blockified (CSS 2.1 §9.7).
    assert_eq!(
        one("display: table-cell; position: absolute").display,
        Display::Block
    );
    assert_eq!(
        one("display: inline-table; position: absolute").display,
        Display::Table
    );
    assert_eq!(
        one("display: table-cell; display: bogus").display,
        Display::TableCell
    );
    assert_eq!(one("display: inline-block").display, Display::InlineBlock);
    assert_eq!(one("display: inline-flex").display, Display::InlineFlex);
    assert_eq!(one("display: grid").display, Display::Grid);
    assert_eq!(one("display: inline-grid").display, Display::InlineGrid);
    assert_eq!(
        one("display: block; display: contents").display,
        Display::Block
    );
}

// ---------- UA ----------

#[test]
fn ua_defaults() {
    let (mut d, html, head, body) = skeleton("");
    let h1 = el(&mut d, body, "h1", &[]);
    let p = el(&mut d, body, "p", &[]);
    let b = el(&mut d, p, "b", &[]);
    let nested_b = el(&mut d, b, "strong", &[]);
    let a = el(&mut d, p, "a", &[("href", "/")]);
    let a_no = el(&mut d, p, "a", &[]);
    let pre = el(&mut d, body, "pre", &[]);
    let li = el(&mut d, body, "li", &[]);
    let hidden = el(&mut d, body, "div", &[("hidden", "")]);
    let under_hidden = el(&mut d, hidden, "span", &[]);
    let st = styled(&d);
    assert_eq!(st.get(body).unwrap().margin, Edges::all(px(8.0)));
    assert_eq!(st.get(head).unwrap().display, Display::None);
    assert_eq!(st.get(html).unwrap().display, Display::Block);
    let h = st.get(h1).unwrap();
    assert_eq!(h.font_size, 32.0);
    assert_eq!(h.font_weight, 700);
    assert_eq!(h.margin.top, px(32.0 * 0.67));
    assert_eq!(st.get(p).unwrap().margin.top, px(16.0));
    assert_eq!(st.get(b).unwrap().font_weight, 700);
    assert_eq!(st.get(nested_b).unwrap().font_weight, 900);
    assert_eq!(st.get(a).unwrap().color, Color::rgb(0, 0, 0xEE));
    assert_eq!(st.get(a_no).unwrap().color, Color::BLACK);
    assert_eq!(st.get(pre).unwrap().font_family, GenericFamily::Monospace);
    assert_eq!(
        st.get(pre).unwrap().white_space_collapse,
        WhiteSpace::Pre.collapse()
    );
    assert_eq!(st.get(li).unwrap().display, Display::ListItem);
    assert_eq!(st.get(hidden).unwrap().display, Display::None);
    // Elements below display:none are still styled.
    assert_eq!(st.get(under_hidden).unwrap().display, Display::Inline);
    assert!(
        user_agent_stylesheet().diagnostics().is_empty(),
        "{:?}",
        user_agent_stylesheet().diagnostics()
    );
}

#[test]
fn inline_block_root_is_blockified() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(
        &mut d,
        root,
        "x-root",
        &[("style", "display: inline-block")],
    );
    let child = el(&mut d, html, "span", &[("style", "display: inline-block")]);
    let st = compute_styles(&d, &[]);
    assert_eq!(st.get(html).unwrap().display, Display::Block);
    assert_eq!(st.get(child).unwrap().display, Display::InlineBlock);
}

#[test]
fn root_is_blockified_and_detached_not_styled() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "x-root", &[]);
    let child = el(&mut d, html, "span", &[]);
    let loose = d.create_element("div", vec![]);
    let st = compute_styles(&d, &[]);
    assert_eq!(st.get(html).unwrap().display, Display::Block);
    assert_eq!(st.get(child).unwrap().display, Display::Inline);
    assert!(st.get(loose).is_none());
    assert!(st.get(root).is_none());
    // display:none on the root stays none.
    let st = only(&d, "x-root { display: none }");
    assert_eq!(st.get(html).unwrap().display, Display::None);
}

#[test]
fn hr_ua_style() {
    let (mut d, _, _, body) = skeleton("");
    let hr = el(&mut d, body, "hr", &[]);
    let st = styled(&d);
    let s = st.get(hr).unwrap();
    assert_eq!(s.border_width, Edges::all(1.0));
    assert_eq!(s.border_color.top, Color::rgb(128, 128, 128));
    assert_eq!(s.margin.left, LengthPercentageAuto::Auto);
    assert_eq!(s.margin.top, px(8.0));
}

// ---------- @media ----------

fn vp(w: f32, h: f32) -> Viewport {
    Viewport {
        width: w,
        height: h,
        device_pixel_ratio: 1.0,
    }
}

/// Color of a `<p>` styled by `css` (no UA sheet) at viewport `v`.
fn p_color(css: &str, v: Viewport) -> Color {
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[]);
    let s = author(css);
    compute_styles_with_viewport(&d, &[&s], v)
        .get(p)
        .unwrap()
        .color
}

#[test]
fn media_rule_applies_at_one_width_and_not_another() {
    let css = "p { color: blue } @media (min-width: 600px) { p { color: red } }";
    assert_eq!(p_color(css, vp(800.0, 600.0)), RED);
    assert_eq!(p_color(css, vp(599.0, 600.0)), BLUE);
    assert_eq!(p_color(css, vp(600.0, 600.0)), RED);
    // the same parsed sheet re-evaluated: no state is cached in it
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[]);
    let s = author(css);
    let wide = compute_styles_with_viewport(&d, &[&s], vp(900.0, 500.0));
    let narrow = compute_styles_with_viewport(&d, &[&s], vp(300.0, 500.0));
    assert_eq!(wide.get(p).unwrap().color, RED);
    assert_eq!(narrow.get(p).unwrap().color, BLUE);
}

#[test]
fn media_ch_and_ex_use_the_initial_font() {
    // The initial font is 16px sans-serif: 1ch = 16 * 1303 / 2048 = 10.18px, 1ex = 8.75px.
    let ch = "p { color: blue } @media (min-width: 40ch) { p { color: red } }";
    assert_eq!(p_color(ch, vp(407.0, 600.0)), BLUE);
    assert_eq!(p_color(ch, vp(408.0, 600.0)), RED);
    let ex = "p { color: blue } @media (min-width: 40ex) { p { color: red } }";
    assert_eq!(p_color(ex, vp(349.0, 600.0)), BLUE);
    assert_eq!(p_color(ex, vp(350.0, 600.0)), RED);
    // The font of the element being styled has no say.
    let s = "p { font-size: 40px; color: blue } @media (min-width: 40ch) { p { color: red } }";
    assert_eq!(p_color(s, vp(407.0, 600.0)), BLUE);
}

#[test]
fn compute_styles_uses_the_default_viewport() {
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[]);
    let s = author("@media (width: 800px) and (height: 600px) { p { color: red } }");
    assert_eq!(compute_styles(&d, &[&s]).get(p).unwrap().color, RED);
}

#[test]
fn media_rules_keep_source_order_and_specificity() {
    let css = "@media screen { p { color: red } } p { color: blue }";
    assert_eq!(p_color(css, vp(800.0, 600.0)), BLUE);
    let css = "#a { color: red } @media screen { p { color: blue } }";
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[("id", "a")]);
    let s = author(css);
    let st = compute_styles(&d, &[&s]);
    assert_eq!(st.get(p).unwrap().color, RED);
}

#[test]
fn nested_media_needs_all_levels() {
    let css = "@media (min-width: 500px) { @media (max-width: 700px) { p { color: red } } \
               p { margin-left: 5px } }";
    assert_eq!(p_color(css, vp(600.0, 400.0)), RED);
    assert_ne!(p_color(css, vp(800.0, 400.0)), RED);
    assert_ne!(p_color(css, vp(400.0, 400.0)), RED);
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[]);
    let s = author(css);
    let st = compute_styles_with_viewport(&d, &[&s], vp(800.0, 400.0));
    assert_eq!(st.get(p).unwrap().margin.left, px(5.0));
    let st = compute_styles_with_viewport(&d, &[&s], vp(400.0, 400.0));
    assert_eq!(st.get(p).unwrap().margin.left, px(0.0));
}

#[test]
fn media_query_lists_and_malformed_queries() {
    let v = vp(800.0, 600.0);
    let red = |q: &str| p_color(&format!("@media {q} {{ p {{ color: red }} }}"), v) == RED;
    assert!(red("print, (min-width: 700px)"));
    assert!(!red("print"));
    assert!(!red("(min-width: 700px) and"));
    assert!(!red("(nonsense: 1)"));
    assert!(!red("not (nonsense: 1)"));
    assert!(red(""));
    assert!(red("not print and (min-width: 1px)"));
    assert!(red("ONLY SCREEN AND (400px <= width <= 900px)"));
}

#[test]
fn media_diagnostics_and_rule_counts() {
    let s =
        author("@media (min-width: 1px) { p { color: red } q { color: blue } } r { color: red }");
    assert_eq!(s.rule_count(), 3);
    assert!(s.diagnostics().is_empty(), "{:?}", s.diagnostics());
    // missing block
    let s = author("@media screen; p { color: red }");
    assert_eq!(s.rule_count(), 1);
    assert_eq!(s.diagnostics().len(), 1);
    // unclosed @media still keeps what was inside
    let s = author("@media screen { p { color: red }");
    assert_eq!(s.rule_count(), 1);
}

#[test]
fn media_depth_cap_drops_deeper_rules_with_a_diagnostic() {
    let nest = |n: usize| {
        let mut css = "@media all {".repeat(n);
        css.push_str("p { color: red }");
        css.push_str(&"}".repeat(n));
        css
    };
    let ok = author(&nest(16));
    assert_eq!(ok.rule_count(), 1);
    assert!(ok.diagnostics().is_empty());
    let deep = author(&nest(17));
    assert_eq!(deep.rule_count(), 0);
    assert_eq!(deep.diagnostics().len(), 1);
    assert_eq!(p_color(&nest(16), vp(1.0, 1.0)), RED);
    assert_ne!(p_color(&nest(17), vp(1.0, 1.0)), RED);
}

#[test]
fn media_rules_share_the_selector_budget() {
    // 70_000 selectors inside @media exceed the 65_536 per-sheet cap like top-level ones.
    let mut css = String::from("@media all {");
    for i in 0..70_000 {
        css.push_str(&format!(".c{i}{{color:red}}"));
    }
    css.push('}');
    let s = author(&css);
    assert_eq!(s.rule_count(), 65_536);
    assert!(
        s.diagnostics()
            .iter()
            .any(|d| d.contains("rule(s) dropped")),
        "{:?}",
        s.diagnostics()
    );
}

#[test]
fn media_robustness_huge_lists_and_deep_nesting() {
    let v = vp(800.0, 600.0);
    // huge query list: the whole rule is dropped with a diagnostic
    let list = vec!["(min-width: 1px)"; 100_000].join(",");
    let s = author(&format!(
        "@media {list} {{ p {{ color: red }} }} p {{ color: blue }}"
    ));
    assert_eq!(s.rule_count(), 1);
    assert_eq!(s.diagnostics().len(), 1);
    // one huge query
    let long = vec!["(min-width: 1px)"; 100_000].join(" and ");
    let css = format!("@media {long} {{ p {{ color: red }} }}");
    assert_ne!(p_color(&css, v), RED);
    // deep parentheses in the prelude
    let deep = format!(
        "@media {}width > 1px{} {{ p {{ color: red }} }}",
        "(".repeat(50_000),
        ")".repeat(50_000)
    );
    assert_ne!(p_color(&deep, v), RED);
    // deep unbalanced nesting
    let _ = author(&"@media all{".repeat(50_000));
    let _ = author(&"@media all{(".repeat(50_000));
    // many sibling @media blocks are capped
    let many = "@media all { p { color: red } }".repeat(10_000);
    let s = author(&many);
    assert!(s.rule_count() <= 4096);
    assert!(!s.diagnostics().is_empty());
    assert_eq!(p_color(&many, v), RED);
    // junk preludes never panic
    for junk in [
        "@media (",
        "@media )",
        "@media (width:",
        "@media ((((",
        "@media {",
        "@media",
        "@media ,,, {}",
        "@media (width >= ) {}",
        "@media (= width) {}",
        "@media (<= <= width) {}",
    ] {
        let _ = author(junk).rule_count();
    }
}

// ---------- font shorthand ----------

fn font_of(decls: &str) -> ComputedStyle {
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[("style", decls)]);
    compute_styles(&d, &[]).get(p).unwrap().clone()
}

#[test]
fn font_shorthand_full_form() {
    let s = font_of("font: italic small-caps bold condensed 20px/30px monospace");
    assert_eq!(s.font_style, FontStyle::Italic);
    assert_eq!(s.font_weight, 700);
    assert_eq!(s.font_size, 20.0);
    assert_eq!(s.line_height, LineHeight::Px(30.0));
    assert_eq!(s.font_family, GenericFamily::Monospace);
}

#[test]
fn font_shorthand_minimal_and_orders() {
    let s = font_of("font: 12px serif");
    assert_eq!(s.font_size, 12.0);
    assert_eq!(s.font_family, GenericFamily::Serif);
    assert_eq!(s.font_weight, 400);
    assert_eq!(s.font_style, FontStyle::Normal);
    assert_eq!(s.line_height, LineHeight::Normal);
    let s = font_of("font: 600 italic 10px/2 'Times New Roman', serif");
    assert_eq!(s.font_weight, 600);
    assert_eq!(s.font_style, FontStyle::Italic);
    assert_eq!(s.line_height, LineHeight::Px(20.0));
    assert_eq!(s.font_family, GenericFamily::Serif);
    let s = font_of("font: normal normal normal normal 15px/normal monospace");
    assert_eq!(s.font_size, 15.0);
    assert_eq!(s.line_height, LineHeight::Normal);
    let s = font_of("font: bold 150% sans-serif");
    assert_eq!(s.font_size, 24.0);
    assert_eq!(s.font_weight, 700);
    let s = font_of("font: large serif; ");
    assert_eq!(s.font_size, 18.0);
}

#[test]
fn font_shorthand_resets_unset_longhands() {
    let s = font_of(
        "font-style: italic; font-weight: bold; line-height: 40px; font-family: monospace; \
         font: 14px serif",
    );
    assert_eq!(s.font_style, FontStyle::Normal);
    assert_eq!(s.font_weight, 400);
    assert_eq!(s.line_height, LineHeight::Normal);
    assert_eq!(s.font_family, GenericFamily::Serif);
    // a later longhand overrides the shorthand
    let s = font_of("font: bold 14px serif; font-weight: 300");
    assert_eq!(s.font_weight, 300);
    // the shorthand also overrides inherited values
    let (mut d, _, _, body) = skeleton("");
    let style = "line-height: 50px; font-style: italic";
    let div = el(&mut d, body, "div", &[("style", style)]);
    let p = el(&mut d, div, "p", &[("style", "font: 10px serif")]);
    let st = compute_styles(&d, &[]);
    assert_eq!(st.get(p).unwrap().line_height, LineHeight::Normal);
    assert_eq!(st.get(p).unwrap().font_style, FontStyle::Normal);
}

#[test]
fn font_shorthand_css_wide_keywords() {
    let (mut d, _, _, body) = skeleton("");
    let style = "font: italic bold 30px monospace";
    let div = el(&mut d, body, "div", &[("style", style)]);
    let p = el(&mut d, div, "p", &[("style", "font: inherit")]);
    let q = el(
        &mut d,
        div,
        "p",
        &[("style", "font: italic 9px serif; font: initial")],
    );
    let st = compute_styles(&d, &[]);
    let s = st.get(p).unwrap();
    assert_eq!(
        (s.font_size, s.font_weight, s.font_style),
        (30.0, 700, FontStyle::Italic)
    );
    assert_eq!(s.font_family, GenericFamily::Monospace);
    let s = st.get(q).unwrap();
    assert_eq!(
        (s.font_size, s.font_weight, s.font_style),
        (16.0, 400, FontStyle::Normal)
    );
}

#[test]
fn font_shorthand_invalid_forms_are_dropped() {
    for bad in [
        "font: caption",
        "font: menu",
        "font: small-caption",
        "font: status-bar",
        "font: 12px",
        "font: serif",
        "font: bold",
        "font: bold italic bold 12px serif",
        "font: italic oblique 12px serif",
        "font: normal normal normal normal normal 12px serif",
        "font: 12px/ serif",
        "font: 12px/-1 serif",
        "font: 12px / 1.5 / 2 serif",
        "font: 12px/1.5",
        "font: bold 12px, serif",
        "font: 12 serif",
        "font: small-caps small-caps 12px serif",
        "font: condensed expanded 12px serif",
        "font: -5px serif",
        "font: bold 12px inherit",
    ] {
        let b = parse_declaration_list(bad);
        assert!(b.declarations.is_empty(), "`{bad}` should be dropped");
        assert_eq!(b.diagnostics.len(), 1, "`{bad}`");
    }
    // a dropped declaration leaves earlier values alone
    let s = font_of("font-weight: bold; font: caption");
    assert_eq!(s.font_weight, 700);
}

// ---------- border-radius ----------

fn lpx(v: f32) -> LengthPercentage {
    LengthPercentage::Px(v)
}

fn corner(h: LengthPercentage, v: LengthPercentage) -> CornerRadius {
    CornerRadius {
        horizontal: h,
        vertical: v,
    }
}

fn radii_of(decl: &str) -> [CornerRadius; 4] {
    let r = one(decl).border_radius;
    [r.top_left, r.top_right, r.bottom_right, r.bottom_left]
}

#[test]
fn border_radius_initial_is_zero() {
    assert_eq!(one("color: red").border_radius, BorderRadius::ZERO);
    assert_eq!(ComputedStyle::default().border_radius, BorderRadius::ZERO);
}

#[test]
fn border_radius_longhands() {
    let r = one("border-top-left-radius: 4px").border_radius;
    assert_eq!(r.top_left, corner(lpx(4.0), lpx(4.0)));
    assert_eq!(r.top_right, CornerRadius::ZERO);
    let r = one("border-bottom-right-radius: 4px 8px").border_radius;
    assert_eq!(r.bottom_right, corner(lpx(4.0), lpx(8.0)));
    let r = one("border-top-right-radius: 10% 50%").border_radius;
    assert_eq!(
        r.top_right,
        corner(
            LengthPercentage::Percent(10.0),
            LengthPercentage::Percent(50.0)
        )
    );
    let r = one("border-bottom-left-radius: 1em; font-size: 10px").border_radius;
    assert_eq!(r.bottom_left, corner(lpx(10.0), lpx(10.0)));
}

#[test]
fn border_radius_shorthand_expansion() {
    let c = |v: f32| corner(lpx(v), lpx(v));
    assert_eq!(
        radii_of("border-radius: 1px"),
        [c(1.0), c(1.0), c(1.0), c(1.0)]
    );
    // TL+BR, TR+BL.
    assert_eq!(
        radii_of("border-radius: 1px 2px"),
        [c(1.0), c(2.0), c(1.0), c(2.0)]
    );
    // TL, TR+BL, BR.
    assert_eq!(
        radii_of("border-radius: 1px 2px 3px"),
        [c(1.0), c(2.0), c(3.0), c(2.0)]
    );
    assert_eq!(
        radii_of("border-radius: 1px 2px 3px 4px"),
        [c(1.0), c(2.0), c(3.0), c(4.0)]
    );
}

#[test]
fn border_radius_slash_syntax() {
    assert_eq!(
        radii_of("border-radius: 10px / 20px"),
        [corner(lpx(10.0), lpx(20.0)); 4]
    );
    assert_eq!(
        radii_of("border-radius: 1px 2px 3px 4px / 5px 6px"),
        [
            corner(lpx(1.0), lpx(5.0)),
            corner(lpx(2.0), lpx(6.0)),
            corner(lpx(3.0), lpx(5.0)),
            corner(lpx(4.0), lpx(6.0)),
        ]
    );
    // No spaces around the slash, percentages and 0.
    let pct = LengthPercentage::Percent(50.0);
    assert_eq!(
        radii_of("border-radius: 50%/10px 0"),
        [
            corner(pct, lpx(10.0)),
            corner(pct, lpx(0.0)),
            corner(pct, lpx(10.0)),
            corner(pct, lpx(0.0)),
        ]
    );
}

#[test]
fn border_radius_invalid_values_are_dropped() {
    for bad in [
        "border-radius: -1px",
        "border-radius: 1px 2px 3px 4px 5px",
        "border-radius: 1px /",
        "border-radius: / 1px",
        "border-radius: 1px / 2px / 3px",
        "border-radius: 1px / 2px 3px 4px 5px 6px",
        "border-radius: red",
        "border-radius: 5",
        "border-radius: auto",
        "border-radius: calc(1px + 2px) calc(1 + 2)",
        "border-top-left-radius: 1px 2px 3px",
        "border-top-left-radius: -5%",
        "border-top-left-radius: 1px / 2px",
    ] {
        assert_eq!(one(bad).border_radius, BorderRadius::ZERO, "{bad}");
    }
    // An invalid declaration does not discard an earlier valid one.
    assert_eq!(
        one("border-radius: 3px; border-radius: -1px")
            .border_radius
            .top_left,
        corner(lpx(3.0), lpx(3.0))
    );
}

#[test]
fn border_radius_cascade_keywords_and_not_inherited() {
    let (mut d, _, _, body) = skeleton("");
    let parent = el(&mut d, body, "div", &[("style", "border-radius: 7px")]);
    let plain = el(&mut d, parent, "div", &[]);
    let inherit = el(
        &mut d,
        parent,
        "div",
        &[("style", "border-radius: inherit")],
    );
    let initial = el(
        &mut d,
        parent,
        "div",
        &[("style", "border-radius: initial")],
    );
    let mixed = el(
        &mut d,
        parent,
        "div",
        &[(
            "style",
            "border-radius: 9px; border-top-left-radius: inherit; border-top-right-radius: 1px 2px",
        )],
    );
    let st = styled_only_style(&d);
    let seven = corner(lpx(7.0), lpx(7.0));
    assert_eq!(st.get(parent).unwrap().border_radius.top_left, seven);
    assert_eq!(st.get(plain).unwrap().border_radius, BorderRadius::ZERO);
    assert_eq!(
        st.get(inherit).unwrap().border_radius,
        st.get(parent).unwrap().border_radius
    );
    assert_eq!(st.get(initial).unwrap().border_radius, BorderRadius::ZERO);
    let m = st.get(mixed).unwrap().border_radius;
    assert_eq!(m.top_left, seven);
    assert_eq!(m.top_right, corner(lpx(1.0), lpx(2.0)));
    assert_eq!(m.bottom_right, corner(lpx(9.0), lpx(9.0)));
}

#[test]
fn border_radius_huge_values_stay_finite() {
    let r = one("border-radius: 3e38in 1e300px / 1e9% 1e10em").border_radius;
    for c in [r.top_left, r.top_right, r.bottom_right, r.bottom_left] {
        for v in [c.horizontal, c.vertical] {
            match v {
                LengthPercentage::Px(p) | LengthPercentage::Percent(p) => {
                    assert!(p.is_finite() && p >= 0.0, "{p}");
                }
                LengthPercentage::Calc(_) => {}
            }
        }
    }
}
// ---------- min/max sizes and box-sizing ----------

#[test]
fn min_max_and_box_sizing_parse_and_do_not_inherit() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("id", "o")]);
    let inner = el(&mut d, outer, "div", &[("id", "i")]);
    let forced = el(&mut d, outer, "div", &[("id", "f")]);
    let st = only(
        &d,
        "#o { min-width: 10px; max-width: 50%; min-height: 2em; max-height: none; box-sizing: border-box } \
         #f { min-width: inherit; box-sizing: inherit; max-width: auto; min-height: -1px }",
    );
    let o = st.get(outer).unwrap();
    assert_eq!(o.min_width, px(10.0));
    assert_eq!(o.max_width, LengthPercentageAuto::Percent(50.0));
    assert_eq!(o.min_height, px(32.0));
    assert_eq!(o.max_height, LengthPercentageAuto::Auto);
    assert_eq!(o.box_sizing, BoxSizing::BorderBox);
    // Not inherited by default.
    let i = st.get(inner).unwrap();
    assert_eq!(i.min_width, LengthPercentageAuto::Auto);
    assert_eq!(i.max_width, LengthPercentageAuto::Auto);
    assert_eq!(i.box_sizing, BoxSizing::ContentBox);
    // Explicit inherit works; invalid declarations (`max-width: auto`, negative) are dropped.
    let f = st.get(forced).unwrap();
    assert_eq!(f.min_width, px(10.0));
    assert_eq!(f.box_sizing, BoxSizing::BorderBox);
    assert_eq!(f.max_width, LengthPercentageAuto::Auto);
    assert_eq!(f.min_height, LengthPercentageAuto::Auto);
}

// ---------- sibling combinators, structural and logical pseudo-classes ----------

/// body > ul > li * n with text between; returns (doc, the li elements).
fn list(n: usize) -> (Document, Vec<NodeId>) {
    let (mut d, _, _, body) = skeleton("");
    let ul = el(&mut d, body, "ul", &[]);
    let lis = (0..n)
        .map(|i| {
            d.append_text(ul, " ");
            el(
                &mut d,
                ul,
                "li",
                &[("class", if i % 3 == 0 { "t" } else { "" })],
            )
        })
        .collect();
    (d, lis)
}

#[test]
fn sibling_combinators_in_the_cascade() {
    let (d, lis) = list(6);
    let st = only(
        &d,
        "li + li { width: 1px } .t ~ li { height: 2px } .t + .t { margin-top: 9px } \
         li + li + li + li + li + li { margin-left: 5px } \
         li + li + li + li + li { margin-right: 6px }",
    );
    let w = |i: usize| st.get(lis[i]).unwrap().width;
    assert_eq!(w(0), LengthPercentageAuto::Auto);
    assert!((1..6).all(|i| w(i) == px(1.0)));
    assert_eq!(st.get(lis[0]).unwrap().height, LengthPercentageAuto::Auto);
    assert!((1..6).all(|i| st.get(lis[i]).unwrap().height == px(2.0)));
    assert!((0..6).all(|i| st.get(lis[i]).unwrap().margin.top == px(0.0)));
    // A chain of n `li` needs n elements up to and including the subject.
    assert_eq!(st.get(lis[5]).unwrap().margin.left, px(5.0));
    assert_eq!(st.get(lis[4]).unwrap().margin.left, px(0.0));
    assert_eq!(st.get(lis[4]).unwrap().margin.right, px(6.0));
    assert_eq!(st.get(lis[5]).unwrap().margin.right, px(6.0));
    assert_eq!(st.get(lis[3]).unwrap().margin.right, px(0.0));
}

#[test]
fn structural_pseudo_classes_in_the_cascade() {
    let (d, lis) = list(7);
    let st = only(
        &d,
        "li:nth-child(odd) { width: 1px } li:nth-child(3n+2) { height: 2px } \
         li:nth-last-child(-n+2) { margin-top: 3px } li:first-child { margin-left: 4px } \
         li:last-child { margin-right: 5px } li:only-child { padding-top: 9px } \
         li:nth-of-type(2) { padding-left: 6px } li:last-of-type { padding-right: 7px }",
    );
    for (i, &n) in lis.iter().enumerate() {
        let s = st.get(n).unwrap();
        let pos = i + 1;
        assert_eq!(s.width == px(1.0), pos % 2 == 1, "{pos}");
        assert_eq!(s.height == px(2.0), pos % 3 == 2, "{pos}");
        assert_eq!(s.margin.top == px(3.0), pos >= 6, "{pos}");
        assert_eq!(s.margin.left == px(4.0), pos == 1);
        assert_eq!(s.margin.right == px(5.0), pos == 7);
        assert_eq!(s.padding.top, LengthPercentage::Px(0.0));
        assert_eq!(s.padding.left == LengthPercentage::Px(6.0), pos == 2);
        assert_eq!(s.padding.right == LengthPercentage::Px(7.0), pos == 7);
    }
}

#[test]
fn logical_pseudo_classes_and_specificity_in_the_cascade() {
    let (d, lis) = list(3);
    // lis[0] has class t. `:where` contributes nothing, so the plain `li.t` rule wins even
    // though it comes first; `:is(.t, #x)` counts as an id, `:not(.t)` as a class.
    let st = only(
        &d,
        "li.t { color: #010101 } :where(li, ul, #zzz).t { color: #020202 } \
         li { width: 1px } li:not(.t) { width: 2px } li:is(.t, #x) { width: 3px } \
         :is(li, p):not(:first-child) { height: 4px } li:where(:last-child) { height: 5px } \
         li:not(.t):not(:last-child) { margin-top: 6px }",
    );
    let c = |i: usize| st.get(lis[i]).unwrap();
    assert_eq!(c(0).color, Color::rgb(1, 1, 1));
    assert_eq!(c(0).width, px(3.0));
    assert_eq!(c(1).width, px(2.0));
    assert_eq!(c(2).width, px(2.0));
    assert_eq!(c(0).height, LengthPercentageAuto::Auto);
    // `li:where(:last-child)` (0,0,1) loses to `:is(li, p):not(:first-child)` (0,1,1).
    assert_eq!(c(2).height, px(4.0));
    assert_eq!(c(1).margin.top, px(6.0));
    assert_eq!(c(2).margin.top, px(0.0));
}

#[test]
fn invalid_new_selector_syntax_drops_the_rule_with_a_diagnostic() {
    let deep = format!("{}a{} {{ color: red }}", ":not(".repeat(9), ")".repeat(9));
    let s = author(&deep);
    assert_eq!(s.rule_count(), 0);
    assert!(
        s.diagnostics().iter().any(|m| m.contains("nested deeper")),
        "{:?}",
        s.diagnostics()
    );
    let ok = format!("{}a{} {{ color: red }}", ":not(".repeat(8), ")".repeat(8));
    assert_eq!(author(&ok).rule_count(), 1);
    // A bad selector in a list drops the entire rule.
    let s = author("li:nth-child(2n+1), p:nth-child(bogus) { color: red }");
    assert_eq!(s.rule_count(), 0);
    assert_eq!(s.diagnostics().len(), 1);
}

#[test]
fn adversarial_selectors_and_wide_trees_stay_bounded() {
    use std::time::{Duration, Instant};
    let start = Instant::now();

    // Parsing: very deep :not nesting, huge an+b numbers, long sibling chains, big lists.
    let deep = ":not(".repeat(100_000) + &")".repeat(100_000);
    let big = "9".repeat(5_000);
    let mut css = String::new();
    css.push_str(&format!("{deep} {{ color: red }}\n"));
    css.push_str(&format!("li:nth-child({big}n+{big}) {{ color: red }}\n"));
    css.push_str(&format!(
        "li:nth-last-of-type(-{big}n-{big}) {{ color: red }}\n"
    ));
    css.push_str(&format!("li:nth-child(n-{big}) {{ width: 1px }}\n"));
    css.push_str(&format!(
        "{} {{ color: red }}\n",
        vec!["li"; 5_000].join(" + ")
    ));
    css.push_str(&format!(
        ":is({}) {{ color: red }}\n",
        vec!["li"; 100_000].join(",")
    ));
    css.push_str(&format!(
        "{} {{ color: red }}\n",
        ":first-child".repeat(100_000)
    ));
    let sheet = author(&css);
    // Valid: the three huge an+b rules and the `:first-child` pile-up (a plain compound);
    // the deep nesting, the 5000-link chain and the 100 000-argument list are dropped.
    assert_eq!(sheet.rule_count(), 4, "{:?}", sheet.diagnostics());

    // Matching: 10 000 siblings and chains of `~` and `+` that mostly cannot match.
    let (d, lis) = list(10_000);
    let rules = [
        "li ~ li ~ li ~ li ~ li ~ li ~ li ~ li ~ li ~ li ~ b { color: red }",
        "i ~ i ~ i ~ li { color: red }",
        "li ~ li ~ li ~ li ~ i { color: red }",
        ".nope ~ li { height: 1px }",
        "li:not(.t) ~ li:not(.t) ~ li:not(.t) ~ .nope { height: 1px }",
        "li + li + li + li + li + li + li + li + li + li + b { color: red }",
        "ul li:nth-child(2n+1) ~ li:nth-last-child(3n+1) + li { margin-top: 1px }",
    ]
    .join("\n");
    let st = only(&d, &rules);
    // None of the rules but the last can match anything.
    for &n in &lis {
        let s = st.get(n).unwrap();
        assert_eq!(s.color, Color::BLACK);
        assert_eq!(s.height, LengthPercentageAuto::Auto);
    }
    assert!(
        lis.iter()
            .any(|&n| st.get(n).unwrap().margin.top == px(1.0))
    );

    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_secs(60),
        "adversarial selectors took {elapsed:?}"
    );
}

// ---------- list-style ----------

fn list_style_of(css: &str) -> (ListStyleType, ListStylePosition) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let li = el(&mut d, html, "li", &[]);
    let st = only(&d, &format!("li {{ {css} }}"));
    let s = st.get(li).unwrap();
    (s.list_style_type.clone(), s.list_style_position)
}

#[test]
fn list_style_type_keywords() {
    use ListStyleType::*;
    for (kw, want) in [
        ("none", None),
        ("disc", Disc),
        ("circle", Circle),
        ("square", Square),
        ("decimal", Decimal),
        ("decimal-leading-zero", DecimalLeadingZero),
        ("lower-alpha", LowerAlpha),
        ("lower-latin", LowerAlpha),
        ("UPPER-ALPHA", UpperAlpha),
        ("upper-latin", UpperAlpha),
        ("lower-roman", LowerRoman),
        ("upper-roman", UpperRoman),
    ] {
        assert_eq!(
            list_style_of(&format!("list-style-type: {kw}")).0,
            want,
            "{kw}"
        );
    }
    // Other counter styles (predefined or the author's) are kept by name, strings as is.
    assert_eq!(
        list_style_of("list-style-type: Armenian").0,
        Named("armenian".into())
    );
    assert_eq!(
        list_style_of("list-style-type: MyStyle").0,
        Named("MyStyle".into())
    );
    assert_eq!(list_style_of("list-style-type: 'x'").0, Str("x".into()));
    // Invalid values drop the declaration: the initial value stays.
    for bad in [
        "1x",
        "inherit inherit",
        "default",
        "'a' 'b'",
        "url(a.png)",
        "2",
    ] {
        assert_eq!(
            list_style_of(&format!("list-style-type: {bad}")).0,
            Disc,
            "{bad}"
        );
    }
}

#[test]
fn list_style_shorthand() {
    use ListStylePosition::*;
    use ListStyleType::*;
    assert_eq!(list_style_of("list-style: square inside"), (Square, Inside));
    assert_eq!(
        list_style_of("list-style: inside lower-roman"),
        (LowerRoman, Inside)
    );
    assert_eq!(list_style_of("list-style: none"), (None, Outside));
    assert_eq!(
        list_style_of("list-style: decimal none"),
        (Decimal, Outside)
    );
    assert_eq!(list_style_of("list-style: none none"), (None, Outside));
    assert_eq!(list_style_of("list-style: inside"), (Disc, Inside));
    // The shorthand resets omitted parts.
    assert_eq!(
        list_style_of("list-style-position: inside; list-style: circle"),
        (Circle, Outside)
    );
    // Invalid: duplicates, images, unknown words; the whole declaration is dropped.
    assert_eq!(list_style_of("list-style: disc square"), (Disc, Outside));
    assert_eq!(
        list_style_of("list-style: url(a.png) square"),
        (Disc, Outside)
    );
    assert_eq!(list_style_of("list-style: square foo"), (Disc, Outside));
    assert_eq!(
        list_style_of("list-style: square; list-style: none none none"),
        (Square, Outside)
    );
}

#[test]
fn list_style_inherits_and_wide_keywords() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let ul = el(&mut d, html, "ul", &[]);
    let li = el(&mut d, ul, "li", &[]);
    let st = only(
        &d,
        "ul { list-style: square inside } li { list-style-position: initial }",
    );
    assert_eq!(st.get(li).unwrap().list_style_type, ListStyleType::Square);
    assert_eq!(
        st.get(li).unwrap().list_style_position,
        ListStylePosition::Outside
    );
    assert_eq!(
        st.get(ul).unwrap().list_style_position,
        ListStylePosition::Inside
    );
    let st = only(
        &d,
        "ul { list-style-type: circle } li { list-style: inherit }",
    );
    assert_eq!(st.get(li).unwrap().list_style_type, ListStyleType::Circle);
}

#[test]
fn ua_list_styles_by_nesting() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let ul1 = el(&mut d, html, "ul", &[]);
    let li1 = el(&mut d, ul1, "li", &[]);
    let ul2 = el(&mut d, li1, "ul", &[]);
    let li2 = el(&mut d, ul2, "li", &[]);
    let ul3 = el(&mut d, li2, "ul", &[]);
    let li3 = el(&mut d, ul3, "li", &[]);
    let ul4 = el(&mut d, li3, "ul", &[]);
    let ol = el(&mut d, html, "ol", &[]);
    let oli = el(&mut d, ol, "li", &[]);
    let oul = el(&mut d, oli, "ul", &[]);
    let st = compute_styles(&d, &[user_agent_stylesheet()]);
    let ty = |n| st.get(n).unwrap().list_style_type.clone();
    assert_eq!(ty(li1), ListStyleType::Disc);
    assert_eq!(ty(ul2), ListStyleType::Circle);
    assert_eq!(ty(li2), ListStyleType::Circle);
    assert_eq!(ty(ul3), ListStyleType::Square);
    assert_eq!(ty(ul4), ListStyleType::Square);
    assert_eq!(ty(oli), ListStyleType::Decimal);
    assert_eq!(ty(oul), ListStyleType::Circle);
    assert!(user_agent_stylesheet().diagnostics().is_empty());
}

// ---------- position, offsets, overflow ----------

fn one_div_style(css: &str) -> ComputedStyle {
    let (mut d, _, _, body) = skeleton("");
    let div = el(&mut d, body, "div", &[]);
    let st = only(&d, css);
    st.get(div).unwrap().clone()
}

#[test]
fn position_relative_and_offsets_parse() {
    let s = one_div_style(
        "div { position: relative; top: 5px; right: -10%; bottom: auto; left: calc(10px + 5%) }",
    );
    assert_eq!(s.position, Position::Relative);
    assert_eq!(s.inset.top, px(5.0));
    assert_eq!(s.inset.right, LengthPercentageAuto::Percent(-10.0));
    assert_eq!(s.inset.bottom, LengthPercentageAuto::Auto);
    assert!(matches!(s.inset.left, LengthPercentageAuto::Calc(_)));
}

#[test]
fn sticky_and_static_compute_without_diagnostics() {
    for (v, want) in [("sticky", Position::Sticky), ("static", Position::Static)] {
        let css = format!("div {{ position: relative }} div {{ position: {v} }}");
        let sheet = author(&css);
        assert!(sheet.diagnostics().is_empty(), "{v}");
        assert_eq!(one_div_style(&css).position, want, "{v}");
    }
    assert!(!author("div { position: bogus }").diagnostics().is_empty());
}

#[test]
fn absolute_and_fixed_compute_and_blockify() {
    for (v, want) in [("absolute", Position::Absolute), ("fixed", Position::Fixed)] {
        let css = format!("div {{ position: relative }} div {{ position: {v} }}");
        assert!(author(&css).diagnostics().is_empty(), "{v}");
        assert_eq!(one_div_style(&css).position, want, "{v}");
        // CSS 2.1 §9.7: inline and inline-block compute to block.
        for d in ["inline", "inline-block", "block", "list-item"] {
            let css = format!("div {{ position: {v}; display: {d} }}");
            let got = one_div_style(&css).display;
            let want_d = match d {
                "list-item" => Display::ListItem,
                _ => Display::Block,
            };
            assert_eq!(got, want_d, "{v} {d}");
        }
    }
}

#[test]
fn position_and_offsets_are_not_inherited_but_can_be_forced() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[]);
    let inner = el(&mut d, outer, "span", &[]);
    let st = only(&d, "div { position: relative; top: 4px }");
    assert_eq!(st.get(inner).unwrap().position, Position::Static);
    assert_eq!(st.get(inner).unwrap().inset.top, LengthPercentageAuto::Auto);
    let st = only(
        &d,
        "div { position: relative; top: 4px } span { position: inherit; top: inherit }",
    );
    assert_eq!(st.get(inner).unwrap().position, Position::Relative);
    assert_eq!(st.get(inner).unwrap().inset.top, px(4.0));
}

fn ov(decls: &str) -> (Overflow, Overflow) {
    let s = one_div_style(&format!("div {{ {decls} }}"));
    (s.overflow_x, s.overflow_y)
}

#[test]
fn overflow_keywords_and_shorthand() {
    use Overflow::*;
    for (v, want) in [
        ("visible", (Visible, Visible)),
        ("hidden", (Hidden, Hidden)),
        ("clip", (Clip, Clip)),
        ("scroll", (Scroll, Scroll)),
        ("auto", (Auto, Auto)),
        ("visible visible", (Visible, Visible)),
        ("clip clip", (Clip, Clip)),
        ("hidden visible", (Hidden, Auto)),
        ("visible auto", (Auto, Auto)),
        ("clip scroll", (Hidden, Scroll)),
        ("scroll clip", (Scroll, Hidden)),
        ("visible clip", (Visible, Clip)),
        ("clip visible", (Clip, Visible)),
        ("hidden auto", (Hidden, Auto)),
        ("HIDDEN Scroll", (Hidden, Scroll)),
    ] {
        assert_eq!(ov(&format!("overflow: {v}")), want, "{v}");
    }
    for bad in [
        "bogus",
        "hidden hidden hidden",
        "",
        "hidden bogus",
        "10px",
        "overlay",
        "hidden, auto",
    ] {
        let css = format!("div {{ overflow: hidden; overflow: {bad} }}");
        assert_eq!(
            ov(&format!("overflow: hidden; overflow: {bad}")),
            (Hidden, Hidden),
            "{css}"
        );
        assert!(!author(&css).diagnostics().is_empty(), "{css}");
    }
    assert_eq!(ov(""), (Visible, Visible));
}

#[test]
fn overflow_longhands_and_computed_value_rules() {
    use Overflow::*;
    assert_eq!(ov("overflow-x: hidden"), (Hidden, Auto));
    assert_eq!(ov("overflow-y: hidden"), (Auto, Hidden));
    assert_eq!(ov("overflow-x: clip"), (Clip, Visible));
    assert_eq!(ov("overflow-y: clip"), (Visible, Clip));
    assert_eq!(ov("overflow-x: clip; overflow-y: auto"), (Hidden, Auto));
    assert_eq!(ov("overflow-x: scroll; overflow-y: clip"), (Scroll, Hidden));
    assert_eq!(ov("overflow-x: clip; overflow-y: clip"), (Clip, Clip));
    assert_eq!(
        ov("overflow-x: visible; overflow-y: visible"),
        (Visible, Visible)
    );
    // A longhand after the shorthand overrides one axis; the shorthand resets both.
    assert_eq!(ov("overflow: scroll; overflow-y: visible"), (Scroll, Auto));
    assert_eq!(ov("overflow-x: scroll; overflow: clip"), (Clip, Clip));
    // Longhands take exactly one keyword.
    for bad in [
        "overflow-x: hidden hidden",
        "overflow-y: bogus",
        "overflow-x:",
    ] {
        assert!(
            !author(&format!("div {{ {bad} }}")).diagnostics().is_empty(),
            "{bad}"
        );
    }
    assert_eq!(ov("overflow-x: hidden; overflow-x: bogus"), (Hidden, Auto));
}

#[test]
fn overflow_is_not_inherited_but_inherit_and_initial_work_per_axis() {
    use Overflow::*;
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[]);
    let plain = el(&mut d, outer, "p", &[("id", "a")]);
    let inh = el(&mut d, outer, "p", &[("id", "b")]);
    let init = el(&mut d, outer, "p", &[("id", "c")]);
    let st = only(
        &d,
        "div { overflow-x: clip; overflow-y: scroll } \
         #b { overflow-x: inherit } #c { overflow: hidden; overflow-y: initial }",
    );
    let pair = |n| {
        let s = st.get(n).unwrap();
        (s.overflow_x, s.overflow_y)
    };
    assert_eq!(pair(outer), (Hidden, Scroll));
    assert_eq!(pair(plain), (Visible, Visible));
    // `inherit` takes the parent's computed value (clip became hidden next to scroll).
    assert_eq!(pair(inh), (Hidden, Auto));
    // Computed rules run after the cascade: hidden next to an initial (visible) y.
    assert_eq!(pair(init), (Hidden, Auto));
}

// ---------- text-transform / letter-spacing / text-indent ----------

#[test]
fn text_transform_values_and_invalid() {
    assert_eq!(one("").text_transform, TextTransform::None);
    assert_eq!(
        one("text-transform: uppercase").text_transform,
        TextTransform::Uppercase
    );
    assert_eq!(
        one("text-transform: LOWERCASE").text_transform,
        TextTransform::Lowercase
    );
    assert_eq!(
        one("text-transform: capitalize").text_transform,
        TextTransform::Capitalize
    );
    // Out of scope values are invalid: the declaration is dropped, the earlier one stays.
    for bad in [
        "full-width",
        "full-size-kana",
        "uppercase full-width",
        "capitalize lowercase",
        "none none",
        "10px",
    ] {
        assert_eq!(
            one(&format!("text-transform: uppercase; text-transform: {bad}")).text_transform,
            TextTransform::Uppercase,
            "{bad}"
        );
    }
}

#[test]
fn text_properties_inherit_and_initial() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[(
            "style",
            "text-transform: capitalize; letter-spacing: 3px; text-indent: 10%",
        )],
    );
    let inner = el(&mut d, outer, "p", &[]);
    let reset = el(
        &mut d,
        outer,
        "p",
        &[(
            "style",
            "text-transform: initial; letter-spacing: initial; text-indent: initial",
        )],
    );
    let st = styled_only_style(&d);
    let i = st.get(inner).unwrap();
    assert_eq!(i.text_transform, TextTransform::Capitalize);
    assert_eq!(i.letter_spacing, 3.0);
    assert_eq!(i.text_indent, LengthPercentage::Percent(10.0));
    let r = st.get(reset).unwrap();
    assert_eq!(r.text_transform, TextTransform::None);
    assert_eq!(r.letter_spacing, 0.0);
    assert_eq!(r.text_indent, LengthPercentage::Px(0.0));
    // Anonymous boxes inherit too.
    let a = ComputedStyle::inherit_from(i);
    assert_eq!(a.letter_spacing, 3.0);
    assert_eq!(a.text_indent, LengthPercentage::Percent(10.0));
    assert_eq!(a.text_transform, TextTransform::Capitalize);
}

#[test]
fn letter_spacing_values() {
    assert_eq!(one("letter-spacing: normal").letter_spacing, 0.0);
    assert_eq!(one("letter-spacing: 2px").letter_spacing, 2.0);
    assert_eq!(one("letter-spacing: -1.5px").letter_spacing, -1.5);
    assert_eq!(one("letter-spacing: 0").letter_spacing, 0.0);
    // em is relative to the element's own font size.
    assert_eq!(
        one("font-size: 20px; letter-spacing: 0.1em").letter_spacing,
        2.0
    );
    assert_eq!(one("letter-spacing: calc(1px + 2px)").letter_spacing, 3.0);
    assert_eq!(
        one("font-size: 10px; letter-spacing: calc(1em - 4px)").letter_spacing,
        6.0
    );
    // Computed as an absolute length: inherited as px, not re-resolved.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "font-size: 10px; letter-spacing: 1em")],
    );
    let inner = el(&mut d, outer, "p", &[("style", "font-size: 30px")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(inner).unwrap().letter_spacing, 10.0);
    for bad in ["5%", "calc(10% + 1px)", "red", "1px 2px", "1", "auto"] {
        assert_eq!(
            one(&format!("letter-spacing: 7px; letter-spacing: {bad}")).letter_spacing,
            7.0,
            "{bad}"
        );
    }
}

#[test]
fn word_spacing_values() {
    assert_eq!(one("").word_spacing, 0.0);
    assert_eq!(one("word-spacing: normal").word_spacing, 0.0);
    assert_eq!(one("word-spacing: 4px").word_spacing, 4.0);
    assert_eq!(one("word-spacing: -3.5px").word_spacing, -3.5);
    assert_eq!(one("word-spacing: 0").word_spacing, 0.0);
    assert_eq!(
        one("font-size: 20px; word-spacing: 0.25em").word_spacing,
        5.0
    );
    assert_eq!(one("word-spacing: calc(1px + 2px)").word_spacing, 3.0);
    // Hostile lengths are clamped finite.
    let big = one("word-spacing: 1e30px").word_spacing;
    assert!(big.is_finite() && big > 0.0 && big < 1e10, "{big}");
    let small = one("word-spacing: -1e30px").word_spacing;
    assert!(small.is_finite() && small < 0.0 && small > -1e10, "{small}");
    // Computed as an absolute length and inherited; `initial` resets.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "font-size: 10px; word-spacing: 1em")],
    );
    let inner = el(&mut d, outer, "p", &[("style", "font-size: 30px")]);
    let reset = el(&mut d, outer, "p", &[("style", "word-spacing: initial")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(inner).unwrap().word_spacing, 10.0);
    assert_eq!(st.get(reset).unwrap().word_spacing, 0.0);
    // Percentages are not implemented, so they are invalid, like every other bad value.
    for bad in ["5%", "calc(10% + 1px)", "red", "1px 2px", "1", "auto", "-"] {
        assert_eq!(
            one(&format!("word-spacing: 7px; word-spacing: {bad}")).word_spacing,
            7.0,
            "{bad}"
        );
    }
}

#[test]
fn tab_size_values() {
    assert_eq!(one("").tab_size, TabSize::Count(8.0));
    assert_eq!(one("tab-size: 4").tab_size, TabSize::Count(4.0));
    assert_eq!(one("tab-size: 0").tab_size, TabSize::Count(0.0));
    assert_eq!(one("tab-size: 2.5").tab_size, TabSize::Count(2.5));
    assert_eq!(one("tab-size: 20px").tab_size, TabSize::Length(20.0));
    assert_eq!(one("tab-size: 0px").tab_size, TabSize::Length(0.0));
    assert_eq!(
        one("font-size: 10px; tab-size: 3em").tab_size,
        TabSize::Length(30.0)
    );
    assert_eq!(
        one("tab-size: calc(1px + 2px)").tab_size,
        TabSize::Length(3.0)
    );
    assert_eq!(one("tab-size: calc(2 + 2)").tab_size, TabSize::Count(4.0));
    // A negative calc clamps at computed-value time.
    assert_eq!(
        one("tab-size: calc(1px - 5px)").tab_size,
        TabSize::Length(0.0)
    );
    // Absurd values are clamped, never infinite.
    assert_eq!(
        one("tab-size: 1e30px").tab_size,
        TabSize::Length(10_000_000.0)
    );
    assert_eq!(one("tab-size: 1e30").tab_size, TabSize::Count(10_000_000.0));
    assert_eq!(one("tab-size: initial").tab_size, TabSize::Count(8.0));
    for bad in [
        "-1",
        "-4px",
        "10%",
        "red",
        "1px 2px",
        "auto",
        "calc(10% + 1px)",
    ] {
        assert_eq!(
            one(&format!("tab-size: 3; tab-size: {bad}")).tab_size,
            TabSize::Count(3.0),
            "{bad}"
        );
    }
}

#[test]
fn tab_size_inherits() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "tab-size: 4; font-size: 10px")],
    );
    let inner = el(&mut d, outer, "p", &[("style", "font-size: 30px")]);
    let own = el(&mut d, outer, "p", &[("style", "tab-size: 2em")]);
    let reset = el(&mut d, outer, "p", &[("style", "tab-size: initial")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(inner).unwrap().tab_size, TabSize::Count(4.0));
    assert_eq!(st.get(own).unwrap().tab_size, TabSize::Length(20.0));
    assert_eq!(st.get(reset).unwrap().tab_size, TabSize::Count(8.0));
    // A length is inherited as px, not re-resolved against the child's font size.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "tab-size: 1em; font-size: 10px")],
    );
    let inner = el(&mut d, outer, "p", &[("style", "font-size: 30px")]);
    assert_eq!(
        styled_only_style(&d).get(inner).unwrap().tab_size,
        TabSize::Length(10.0)
    );
}

#[test]
fn text_indent_values() {
    assert_eq!(one("").text_indent, LengthPercentage::Px(0.0));
    assert_eq!(
        one("text-indent: 12px").text_indent,
        LengthPercentage::Px(12.0)
    );
    assert_eq!(
        one("text-indent: -2em").text_indent,
        LengthPercentage::Px(-32.0)
    );
    assert_eq!(
        one("text-indent: 25%").text_indent,
        LengthPercentage::Percent(25.0)
    );
    assert_eq!(
        one("text-indent: -10%").text_indent,
        LengthPercentage::Percent(-10.0)
    );
    assert!(matches!(
        one("text-indent: calc(10px + 5%)").text_indent,
        LengthPercentage::Calc(_)
    ));
    assert_eq!(
        one("text-indent: calc(10px + 5px)").text_indent,
        LengthPercentage::Px(15.0)
    );
    // `hanging` / `each-line` are not supported: invalid.
    for bad in [
        "hanging",
        "10px hanging",
        "10px each-line",
        "10px each-line hanging",
        "each-line",
        "auto",
        "3",
    ] {
        assert_eq!(
            one(&format!("text-indent: 7px; text-indent: {bad}")).text_indent,
            LengthPercentage::Px(7.0),
            "{bad}"
        );
    }
}

#[test]
fn white_space_values_inherit_and_reset() {
    for (kw, v) in [
        ("normal", WhiteSpace::Normal),
        ("pre", WhiteSpace::Pre),
        ("nowrap", WhiteSpace::Nowrap),
        ("pre-wrap", WhiteSpace::PreWrap),
        ("pre-line", WhiteSpace::PreLine),
        ("break-spaces", WhiteSpace::BreakSpaces),
    ] {
        let (mut d, _, _, body) = skeleton("");
        let outer = el(&mut d, body, "div", &[]);
        let inner = el(&mut d, outer, "span", &[("id", "i")]);
        let reset = el(&mut d, outer, "span", &[("id", "r")]);
        let st = only(
            &d,
            &format!("div {{ white-space: {kw} }} #r {{ white-space: initial }}"),
        );
        assert_eq!(
            st.get(outer).unwrap().white_space_collapse,
            v.collapse(),
            "{kw}"
        );
        assert_eq!(
            st.get(inner).unwrap().white_space_collapse,
            v.collapse(),
            "{kw} inherits"
        );
        assert_eq!(
            st.get(reset).unwrap().white_space_collapse,
            WhiteSpace::Normal.collapse()
        );
    }
    // Invalid keywords are dropped; the property keeps its inherited value.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[]);
    let inner = el(&mut d, outer, "span", &[]);
    let st = only(
        &d,
        "div { white-space: pre-wrap } span { white-space: preserve-all }",
    );
    assert_eq!(
        st.get(inner).unwrap().white_space_collapse,
        WhiteSpace::PreWrap.collapse()
    );
    assert!(WhiteSpace::PreLine.preserves_newlines() && WhiteSpace::PreLine.wraps());
    assert!(WhiteSpace::PreLine.collapses_spaces());
    assert!(!WhiteSpace::PreWrap.collapses_spaces() && !WhiteSpace::Pre.wraps());
}

#[test]
fn border_styles_keep_their_keyword() {
    for (kw, want) in [
        ("solid", BorderStyle::Solid),
        ("dashed", BorderStyle::Dashed),
        ("dotted", BorderStyle::Dotted),
        ("double", BorderStyle::Double),
        ("groove", BorderStyle::Groove),
        ("ridge", BorderStyle::Ridge),
        ("inset", BorderStyle::Inset),
        ("outset", BorderStyle::Outset),
        ("none", BorderStyle::None),
        ("hidden", BorderStyle::Hidden),
    ] {
        assert_eq!(
            one(&format!("border-style: {kw}")).border_style,
            Edges::all(want),
            "{kw}"
        );
    }
    let s = one("border-style: dashed dotted double solid");
    assert_eq!(s.border_style.top, BorderStyle::Dashed);
    assert_eq!(s.border_style.right, BorderStyle::Dotted);
    assert_eq!(s.border_style.bottom, BorderStyle::Double);
    assert_eq!(s.border_style.left, BorderStyle::Solid);
    assert_eq!(
        one("border-style: wavy").border_style,
        Edges::all(BorderStyle::None)
    );
}

#[test]
fn outline_initial_values() {
    let s = one("color: #0a0");
    assert_eq!(s.outline_style, BorderStyle::None);
    assert_eq!(s.outline_width, 3.0);
    assert_eq!(s.outline_offset, 0.0);
    assert_eq!(s.outline_color, Color::rgb(0, 0xaa, 0));
}

#[test]
fn outline_shorthand_and_longhands() {
    let s = one("outline: 2px dashed red");
    assert_eq!(s.outline_width, 2.0);
    assert_eq!(s.outline_style, BorderStyle::Dashed);
    assert_eq!(s.outline_color, Color::rgb(255, 0, 0));
    // Any order; the colour defaults to currentcolor, the width to medium.
    let s = one("color: #123456; outline: dotted");
    assert_eq!(s.outline_width, 3.0);
    assert_eq!(s.outline_style, BorderStyle::Dotted);
    assert_eq!(s.outline_color, Color::rgb(0x12, 0x34, 0x56));
    let s = one("outline: blue thick double");
    assert_eq!(s.outline_width, 5.0);
    assert_eq!(s.outline_style, BorderStyle::Double);
    assert_eq!(s.outline_color, Color::rgb(0, 0, 255));
    assert_eq!(
        one("outline-width: thin; outline-style: solid").outline_width,
        1.0
    );
    assert_eq!(
        one("outline-width: 2em; outline-style: solid; font-size: 10px").outline_width,
        20.0
    );
    // `auto` acts as solid.
    assert_eq!(one("outline: auto").outline_style, BorderStyle::Solid);
    assert_eq!(one("outline-style: auto").outline_style, BorderStyle::Solid);
    // The shorthand resets everything it covers (but not outline-offset).
    let s = one("outline-offset: 4px; outline-color: red; outline-style: solid; outline: 1px");
    assert_eq!(s.outline_style, BorderStyle::None);
    assert_eq!(s.outline_width, 1.0);
    assert_eq!(s.outline_offset, 4.0);
    assert_eq!(s.outline_color, s.color);
}

#[test]
fn outline_offset_allows_negative_lengths() {
    assert_eq!(one("outline-offset: 5px").outline_offset, 5.0);
    assert_eq!(one("outline-offset: -3px").outline_offset, -3.0);
    assert_eq!(
        one("outline-offset: 1em; font-size: 20px").outline_offset,
        20.0
    );
    assert_eq!(one("outline-offset: 0").outline_offset, 0.0);
    assert_eq!(
        one("outline-offset: 5px; outline-offset: 10%").outline_offset,
        5.0
    );
    assert_eq!(
        one("outline-offset: 5px; outline-offset: auto").outline_offset,
        5.0
    );
}

#[test]
fn invalid_outline_declarations_are_dropped() {
    // `hidden` is not an outline style; negative widths are invalid; a duplicate component
    // invalidates the shorthand.
    assert_eq!(
        one("outline-style: hidden").outline_style,
        BorderStyle::None
    );
    assert_eq!(one("outline: 2px hidden").outline_width, 3.0);
    assert_eq!(
        one("outline-style: solid; outline-width: -1px").outline_width,
        3.0
    );
    let s = one("outline-style: solid; outline: 1px 2px red");
    assert_eq!(s.outline_style, BorderStyle::Solid);
    assert_eq!(s.outline_width, 3.0);
    assert_eq!(
        one("outline-style: solid; outline: red blue").outline_style,
        BorderStyle::Solid
    );
    assert_eq!(one("outline-style: wavy").outline_style, BorderStyle::None);
    // `invert` was removed from CSS UI 4.
    assert_eq!(
        one("outline-style: solid; outline-color: invert").outline_color,
        Color::BLACK
    );
}

#[test]
fn outline_is_not_inherited_but_inherit_works() {
    let (mut d, _, _, body) = skeleton("");
    let a = el(
        &mut d,
        body,
        "div",
        &[("style", "outline: 3px solid red; outline-offset: 2px")],
    );
    let c = el(&mut d, a, "p", &[]);
    let e = el(
        &mut d,
        a,
        "p",
        &[("style", "outline: inherit; outline-offset: inherit")],
    );
    let st = styled_only_style(&d);
    let sc = st.get(c).unwrap();
    assert_eq!(sc.outline_style, BorderStyle::None);
    assert_eq!(sc.outline_offset, 0.0);
    let se = st.get(e).unwrap();
    assert_eq!(se.outline_style, BorderStyle::Solid);
    assert_eq!(se.outline_width, 3.0);
    assert_eq!(se.outline_offset, 2.0);
    assert_eq!(se.outline_color, Color::rgb(255, 0, 0));
}

#[test]
fn visibility_values_inherit_and_reject_invalid() {
    use lode_css::Visibility;
    assert_eq!(one("").visibility, Visibility::Visible);
    assert_eq!(one("visibility: hidden").visibility, Visibility::Hidden);
    assert_eq!(one("visibility: collapse").visibility, Visibility::Collapse);
    assert_eq!(one("visibility: HIDDEN").visibility, Visibility::Hidden);
    assert_eq!(one("visibility: visible").visibility, Visibility::Visible);
    // Invalid values are dropped, so an earlier valid declaration stays.
    assert_eq!(
        one("visibility: hidden; visibility: none").visibility,
        Visibility::Hidden
    );
    assert_eq!(one("visibility: 3px").visibility, Visibility::Visible);
    assert_eq!(
        one("visibility: hidden visible").visibility,
        Visibility::Visible
    );

    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "visibility: hidden")]);
    let inherits = el(&mut d, outer, "span", &[]);
    let shows = el(&mut d, outer, "span", &[("style", "visibility: visible")]);
    let under_shown = el(&mut d, shows, "b", &[]);
    let explicit = el(&mut d, outer, "span", &[("style", "visibility: inherit")]);
    let reset = el(&mut d, outer, "span", &[("style", "visibility: initial")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(inherits).unwrap().visibility, Visibility::Hidden);
    assert_eq!(st.get(shows).unwrap().visibility, Visibility::Visible);
    assert_eq!(st.get(under_shown).unwrap().visibility, Visibility::Visible);
    assert_eq!(st.get(explicit).unwrap().visibility, Visibility::Hidden);
    assert_eq!(st.get(reset).unwrap().visibility, Visibility::Visible);
}

fn sh(x: f32, y: f32, blur: f32, spread: f32, color: Option<Color>, inset: bool) -> BoxShadow {
    BoxShadow {
        offset_x: x,
        offset_y: y,
        blur,
        spread,
        color,
        inset,
    }
}

#[test]
fn box_shadow_initial_none_and_not_inherited() {
    assert!(one("color: red").box_shadow.is_empty());
    assert!(one("box-shadow: none").box_shadow.is_empty());
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "box-shadow: 1px 1px red")]);
    let inner = el(&mut d, outer, "div", &[]);
    let inh = el(&mut d, outer, "div", &[("style", "box-shadow: inherit")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(outer).unwrap().box_shadow.len(), 1);
    assert!(st.get(inner).unwrap().box_shadow.is_empty());
    // `inherit` takes the parent's value.
    assert_eq!(st.get(inh).unwrap().box_shadow.len(), 1);
}

#[test]
fn box_shadow_forms() {
    let red = Some(Color::rgb(255, 0, 0));
    // Two lengths; colour defaults to currentcolor (None).
    assert_eq!(
        one("box-shadow: 2px 3px").box_shadow,
        vec![sh(2.0, 3.0, 0.0, 0.0, None, false)]
    );
    assert_eq!(
        one("box-shadow: 2px 3px 4px 5px red").box_shadow,
        vec![sh(2.0, 3.0, 4.0, 5.0, red, false)]
    );
    // Colour first or last, inset first or last, negative offsets and spread, unitless 0.
    assert_eq!(
        one("box-shadow: red -2px 0 3px -1px inset").box_shadow,
        vec![sh(-2.0, 0.0, 3.0, -1.0, red, true)]
    );
    assert_eq!(
        one("box-shadow: inset 1px 2px red").box_shadow,
        vec![sh(1.0, 2.0, 0.0, 0.0, red, true)]
    );
    assert_eq!(
        one("box-shadow: inset rgb(255, 0, 0) 1px 2px").box_shadow,
        vec![sh(1.0, 2.0, 0.0, 0.0, red, true)]
    );
    // Units and calc().
    assert_eq!(
        one("box-shadow: 1em 2rem calc(1px + 2px) red; font-size: 10px").box_shadow,
        vec![sh(10.0, 32.0, 3.0, 0.0, red, false)]
    );
    // Several layers keep their order (first paints on top).
    let s = one("box-shadow: 1px 1px red, inset 2px 2px blue , 0 0 1px");
    assert_eq!(s.box_shadow.len(), 3);
    assert_eq!(s.box_shadow[0].offset_x, 1.0);
    assert!(s.box_shadow[1].inset);
    assert_eq!(s.box_shadow[2].blur, 1.0);
    // currentcolor is kept symbolic.
    assert_eq!(
        one("box-shadow: 1px 1px currentcolor").box_shadow[0].color,
        None
    );
}

#[test]
fn box_shadow_invalid_values_are_dropped() {
    let keep = "box-shadow: 1px 1px red; ";
    for bad in [
        "1px",                    // too few lengths
        "red",                    // no lengths
        "1px 2px -3px red",       // negative blur
        "1px 2px 3px 4px 5px",    // too many lengths
        "1px red 2px",            // lengths not contiguous
        "1px 2px red blue",       // two colours
        "inset inset 1px 2px",    // two insets
        "1px 2px 5%",             // percentage
        "1 2",                    // unitless
        "1px 2px,",               // trailing comma
        ", 1px 2px",              // leading comma
        "none, 1px 2px",          // none inside a list
        "1px 2px outset",         // unknown keyword
        "1px 2px calc(1px + 5%)", // percentage in calc
        "",
    ] {
        let s = one(&format!("{keep}box-shadow: {bad}"));
        assert_eq!(s.box_shadow.len(), 1, "{bad:?} must be invalid");
    }
}

#[test]
fn box_shadow_list_is_capped() {
    let layers = vec!["1px 1px red"; 40].join(", ");
    let s = one(&format!("box-shadow: {layers}"));
    assert_eq!(s.box_shadow.len(), MAX_BOX_SHADOWS);
    assert_eq!(MAX_BOX_SHADOWS, 16);
}

fn tsh(x: f32, y: f32, blur: f32, color: Option<Color>) -> TextShadow {
    TextShadow {
        offset_x: x,
        offset_y: y,
        blur,
        color,
    }
}

#[test]
fn text_shadow_initial_none_and_inherited() {
    assert!(one("color: red").text_shadow.is_empty());
    assert!(one("text-shadow: none").text_shadow.is_empty());
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "text-shadow: 1px 1px red")],
    );
    let inner = el(&mut d, outer, "div", &[]);
    let reset = el(&mut d, outer, "div", &[("style", "text-shadow: none")]);
    let initial = el(&mut d, outer, "div", &[("style", "text-shadow: initial")]);
    let deep = el(&mut d, reset, "span", &[]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(outer).unwrap().text_shadow.len(), 1);
    // Inherited, also by a child of the element and by `none` descendants' children.
    assert_eq!(
        st.get(inner).unwrap().text_shadow,
        st.get(outer).unwrap().text_shadow
    );
    assert!(st.get(reset).unwrap().text_shadow.is_empty());
    assert!(st.get(deep).unwrap().text_shadow.is_empty());
    assert!(st.get(initial).unwrap().text_shadow.is_empty());
}

#[test]
fn text_shadow_forms() {
    let red = Some(Color::rgb(255, 0, 0));
    assert_eq!(
        one("text-shadow: 2px 3px").text_shadow,
        vec![tsh(2.0, 3.0, 0.0, None)]
    );
    assert_eq!(
        one("text-shadow: 2px 3px 4px red").text_shadow,
        vec![tsh(2.0, 3.0, 4.0, red)]
    );
    // Colour first or last, negative offsets, unitless 0, calc and font-relative units.
    assert_eq!(
        one("text-shadow: -2px 0 3px red").text_shadow,
        vec![tsh(-2.0, 0.0, 3.0, red)]
    );
    assert_eq!(
        one("text-shadow: red 1em calc(1px + 2px); font-size: 10px").text_shadow,
        vec![tsh(10.0, 3.0, 0.0, red)]
    );
    assert_eq!(
        one("text-shadow: rgb(255, 0, 0) 1px 2px").text_shadow,
        vec![tsh(1.0, 2.0, 0.0, red)]
    );
    // Several layers keep their order (first paints on top).
    let s = one("text-shadow: 1px 1px red, 2px 2px blue , 0 0 1px");
    assert_eq!(s.text_shadow.len(), 3);
    assert_eq!(s.text_shadow[0].offset_x, 1.0);
    assert_eq!(s.text_shadow[1].color, Some(Color::rgb(0, 0, 255)));
    assert_eq!(s.text_shadow[2].blur, 1.0);
    assert_eq!(
        one("text-shadow: 1px 1px currentcolor").text_shadow[0].color,
        None
    );
}

#[test]
fn text_shadow_invalid_values_are_dropped() {
    let keep = "text-shadow: 1px 1px red; ";
    for bad in [
        "1px",                    // too few lengths
        "red",                    // no lengths
        "1px 2px -3px red",       // negative blur
        "1px 2px 3px 4px",        // spread is not allowed
        "1px red 2px",            // lengths not contiguous
        "1px 2px red blue",       // two colours
        "inset 1px 2px",          // inset is not allowed
        "1px 2px inset",          // inset is not allowed
        "1px 2px 5%",             // percentage
        "1 2",                    // unitless
        "1px 2px,",               // trailing comma
        ", 1px 2px",              // leading comma
        "none, 1px 2px",          // none inside a list
        "1px 2px notacolor",      // unknown keyword
        "1px 2px calc(1px + 5%)", // percentage in calc
        "",
    ] {
        let s = one(&format!("{keep}text-shadow: {bad}"));
        assert_eq!(s.text_shadow.len(), 1, "{bad:?} must be invalid");
    }
}

#[test]
fn text_shadow_list_is_capped_like_box_shadow() {
    let layers = vec!["1px 1px red"; 40].join(", ");
    let s = one(&format!("text-shadow: {layers}"));
    assert_eq!(s.text_shadow.len(), MAX_BOX_SHADOWS);
}

// ---------- @supports ----------

#[test]
fn supports_rules_apply_only_when_the_condition_holds() {
    let v = vp(800.0, 600.0);
    let red = |q: &str| {
        p_color(
            &format!("p {{ color: blue }} @supports {q} {{ p {{ color: red }} }}"),
            v,
        ) == RED
    };
    assert!(red("(color: green)"));
    assert!(red("(display: block)"));
    assert!(!red("not (display: grid)"));
    assert!(red("not (display: ruby)"));
    assert!(red("(display: flex)"));
    assert!(red("(text-shadow: 1px 1px 2px red)"));
    assert!(!red("(text-shadow: inset 1px 1px red)"));
    assert!(red("(display: grid)"));
    assert!(red("(display: inline-grid)"));
    assert!(!red("(display: ruby)"));
    assert!(red("(position: absolute)"));
    assert!(red("(position: fixed)"));
    assert!(red("(position: sticky)"));
    assert!(red("(--custom: whatever)"));
    assert!(red("not (display: masonry)"));
    assert!(red("(color: green) and (margin: 1px 2px)"));
    assert!(red("(bogus: 1) or (color: green)"));
    assert!(red("selector(p > a:first-child)"));
    assert!(red("not selector(:frobnicate)"));
    assert!(red("(not (bogus: 1))"));
    // unsupported value, property, selector, unknown function: false
    assert!(!red("(color: notacolor)"));
    assert!(!red("(display: masonry)"));
    assert!(!red("(bogus: 1)"));
    assert!(!red("selector(:frobnicate)"));
    assert!(!red("font-tech(color-COLRv1)"));
    assert!(!red("(color: green) and (bogus: 1)"));
    assert!(!red("not (color: green)"));
    // mixing and/or without parentheses invalidates the rule (even though it would be true)
    assert!(!red("(color: green) and (color: red) or (color: blue)"));
    assert!(!red("not (bogus: 1) and (color: green)"));
    assert!(!red(""));
}

#[test]
fn supports_keeps_document_order_and_nests() {
    let v = vp(800.0, 600.0);
    let css = "@supports (color: red) { p { color: red } } p { color: blue }";
    assert_eq!(p_color(css, v), BLUE);
    let css = "p { color: blue } @supports (color: red) { @supports (display: block) { p { color: red } } }";
    assert_eq!(p_color(css, v), RED);
    let css =
        "p { color: blue } @supports (color: red) { @supports (bogus: 1) { p { color: red } } }";
    assert_eq!(p_color(css, v), BLUE);
    // nested with @media in both orders
    let css = "p { color: blue } @supports (color: red) { @media (min-width: 600px) { p { color: red } } }";
    assert_eq!(p_color(css, vp(700.0, 500.0)), RED);
    assert_eq!(p_color(css, vp(500.0, 500.0)), BLUE);
    let css = "p { color: blue } @media (min-width: 600px) { @supports (color: red) { p { color: red } } }";
    assert_eq!(p_color(css, vp(700.0, 500.0)), RED);
    assert_eq!(p_color(css, vp(500.0, 500.0)), BLUE);
    // a false @supports hides everything inside it, including nested @media
    let css = "p { color: blue } @supports (bogus: 1) { @media screen { p { color: red } } }";
    assert_eq!(p_color(css, v), BLUE);
}

#[test]
fn supports_rules_follow_the_normal_cascade() {
    let (mut d, _, _, body) = skeleton("");
    let p = el(&mut d, body, "p", &[("id", "a")]);
    let s = author(
        "#a { margin-left: 3px } @supports (color: red) { p { margin-left: 9px; color: red } }",
    );
    let st = compute_styles(&d, &[&s]);
    // specificity still wins over the later position inside @supports
    assert_eq!(st.get(p).unwrap().margin.left, px(3.0));
    assert_eq!(st.get(p).unwrap().color, RED);
    assert_eq!(s.rule_count(), 2);
}

#[test]
fn supports_malformed_and_capped_input() {
    let s = author(
        "@supports (color: red) and (a: b) or (c: d) { p { color: red } } p { color: blue }",
    );
    assert_eq!(s.rule_count(), 1);
    assert!(s.diagnostics().iter().any(|d| d.contains("@supports")));
    let s = author("@supports (color: red);  p { color: blue }");
    assert_eq!(s.rule_count(), 1);
    let s = author("@supports (color: red)");
    assert_eq!(s.rule_count(), 0);
    // an unclosed block still yields its rules
    let s = author("@supports (color: red) { p { color: red }");
    assert_eq!(s.rule_count(), 1);
    // the depth cap is shared with @media
    let n = 40;
    let css = format!(
        "{}p {{ color: red }}{}",
        "@supports (color: red) {".repeat(n),
        "}".repeat(n)
    );
    assert_eq!(author(&css).rule_count(), 0);
    let css = format!(
        "{}p {{ color: red }}{}",
        "@supports (color: red) {".repeat(10),
        "}".repeat(10)
    );
    assert_eq!(author(&css).rule_count(), 1);
    // hostile preludes do not panic
    for q in [
        "(((((",
        ")))))",
        "not not not",
        "selector(",
        "(color: red) and (",
        "\\",
        "((a:b)or(c:d))",
    ] {
        let _ = author(&format!("@supports {q} {{ p {{ color: red }} }}"));
        let _ = author(&format!("@supports {q}"));
    }
}

// ---------- word-break / overflow-wrap ----------

#[test]
fn word_break_values_and_invalid() {
    assert_eq!(one("").word_break, WordBreak::Normal);
    for (v, want) in [
        ("normal", WordBreak::Normal),
        ("break-all", WordBreak::BreakAll),
        ("keep-all", WordBreak::KeepAll),
        ("break-word", WordBreak::BreakWord),
        ("BREAK-ALL", WordBreak::BreakAll),
    ] {
        assert_eq!(one(&format!("word-break: {v}")).word_break, want, "{v}");
    }
    for bad in [
        "anywhere",
        "break",
        "break-all keep-all",
        "10px",
        "",
        "auto",
    ] {
        assert_eq!(
            one(&format!("word-break: keep-all; word-break: {bad}")).word_break,
            WordBreak::KeepAll,
            "{bad}"
        );
    }
}

#[test]
fn overflow_wrap_values_alias_and_invalid() {
    assert_eq!(one("").overflow_wrap, OverflowWrap::Normal);
    for (v, want) in [
        ("normal", OverflowWrap::Normal),
        ("break-word", OverflowWrap::BreakWord),
        ("anywhere", OverflowWrap::Anywhere),
    ] {
        assert_eq!(
            one(&format!("overflow-wrap: {v}")).overflow_wrap,
            want,
            "{v}"
        );
        // `word-wrap` is the legacy alias of the same property.
        assert_eq!(one(&format!("word-wrap: {v}")).overflow_wrap, want, "{v}");
    }
    // Later declaration wins across the two names.
    assert_eq!(
        one("overflow-wrap: anywhere; word-wrap: normal").overflow_wrap,
        OverflowWrap::Normal
    );
    for bad in [
        "break-all",
        "keep-all",
        "break",
        "anywhere break-word",
        "5",
        "",
    ] {
        assert_eq!(
            one(&format!("overflow-wrap: anywhere; overflow-wrap: {bad}")).overflow_wrap,
            OverflowWrap::Anywhere,
            "{bad}"
        );
        assert_eq!(
            one(&format!("overflow-wrap: anywhere; word-wrap: {bad}")).overflow_wrap,
            OverflowWrap::Anywhere,
            "{bad}"
        );
    }
}

#[test]
fn word_break_and_overflow_wrap_inherit_and_reset() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "word-break: break-all; word-wrap: anywhere")],
    );
    let inner = el(&mut d, outer, "p", &[]);
    let reset = el(
        &mut d,
        outer,
        "p",
        &[("style", "word-break: initial; overflow-wrap: initial")],
    );
    let inherit = el(
        &mut d,
        reset,
        "span",
        &[("style", "word-break: inherit; overflow-wrap: inherit")],
    );
    let st = styled_only_style(&d);
    let i = st.get(inner).unwrap();
    assert_eq!(i.word_break, WordBreak::BreakAll);
    assert_eq!(i.overflow_wrap, OverflowWrap::Anywhere);
    let r = st.get(reset).unwrap();
    assert_eq!(r.word_break, WordBreak::Normal);
    assert_eq!(r.overflow_wrap, OverflowWrap::Normal);
    let n = st.get(inherit).unwrap();
    assert_eq!(n.word_break, WordBreak::Normal);
    // Anonymous boxes inherit too.
    let a = ComputedStyle::inherit_from(i);
    assert_eq!(a.word_break, WordBreak::BreakAll);
    assert_eq!(a.overflow_wrap, OverflowWrap::Anywhere);
}

#[test]
fn line_break_values_invalid_and_inheritance() {
    assert_eq!(one("").line_break, LineBreak::Auto);
    for (v, want) in [
        ("auto", LineBreak::Auto),
        ("loose", LineBreak::Loose),
        ("normal", LineBreak::Normal),
        ("strict", LineBreak::Strict),
        ("anywhere", LineBreak::Anywhere),
        ("ANYWHERE", LineBreak::Anywhere),
    ] {
        assert_eq!(one(&format!("line-break: {v}")).line_break, want, "{v}");
    }
    for bad in ["break-all", "none", "strict loose", "5", "", "break-word"] {
        assert_eq!(
            one(&format!("line-break: strict; line-break: {bad}")).line_break,
            LineBreak::Strict,
            "{bad}"
        );
    }
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "line-break: anywhere")]);
    let inner = el(&mut d, outer, "p", &[]);
    let reset = el(&mut d, outer, "p", &[("style", "line-break: initial")]);
    let inherit = el(&mut d, reset, "span", &[("style", "line-break: inherit")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(inner).unwrap().line_break, LineBreak::Anywhere);
    assert_eq!(st.get(reset).unwrap().line_break, LineBreak::Auto);
    assert_eq!(st.get(inherit).unwrap().line_break, LineBreak::Auto);
    let a = ComputedStyle::inherit_from(st.get(inner).unwrap());
    assert_eq!(a.line_break, LineBreak::Anywhere);
}

#[test]
fn hyphens_values_auto_invalid_and_inheritance() {
    assert_eq!(one("").hyphens, Hyphens::Manual);
    assert_eq!(one("hyphens: none").hyphens, Hyphens::None);
    assert_eq!(one("hyphens: MANUAL").hyphens, Hyphens::Manual);
    // `auto` needs dictionaries and is invalid, as is everything else.
    for bad in ["auto", "none manual", "5", "", "all"] {
        assert_eq!(
            one(&format!("hyphens: none; hyphens: {bad}")).hyphens,
            Hyphens::None,
            "{bad}"
        );
    }
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "hyphens: none")]);
    let inner = el(&mut d, outer, "p", &[]);
    let reset = el(&mut d, outer, "p", &[("style", "hyphens: initial")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(inner).unwrap().hyphens, Hyphens::None);
    assert_eq!(st.get(reset).unwrap().hyphens, Hyphens::Manual);
    assert_eq!(
        ComputedStyle::inherit_from(st.get(inner).unwrap()).hyphens,
        Hyphens::None
    );
}

// ---------- transform / transform-origin ----------

use TransformFunction as TF;

fn px_lp(v: f32) -> LengthPercentage {
    LengthPercentage::Px(v)
}

fn pct_lp(v: f32) -> LengthPercentage {
    LengthPercentage::Percent(v)
}

#[test]
fn transform_initial_none_and_not_inherited() {
    assert!(one("color: red").transform.is_empty());
    assert_eq!(one("color: red").transform_origin, TransformOrigin::CENTER);
    assert!(one("transform: none").transform.is_empty());
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "transform: scale(2); transform-origin: 0 0")],
    );
    let inner = el(&mut d, outer, "div", &[]);
    let inh = el(
        &mut d,
        outer,
        "div",
        &[("style", "transform: inherit; transform-origin: inherit")],
    );
    let st = styled_only_style(&d);
    assert_eq!(st.get(outer).unwrap().transform, vec![TF::Scale(2.0, 2.0)]);
    assert!(st.get(inner).unwrap().transform.is_empty());
    assert_eq!(
        st.get(inner).unwrap().transform_origin,
        TransformOrigin::CENTER
    );
    assert_eq!(st.get(inh).unwrap().transform, vec![TF::Scale(2.0, 2.0)]);
    assert_eq!(
        st.get(inh).unwrap().transform_origin,
        st.get(outer).unwrap().transform_origin
    );
}

#[test]
fn transform_functions_parse() {
    assert_eq!(
        one("transform: translate(10px, 20%)").transform,
        vec![TF::Translate(px_lp(10.0), pct_lp(20.0))]
    );
    assert_eq!(
        one("transform: translate(10px)").transform,
        vec![TF::Translate(px_lp(10.0), px_lp(0.0))]
    );
    assert_eq!(
        one("transform: translateX(5px) translateY(-6px)").transform,
        vec![
            TF::Translate(px_lp(5.0), px_lp(0.0)),
            TF::Translate(px_lp(0.0), px_lp(-6.0))
        ]
    );
    assert_eq!(
        one("transform: scale(2)").transform,
        vec![TF::Scale(2.0, 2.0)]
    );
    assert_eq!(
        one("transform: scale(2, .5)").transform,
        vec![TF::Scale(2.0, 0.5)]
    );
    assert_eq!(
        one("transform: scaleX(3)").transform,
        vec![TF::Scale(3.0, 1.0)]
    );
    assert_eq!(
        one("transform: scaleY(-1)").transform,
        vec![TF::Scale(1.0, -1.0)]
    );
    assert_eq!(
        one("transform: rotate(90deg)").transform,
        vec![TF::Rotate(90.0)]
    );
    assert_eq!(
        one("transform: rotate(0.25turn)").transform,
        vec![TF::Rotate(90.0)]
    );
    assert_eq!(
        one("transform: rotate(100grad)").transform,
        vec![TF::Rotate(90.0)]
    );
    assert_eq!(one("transform: rotate(0)").transform, vec![TF::Rotate(0.0)]);
    let TF::Rotate(r) = one("transform: rotate(3.14159265rad)").transform[0] else {
        panic!()
    };
    assert!((r - 180.0).abs() < 0.01);
    assert_eq!(
        one("transform: skew(10deg)").transform,
        vec![TF::Skew(10.0, 0.0)]
    );
    assert_eq!(
        one("transform: skew(10deg, 20deg)").transform,
        vec![TF::Skew(10.0, 20.0)]
    );
    assert_eq!(
        one("transform: skewX(5deg)").transform,
        vec![TF::Skew(5.0, 0.0)]
    );
    assert_eq!(
        one("transform: skewY(5deg)").transform,
        vec![TF::Skew(0.0, 5.0)]
    );
    assert_eq!(
        one("transform: matrix(1, 2, 3, 4, 5, 6)").transform,
        vec![TF::Matrix([1.0, 2.0, 3.0, 4.0, 5.0, 6.0])]
    );
    // Case-insensitive names, em lengths resolve, calc() works.
    assert_eq!(
        one("transform: TranslateX(2em)").transform,
        vec![TF::Translate(px_lp(32.0), px_lp(0.0))]
    );
    assert_eq!(
        one("transform: scale(calc(1 + 1))").transform,
        vec![TF::Scale(2.0, 2.0)]
    );
    assert_eq!(
        one("transform: translate(10px,20px)rotate(5deg)")
            .transform
            .len(),
        2
    );
}

#[test]
fn transform_invalid_values_are_dropped() {
    // An invalid declaration leaves the earlier valid one.
    for bad in [
        "translate3d(1px, 2px, 3px)",
        "rotateX(10deg)",
        "perspective(10px)",
        "matrix3d(1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1)",
        "translate()",
        "translate(1px, 2px, 3px)",
        "translate(10)",
        "scale()",
        "scale(1, 2, 3)",
        "scale(50%)",
        "scale(1px)",
        "rotate(10)",
        "rotate(10px)",
        "rotate()",
        "skew(1deg, 2deg, 3deg)",
        "matrix(1, 2, 3, 4, 5)",
        "matrix(1 2 3 4 5 6)",
        "translate(1px 2px)",
        "scale(1,)",
        "none scale(2)",
        "scale(2) none",
        "scale(2),scale(3)",
        "bogus(1)",
        "10px",
    ] {
        let decl = format!("transform: scale(7); transform: {bad}");
        assert_eq!(one(&decl).transform, vec![TF::Scale(7.0, 7.0)], "{bad}");
    }
    // Over the cap.
    let ok = "rotate(1deg) ".repeat(MAX_TRANSFORM_FUNCTIONS);
    assert_eq!(
        one(&format!("transform: {ok}")).transform.len(),
        MAX_TRANSFORM_FUNCTIONS
    );
    let too_many = "rotate(1deg) ".repeat(MAX_TRANSFORM_FUNCTIONS + 1);
    assert!(one(&format!("transform: {too_many}")).transform.is_empty());
}

#[test]
fn transform_huge_numbers_stay_finite() {
    let s = one("transform: scale(1e999) translate(1e999px, -1e999px) rotate(1e999deg)");
    assert_eq!(s.transform.len(), 3);
    for f in &s.transform {
        match f {
            TF::Scale(x, y) => assert!(x.is_finite() && y.is_finite()),
            TF::Rotate(a) => assert!(a.is_finite()),
            TF::Translate(x, y) => {
                for v in [x, y] {
                    if let LengthPercentage::Px(p) = v {
                        assert!(p.is_finite());
                    }
                }
            }
            _ => {}
        }
    }
}

#[test]
fn transform_origin_forms() {
    let o = |v: &str| {
        let s = one(&format!("transform-origin: {v}"));
        (s.transform_origin.x, s.transform_origin.y)
    };
    assert_eq!(o("left"), (pct_lp(0.0), pct_lp(50.0)));
    assert_eq!(o("right"), (pct_lp(100.0), pct_lp(50.0)));
    assert_eq!(o("top"), (pct_lp(50.0), pct_lp(0.0)));
    assert_eq!(o("bottom"), (pct_lp(50.0), pct_lp(100.0)));
    assert_eq!(o("center"), (pct_lp(50.0), pct_lp(50.0)));
    assert_eq!(o("10px"), (px_lp(10.0), pct_lp(50.0)));
    assert_eq!(o("25%"), (pct_lp(25.0), pct_lp(50.0)));
    assert_eq!(o("10px 20px"), (px_lp(10.0), px_lp(20.0)));
    assert_eq!(o("left top"), (pct_lp(0.0), pct_lp(0.0)));
    assert_eq!(o("top left"), (pct_lp(0.0), pct_lp(0.0)));
    assert_eq!(o("bottom right"), (pct_lp(100.0), pct_lp(100.0)));
    assert_eq!(o("center top"), (pct_lp(50.0), pct_lp(0.0)));
    assert_eq!(o("top center"), (pct_lp(50.0), pct_lp(0.0)));
    assert_eq!(o("left center"), (pct_lp(0.0), pct_lp(50.0)));
    assert_eq!(o("center left"), (pct_lp(0.0), pct_lp(50.0)));
    assert_eq!(o("right 30%"), (pct_lp(100.0), pct_lp(30.0)));
    assert_eq!(o("5px bottom"), (px_lp(5.0), pct_lp(100.0)));
    assert_eq!(o("-10px -20%"), (px_lp(-10.0), pct_lp(-20.0)));
    // The z length is accepted and ignored.
    assert_eq!(o("10px 20px 30px"), (px_lp(10.0), px_lp(20.0)));
    assert_eq!(o("left top 0"), (pct_lp(0.0), pct_lp(0.0)));
}

#[test]
fn transform_origin_invalid_values_are_dropped() {
    for bad in [
        "",
        "left right",
        "top bottom",
        "top 10px",
        "10px left",
        "left left",
        "10px 20px 30%",
        "10px 20px 30px 40px",
        "center center center center",
        "10px 20px 30",
        "bogus",
        "10px, 20px",
        "auto",
    ] {
        let decl = format!("transform-origin: 1px 2px; transform-origin: {bad}");
        let s = one(&decl);
        assert_eq!(
            (s.transform_origin.x, s.transform_origin.y),
            (px_lp(1.0), px_lp(2.0)),
            "{bad}"
        );
    }
}

// ---------- z-index ----------

fn z_of(decl: &str) -> Option<i32> {
    one_div_style(&format!("div {{ z-index: 7; z-index: {decl} }}")).z_index
}

#[test]
fn z_index_parses_auto_and_integers() {
    assert_eq!(one_div_style("div { }").z_index, None);
    assert_eq!(one_div_style("div { z-index: 3 }").z_index, Some(3));
    assert_eq!(one_div_style("div { z-index: -12 }").z_index, Some(-12));
    assert_eq!(one_div_style("div { z-index: +0 }").z_index, Some(0));
    assert_eq!(z_of("auto"), None);
    assert_eq!(z_of("AUTO"), None);
}

#[test]
fn z_index_out_of_range_clamps_and_non_integers_are_invalid() {
    assert_eq!(z_of("99999999999"), Some(i32::MAX));
    assert_eq!(z_of("-99999999999"), Some(i32::MIN));
    // Invalid declarations are dropped, so the earlier `7` stays.
    for bad in ["1.5", "1e2", "10px", "50%", "foo", "1 2", "calc(1 + 1)"] {
        assert_eq!(z_of(bad), Some(7), "{bad:?}");
    }
}

#[test]
fn z_index_is_not_inherited_but_can_be_forced() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[]);
    let inner = el(&mut d, outer, "p", &[]);
    let st = only(&d, "div { z-index: 4 }");
    assert_eq!(st.get(outer).unwrap().z_index, Some(4));
    assert_eq!(st.get(inner).unwrap().z_index, None);
    let st = only(&d, "div { z-index: 4 } p { z-index: inherit }");
    assert_eq!(st.get(inner).unwrap().z_index, Some(4));
    let st = only(&d, "div { z-index: 4 } div { z-index: initial }");
    assert_eq!(st.get(outer).unwrap().z_index, None);
}

// ---------- vertical-align ----------

#[test]
fn vertical_align_values() {
    use lode_css::VerticalAlign as VA;
    assert_eq!(one("").vertical_align, VA::Baseline);
    for (css, want) in [
        ("baseline", VA::Baseline),
        ("sub", VA::Sub),
        ("super", VA::Super),
        ("text-top", VA::TextTop),
        ("text-bottom", VA::TextBottom),
        ("MIDDLE", VA::Middle),
        ("top", VA::Top),
        ("bottom", VA::Bottom),
        ("5px", VA::Length(LengthPercentage::Px(5.0))),
        ("-2em", VA::Length(LengthPercentage::Px(-32.0))),
        ("0", VA::Length(LengthPercentage::Px(0.0))),
        ("50%", VA::Length(LengthPercentage::Percent(50.0))),
        ("-10%", VA::Length(LengthPercentage::Percent(-10.0))),
    ] {
        assert_eq!(
            one(&format!("vertical-align: {css}")).vertical_align,
            want,
            "{css}"
        );
    }
    assert!(matches!(
        one("vertical-align: calc(2px + 10%)").vertical_align,
        VA::Length(LengthPercentage::Calc(_))
    ));
}

#[test]
fn vertical_align_invalid_values_are_dropped() {
    use lode_css::VerticalAlign as VA;
    for bad in [
        "middle top",
        "5",
        "foo",
        "auto",
        "baseline 1px",
        "1px 2px",
        "5px bottom",
        "",
        "center",
    ] {
        assert_eq!(
            one(&format!("vertical-align: super; vertical-align: {bad}")).vertical_align,
            VA::Super,
            "`{bad}` must not override"
        );
    }
}

#[test]
fn transform_via_var_and_css_wide_keywords() {
    let s = one("--t: rotate(45deg); transform: var(--t)");
    assert_eq!(s.transform, vec![TF::Rotate(45.0)]);
    let s = one("transform: scale(2); transform: initial");
    assert!(s.transform.is_empty());
    let s = one("transform: scale(2); transform: unset");
    assert!(s.transform.is_empty());
}

#[test]
fn vertical_align_is_not_inherited() {
    use lode_css::VerticalAlign as VA;
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "vertical-align: super")]);
    let inner = el(&mut d, outer, "div", &[]);
    let forced = el(
        &mut d,
        outer,
        "div",
        &[("style", "vertical-align: inherit")],
    );
    let reset = el(
        &mut d,
        forced,
        "div",
        &[("style", "vertical-align: initial")],
    );
    let styles = styled_only_style(&d);
    assert_eq!(styles.get(outer).unwrap().vertical_align, VA::Super);
    assert_eq!(styles.get(inner).unwrap().vertical_align, VA::Baseline);
    assert_eq!(styles.get(forced).unwrap().vertical_align, VA::Super);
    assert_eq!(styles.get(reset).unwrap().vertical_align, VA::Baseline);
}

// ---------- flexbox properties ----------

#[test]
fn flex_properties_parse_and_compute() {
    use lode_css::{AlignItems, FlexBasis, FlexDirection, JustifyContent};
    let s = one("");
    assert_eq!(s.flex_direction, FlexDirection::Row);
    assert_eq!((s.flex_grow, s.flex_shrink), (0.0, 1.0));
    assert_eq!(s.flex_basis, FlexBasis::Auto);
    assert_eq!(s.justify_content, JustifyContent::Normal);
    assert_eq!(s.align_items, AlignItems::Stretch);
    assert_eq!(s.align_self, None);

    assert_eq!(
        one("flex-direction: column-reverse").flex_direction,
        FlexDirection::ColumnReverse
    );
    assert_eq!(
        one("flex-flow: row-reverse nowrap").flex_direction,
        FlexDirection::RowReverse
    );
    assert_eq!(
        one("flex-flow: column").flex_direction,
        FlexDirection::Column
    );
    assert_eq!(one("flex-flow: nowrap").flex_direction, FlexDirection::Row);

    let pct0 = FlexBasis::Size(LengthPercentage::Percent(0.0));
    let f = one("flex: 2");
    assert_eq!((f.flex_grow, f.flex_shrink, f.flex_basis), (2.0, 1.0, pct0));
    let f = one("flex: none");
    assert_eq!(
        (f.flex_grow, f.flex_shrink, f.flex_basis),
        (0.0, 0.0, FlexBasis::Auto)
    );
    let f = one("flex: auto");
    assert_eq!(
        (f.flex_grow, f.flex_shrink, f.flex_basis),
        (1.0, 1.0, FlexBasis::Auto)
    );
    let px10 = FlexBasis::Size(LengthPercentage::Px(10.0));
    let f = one("flex: 3 4 10px");
    assert_eq!((f.flex_grow, f.flex_shrink, f.flex_basis), (3.0, 4.0, px10));
    let f = one("flex: 10px");
    assert_eq!((f.flex_grow, f.flex_shrink, f.flex_basis), (1.0, 1.0, px10));
    let f = one("flex: 10px 2");
    assert_eq!((f.flex_grow, f.flex_shrink, f.flex_basis), (2.0, 1.0, px10));
    let f = one("flex: 1 1 0");
    assert_eq!(f.flex_basis, FlexBasis::Size(LengthPercentage::Px(0.0)));
    let f = one("flex: 0 content");
    assert_eq!((f.flex_grow, f.flex_basis), (0.0, FlexBasis::Content));
    assert_eq!(
        one("flex-basis: 25%").flex_basis,
        FlexBasis::Size(LengthPercentage::Percent(25.0))
    );

    assert_eq!(
        one("justify-content: space-evenly").justify_content,
        JustifyContent::SpaceEvenly
    );
    assert_eq!(
        one("justify-content: end").justify_content,
        JustifyContent::End
    );
    assert_eq!(
        one("justify-content: normal").justify_content,
        JustifyContent::Normal
    );
    assert_eq!(
        one("align-items: baseline").align_items,
        AlignItems::Baseline
    );
    assert_eq!(
        one("align-items: first baseline").align_items,
        AlignItems::Baseline
    );
    assert_eq!(one("align-items: normal").align_items, AlignItems::Stretch);
    assert_eq!(
        one("align-self: center").align_self,
        Some(AlignItems::Center)
    );
    assert_eq!(one("align-self: auto").align_self, None);
}

#[test]
fn invalid_flex_values_are_dropped() {
    use lode_css::{AlignItems, FlexBasis, FlexDirection, JustifyContent};
    // Each last declaration is invalid, so the earlier valid one stays.
    let col = |d: &str| one(d).flex_direction == FlexDirection::Column;
    assert!(col("flex-direction: column; flex-direction: diagonal"));
    assert!(col("flex-direction: column; flex-flow: row column"));
    assert!(col("flex-direction: column; flex-flow: nowrap nowrap"));
    assert!(col("flex-direction: column; flex-flow: "));
    assert_eq!(one("flex-grow: 2; flex-grow: -1").flex_grow, 2.0);
    assert_eq!(one("flex-shrink: 0; flex-shrink: x").flex_shrink, 0.0);
    assert_eq!(one("flex: 1; flex: 1 2 3 4").flex_grow, 1.0);
    // The grow and shrink numbers must be adjacent.
    assert_eq!(one("flex: 1; flex: 1 10px 2").flex_grow, 1.0);
    assert_eq!(one("flex: 1; flex: -1").flex_grow, 1.0);
    let five = FlexBasis::Size(LengthPercentage::Px(5.0));
    assert_eq!(one("flex-basis: 5px; flex-basis: -5px").flex_basis, five);
    assert_eq!(
        one("flex-basis: 5px; flex-basis: max-content").flex_basis,
        five
    );
    assert_eq!(
        one("justify-content: center; justify-content: left").justify_content,
        JustifyContent::Center
    );
    assert_eq!(
        one("align-items: center; align-items: last baseline").align_items,
        AlignItems::Center
    );
    assert_eq!(
        one("align-items: center; align-items: auto").align_items,
        AlignItems::Center
    );
}

#[test]
fn flex_css_wide_keywords_and_inheritance() {
    use lode_css::{AlignItems, FlexDirection};
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[(
            "style",
            "flex-direction: column; flex-grow: 3; align-items: center",
        )],
    );
    let inherit = el(
        &mut d,
        outer,
        "p",
        &[(
            "style",
            "flex-direction: inherit; flex-grow: inherit; align-items: inherit",
        )],
    );
    let plain = el(&mut d, outer, "p", &[]);
    let reset = el(
        &mut d,
        inherit,
        "p",
        &[("style", "flex: initial; flex-direction: initial")],
    );
    let st = styled_only_style(&d);
    let i = st.get(inherit).unwrap();
    assert_eq!(i.flex_direction, FlexDirection::Column);
    assert_eq!(i.flex_grow, 3.0);
    assert_eq!(i.align_items, AlignItems::Center);
    // Not inherited by default.
    let p = st.get(plain).unwrap();
    assert_eq!(p.flex_direction, FlexDirection::Row);
    assert_eq!((p.flex_grow, p.align_items), (0.0, AlignItems::Stretch));
    let r = st.get(reset).unwrap();
    assert_eq!(r.flex_direction, FlexDirection::Row);
    assert_eq!((r.flex_grow, r.flex_shrink), (0.0, 1.0));
}

#[test]
fn flex_wrap_parses_and_computes() {
    use lode_css::FlexWrap;
    assert_eq!(one("").flex_wrap, FlexWrap::NoWrap);
    assert_eq!(one("flex-wrap: wrap").flex_wrap, FlexWrap::Wrap);
    assert_eq!(
        one("flex-wrap: WRAP-REVERSE").flex_wrap,
        FlexWrap::WrapReverse
    );
    assert_eq!(
        one("flex-wrap: wrap; flex-wrap: nowrap").flex_wrap,
        FlexWrap::NoWrap
    );
    // Invalid values are dropped.
    assert_eq!(
        one("flex-wrap: wrap; flex-wrap: row").flex_wrap,
        FlexWrap::Wrap
    );
    assert_eq!(
        one("flex-wrap: wrap; flex-wrap: wrap wrap").flex_wrap,
        FlexWrap::Wrap
    );
    assert_eq!(
        one("flex-wrap: wrap; flex-wrap: auto").flex_wrap,
        FlexWrap::Wrap
    );
    // Not inherited, but `inherit` works.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "flex-wrap: wrap-reverse")]);
    let plain = el(&mut d, outer, "p", &[]);
    let inh = el(&mut d, outer, "p", &[("style", "flex-wrap: inherit")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(plain).unwrap().flex_wrap, FlexWrap::NoWrap);
    assert_eq!(st.get(inh).unwrap().flex_wrap, FlexWrap::WrapReverse);
}

#[test]
fn flex_flow_takes_direction_and_wrap_in_either_order() {
    use lode_css::{FlexDirection, FlexWrap};
    let f = |d: &str| {
        let s = one(d);
        (s.flex_direction, s.flex_wrap)
    };
    let cw = (FlexDirection::Column, FlexWrap::Wrap);
    assert_eq!(f("flex-flow: column wrap"), cw);
    assert_eq!(
        f("flex-flow: wrap-reverse row-reverse"),
        (FlexDirection::RowReverse, FlexWrap::WrapReverse)
    );
    assert_eq!(f("flex-flow: wrap"), (FlexDirection::Row, FlexWrap::Wrap));
    assert_eq!(
        f("flex-flow: column"),
        (FlexDirection::Column, FlexWrap::NoWrap)
    );
    // The shorthand resets the omitted longhand.
    assert_eq!(
        f("flex-wrap: wrap; flex-flow: column"),
        (FlexDirection::Column, FlexWrap::NoWrap)
    );
    // Invalid: repeated or unknown parts keep the earlier declaration.
    for bad in [
        "wrap nowrap",
        "row column",
        "wrap wrap",
        "row wrap nowrap",
        "wrap, row",
        "",
    ] {
        assert_eq!(
            f(&format!("flex-flow: column wrap; flex-flow: {bad}")),
            cw,
            "{bad}"
        );
    }
}

#[test]
fn align_content_order_and_gap_parse() {
    use lode_css::{AlignContent, Gap};
    assert_eq!(one("").align_content, AlignContent::Stretch);
    for (v, want) in [
        ("normal", AlignContent::Stretch),
        ("stretch", AlignContent::Stretch),
        ("flex-start", AlignContent::FlexStart),
        ("flex-end", AlignContent::FlexEnd),
        ("center", AlignContent::Center),
        ("space-between", AlignContent::SpaceBetween),
        ("space-around", AlignContent::SpaceAround),
        ("space-evenly", AlignContent::SpaceEvenly),
        ("start", AlignContent::Start),
        ("end", AlignContent::End),
    ] {
        assert_eq!(
            one(&format!("align-content: {v}")).align_content,
            want,
            "{v}"
        );
    }
    for bad in ["baseline", "left", "safe center", "auto"] {
        assert_eq!(
            one(&format!("align-content: center; align-content: {bad}")).align_content,
            AlignContent::Center,
            "{bad}"
        );
    }

    assert_eq!(one("").order, 0);
    assert_eq!(one("order: -3").order, -3);
    assert_eq!(one("order: 2; order: 1.5").order, 2);
    assert_eq!(one("order: 2; order: auto").order, 2);
    assert_eq!(one("order: 2; order: 1e1").order, 2);
    assert_eq!(one("order: 99999999999").order, i32::MAX);
    assert_eq!(one("order: -99999999999").order, i32::MIN);

    let px = |v: f32| Gap::Size(LengthPercentage::Px(v));
    assert_eq!(
        (one("").row_gap, one("").column_gap),
        (Gap::Normal, Gap::Normal)
    );
    let g = one("gap: 10px");
    assert_eq!((g.row_gap, g.column_gap), (px(10.0), px(10.0)));
    let g = one("gap: 5px 7px");
    assert_eq!((g.row_gap, g.column_gap), (px(5.0), px(7.0)));
    let g = one("gap: normal 20%");
    assert_eq!(
        (g.row_gap, g.column_gap),
        (Gap::Normal, Gap::Size(LengthPercentage::Percent(20.0)))
    );
    let g = one("row-gap: 3px; column-gap: 4px");
    assert_eq!((g.row_gap, g.column_gap), (px(3.0), px(4.0)));
    let g = one("gap: 1em; font-size: 20px");
    assert_eq!(g.row_gap, px(20.0));
    assert!(matches!(
        one("gap: calc(10px + 5%)").column_gap,
        Gap::Size(LengthPercentage::Calc(_))
    ));
    // The shorthand resets both longhands; a longhand after it wins.
    let g = one("row-gap: 9px; gap: 2px; column-gap: 8px");
    assert_eq!((g.row_gap, g.column_gap), (px(2.0), px(8.0)));
    // Negative values, extra values and unknown keywords are invalid.
    for bad in ["-1px", "1px 2px 3px", "auto", "1px -2px", ""] {
        let g = one(&format!("gap: 4px; gap: {bad}"));
        assert_eq!((g.row_gap, g.column_gap), (px(4.0), px(4.0)), "{bad}");
    }
    assert_eq!(one("row-gap: 4px; row-gap: -1px").row_gap, px(4.0));
    assert_eq!(
        one("column-gap: 4px; column-gap: 1px 2px").column_gap,
        px(4.0)
    );
    // Not inherited.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "gap: 6px; order: 4")]);
    let inner = el(&mut d, outer, "p", &[]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(inner).unwrap().row_gap, Gap::Normal);
    assert_eq!(st.get(inner).unwrap().order, 0);
}

// ---------- text-overflow ----------

#[test]
fn text_overflow_parses_clip_and_ellipsis_only() {
    assert_eq!(one("").text_overflow, TextOverflow::Clip);
    assert_eq!(
        one("text-overflow: ellipsis").text_overflow,
        TextOverflow::Ellipsis
    );
    assert_eq!(
        one("text-overflow: ELLIPSIS").text_overflow,
        TextOverflow::Ellipsis
    );
    assert_eq!(one("text-overflow: clip").text_overflow, TextOverflow::Clip);
    // Unsupported syntax makes the declaration invalid, so an earlier one stands.
    for bad in [
        "clip clip",
        "ellipsis ellipsis",
        "clip ellipsis",
        "'...'",
        "\"-\"",
        "fade",
        "5px",
        "",
    ] {
        assert_eq!(
            one(&format!("text-overflow: ellipsis; text-overflow: {bad}")).text_overflow,
            TextOverflow::Ellipsis,
            "{bad}"
        );
    }
}

#[test]
fn text_overflow_is_not_inherited() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "text-overflow: ellipsis")]);
    let inner = el(&mut d, outer, "div", &[]);
    let forced = el(&mut d, outer, "div", &[("style", "text-overflow: inherit")]);
    let s = styled_only_style(&d);
    assert_eq!(s.get(outer).unwrap().text_overflow, TextOverflow::Ellipsis);
    assert_eq!(s.get(inner).unwrap().text_overflow, TextOverflow::Clip);
    assert_eq!(s.get(forced).unwrap().text_overflow, TextOverflow::Ellipsis);
}

#[test]
fn text_overflow_supports_query() {
    let v = vp(800.0, 600.0);
    let red = |q: &str| {
        p_color(
            &format!("p {{ color: blue }} @supports {q} {{ p {{ color: red }} }}"),
            v,
        ) == RED
    };
    assert!(red("(text-overflow: ellipsis)"));
    assert!(red("(text-overflow: clip)"));
    assert!(!red("(text-overflow: \"x\")"));
    assert!(!red("(text-overflow: clip clip)"));
}

#[test]
fn font_style_oblique_angle_and_skew() {
    let style = |decls: &str| font_of(decls).font_style;
    assert_eq!(style("font-style: oblique 10deg"), FontStyle::Oblique(10.0));
    assert_eq!(
        style("font-style: oblique -20deg"),
        FontStyle::Oblique(-20.0)
    );
    assert_eq!(
        style("font-style: oblique 0.25turn"),
        FontStyle::Oblique(90.0)
    );
    assert_eq!(
        style("font-style: oblique -90deg"),
        FontStyle::Oblique(-90.0)
    );
    // Angles outside -90..=90 are invalid, also in the shorthand.
    for bad in ["oblique 200deg", "oblique -1turn", "oblique 90.5deg"] {
        assert_eq!(style(&format!("font-style: {bad}")), FontStyle::Normal);
        let s = font_of(&format!("font: italic 20px serif; font: {bad} 12px serif"));
        assert_eq!(s.font_style, FontStyle::Italic, "{bad}");
        assert_eq!(s.font_size, 20.0, "{bad}");
    }
    // Invalid forms leave the initial value.
    for bad in [
        "font-style: oblique 10",
        "font-style: oblique 10px",
        "font-style: oblique 10deg 20deg",
        "font-style: italic 10deg",
        "font-style: normal 10deg",
    ] {
        assert_eq!(style(bad), FontStyle::Normal, "{bad}");
    }
    // In the shorthand the angle follows `oblique`.
    let s = font_of("font: oblique 8deg bold 12px serif");
    assert_eq!(s.font_style, FontStyle::Oblique(8.0));
    assert_eq!(s.font_weight, 700);
    assert_eq!(
        font_of("font: oblique bold 12px serif").font_style,
        FontStyle::Italic
    );

    // Skew: 0 for normal, tan(14deg) for italic / bare oblique, clamped for synthesis.
    assert_eq!(FontStyle::Normal.skew(), 0.0);
    let t14 = 14.0f32.to_radians().tan();
    assert!((FontStyle::Italic.skew() - t14).abs() < 1e-6);
    assert!((FontStyle::Oblique(10.0).skew() - 10.0f32.to_radians().tan()).abs() < 1e-6);
    assert!(FontStyle::Oblique(-10.0).skew() < 0.0);
    let t30 = 30.0f32.to_radians().tan();
    assert!((FontStyle::Oblique(90.0).skew() - t30).abs() < 1e-6);
    assert!((FontStyle::Oblique(-90.0).skew() + t30).abs() < 1e-6);
    assert_eq!(FontStyle::Oblique(f32::NAN).skew(), 0.0);
    assert!(FontStyle::Oblique(f32::INFINITY).skew().is_finite());
}

// ---------- tables ----------

#[test]
fn border_spacing_takes_one_or_two_non_negative_lengths_and_inherits() {
    let sp = |v: &str| one(&format!("border-spacing: {v}")).border_spacing;
    assert_eq!(sp("3px"), (3.0, 3.0));
    assert_eq!(sp("3px 5px"), (3.0, 5.0));
    assert_eq!(sp("1em 2em"), (16.0, 32.0));
    assert_eq!(sp("calc(1px + 2px)"), (3.0, 3.0));
    assert_eq!(sp("0"), (0.0, 0.0));
    // Invalid values are dropped, leaving the initial 0.
    for bad in [
        "-1px",
        "5%",
        "1px 2px 3px",
        "auto",
        "1px -2px",
        "calc(5% + 1px)",
    ] {
        assert_eq!(sp(bad), (0.0, 0.0), "{bad}");
    }
    let (mut d, _, _, body) =
        skeleton("div { border-spacing: 7px 9px } p { border-spacing: inherit }");
    let div = el(&mut d, body, "div", &[]);
    let span = el(&mut d, div, "span", &[]);
    let p = el(&mut d, div, "p", &[]);
    let st = styled(&d);
    assert_eq!(
        st.get(span).unwrap().border_spacing,
        (7.0, 9.0),
        "inherited"
    );
    assert_eq!(st.get(p).unwrap().border_spacing, (7.0, 9.0));
}

#[test]
fn table_properties_parse_inherit_and_reject_other_values() {
    let collapse = |v: &str| one(&format!("border-collapse: {v}")).border_collapse;
    assert_eq!(collapse("collapse"), BorderCollapse::Collapse);
    assert_eq!(collapse("SEPARATE"), BorderCollapse::Separate);
    // Invalid values are dropped (the initial value stays).
    for bad in [
        "inherit-ish",
        "none",
        "collapse separate",
        "1px",
        "initial2",
    ] {
        assert_eq!(collapse(bad), BorderCollapse::Separate, "{bad}");
    }
    let side = |v: &str| one(&format!("caption-side: {v}")).caption_side;
    assert_eq!(side("bottom"), CaptionSide::Bottom);
    assert_eq!(side("top"), CaptionSide::Top);
    for bad in ["left", "right", "top-outside", "bottom top"] {
        assert_eq!(side(bad), CaptionSide::Top, "{bad}");
    }
    let empty = |v: &str| one(&format!("empty-cells: {v}")).empty_cells;
    assert_eq!(empty("hide"), EmptyCells::Hide);
    assert_eq!(empty("show"), EmptyCells::Show);
    for bad in ["none", "collapse", "hide show", "0"] {
        assert_eq!(empty(bad), EmptyCells::Show, "{bad}");
    }
    let layout = |v: &str| one(&format!("table-layout: {v}")).table_layout;
    assert_eq!(layout("fixed"), TableLayout::Fixed);
    assert_eq!(layout("auto"), TableLayout::Auto);
    for bad in ["inherit-not", "none", "fixed auto", "0", "10px"] {
        assert_eq!(layout(bad), TableLayout::Auto, "{bad}");
    }
    // `table-layout` is not inherited.
    let (mut d, _, _, body) = skeleton("div { table-layout: fixed } p { table-layout: inherit }");
    let div = el(&mut d, body, "div", &[]);
    let span = el(&mut d, div, "span", &[]);
    let p = el(&mut d, div, "p", &[]);
    let st = styled(&d);
    assert_eq!(st.get(div).unwrap().table_layout, TableLayout::Fixed);
    assert_eq!(st.get(span).unwrap().table_layout, TableLayout::Auto);
    assert_eq!(st.get(p).unwrap().table_layout, TableLayout::Fixed);
    // All three are inherited.
    let (mut d, _, _, body) = skeleton(
        "div { border-collapse: collapse; caption-side: bottom; empty-cells: hide } \
         p { border-collapse: inherit } i { border-collapse: separate; caption-side: initial }",
    );
    let div = el(&mut d, body, "div", &[]);
    let span = el(&mut d, div, "span", &[]);
    let p = el(&mut d, div, "p", &[]);
    let i = el(&mut d, div, "i", &[]);
    let st = styled(&d);
    let s = st.get(span).unwrap();
    assert_eq!(s.border_collapse, BorderCollapse::Collapse);
    assert_eq!(s.caption_side, CaptionSide::Bottom);
    assert_eq!(s.empty_cells, EmptyCells::Hide);
    assert_eq!(st.get(p).unwrap().border_collapse, BorderCollapse::Collapse);
    let i = st.get(i).unwrap();
    assert_eq!(i.border_collapse, BorderCollapse::Separate);
    assert_eq!(i.caption_side, CaptionSide::Top);
    assert_eq!(i.empty_cells, EmptyCells::Hide);
}

#[test]
fn hidden_borders_have_no_width_but_keep_their_style() {
    let s = one("border: 5px hidden red; border-left: 3px solid blue");
    assert_eq!(s.border_style.top, BorderStyle::Hidden);
    assert_eq!(s.border_width.top, 0.0);
    assert_eq!(s.border_style.left, BorderStyle::Solid);
    assert_eq!(s.border_width.left, 3.0);
    assert!(!BorderStyle::Hidden.paints() && !BorderStyle::None.paints());
    assert!(BorderStyle::Double.paints());
    // `outline-style: hidden` stays invalid.
    assert_eq!(
        one("outline: 3px solid red; outline-style: hidden").outline_style,
        BorderStyle::Solid
    );
}

#[test]
fn ua_stylesheet_aligns_table_cells_in_the_middle_by_default() {
    let (mut d, _, _, body) = skeleton("");
    let table = el(&mut d, body, "table", &[]);
    let tbody = el(&mut d, table, "tbody", &[]);
    let tr = el(&mut d, tbody, "tr", &[]);
    let td = el(&mut d, tr, "td", &[]);
    let th = el(&mut d, tr, "th", &[("style", "vertical-align: top")]);
    let st = styled(&d);
    assert_eq!(st.get(tr).unwrap().vertical_align, VerticalAlign::Middle);
    assert_eq!(st.get(td).unwrap().vertical_align, VerticalAlign::Middle);
    assert_eq!(st.get(th).unwrap().vertical_align, VerticalAlign::Top);
}

#[test]
fn ua_stylesheet_styles_table_elements() {
    let (mut d, _, _, body) = skeleton("");
    let table = el(&mut d, body, "table", &[]);
    let caption = el(&mut d, table, "caption", &[]);
    let colgroup = el(&mut d, table, "colgroup", &[]);
    let col = el(&mut d, colgroup, "col", &[]);
    let thead = el(&mut d, table, "thead", &[]);
    let tbody = el(&mut d, table, "tbody", &[]);
    let tfoot = el(&mut d, table, "tfoot", &[]);
    let tr = el(&mut d, tbody, "tr", &[]);
    let td = el(&mut d, tr, "td", &[]);
    let th = el(&mut d, tr, "th", &[]);
    let st = styled(&d);
    let display = |n| st.get(n).unwrap().display;
    assert_eq!(display(table), Display::Table);
    assert_eq!(display(caption), Display::TableCaption);
    assert_eq!(display(colgroup), Display::TableColumnGroup);
    assert_eq!(display(col), Display::TableColumn);
    assert_eq!(display(thead), Display::TableHeaderGroup);
    assert_eq!(display(tbody), Display::TableRowGroup);
    assert_eq!(display(tfoot), Display::TableFooterGroup);
    assert_eq!(display(tr), Display::TableRow);
    assert_eq!(display(td), Display::TableCell);
    assert_eq!(display(th), Display::TableCell);
    assert_eq!(st.get(table).unwrap().border_spacing, (2.0, 2.0));
    assert_eq!(st.get(td).unwrap().border_spacing, (2.0, 2.0), "inherited");
    assert_eq!(st.get(th).unwrap().font_weight, 700);
    assert_eq!(st.get(th).unwrap().text_align, TextAlign::Center);
    assert_eq!(st.get(td).unwrap().font_weight, 400);
    assert_eq!(st.get(td).unwrap().padding.left, LengthPercentage::Px(1.0));
}

// ---------- filter ----------

fn filt(decl: &str) -> Vec<FilterFunction> {
    one(&format!("filter: {decl}")).filter
}

#[test]
fn filter_initial_none_and_not_inherited() {
    assert!(one("color: red").filter.is_empty());
    assert!(filt("none").is_empty());
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "filter: blur(2px)")]);
    let inner = el(&mut d, outer, "div", &[]);
    let inh = el(&mut d, outer, "div", &[("style", "filter: inherit")]);
    let st = styled_only_style(&d);
    assert_eq!(
        st.get(outer).unwrap().filter,
        vec![FilterFunction::Blur(2.0)]
    );
    assert!(st.get(inner).unwrap().filter.is_empty());
    assert_eq!(st.get(inh).unwrap().filter, vec![FilterFunction::Blur(2.0)]);
}

#[test]
fn filter_functions_and_defaults() {
    use FilterFunction as F;
    assert_eq!(filt("blur(3px)"), vec![F::Blur(3.0)]);
    assert_eq!(filt("blur(0)"), vec![F::Blur(0.0)]);
    assert_eq!(filt("blur()"), vec![F::Blur(0.0)]);
    assert_eq!(filt("blur(2em)"), vec![F::Blur(32.0)]);
    assert_eq!(filt("BLUR(1px)"), vec![F::Blur(1.0)]);
    assert_eq!(filt("brightness(1.5)"), vec![F::Brightness(1.5)]);
    assert_eq!(filt("brightness(150%)"), vec![F::Brightness(1.5)]);
    assert_eq!(filt("brightness()"), vec![F::Brightness(1.0)]);
    assert_eq!(filt("contrast(200%)"), vec![F::Contrast(2.0)]);
    assert_eq!(filt("contrast()"), vec![F::Contrast(1.0)]);
    assert_eq!(filt("grayscale()"), vec![F::Grayscale(1.0)]);
    assert_eq!(filt("grayscale(0.25)"), vec![F::Grayscale(0.25)]);
    assert_eq!(filt("sepia(50%)"), vec![F::Sepia(0.5)]);
    assert_eq!(filt("saturate(3)"), vec![F::Saturate(3.0)]);
    assert_eq!(filt("saturate()"), vec![F::Saturate(1.0)]);
    assert_eq!(filt("invert()"), vec![F::Invert(1.0)]);
    assert_eq!(filt("opacity(40%)"), vec![F::Opacity(0.4)]);
    assert_eq!(filt("opacity()"), vec![F::Opacity(1.0)]);
    assert_eq!(filt("hue-rotate(90deg)"), vec![F::HueRotate(90.0)]);
    assert_eq!(filt("hue-rotate(0.25turn)"), vec![F::HueRotate(90.0)]);
    assert_eq!(filt("hue-rotate(0)"), vec![F::HueRotate(0.0)]);
    assert_eq!(filt("hue-rotate()"), vec![F::HueRotate(0.0)]);
    assert_eq!(filt("brightness(calc(1 + 1))"), vec![F::Brightness(2.0)]);
    assert_eq!(
        filt("blur(1px) grayscale(1)"),
        vec![F::Blur(1.0), F::Grayscale(1.0)]
    );
}

#[test]
fn filter_amounts_clamp_to_one_where_the_spec_says() {
    use FilterFunction as F;
    assert_eq!(filt("grayscale(5)"), vec![F::Grayscale(1.0)]);
    assert_eq!(filt("sepia(250%)"), vec![F::Sepia(1.0)]);
    assert_eq!(filt("invert(2)"), vec![F::Invert(1.0)]);
    assert_eq!(filt("opacity(3)"), vec![F::Opacity(1.0)]);
    assert_eq!(filt("brightness(5)"), vec![F::Brightness(5.0)]);
}

#[test]
fn filter_drop_shadow_forms() {
    use FilterFunction as F;
    let red = Some(Color {
        r: 255,
        g: 0,
        b: 0,
        a: 255,
    });
    assert_eq!(
        filt("drop-shadow(2px 3px)"),
        vec![F::DropShadow {
            offset_x: 2.0,
            offset_y: 3.0,
            blur: 0.0,
            color: None
        }]
    );
    let with_blur = vec![F::DropShadow {
        offset_x: 2.0,
        offset_y: -3.0,
        blur: 4.0,
        color: red,
    }];
    assert_eq!(filt("drop-shadow(red 2px -3px 4px)"), with_blur);
    assert_eq!(filt("drop-shadow(2px -3px 4px red)"), with_blur);
    for bad in [
        "drop-shadow()",
        "drop-shadow(red)",
        "drop-shadow(2px)",
        "drop-shadow(2px 3px 4px 5px)",
        "drop-shadow(2px 3px -4px)",
        "drop-shadow(inset 2px 3px)",
        "drop-shadow(2px 3px, 4px 5px)",
        "drop-shadow(red blue 2px 3px)",
    ] {
        assert!(filt(bad).is_empty(), "{bad}");
    }
}

#[test]
fn filter_invalid_values_keep_the_previous_declaration() {
    for bad in [
        "blur(-1px)",
        "blur(10%)",
        "blur(1)",
        "blur(1px 2px)",
        "blur(1deg)",
        "brightness(-1)",
        "brightness(-10%)",
        "contrast(1px)",
        "grayscale(-0.1)",
        "grayscale(1 2)",
        "grayscale(a)",
        "hue-rotate(10px)",
        "hue-rotate(1)",
        "hue-rotate(1deg 2deg)",
        "url(#a)",
        "url(a.svg) blur(1px)",
        "blur(1px) url(#a)",
        "blur(1px),blur(1px)",
        "none blur(1px)",
        "blur(1px) none",
        "sharpen(1)",
        "blur",
        "blur(1px",
        "",
        "1px",
    ] {
        let decl = format!("filter: blur(7px); filter: {bad}");
        assert_eq!(one(&decl).filter, vec![FilterFunction::Blur(7.0)], "{bad}");
    }
}

#[test]
fn filter_function_count_is_capped() {
    let ok = "blur(1px) ".repeat(MAX_FILTER_FUNCTIONS);
    assert_eq!(
        one(&format!("filter: {ok}")).filter.len(),
        MAX_FILTER_FUNCTIONS
    );
    let too_many = "blur(1px) ".repeat(MAX_FILTER_FUNCTIONS + 1);
    assert!(one(&format!("filter: {too_many}")).filter.is_empty());
}

#[test]
fn filter_hostile_numbers_stay_finite() {
    for decl in [
        "brightness(1e999)",
        "contrast(9999999999999999999999999999999999999999999%)",
        "saturate(1e308)",
        "blur(1e999px)",
        "drop-shadow(1e999px -1e999px 1e999px)",
        "hue-rotate(1e999deg)",
        "hue-rotate(1e999turn)",
        "brightness(calc(1e999 * 1e999))",
    ] {
        for f in filt(decl) {
            let vals: Vec<f32> = match f {
                FilterFunction::DropShadow {
                    offset_x,
                    offset_y,
                    blur,
                    ..
                } => vec![offset_x, offset_y, blur],
                FilterFunction::Blur(v)
                | FilterFunction::Brightness(v)
                | FilterFunction::Contrast(v)
                | FilterFunction::Grayscale(v)
                | FilterFunction::HueRotate(v)
                | FilterFunction::Invert(v)
                | FilterFunction::Opacity(v)
                | FilterFunction::Saturate(v)
                | FilterFunction::Sepia(v) => vec![v],
            };
            assert!(vals.iter().all(|v| v.is_finite()), "{decl}: {vals:?}");
        }
    }
}

// ---------- grid ----------

fn len(px: f32) -> TrackBreadth {
    TrackBreadth::Length(LengthPercentage::Px(px))
}

fn fixed(px: f32) -> TrackSize {
    TrackSize {
        min: len(px),
        max: len(px),
    }
}

fn fr(f: f32) -> TrackSize {
    TrackSize {
        min: TrackBreadth::Auto,
        max: TrackBreadth::Fr(f),
    }
}

#[test]
fn grid_template_tracks_parse() {
    let s = one(
        "grid-template-columns: 100px 1fr 2.5fr 50% auto min-content max-content minmax(10px, 1fr) \
         minmax(auto, max-content); grid-template-rows: 2em",
    );
    use TrackBreadth::*;
    assert_eq!(
        s.grid_template_columns,
        vec![
            fixed(100.0),
            fr(1.0),
            fr(2.5),
            TrackSize {
                min: Length(LengthPercentage::Percent(50.0)),
                max: Length(LengthPercentage::Percent(50.0)),
            },
            TrackSize::AUTO,
            TrackSize {
                min: MinContent,
                max: MinContent
            },
            TrackSize {
                min: MaxContent,
                max: MaxContent
            },
            TrackSize {
                min: len(10.0),
                max: Fr(1.0)
            },
            TrackSize {
                min: Auto,
                max: MaxContent
            },
        ]
    );
    assert_eq!(s.grid_template_rows, vec![fixed(32.0)]);
    assert!(
        one("grid-template-columns: none")
            .grid_template_columns
            .is_empty()
    );
}

#[test]
fn grid_repeat_expands_and_is_capped() {
    let s = one("grid-template-columns: 10px repeat(3, 20px 1fr) 30px");
    assert_eq!(s.grid_template_columns.len(), 1 + 6 + 1);
    assert_eq!(s.grid_template_columns[1], fixed(20.0));
    assert_eq!(s.grid_template_columns[2], fr(1.0));
    assert_eq!(s.grid_template_columns[7], fixed(30.0));
    // Huge counts stop at the cap instead of allocating.
    let s = one("grid-template-columns: repeat(2147483647, 1px 2px 3px)");
    assert_eq!(s.grid_template_columns.len(), MAX_GRID_TEMPLATE_TRACKS);
    let s = one("grid-template-columns: repeat(99999999999999999999, 1px)");
    assert_eq!(s.grid_template_columns.len(), MAX_GRID_TEMPLATE_TRACKS);
    let s = one("grid-template-columns: repeat(999, 1px) 2px 3px 4px");
    assert_eq!(s.grid_template_columns.len(), MAX_GRID_TEMPLATE_TRACKS);
    assert_eq!(s.grid_template_columns[999], fixed(2.0));
}

#[test]
fn invalid_grid_templates_are_dropped() {
    for bad in [
        "grid-template-columns: 1px [a",
        "grid-template-columns: [a b",
        "grid-template-columns: [] ",
        "grid-template-columns: [span] 1px",
        "grid-template-columns: [a 1px] 2px",
        "grid-template-columns: repeat(auto-fill, 1fr)",
        "grid-template-columns: repeat(auto-fit, auto)",
        "grid-template-columns: repeat(auto-fill, 10px) repeat(auto-fit, 10px)",
        "grid-template-columns: repeat(auto-fill, 10px) 1fr",
        "grid-template-columns: repeat(auto-fill, 10px) auto",
        "grid-template-columns: repeat(auto-fill, minmax(auto, 1fr))",
        "grid-template-columns: repeat(auto-fill)",
        "grid-template-columns: repeat(auto-fill, )",
        "grid-template-columns: repeat(auto-fill, repeat(2, 1px))",
        "grid-template-columns: repeat(2, repeat(auto-fill, 1px))",
        "grid-template-columns: repeat(0, 10px)",
        "grid-template-columns: repeat(-2, 10px)",
        "grid-template-columns: repeat(1.5, 10px)",
        "grid-template-columns: repeat(2)",
        "grid-template-columns: repeat(2, )",
        "grid-template-columns: repeat(2, repeat(2, 1px))",
        "grid-template-columns: fit-content(10px)",
        "grid-template-columns: minmax(1fr, 2fr)",
        "grid-template-columns: minmax(1px)",
        "grid-template-columns: minmax(1px, 2px, 3px)",
        "grid-template-columns: -5px",
        "grid-template-columns: -1fr",
        "grid-template-columns: subgrid",
        "grid-template-columns: masonry",
        "grid-template-columns: 1 2",
        "grid-template-columns: none 1px",
        "grid-auto-rows: none",
        "grid-auto-rows: repeat(2, 1px)",
    ] {
        let s = one(&format!("{bad}; display: grid"));
        assert!(
            s.grid_template_columns.is_empty() && s.grid_auto_rows.is_empty(),
            "{bad} was accepted"
        );
    }
}

#[test]
fn grid_auto_tracks_and_flow() {
    let s =
        one("grid-auto-rows: 10px 1fr; grid-auto-columns: minmax(5px, auto); grid-auto-flow: row");
    assert_eq!(s.grid_auto_rows, vec![fixed(10.0), fr(1.0)]);
    assert_eq!(
        s.grid_auto_columns,
        vec![TrackSize {
            min: len(5.0),
            max: TrackBreadth::Auto
        }]
    );
    assert_eq!(s.grid_auto_flow, GridAutoFlow::Row);
    assert!(one("grid-auto-rows: 1px").grid_auto_columns.is_empty());
    assert_eq!(
        one("grid-auto-flow: column").grid_auto_flow,
        GridAutoFlow::Column
    );
    assert_eq!(
        one("grid-auto-flow: dense").grid_auto_flow,
        GridAutoFlow::RowDense
    );
    assert_eq!(
        one("grid-auto-flow: row dense").grid_auto_flow,
        GridAutoFlow::RowDense
    );
    assert_eq!(
        one("grid-auto-flow: dense column").grid_auto_flow,
        GridAutoFlow::ColumnDense
    );
    assert_eq!(
        one("grid-auto-flow: COLUMN DENSE").grid_auto_flow,
        GridAutoFlow::ColumnDense
    );
    // Duplicates, extra keywords and unknown ones make the declaration invalid.
    let (mut d, _, _, body) = skeleton("");
    let n = el(&mut d, body, "div", &[]);
    for bad in [
        "row column",
        "dense dense",
        "row row",
        "column column dense",
        "row dense column",
        "sparse",
        "auto",
        "",
    ] {
        let sheet = author(&format!("div {{ grid-auto-flow: {bad} }}"));
        assert_eq!(sheet.diagnostics().len(), 1, "{bad}");
        assert_eq!(
            compute_styles(&d, &[&sheet]).get(n).unwrap().grid_auto_flow,
            GridAutoFlow::Row
        );
    }
}

#[test]
fn grid_lines_parse() {
    let s = one("grid-column: 2 / span 3; grid-row: -1");
    assert_eq!(
        s.grid_column,
        GridPlacement {
            start: GridLine::Line(2),
            end: GridLine::Span(3)
        }
    );
    assert_eq!(
        s.grid_row,
        GridPlacement {
            start: GridLine::Line(-1),
            end: GridLine::Auto
        }
    );
    let s = one(
        "grid-column-start: span 2; grid-column-end: 5 span; grid-row-start: auto; grid-row-end: -3",
    );
    assert_eq!(s.grid_column.start, GridLine::Span(2));
    assert_eq!(s.grid_column.end, GridLine::Span(5));
    assert_eq!(s.grid_row.start, GridLine::Auto);
    assert_eq!(s.grid_row.end, GridLine::Line(-3));
    // No whitespace around the slash works too.
    assert_eq!(one("grid-column: 1/3").grid_column.end, GridLine::Line(3));
    // Hostile numbers are clamped.
    let s = one("grid-column: 99999999999 / -99999999999; grid-row: span 99999999");
    assert_eq!(s.grid_column.start, GridLine::Line(MAX_GRID_LINE));
    assert_eq!(s.grid_column.end, GridLine::Line(-MAX_GRID_LINE));
    assert_eq!(s.grid_row.start, GridLine::Span(MAX_GRID_SPAN));
    for bad in [
        "0",
        "span",
        "span 0",
        "span -1",
        "1.5",
        "span span",
        "span 2 foo bar",
        "1 2 foo",
        "foo bar",
        "foo 0",
        "span foo 0",
        "span foo -2",
        "auto foo",
        "1 / 2 / 3",
        "1 /",
        "/ 2",
        "span 2 span",
        "2 3",
    ] {
        let s = one(&format!("grid-column: {bad}"));
        assert_eq!(
            s.grid_column,
            GridPlacement::default(),
            "{bad} was accepted"
        );
    }
}

#[test]
fn justify_items_and_self() {
    use AlignItems::*;
    let s = one("justify-items: center; justify-self: end");
    assert_eq!((s.justify_items, s.justify_self), (Center, Some(End)));
    let s = one("justify-items: normal; justify-self: auto");
    assert_eq!((s.justify_items, s.justify_self), (Stretch, None));
    for bad in [
        "baseline",
        "first baseline",
        "legacy",
        "left",
        "self-start",
        "foo",
    ] {
        let s = one(&format!("justify-items: {bad}; justify-self: {bad}"));
        assert_eq!((s.justify_items, s.justify_self), (Stretch, None), "{bad}");
    }
}

#[test]
fn grid_properties_inherit_only_when_asked() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[]);
    let inner = el(&mut d, outer, "div", &[]);
    let sheet = author(
        "div { grid-template-columns: 5px 6px; grid-column: 2 / 4 }\
         div div { grid-template-columns: inherit; grid-column: inherit }",
    );
    let st = compute_styles(&d, &[&sheet]);
    let (o, i) = (st.get(outer).unwrap(), st.get(inner).unwrap());
    assert_eq!(i.grid_template_columns, vec![fixed(5.0), fixed(6.0)]);
    assert_eq!(i.grid_column, o.grid_column);
    let sheet = author("div { grid-template-columns: 5px; justify-items: end }");
    let st = compute_styles(&d, &[&sheet]);
    assert_eq!(st.get(inner).unwrap().grid_template_columns.len(), 1);
    let sheet = author("body > div { grid-template-columns: 5px }");
    let st = compute_styles(&d, &[&sheet]);
    assert!(st.get(inner).unwrap().grid_template_columns.is_empty());
}

#[test]
fn grid_values_with_var_are_resolved_at_computed_time() {
    let s =
        one("--cols: 10px 1fr; grid-template-columns: var(--cols); --l: 3; grid-column: var(--l)");
    assert_eq!(s.grid_template_columns, vec![fixed(10.0), fr(1.0)]);
    assert_eq!(s.grid_column.start, GridLine::Line(3));
}

#[test]
fn inline_grid_is_blockified_when_out_of_flow() {
    let s = one("display: inline-grid; position: absolute");
    assert_eq!(s.display, Display::Grid);
}

// ---------- mix-blend-mode and isolation ----------

#[test]
fn mix_blend_mode_keywords_parse_and_invalid_values_are_rejected() {
    use lode_css::BlendMode as B;
    for (kw, want) in [
        ("normal", B::Normal),
        ("multiply", B::Multiply),
        ("screen", B::Screen),
        ("overlay", B::Overlay),
        ("darken", B::Darken),
        ("lighten", B::Lighten),
        ("color-dodge", B::ColorDodge),
        ("color-burn", B::ColorBurn),
        ("hard-light", B::HardLight),
        ("soft-light", B::SoftLight),
        ("difference", B::Difference),
        ("exclusion", B::Exclusion),
        ("hue", B::Hue),
        ("saturation", B::Saturation),
        ("color", B::Color),
        ("luminosity", B::Luminosity),
        ("MULTIPLY", B::Multiply),
    ] {
        assert_eq!(
            one(&format!("mix-blend-mode: {kw}")).mix_blend_mode,
            want,
            "{kw}"
        );
    }
    // Invalid declarations are dropped: the earlier one stays.
    for bad in [
        "plus-lighter",
        "plus-darker",
        "bogus",
        "multiply screen",
        "multiply,screen",
        "1",
        "",
        "auto",
    ] {
        let decl = format!("mix-blend-mode: screen; mix-blend-mode: {bad}");
        assert_eq!(one(&decl).mix_blend_mode, B::Screen, "{bad}");
    }
}

#[test]
fn isolation_keywords_parse_and_invalid_values_are_rejected() {
    assert!(!one("color: red").isolate);
    assert!(one("isolation: isolate").isolate);
    assert!(one("isolation: ISOLATE").isolate);
    assert!(!one("isolation: isolate; isolation: auto").isolate);
    for bad in ["none", "isolate auto", "1", "", "isolated"] {
        assert!(
            one(&format!("isolation: isolate; isolation: {bad}")).isolate,
            "{bad}"
        );
    }
}

#[test]
fn blend_mode_and_isolation_are_not_inherited() {
    use lode_css::BlendMode as B;
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "mix-blend-mode: multiply; isolation: isolate")],
    );
    let inner = el(&mut d, outer, "div", &[]);
    let inh = el(
        &mut d,
        outer,
        "div",
        &[("style", "mix-blend-mode: inherit; isolation: inherit")],
    );
    let st = styled_only_style(&d);
    assert_eq!(st.get(outer).unwrap().mix_blend_mode, B::Multiply);
    assert!(st.get(outer).unwrap().isolate);
    assert_eq!(st.get(inner).unwrap().mix_blend_mode, B::Normal);
    assert!(!st.get(inner).unwrap().isolate);
    assert_eq!(st.get(inh).unwrap().mix_blend_mode, B::Multiply);
    assert!(st.get(inh).unwrap().isolate);
}

#[test]
fn blend_properties_are_true_in_supports_except_plus_lighter() {
    let v = vp(800.0, 600.0);
    let red = |q: &str| {
        p_color(
            &format!("p {{ color: blue }} @supports {q} {{ p {{ color: red }} }}"),
            v,
        ) == RED
    };
    assert!(red("(mix-blend-mode: multiply)"));
    assert!(red("(mix-blend-mode: normal)"));
    assert!(red("(isolation: isolate)"));
    assert!(red("(isolation: auto)"));
    assert!(!red("(mix-blend-mode: plus-lighter)"));
    assert!(!red("(isolation: nope)"));
}

// ---------- aspect-ratio ----------

#[test]
fn aspect_ratio_parses_auto_and_ratios_in_either_order() {
    let ar = |v: &str| one(&format!("aspect-ratio: {v}")).aspect_ratio;
    assert_eq!(ar("auto"), None);
    assert_eq!(ar("2"), Some(2.0));
    assert_eq!(ar("1.5"), Some(1.5));
    assert_eq!(ar("2/1"), Some(2.0));
    assert_eq!(ar("16 / 9"), Some((16.0f64 / 9.0) as f32));
    assert_eq!(ar("4/3"), Some((4.0f64 / 3.0) as f32));
    assert_eq!(ar("auto 4/3"), Some((4.0f64 / 3.0) as f32));
    assert_eq!(ar("4 / 3 auto"), Some((4.0f64 / 3.0) as f32));
    assert_eq!(ar("AUTO 2"), Some(2.0));
    assert_eq!(ar("0 / 0"), None, "degenerate: auto");
    assert_eq!(ar("0/0 auto"), None);
}

#[test]
fn aspect_ratio_rejects_invalid_values() {
    // An invalid declaration is dropped, so the earlier valid one stays.
    let ar = |v: &str| one(&format!("aspect-ratio: 3; aspect-ratio: {v}")).aspect_ratio;
    for bad in [
        "-1",
        "1 / -2",
        "0",
        "0 / 1",
        "1 / 0",
        "1px",
        "50%",
        "1 / 2 / 3",
        "/ 2",
        "2 /",
        "auto auto",
        "auto 2 auto",
        "none",
        "calc(1 + 1)",
        "1 2",
        "auto /",
    ] {
        assert_eq!(ar(bad), Some(3.0), "{bad}");
    }
}

#[test]
fn aspect_ratio_clamps_hostile_values_and_is_not_inherited() {
    let ar = |v: &str| one(&format!("aspect-ratio: {v}")).aspect_ratio;
    assert_eq!(ar("1e30 / 1e-30"), Some(lode_css::MAX_ASPECT_RATIO));
    assert_eq!(ar("1e-30 / 1e30"), Some(lode_css::MIN_ASPECT_RATIO));
    assert_eq!(ar("1e300"), Some(lode_css::MAX_ASPECT_RATIO));
    let (mut d, _, _, body) =
        skeleton("div { aspect-ratio: 2 } p { aspect-ratio: inherit } q { aspect-ratio: unset }");
    let div = el(&mut d, body, "div", &[]);
    let span = el(&mut d, div, "span", &[]);
    let p = el(&mut d, div, "p", &[]);
    let q = el(&mut d, div, "q", &[]);
    let st = styled(&d);
    assert_eq!(st.get(span).unwrap().aspect_ratio, None, "not inherited");
    assert_eq!(
        st.get(p).unwrap().aspect_ratio,
        Some(2.0),
        "inherit keyword"
    );
    assert_eq!(st.get(q).unwrap().aspect_ratio, None, "unset");
}

// ---------- width keywords: min-content, max-content, fit-content ----------

#[test]
fn size_keywords_parse_on_width_min_width_and_max_width() {
    let k = |p: &str, v: &str| {
        let s = one(&format!("{p}: {v}"));
        match p {
            "width" => (s.width, s.size_keywords.width),
            "min-width" => (s.min_width, s.size_keywords.min_width),
            _ => (s.max_width, s.size_keywords.max_width),
        }
    };
    for p in ["width", "min-width", "max-width"] {
        assert_eq!(
            k(p, "min-content"),
            (LengthPercentageAuto::Auto, SizeKeyword::MinContent)
        );
        assert_eq!(
            k(p, "MAX-Content"),
            (LengthPercentageAuto::Auto, SizeKeyword::MaxContent)
        );
        assert_eq!(
            k(p, "fit-content"),
            (LengthPercentageAuto::Auto, SizeKeyword::FitContent)
        );
        assert_eq!(
            k(p, "fit-content(100px)"),
            (
                LengthPercentageAuto::Auto,
                SizeKeyword::FitContentLp(LengthPercentage::Px(100.0))
            )
        );
        assert_eq!(
            k(p, "FIT-CONTENT( 25% )"),
            (
                LengthPercentageAuto::Auto,
                SizeKeyword::FitContentLp(LengthPercentage::Percent(25.0))
            )
        );
    }
    // A later length replaces the keyword.
    let s = one("width: min-content; width: 10px");
    assert_eq!(s.width, LengthPercentageAuto::Px(10.0));
    assert_eq!(s.size_keywords.width, SizeKeyword::None);
    assert!(!s.size_keywords.any());
}

#[test]
fn size_keywords_reject_invalid_input() {
    let w = |v: &str| one(&format!("width: 7px; width: {v}")).width;
    for bad in [
        "fit-content()",
        "fit-content(auto)",
        "fit-content(min-content)",
        "fit-content(-5px)",
        "fit-content(1px 2px)",
        "fit-content(1px",
        "fit-content(1px, 2px)",
        "fit-content 10px",
        "min-content 10px",
        "-webkit-fit-content",
        "-moz-min-content",
        "-webkit-max-content",
        "stretch",
        "min-content()",
    ] {
        assert_eq!(w(bad), LengthPercentageAuto::Px(7.0), "{bad}");
    }
    // `none` stays max-width only, `auto` is not a max-width.
    let mw = |v: &str| one(&format!("max-width: 7px; max-width: {v}")).max_width;
    assert_eq!(mw("none"), LengthPercentageAuto::Auto);
    assert_eq!(mw("auto"), LengthPercentageAuto::Px(7.0));
    assert_eq!(mw("fit-content(auto)"), LengthPercentageAuto::Px(7.0));
}

#[test]
fn size_keywords_compute_as_auto_on_the_block_axis() {
    let s = one("height: 5px; min-height: 5px; max-height: 5px;\
         height: min-content; min-height: max-content; max-height: fit-content(10px)");
    assert_eq!(s.height, LengthPercentageAuto::Auto);
    assert_eq!(s.min_height, LengthPercentageAuto::Auto);
    assert_eq!(s.max_height, LengthPercentageAuto::Auto);
    assert!(!s.size_keywords.any(), "nothing is stored for heights");
    assert_eq!(
        one("height: fit-content").height,
        LengthPercentageAuto::Auto
    );
    // Invalid keyword forms are still invalid on heights.
    assert_eq!(
        one("height: 3px; height: fit-content(auto)").height,
        LengthPercentageAuto::Px(3.0)
    );
}

#[test]
fn size_keywords_inherit_only_with_the_inherit_keyword() {
    let (mut d, _, _, body) = skeleton(
        "div { width: max-content; min-width: min-content } p { width: inherit; min-width: unset }",
    );
    let div = el(&mut d, body, "div", &[]);
    let p = el(&mut d, div, "p", &[]);
    let span = el(&mut d, div, "span", &[]);
    let st = styled(&d);
    assert_eq!(
        st.get(p).unwrap().size_keywords.width,
        SizeKeyword::MaxContent
    );
    assert_eq!(
        st.get(p).unwrap().size_keywords.min_width,
        SizeKeyword::None
    );
    assert!(!st.get(span).unwrap().size_keywords.any());
}

#[test]
fn size_keywords_resolve_fit_content_lengths_and_calc() {
    let s = one("font-size: 10px; width: fit-content(2em)");
    assert_eq!(
        s.size_keywords.width,
        SizeKeyword::FitContentLp(LengthPercentage::Px(20.0))
    );
    let s = one("width: fit-content(calc(10px + 5%))");
    assert!(matches!(
        s.size_keywords.width,
        SizeKeyword::FitContentLp(LengthPercentage::Calc(_))
    ));
}

// ---------- clip-path ----------

fn clip(decl: &str) -> Option<ClipPath> {
    one(&format!("clip-path: {decl}"))
        .clip_path
        .map(|c| (*c).clone())
}

#[test]
fn clip_path_initial_none_and_not_inherited() {
    assert_eq!(one("color: red").clip_path, None);
    assert_eq!(clip("none"), None);
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "clip-path: circle(5px)")]);
    let inner = el(&mut d, outer, "div", &[]);
    let inh = el(&mut d, outer, "div", &[("style", "clip-path: inherit")]);
    let st = styled_only_style(&d);
    assert!(st.get(outer).unwrap().clip_path.is_some());
    assert_eq!(st.get(inner).unwrap().clip_path, None);
    assert_eq!(
        st.get(inh).unwrap().clip_path,
        st.get(outer).unwrap().clip_path
    );
}

#[test]
fn clip_path_computes_shapes_and_boxes() {
    let c = clip("inset(1em 10% round 2px) content-box").unwrap();
    assert_eq!(c.geometry_box, GeometryBox::ContentBox);
    let Some(BasicShape::Inset {
        top, right, radius, ..
    }) = c.shape
    else {
        panic!("not an inset");
    };
    assert_eq!(top, LengthPercentage::Px(16.0));
    assert_eq!(right, LengthPercentage::Percent(10.0));
    assert_eq!(radius.top_left.horizontal, LengthPercentage::Px(2.0));
    let c = clip("margin-box").unwrap();
    assert_eq!((c.shape, c.geometry_box), (None, GeometryBox::MarginBox));
    let c = clip("circle(farthest-side at 10px 20%)").unwrap();
    assert_eq!(c.geometry_box, GeometryBox::BorderBox);
    assert_eq!(
        c.shape,
        Some(BasicShape::Circle {
            radius: ShapeRadius::FarthestSide,
            x: LengthPercentage::Px(10.0),
            y: LengthPercentage::Percent(20.0),
        })
    );
    let Some(BasicShape::Polygon { evenodd, points }) =
        clip("polygon(evenodd, 0 0, 1em 0, 50% 100%)")
            .unwrap()
            .shape
    else {
        panic!("not a polygon");
    };
    assert!(evenodd);
    assert_eq!(points.len(), 3);
    assert_eq!(points[1].0, LengthPercentage::Px(16.0));
}

#[test]
fn clip_path_invalid_declarations_are_dropped() {
    let (mut d, _, _, body) = skeleton("");
    let a = el(
        &mut d,
        body,
        "div",
        &[("style", "clip-path: circle(5px); clip-path: url(#x)")],
    );
    let b = el(
        &mut d,
        body,
        "div",
        &[("style", "clip-path: circle(5px); clip-path: fill-box")],
    );
    let st = styled_only_style(&d);
    assert!(st.get(a).unwrap().clip_path.is_some());
    assert!(st.get(b).unwrap().clip_path.is_some());
}

#[test]
fn clip_path_is_reported_by_supports() {
    let v = vp(800.0, 600.0);
    let red = |q: &str| {
        p_color(
            &format!("p {{ color: blue }} @supports {q} {{ p {{ color: red }} }}"),
            v,
        ) == RED
    };
    for f in [
        "none",
        "inset(5px)",
        "inset(5px round 3px)",
        "circle(50%)",
        "ellipse(10px 20px at 5px 5px)",
        "polygon(0 0, 10px 0, 5px 10px)",
        "border-box",
        "circle(5px) content-box",
    ] {
        assert!(red(&format!("(clip-path: {f})")), "{f}");
    }
    for f in [
        "url(#a)",
        "path('M0 0')",
        "fill-box",
        "view-box",
        "polygon()",
    ] {
        assert!(!red(&format!("(clip-path: {f})")), "{f}");
    }
}

// ------------------------------------------------------------------------------- grid, part 2

fn ident(n: &str) -> GridLine {
    GridLine::Ident(std::sync::Arc::from(n))
}

#[test]
fn auto_repeat_parses_with_fixed_tracks_and_names() {
    let s = one("grid-template-columns: 50px repeat(auto-fill, 100px 20%) 1em; display: grid");
    assert_eq!(s.grid_template_columns, vec![fixed(50.0), fixed(16.0)]);
    let r = s.grid_columns_extra.unwrap().repeat.clone().unwrap();
    assert!(!r.fit);
    assert_eq!(r.at, 1);
    assert_eq!(r.tracks.len(), 2);
    assert_eq!(r.tracks[0], fixed(100.0));
    let s = one("grid-template-columns: repeat(AUTO-FIT, minmax(100px, 1fr))");
    let r = s.grid_columns_extra.unwrap().repeat.clone().unwrap();
    assert!(r.fit);
    assert_eq!(r.at, 0);
    assert_eq!(
        r.tracks,
        vec![TrackSize {
            min: len(100.0),
            max: TrackBreadth::Fr(1.0)
        }]
    );
    assert!(s.grid_template_columns.is_empty());
    // Rows too, and a plain template has no extra data.
    assert!(
        one("grid-template-rows: repeat(auto-fill, 10px)")
            .grid_rows_extra
            .is_some()
    );
    assert!(
        one("grid-template-columns: 1px 2px")
            .grid_columns_extra
            .is_none()
    );
    // `minmax(auto, 10px)` is a fixed size.
    let s = one("grid-template-columns: repeat(auto-fill, minmax(auto, 10px))");
    assert!(s.grid_columns_extra.is_some());
}

#[test]
fn line_names_parse_in_track_lists() {
    let s = one(
        "grid-template-columns: [a b] 10px [c] 20px [d]; grid-template-rows: repeat(2, [x] 5px [y])",
    );
    let e = s.grid_columns_extra.unwrap();
    let names: Vec<(usize, &str)> = e.names.iter().map(|(l, n, _)| (*l, &**n)).collect();
    assert_eq!(names, vec![(0, "a"), (0, "b"), (1, "c"), (2, "d")]);
    assert_eq!(s.grid_template_columns.len(), 2);
    let e = s.grid_rows_extra.unwrap();
    let names: Vec<(usize, &str)> = e.names.iter().map(|(l, n, _)| (*l, &**n)).collect();
    // Lines: x y  x y (one for each repetition start / end).
    assert_eq!(names, vec![(0, "x"), (1, "y"), (1, "x"), (2, "y")]);
    // Names are case-sensitive and inside an auto repeat they stay with it.
    let s = one("grid-template-columns: [A] 10px repeat(auto-fill, [a] 10px [b]) [z]");
    let e = s.grid_columns_extra.unwrap();
    assert_eq!(&*e.names[0].1, "A");
    assert_eq!(e.names[1], (1, "z".into(), true));
    let r = e.repeat.as_ref().unwrap();
    assert_eq!(r.names, vec![(0, "a".into()), (1, "b".into())]);
}

#[test]
fn line_name_count_is_capped() {
    let names = "[a] 1px ".repeat(3000);
    let s = one(&format!("grid-template-columns: {names}"));
    assert_eq!(s.grid_template_columns.len(), MAX_GRID_TEMPLATE_TRACKS);
    assert!(s.grid_columns_extra.unwrap().names.len() <= MAX_GRID_LINE_NAMES);
}

#[test]
fn grid_template_areas_parse() {
    let s = one("grid-template-areas: 'head head' 'nav main' '. foot'; display: grid");
    let a = s.grid_template_areas.unwrap();
    assert_eq!((a.rows, a.cols), (3, 2));
    let get = |n: &str| a.areas.iter().find(|x| &*x.name == n).unwrap().clone();
    let h = get("head");
    assert_eq!(
        (h.row_start, h.row_end, h.col_start, h.col_end),
        (0, 1, 0, 2)
    );
    let f = get("foot");
    assert_eq!(
        (f.row_start, f.row_end, f.col_start, f.col_end),
        (2, 3, 1, 2)
    );
    assert_eq!(a.areas.len(), 4);
    // Several dots are one empty cell, strings may have any spacing, multi-row areas work.
    let s = one("grid-template-areas: \"a  ... b\" \"a . b\"");
    let a = s.grid_template_areas.unwrap();
    assert_eq!((a.rows, a.cols), (2, 3));
    assert_eq!(a.areas[0].row_end, 2);
    // Case matters.
    let s = one("grid-template-areas: 'a A'");
    assert_eq!(s.grid_template_areas.unwrap().areas.len(), 2);
    // `none` leaves none; later declarations win.
    assert!(
        one("grid-template-areas: none")
            .grid_template_areas
            .is_none()
    );
    assert!(
        one("grid-template-areas: 'a'; grid-template-areas: none")
            .grid_template_areas
            .is_none()
    );
}

#[test]
fn invalid_grid_template_areas_are_dropped() {
    for bad in [
        // Not a rectangle: L shape, split name, hole.
        "'a a' 'a b'",
        "'a b a'",
        "'a b' 'b b'",
        "'a . a'",
        // Unequal row lengths, empty rows, no strings, other tokens.
        "'a a' 'b'",
        "'a' 'b b'",
        "''",
        "'  '",
        "'a' ''",
        "",
        "a",
        "'a' b",
        "'a', 'b'",
        "none 'a'",
        "'a' none",
        // Characters that are neither name characters nor dots.
        "'a, b'",
        "'a/b'",
        "'a (b)'",
        "'a #'",
    ] {
        let s = one(&format!("grid-template-areas: {bad}"));
        assert!(s.grid_template_areas.is_none(), "{bad} was accepted");
    }
    // Too many rows or columns (more than the track cap) and too many names.
    let rows = "'a' ".repeat(MAX_GRID_TEMPLATE_TRACKS + 1);
    assert!(
        one(&format!("grid-template-areas: {rows}"))
            .grid_template_areas
            .is_none()
    );
    let rows = "'a' ".repeat(MAX_GRID_TEMPLATE_TRACKS);
    assert!(
        one(&format!("grid-template-areas: {rows}"))
            .grid_template_areas
            .is_some()
    );
    let cols = format!("'{}'", "a ".repeat(MAX_GRID_TEMPLATE_TRACKS + 1));
    assert!(
        one(&format!("grid-template-areas: {cols}"))
            .grid_template_areas
            .is_none()
    );
    let names: String = (0..=MAX_GRID_AREAS).map(|i| format!("n{i} ")).collect();
    assert!(
        one(&format!("grid-template-areas: '{names}'"))
            .grid_template_areas
            .is_none()
    );
    let names: String = (0..MAX_GRID_AREAS).map(|i| format!("n{i} ")).collect();
    assert!(
        one(&format!("grid-template-areas: '{names}'"))
            .grid_template_areas
            .is_some()
    );
}

#[test]
fn grid_area_and_named_placements_parse() {
    let s = one("grid-area: main");
    assert_eq!(s.grid_row.start, ident("main"));
    assert_eq!(s.grid_column.start, ident("main"));
    assert_eq!(s.grid_row.end, ident("main"));
    assert_eq!(s.grid_column.end, ident("main"));
    // Omitted sides copy a custom ident, else they are `auto`.
    let s = one("grid-area: 2 / 3");
    assert_eq!(s.grid_row.start, GridLine::Line(2));
    assert_eq!(s.grid_column.start, GridLine::Line(3));
    assert_eq!(s.grid_row.end, GridLine::Auto);
    assert_eq!(s.grid_column.end, GridLine::Auto);
    let s = one("grid-area: a / b / c");
    assert_eq!(s.grid_row.start, ident("a"));
    assert_eq!(s.grid_column.start, ident("b"));
    assert_eq!(s.grid_row.end, ident("c"));
    assert_eq!(s.grid_column.end, ident("b"));
    let s = one("grid-area: 1 / 2 / span 3 / -1");
    assert_eq!(s.grid_row.start, GridLine::Line(1));
    assert_eq!(s.grid_column.start, GridLine::Line(2));
    assert_eq!(s.grid_row.end, GridLine::Span(3));
    assert_eq!(s.grid_column.end, GridLine::Line(-1));
    let s = one("grid-row: foo; grid-column: bar / span baz");
    assert_eq!(s.grid_row.end, ident("foo"));
    assert_eq!(s.grid_column.start, ident("bar"));
    assert_eq!(
        s.grid_column.end,
        GridLine::SpanNamed {
            name: "baz".into(),
            n: 1
        }
    );
    let s = one("grid-column: 2 foo / foo 3; grid-row: span 2 bar / span baz 4");
    assert_eq!(
        s.grid_column.start,
        GridLine::Named {
            name: "foo".into(),
            n: 2
        }
    );
    assert_eq!(
        s.grid_column.end,
        GridLine::Named {
            name: "foo".into(),
            n: 3
        }
    );
    assert_eq!(
        s.grid_row.start,
        GridLine::SpanNamed {
            name: "bar".into(),
            n: 2
        }
    );
    assert_eq!(
        s.grid_row.end,
        GridLine::SpanNamed {
            name: "baz".into(),
            n: 4
        }
    );
    // Names are case-sensitive; `grid-row: 3` leaves the end `auto` (not an ident).
    assert_eq!(one("grid-row: Foo").grid_row.start, ident("Foo"));
    assert_eq!(one("grid-row: 3").grid_row.end, GridLine::Auto);
}

#[test]
fn invalid_grid_area_declarations_are_dropped() {
    for bad in [
        "grid-area: ",
        "grid-area: a / b / c / d / e",
        "grid-area: a //",
        "grid-area: a / / b",
        "grid-area: span",
        "grid-area: 0",
        "grid-area: auto auto",
        "grid-area: span 0 foo",
        "grid-area: span span foo",
        "grid-area: 1 2",
        "grid-area: foo bar",
        "grid-row: span foo foo",
        "grid-row: foo / span",
        "grid-column-start: a / b",
        "grid-column-end: 1 / 2",
    ] {
        let s = one(&format!("{bad}; display: grid"));
        assert_eq!(s.grid_row, GridPlacement::default(), "{bad}");
        assert_eq!(s.grid_column, GridPlacement::default(), "{bad}");
    }
    // `span` and `auto` are not names (`grid-area: auto` is auto).
    assert_eq!(one("grid-area: auto").grid_row.start, GridLine::Auto);
    assert_eq!(one("grid-row: SPAN").grid_row, GridPlacement::default());
}

#[test]
fn justify_content_for_grids_parses() {
    use JustifyContent::*;
    for (v, want) in [
        ("normal", Normal),
        ("stretch", Stretch),
        ("flex-start", FlexStart),
        ("start", Start),
        ("end", End),
        ("center", Center),
        ("space-between", SpaceBetween),
        ("space-around", SpaceAround),
        ("space-evenly", SpaceEvenly),
    ] {
        assert_eq!(
            one(&format!("justify-content: {v}")).justify_content,
            want,
            "{v}"
        );
    }
    assert_eq!(
        one("justify-content: left").justify_content,
        JustifyContent::Normal
    );
}

// ---------- text-decoration-style / -thickness ----------

#[test]
fn decoration_style_and_thickness_parse_and_compute() {
    use TextDecorationStyle as S;
    use TextDecorationThickness as T;
    let d = one("text-decoration-line: underline");
    assert_eq!(d.text_decoration_style, S::Solid);
    assert_eq!(d.text_decoration_thickness, T::Auto);
    for (v, s) in [
        ("solid", S::Solid),
        ("double", S::Double),
        ("dotted", S::Dotted),
        ("dashed", S::Dashed),
        ("WAVY", S::Wavy),
    ] {
        assert_eq!(
            one(&format!("text-decoration-style: {v}")).text_decoration_style,
            s
        );
    }
    let cases = [
        ("auto", T::Auto),
        ("from-font", T::FromFont),
        ("3px", T::Px(3.0)),
        ("0", T::Px(0.0)),
        ("0.25em", T::Px(4.0)),
        ("50%", T::Em(0.5)),
        ("calc(1px + 2px)", T::Px(3.0)),
    ];
    for (v, t) in cases {
        assert_eq!(
            one(&format!("text-decoration-thickness: {v}")).text_decoration_thickness,
            t,
            "{v}"
        );
    }
}

#[test]
fn invalid_decoration_style_and_thickness_drop_the_declaration() {
    for v in ["squiggly", "solid double", "1px", "", "wavy dotted"] {
        let s = one(&format!(
            "text-decoration-style: dashed; text-decoration-style: {v}"
        ));
        assert_eq!(
            s.text_decoration_style,
            TextDecorationStyle::Dashed,
            "{v:?}"
        );
    }
    for v in [
        "-1px",
        "-5%",
        "wide",
        "2",
        "1px 2px",
        "auto auto",
        "calc(1px + 1)",
    ] {
        let s = one(&format!(
            "text-decoration-thickness: 2px; text-decoration-thickness: {v}"
        ));
        assert_eq!(
            s.text_decoration_thickness,
            TextDecorationThickness::Px(2.0),
            "{v:?}"
        );
    }
}

#[test]
fn text_decoration_shorthand_takes_style_and_thickness() {
    use TextDecorationStyle as S;
    use TextDecorationThickness as T;
    let s = one("text-decoration: underline wavy red 3px");
    assert!(s.text_decoration_line.underline);
    assert_eq!(s.text_decoration_style, S::Wavy);
    assert_eq!(s.text_decoration_thickness, T::Px(3.0));
    let s = one("text-decoration: dotted line-through from-font");
    assert_eq!(s.text_decoration_style, S::Dotted);
    assert_eq!(s.text_decoration_thickness, T::FromFont);
    let s = one("text-decoration: 20% dotted line-through");
    assert_eq!(s.text_decoration_thickness, T::Em(0.2));
    // The shorthand resets what it omits.
    let s = one(
        "text-decoration-style: double; text-decoration-thickness: 4px; \
         text-decoration: underline",
    );
    assert_eq!(s.text_decoration_style, S::Solid);
    assert_eq!(s.text_decoration_thickness, T::Auto);
    // Invalid: duplicate style, negative thickness, two thicknesses, unknown keyword.
    for v in [
        "underline dotted dashed",
        "underline -2px",
        "underline 1px 2px",
        "underline squiggly",
        "underline auto from-font",
    ] {
        let s = one(&format!("text-decoration: overline; text-decoration: {v}"));
        assert!(
            s.text_decoration_line.overline && !s.text_decoration_line.underline,
            "{v}"
        );
    }
}

#[test]
fn decoration_style_is_not_inherited_but_decorations_keep_theirs() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "text-decoration: underline wavy 4px")],
    );
    let inner = el(
        &mut d,
        outer,
        "span",
        &[("style", "text-decoration: overline double")],
    );
    let st = styled_only_style(&d);
    assert_eq!(
        st.get(inner).unwrap().text_decoration_style,
        TextDecorationStyle::Double
    );
    // Both decorations propagate to the inner text and keep their own style and thickness.
    let ds = &st.get(inner).unwrap().text_decorations;
    assert_eq!(ds.len(), 2, "{ds:?}");
    assert_eq!(ds[0].style, TextDecorationStyle::Wavy);
    assert_eq!(ds[0].thickness, TextDecorationThickness::Px(4.0));
    assert_eq!(ds[1].style, TextDecorationStyle::Double);
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "text-decoration-style: wavy")],
    );
    let inner = el(&mut d, outer, "span", &[]);
    let st = styled_only_style(&d);
    assert_eq!(
        st.get(inner).unwrap().text_decoration_style,
        TextDecorationStyle::Solid
    );
}

// ---------- text-underline-offset / -position ----------

#[test]
fn underline_offset_parses_and_computes() {
    use TextUnderlineOffset as O;
    assert_eq!(one("color: red").text_underline_offset, O::Auto);
    let cases = [
        ("auto", O::Auto),
        ("4px", O::Px(4.0)),
        ("-3px", O::Px(-3.0)),
        ("0", O::Px(0.0)),
        ("0.5em", O::Px(8.0)),
        ("25%", O::Em(0.25)),
        ("-50%", O::Em(-0.5)),
        ("calc(1px + 2px)", O::Px(3.0)),
        ("calc(2px - 5px)", O::Px(-3.0)),
    ];
    for (v, o) in cases {
        assert_eq!(
            one(&format!("text-underline-offset: {v}")).text_underline_offset,
            o,
            "{v}"
        );
    }
    // Hostile values are clamped to a finite range.
    for v in ["1e30px", "-1e30px", "1e30%"] {
        match one(&format!("text-underline-offset: {v}")).text_underline_offset {
            O::Px(p) | O::Em(p) => assert!(p.is_finite(), "{v}"),
            O::Auto => panic!("{v}"),
        }
    }
}

#[test]
fn invalid_underline_offset_and_position_drop_the_declaration() {
    for v in [
        "",
        "10",
        "10deg",
        "from-font",
        "under",
        "1px 2px",
        "none",
        "px",
    ] {
        let s = one(&format!(
            "text-underline-offset: 7px; text-underline-offset: {v}"
        ));
        assert_eq!(
            s.text_underline_offset,
            TextUnderlineOffset::Px(7.0),
            "{v:?}"
        );
    }
    for v in [
        "",
        "from-font",
        "left",
        "under left",
        "right",
        "below",
        "1px",
        "auto auto",
    ] {
        let s = one(&format!(
            "text-underline-position: under; text-underline-position: {v}"
        ));
        assert_eq!(
            s.text_underline_position,
            TextUnderlinePosition::Under,
            "{v:?}"
        );
    }
    assert_eq!(
        one("text-underline-position: under; text-underline-position: auto")
            .text_underline_position,
        TextUnderlinePosition::Auto
    );
}

#[test]
fn underline_offset_and_position_inherit_and_travel_with_the_decoration() {
    let (mut d, _, _, body) = skeleton("");
    let p = el(
        &mut d,
        body,
        "p",
        &[(
            "style",
            "text-underline-offset: 5px; text-underline-position: under; text-decoration: underline",
        )],
    );
    let u = el(&mut d, p, "u", &[]);
    let s = styled_only_style(&d);
    let su = s.get(u).unwrap();
    assert_eq!(su.text_underline_offset, TextUnderlineOffset::Px(5.0));
    assert_eq!(su.text_underline_position, TextUnderlinePosition::Under);
    let dec = su.text_decorations[0];
    assert_eq!(dec.underline_offset, TextUnderlineOffset::Px(5.0));
    assert_eq!(dec.underline_position, TextUnderlinePosition::Under);
}

#[test]
fn decoration_offset_comes_from_the_decorating_element() {
    let (mut d, _, _, body) = skeleton("");
    let p = el(
        &mut d,
        body,
        "p",
        &[(
            "style",
            "text-decoration: underline; text-underline-offset: 5px",
        )],
    );
    let span = el(
        &mut d,
        p,
        "span",
        &[("style", "text-underline-offset: 9px")],
    );
    let s = styled_only_style(&d);
    let ss = s.get(span).unwrap();
    assert_eq!(ss.text_underline_offset, TextUnderlineOffset::Px(9.0));
    // The propagated underline keeps the offset of the element that declared it.
    assert_eq!(ss.text_decorations.len(), 1);
    assert_eq!(
        ss.text_decorations[0].underline_offset,
        TextUnderlineOffset::Px(5.0)
    );
}

// ---------- font-variant-caps / font-variant / font shorthand ----------

#[test]
fn font_variant_caps_values_and_inheritance() {
    assert_eq!(one("").font_variant_caps, FontVariantCaps::Normal);
    for (v, want) in [
        ("normal", FontVariantCaps::Normal),
        ("small-caps", FontVariantCaps::SmallCaps),
        ("ALL-SMALL-CAPS", FontVariantCaps::AllSmallCaps),
    ] {
        assert_eq!(
            one(&format!("font-variant-caps: {v}")).font_variant_caps,
            want,
            "{v}"
        );
        assert_eq!(one(&format!("font-variant: {v}")).font_variant_caps, want);
    }
    // Inherited, and `initial` resets it.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "font-variant: small-caps")],
    );
    let inner = el(&mut d, outer, "p", &[]);
    let reset = el(
        &mut d,
        outer,
        "p",
        &[("style", "font-variant-caps: initial")],
    );
    let st = styled_only_style(&d);
    assert_eq!(
        st.get(inner).unwrap().font_variant_caps,
        FontVariantCaps::SmallCaps
    );
    assert_eq!(
        st.get(reset).unwrap().font_variant_caps,
        FontVariantCaps::Normal
    );
}

#[test]
fn font_variant_caps_invalid_values_are_rejected() {
    for prop in ["font-variant-caps", "font-variant"] {
        for bad in [
            "petite-caps",
            "all-petite-caps",
            "unicase",
            "titling-caps",
            "none",
            "small-caps small-caps",
            "small-caps normal",
            "10px",
            "ligatures",
            "",
        ] {
            assert_eq!(
                one(&format!("{prop}: small-caps; {prop}: {bad}")).font_variant_caps,
                FontVariantCaps::SmallCaps,
                "{prop}: {bad}"
            );
        }
    }
}

#[test]
fn font_shorthand_sets_and_resets_small_caps() {
    let s = one("font: small-caps bold 16px serif");
    assert_eq!(s.font_variant_caps, FontVariantCaps::SmallCaps);
    assert_eq!(s.font_weight, 700);
    assert_eq!(s.font_size, 16.0);
    // Any order of the optional prefix.
    assert_eq!(
        one("font: italic small-caps 700 12px serif").font_variant_caps,
        FontVariantCaps::SmallCaps
    );
    // The shorthand resets font-variant-caps when it has no variant.
    assert_eq!(
        one("font-variant: small-caps; font: 16px serif").font_variant_caps,
        FontVariantCaps::Normal
    );
    assert_eq!(
        one("font-variant: all-small-caps; font: normal 16px serif").font_variant_caps,
        FontVariantCaps::Normal
    );
    // A later longhand wins over the shorthand.
    assert_eq!(
        one("font: 16px serif; font-variant-caps: small-caps").font_variant_caps,
        FontVariantCaps::SmallCaps
    );
    // `font-variant` does not touch the other font properties.
    let s = one("font: bold 20px serif; font-variant: small-caps");
    assert_eq!((s.font_weight, s.font_size), (700, 20.0));
    // The font shorthand only knows `normal` and `small-caps` for the variant slot: the invalid
    // declarations are dropped and the earlier value stays.
    assert_eq!(
        one("font-variant: small-caps; font: all-small-caps 16px serif").font_variant_caps,
        FontVariantCaps::SmallCaps
    );
    assert_eq!(
        one("font-variant: small-caps; font: normal 16px serif; font: small-caps small-caps 16px serif")
            .font_variant_caps,
        FontVariantCaps::Normal
    );
    // `font: inherit` takes the parent's value.
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", "font-variant: small-caps")],
    );
    let inner = el(&mut d, outer, "p", &[("style", "font: inherit")]);
    assert_eq!(
        styled_only_style(&d).get(inner).unwrap().font_variant_caps,
        FontVariantCaps::SmallCaps
    );
}

#[test]
fn modern_colour_functions_work_wherever_colours_do() {
    let lime = Color::rgb(0, 255, 0);
    assert_eq!(one("color: hwb(120 0% 0%)").color, lime);
    assert_eq!(
        one("background-color: hwb(120 0% 0%)").background_color,
        lime
    );
    assert_eq!(one("background: hwb(120 0% 0%)").background_color, lime);
    assert_eq!(
        one("border: 2px solid color-mix(in srgb, lime, lime)")
            .border_color
            .top,
        lime
    );
    assert_eq!(
        one("text-decoration-color: hwb(120 0% 0%)").text_decoration_color,
        lime
    );
    assert_eq!(
        one("box-shadow: 1px 1px hwb(120 0% 0%)").box_shadow[0].color,
        Some(lime)
    );
    assert_eq!(
        one("text-shadow: 1px 1px hwb(120 0% 0%)").text_shadow[0].color,
        Some(lime)
    );
    let g = gradients(
        "background-image: linear-gradient(hwb(120 0% 0%), color-mix(in srgb, red 50%, blue))",
    );
    assert_eq!(
        g[0].items.as_slice(),
        &[stop(lime, None), stop(Color::rgb(128, 0, 128), None)]
    );
    // An invalid colour drops the declaration.
    assert_eq!(
        one("color: lime; color: color-mix(in srgb, currentcolor, blue)").color,
        lime
    );
    assert_eq!(one("color: lime; color: lab(50%, 0, 0)").color, lime);
    assert_eq!(one("color: lime; color: color(srgb 1 0 0)").color, lime);
}

// ---------- mask-image and the mask properties ----------

const G1: &str = "linear-gradient(#000, transparent)";
const G2: &str = "radial-gradient(#fff, #000)";

#[test]
fn mask_longhands_parse_per_layer() {
    use lode_css::{MaskComposite as C, MaskMode as M};
    assert!(one("mask-image: none").mask.is_empty());
    assert!(one("").mask.is_empty());
    let s = one(&format!("mask-image: {G1}, none, {G2}"));
    assert_eq!(s.mask.len(), 3);
    assert!(s.mask[0].image.is_some() && s.mask[1].image.is_none() && s.mask[2].image.is_some());
    // The other lists default to the initial values.
    assert!(s.mask.iter().all(|l| l.mode == M::MatchSource
        && l.composite == C::Add
        && l.origin == BackgroundBox::BorderBox
        && l.clip == Some(BackgroundBox::BorderBox)));
    let s = one(&format!(
        "mask-image: {G1}, {G2}, {G1}; mask-mode: luminance, alpha; \
         mask-composite: subtract, intersect, exclude; mask-clip: content-box, no-clip; \
         mask-origin: padding-box; mask-repeat: no-repeat, repeat-x; mask-size: 10px 20%, cover; \
         mask-position: right 5px top 10px, center"
    ));
    let modes: Vec<_> = s.mask.iter().map(|l| l.mode).collect();
    assert_eq!(modes, [M::Luminance, M::Alpha, M::Luminance]);
    let ops: Vec<_> = s.mask.iter().map(|l| l.composite).collect();
    assert_eq!(ops, [C::Subtract, C::Intersect, C::Exclude]);
    let clips: Vec<_> = s.mask.iter().map(|l| l.clip).collect();
    assert_eq!(
        clips,
        [
            Some(BackgroundBox::ContentBox),
            None,
            Some(BackgroundBox::ContentBox)
        ]
    );
    assert!(s.mask.iter().all(|l| l.origin == BackgroundBox::PaddingBox));
    assert_eq!(s.mask[0].repeat.x, BackgroundRepeatStyle::NoRepeat);
    assert_eq!(s.mask[1].repeat.x, BackgroundRepeatStyle::Repeat);
    assert_eq!(s.mask[1].repeat.y, BackgroundRepeatStyle::NoRepeat);
    assert_eq!(s.mask[1].size, BackgroundSize::Cover);
    assert_eq!(
        s.mask[0].size,
        BackgroundSize::Dims(
            BackgroundSizeDim::Px(10.0),
            BackgroundSizeDim::Percent(20.0)
        )
    );
    assert_eq!(s.mask[0].position.x_percent, 100.0);
    assert_eq!(s.mask[0].position.x_px, -5.0);
    assert_eq!(s.mask[0].position.y_px, 10.0);
    assert_eq!(s.mask[1].position.x_percent, 50.0);
}

#[test]
fn mask_shorthand_parses_layers_and_resets_longhands() {
    use lode_css::{MaskComposite as C, MaskMode as M};
    let s = one(&format!(
        "mask-mode: luminance; mask: {G1} 10px 20px / 30px 40px no-repeat padding-box content-box \
         intersect alpha, {G2} no-clip subtract"
    ));
    assert_eq!(s.mask.len(), 2);
    let a = &s.mask[0];
    assert_eq!(a.mode, M::Alpha);
    assert_eq!(a.composite, C::Intersect);
    assert_eq!(a.origin, BackgroundBox::PaddingBox);
    assert_eq!(a.clip, Some(BackgroundBox::ContentBox));
    assert_eq!(a.repeat.x, BackgroundRepeatStyle::NoRepeat);
    assert_eq!(
        a.size,
        BackgroundSize::Dims(BackgroundSizeDim::Px(30.0), BackgroundSizeDim::Px(40.0))
    );
    assert_eq!((a.position.x_px, a.position.y_px), (10.0, 20.0));
    let b = &s.mask[1];
    assert_eq!(b.mode, M::MatchSource, "the shorthand resets mask-mode");
    assert_eq!(b.composite, C::Subtract);
    assert_eq!(b.clip, None);
    assert_eq!(b.origin, BackgroundBox::BorderBox);
    // One box sets origin and clip.
    let s = one(&format!("mask: {G1} content-box"));
    assert_eq!(s.mask[0].origin, BackgroundBox::ContentBox);
    assert_eq!(s.mask[0].clip, Some(BackgroundBox::ContentBox));
    // `none` alone is no mask; it resets earlier longhands.
    assert!(
        one(&format!("mask-image: {G1}; mask: none"))
            .mask
            .is_empty()
    );
}

#[test]
fn mask_invalid_values_are_rejected() {
    for bad in [
        "mask-image: url(a.png)",
        "mask-image: url(\"a.png\")",
        "mask-image: url(#m)",
        "mask-image: none, url(a.svg#m)",
        "mask-image: image-set(\"a.png\" 1x)",
        "mask-image: linear-gradient(#000)",
        "mask-image: bogus",
        "mask: url(a.svg#m) alpha",
        "mask: none none",
        "mask: no-clip border-box",
        "mask: border-box no-clip",
        "mask: repeat no-repeat repeat",
        "mask: alpha luminance",
        "mask: add subtract",
        "mask: bogus",
        "mask-composite: xor",
        "mask-composite: add subtract",
        "mask-composite: plus-lighter",
        "mask-mode: bogus",
        "mask-mode: alpha luminance",
        "mask-clip: fill-box",
        "mask-clip: stroke-box",
        "mask-clip: margin-box",
        "mask-origin: no-clip",
        "mask-origin: view-box",
        "mask-size: -1px",
        "mask-size: 1px 2px 3px",
        "mask-repeat: sideways",
    ] {
        // The bad declaration is dropped: the earlier valid mask stays as it was.
        let s = one(&format!("mask-image: {G1}; {bad}"));
        assert_eq!(s.mask.len(), 1, "{bad}");
        assert!(s.mask[0].image.is_some(), "{bad}");
        assert!(
            s.mask[0].mode == lode_css::MaskMode::MatchSource
                && s.mask[0].composite == lode_css::MaskComposite::Add
                && s.mask[0].clip == Some(BackgroundBox::BorderBox),
            "{bad}"
        );
    }
    // More than 16 layers is invalid.
    let many = vec![G1; 17].join(",");
    assert!(one(&format!("mask-image: {many}")).mask.is_empty());
    let many = vec![G1; 16].join(",");
    assert_eq!(one(&format!("mask-image: {many}")).mask.len(), 16);
}

#[test]
fn mask_is_not_inherited_but_inherit_works() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(
        &mut d,
        body,
        "div",
        &[("style", &format!("mask-image: {G1}; mask-mode: luminance"))],
    );
    let plain = el(&mut d, outer, "div", &[]);
    let inh = el(&mut d, outer, "div", &[("style", "mask-image: inherit")]);
    let st = styled_only_style(&d);
    assert_eq!(st.get(outer).unwrap().mask.len(), 1);
    assert!(st.get(plain).unwrap().mask.is_empty());
    let m = &st.get(inh).unwrap().mask;
    assert_eq!(m.len(), 1);
    assert!(m[0].image.is_some());
}

#[test]
fn mask_properties_are_true_in_supports_except_urls() {
    let v = vp(800.0, 600.0);
    let red = |q: &str| {
        p_color(
            &format!("p {{ color: blue }} @supports {q} {{ p {{ color: red }} }}"),
            v,
        ) == RED
    };
    assert!(red(&format!("(mask-image: {G1})")));
    assert!(red("(mask-mode: luminance)"));
    assert!(red("(mask-composite: exclude)"));
    assert!(red("(mask-clip: no-clip)"));
    assert!(!red("(mask-image: url(a.png))"));
    assert!(!red("(mask-composite: xor)"));
}

/// Computed style of a div nested in `outer > mid > inner` with the given inline styles.
fn nested_align(outer: &str, mid: &str, inner: &str) -> ComputedStyle {
    let (mut d, _, _, body) = skeleton("");
    let a = el(&mut d, body, "div", &[("style", outer)]);
    let b = el(&mut d, a, "div", &[("style", mid)]);
    let c = el(&mut d, b, "div", &[("style", inner)]);
    compute_styles(&d, &[]).get(c).unwrap().clone()
}

#[test]
fn text_align_match_parent_takes_the_parents_computed_value() {
    // The parent's `end` / `start` stay symbolic (the directions are equal here).
    for (parent, want) in [
        ("end", TextAlign::End),
        ("start", TextAlign::Start),
        ("right", TextAlign::Right),
        ("center", TextAlign::Center),
        ("justify", TextAlign::Justify),
    ] {
        let s = nested_align(
            "text-align: center",
            &format!("text-align: {parent}"),
            "text-align: match-parent",
        );
        assert_eq!(s.text_align, want, "parent {parent}");
    }
    // Through a chain of match-parent and plain inheritance.
    let s = nested_align("text-align: end", "text-align: match-parent", "");
    assert_eq!(s.text_align, TextAlign::End);
    let s = nested_align(
        "text-align: end",
        "text-align: match-parent",
        "text-align: match-parent",
    );
    assert_eq!(s.text_align, TextAlign::End);
    let s = nested_align(
        "text-align: right",
        "",
        "text-align: MATCH-PARENT !important",
    );
    assert_eq!(s.text_align, TextAlign::Right);
}

#[test]
fn text_align_justify_all_sets_both_text_align_and_last() {
    let s = nested_align("", "", "text-align: justify-all");
    assert_eq!(s.text_align, TextAlign::Justify);
    assert_eq!(s.text_align_last, TextAlignLast::Justify);
    // Inherited by descendants (both properties are inherited).
    let s = nested_align("text-align: justify-all", "", "");
    assert_eq!(s.text_align, TextAlign::Justify);
    assert_eq!(s.text_align_last, TextAlignLast::Justify);
    // An explicit `text-align-last` declared after wins over the implied value.
    let s = nested_align("", "", "text-align: justify-all; text-align-last: right");
    assert_eq!(s.text_align, TextAlign::Justify);
    assert_eq!(s.text_align_last, TextAlignLast::Right);
    // A plain `justify` leaves text-align-last alone.
    let s = nested_align("", "", "text-align: justify");
    assert_eq!(s.text_align_last, TextAlignLast::Auto);
    // match-parent of a justify-all parent is justify.
    let s = nested_align("", "text-align: justify-all", "text-align: match-parent");
    assert_eq!(s.text_align, TextAlign::Justify);
}

#[test]
fn text_align_start_end_and_invalid_values() {
    assert_eq!(one("text-align: start").text_align, TextAlign::Start);
    assert_eq!(one("text-align: end").text_align, TextAlign::End);
    // Invalid values (including <string> alignment, which is not supported) drop the
    // declaration: the value stays the inherited one.
    for bad in [
        "text-align: 'x'",
        "text-align: \"-\"",
        "text-align: justify-all match-parent",
        "text-align: left right",
        "text-align: justify-last",
        "text-align: match-parent 1",
        "text-align: 5",
    ] {
        let s = nested_align("text-align: center", bad, "");
        assert_eq!(s.text_align, TextAlign::Center, "{bad}");
    }
}

// ---------- font-synthesis ----------

fn synthesis(s: &ComputedStyle) -> (bool, bool, bool) {
    (
        s.font_synthesis_weight,
        s.font_synthesis_style,
        s.font_synthesis_small_caps,
    )
}

#[test]
fn font_synthesis_shorthand_keywords_in_any_combination() {
    assert_eq!(synthesis(&one("")), (true, true, true));
    for (v, want) in [
        ("none", (false, false, false)),
        ("weight", (true, false, false)),
        ("style", (false, true, false)),
        ("small-caps", (false, false, true)),
        ("weight style", (true, true, false)),
        ("style weight", (true, true, false)),
        ("small-caps weight", (true, false, true)),
        ("style small-caps weight", (true, true, true)),
        ("WEIGHT  Style", (true, true, false)),
    ] {
        assert_eq!(
            synthesis(&one(&format!("font-synthesis: {v}"))),
            want,
            "{v}"
        );
    }
    // The shorthand resets all three longhands.
    assert_eq!(
        synthesis(&one("font-synthesis-weight: none; font-synthesis: style")),
        (false, true, false)
    );
}

#[test]
fn font_synthesis_longhands_take_auto_and_none() {
    assert_eq!(
        synthesis(&one("font-synthesis-weight: none")),
        (false, true, true)
    );
    assert_eq!(
        synthesis(&one("font-synthesis-style: none")),
        (true, false, true)
    );
    assert_eq!(
        synthesis(&one("font-synthesis-small-caps: none")),
        (true, true, false)
    );
    assert_eq!(
        synthesis(&one(
            "font-synthesis: none; font-synthesis-weight: auto; font-synthesis-small-caps: AUTO"
        )),
        (true, false, true)
    );
}

#[test]
fn font_synthesis_invalid_values_are_rejected() {
    for bad in [
        "auto",
        "weight weight",
        "none weight",
        "weight none",
        "position",
        "small-caps, style",
        "bold",
        "10px",
        "",
    ] {
        assert_eq!(
            synthesis(&one(&format!(
                "font-synthesis: none; font-synthesis: {bad}"
            ))),
            (false, false, false),
            "{bad}"
        );
    }
    for prop in [
        "font-synthesis-weight",
        "font-synthesis-style",
        "font-synthesis-small-caps",
    ] {
        for bad in ["weight", "normal", "auto none", "none none", "1", ""] {
            assert_eq!(
                synthesis(&one(&format!(
                    "font-synthesis: none; {prop}: auto; {prop}: {bad}"
                ))),
                match prop {
                    "font-synthesis-weight" => (true, false, false),
                    "font-synthesis-style" => (false, true, false),
                    _ => (false, false, true),
                },
                "{prop}: {bad}"
            );
        }
    }
}

#[test]
fn font_synthesis_is_inherited() {
    let (mut d, _, _, body) = skeleton("");
    let outer = el(&mut d, body, "div", &[("style", "font-synthesis: weight")]);
    let inner = el(&mut d, outer, "p", &[]);
    let reset = el(&mut d, outer, "p", &[("style", "font-synthesis: initial")]);
    let own = el(
        &mut d,
        outer,
        "p",
        &[("style", "font-synthesis-style: auto")],
    );
    let inherit = el(
        &mut d,
        inner,
        "span",
        &[("style", "font-synthesis-weight: inherit")],
    );
    let st = styled_only_style(&d);
    assert_eq!(synthesis(st.get(outer).unwrap()), (true, false, false));
    assert_eq!(synthesis(st.get(inner).unwrap()), (true, false, false));
    assert_eq!(synthesis(st.get(reset).unwrap()), (true, true, true));
    assert_eq!(synthesis(st.get(own).unwrap()), (true, true, false));
    assert_eq!(synthesis(st.get(inherit).unwrap()), (true, false, false));
}

// ---------- @import and sheet gates ----------

#[test]
fn imports_are_recorded_in_order_with_their_media() {
    let s = author(
        "@charset \"utf-8\"; @import url(a.css); @import 'b.css' screen and (min-width: 10px);\n\
         @import url(d.css) layer(x); @import supports(display:grid) \"e.css\";\n\
         @import ; p { color: red } @import url(late.css);",
    );
    let hrefs: Vec<&str> = s.imports().iter().map(|i| i.href.as_str()).collect();
    assert_eq!(hrefs, ["a.css", "b.css"]);
    assert_eq!(s.rule_count(), 1);
    // layer(), supports(), a missing URL and a late @import are diagnostics.
    assert!(s.diagnostics().len() >= 4, "{:?}", s.diagnostics());
}

#[test]
fn imports_are_capped_per_sheet() {
    let css = "@import 'a.css';".repeat(MAX_IMPORTS_PER_SHEET + 5);
    let s = author(&css);
    assert_eq!(s.imports().len(), MAX_IMPORTS_PER_SHEET);
}

#[test]
fn gated_sheet_applies_only_while_every_gate_matches() {
    let gated = |gates: &[&str], w: f32| {
        let gates: Vec<MediaCondition> = gates.iter().map(|g| MediaCondition::parse(g)).collect();
        let s = parse_stylesheet_gated(
            "p { color: rgb(255, 0, 0) } @media (max-width: 500px) { p { color: blue } }",
            Origin::Author,
            &gates,
        );
        let mut d = Document::new();
        let root = d.root();
        let p = el(&mut d, root, "p", &[]);
        compute_styles_with_viewport(&d, &[&s], vp(w, 100.0))
            .get(p)
            .unwrap()
            .color
    };
    let red = Color::rgb(255, 0, 0);
    let blue = Color::rgb(0, 0, 255);
    let initial = Color::rgb(0, 0, 0);
    assert_eq!(gated(&[], 400.0), blue);
    assert_eq!(gated(&[""], 400.0), blue);
    assert_eq!(gated(&["(min-width: 300px)"], 400.0), blue);
    assert_eq!(gated(&["(min-width: 300px)"], 200.0), initial);
    assert_eq!(gated(&["(min-width: 300px)"], 800.0), red);
    // Two gates: both must match.
    assert_eq!(
        gated(&["(min-width: 300px)", "(max-width: 600px)"], 400.0),
        blue
    );
    assert_eq!(
        gated(&["(min-width: 300px)", "(max-width: 600px)"], 800.0),
        initial
    );
    // Garbage and `not all` never match.
    assert_eq!(gated(&["("], 400.0), initial);
    assert_eq!(gated(&["not all"], 400.0), initial);
}

#[test]
fn author_stylesheets_with_visits_links_in_tree_order() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let s1 = el(&mut d, html, "style", &[]);
    d.append_text(s1, "a{}");
    let l = el(&mut d, html, "link", &[]);
    let s2 = el(&mut d, html, "style", &[]);
    d.append_text(s2, "b{} c{}");
    let mut seen = Vec::new();
    let sheets = author_stylesheets_with(&d, |n| {
        seen.push(n);
        vec![author("x{} y{} z{}")]
    });
    assert_eq!(seen, [l]);
    let counts: Vec<usize> = sheets.iter().map(Stylesheet::rule_count).collect();
    assert_eq!(counts, [1, 3, 2]);
    // Without a callback links add nothing.
    assert_eq!(author_stylesheets(&d).len(), 2);
}
