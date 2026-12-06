//! `container-type`, `container-name`, `container` and `@container` (CSS Containment 3): parsing
//! and the cascade against recorded container sizes.

use std::sync::Arc;

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

fn el(doc: &mut Document, parent: NodeId, name: &str, attrs: &[(&str, &str)]) -> NodeId {
    let a = attrs.iter().map(|(k, v)| Attribute::new(*k, *v)).collect();
    let n = doc.create_element(name, a);
    doc.append_child(parent, n).unwrap();
    n
}

fn author(css: &str) -> Stylesheet {
    parse_stylesheet(css, Origin::Author)
}

/// html > body > div#c > div#t (and a sibling div#u after #c). Returns (doc, c, t, u).
fn tree() -> (Document, NodeId, NodeId, NodeId) {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let c = el(&mut d, body, "div", &[("id", "c")]);
    let t = el(&mut d, c, "div", &[("id", "t")]);
    let u = el(&mut d, body, "div", &[("id", "u")]);
    (d, c, t, u)
}

fn color_of(d: &Document, css: &str, sizes: &ContainerSizes, n: NodeId) -> Color {
    let s = author(css);
    let st = compute_styles_with_containers(d, &[&s], Viewport::default(), sizes);
    st.get(n).unwrap().color
}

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

// ---------- properties ----------

fn style_of(css: &str) -> ComputedStyle {
    let (d, c, _, _) = tree();
    let s = author(css);
    compute_styles(&d, &[&s]).get(c).unwrap().clone()
}

#[test]
fn container_type_values() {
    assert_eq!(style_of("#c{}").container_type, ContainerType::Normal);
    assert_eq!(
        style_of("#c{container-type:size}").container_type,
        ContainerType::Size
    );
    assert_eq!(
        style_of("#c{container-type:INLINE-SIZE}").container_type,
        ContainerType::InlineSize
    );
    assert_eq!(
        style_of("#c{container-type:size;container-type:normal}").container_type,
        ContainerType::Normal
    );
    // Invalid values drop the declaration, so the earlier one stays.
    for bad in [
        "scroll-state",
        "inline",
        "block-size",
        "size size",
        "1px",
        "none",
    ] {
        assert_eq!(
            style_of(&format!("#c{{container-type:size;container-type:{bad}}}")).container_type,
            ContainerType::Size,
            "{bad}"
        );
    }
}

#[test]
fn container_type_is_not_inherited() {
    let (d, _, t, _) = tree();
    let s = author("#c{container-type:size;container-name:a}");
    let st = compute_styles(&d, &[&s]);
    assert_eq!(st.get(t).unwrap().container_type, ContainerType::Normal);
    assert!(st.get(t).unwrap().container_name.is_empty());
    let s = author(
        "#c{container-type:size;container-name:a} #t{container-type:inherit;container-name:inherit}",
    );
    let st = compute_styles(&d, &[&s]);
    assert_eq!(st.get(t).unwrap().container_type, ContainerType::Size);
    assert_eq!(st.get(t).unwrap().container_name.len(), 1);
}

fn names(css: &str) -> Vec<String> {
    style_of(css)
        .container_name
        .iter()
        .map(|n| n.to_string())
        .collect()
}

#[test]
fn container_name_values() {
    assert_eq!(names("#c{container-name:card}"), ["card"]);
    assert_eq!(names("#c{container-name:a b Card}"), ["a", "b", "Card"]);
    assert!(names("#c{container-name:none}").is_empty());
    assert!(names("#c{container-name:a;container-name:initial}").is_empty());
    // Reserved words, strings, numbers and an empty list are invalid.
    for bad in [
        "and", "or", "not", "a none", "none a", "'a'", "1", "a, b", "default",
    ] {
        assert_eq!(
            names(&format!("#c{{container-name:keep;container-name:{bad}}}")),
            ["keep"],
            "{bad}"
        );
    }
    let many = (0..MAX_CONTAINER_NAMES)
        .map(|i| format!("n{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    assert_eq!(
        names(&format!("#c{{container-name:{many}}}")).len(),
        MAX_CONTAINER_NAMES
    );
    assert!(names(&format!("#c{{container-name:{many} extra}}")).is_empty());
}

#[test]
fn container_shorthand() {
    let s = style_of("#c{container:card / inline-size}");
    assert_eq!(s.container_type, ContainerType::InlineSize);
    assert_eq!(s.container_name, [Arc::<str>::from("card")]);
    let s = style_of("#c{container:a b/size}");
    assert_eq!(s.container_type, ContainerType::Size);
    assert_eq!(s.container_name.len(), 2);
    // The type resets to normal when omitted; the longhands are reset by the shorthand.
    let s = style_of("#c{container-type:size;container:card}");
    assert_eq!(s.container_type, ContainerType::Normal);
    assert_eq!(s.container_name.len(), 1);
    let s = style_of("#c{container-name:x;container-type:size;container:none}");
    assert_eq!(s.container_type, ContainerType::Normal);
    assert!(s.container_name.is_empty());
    // Invalid: no name, bad type, extra parts.
    for bad in ["/ size", "card /", "card / size / size", "card / bogus", ""] {
        let s = style_of(&format!("#c{{container-type:size;container:{bad}}}"));
        assert_eq!(s.container_type, ContainerType::Size, "{bad}");
    }
}

#[test]
fn css_wide_keywords_reset_the_shorthand() {
    let s = style_of("#c{container-type:size;container-name:a;container:initial}");
    assert_eq!(s.container_type, ContainerType::Normal);
    assert!(s.container_name.is_empty());
}

// ---------- @container parsing ----------

fn kept(css: &str) -> (usize, usize) {
    let s = author(css);
    (s.rule_count(), s.diagnostics().len())
}

#[test]
fn container_preludes() {
    for ok in [
        "@container (min-width: 400px) { a { color: red } }",
        "@container card (min-width: 400px) { a { color: red } }",
        "@container (400px <= width <= 800px) { a { color: red } }",
        "@container (width > 400px) and (height < 90px) { a { color: red } }",
        "@container (width > 400px) or (orientation: portrait) { a { color: red } }",
        "@container not (width > 400px) { a { color: red } }",
        "@container card not (width > 400px) { a { color: red } }",
        "@container ((inline-size > 1px) and (block-size > 1px)) or (aspect-ratio > 1) { a { color: red } }",
        // general-enclosed: kept, but never true
        "@container style(--x: 1) { a { color: red } }",
        "@container scroll-state(stuck: top) { a { color: red } }",
        "@container (foo: bar) { a { color: red } }",
    ] {
        assert_eq!(kept(ok), (1, 0), "{ok}");
        assert!(author(ok).has_container_queries(), "{ok}");
    }
    for bad in [
        "@container { a { color: red } }",
        "@container card { a { color: red } }",
        "@container none (width > 1px) { a { color: red } }",
        "@container and (width > 1px) { a { color: red } }",
        "@container (width > 1px) and (width < 9px) or (height > 1px) { a { color: red } }",
        "@container (width > 1px), (width < 9px) { a { color: red } }",
        "@container (width > 1px { a { color: red } }",
        "@container (width > 1px);",
    ] {
        let s = author(bad);
        assert_eq!(s.rule_count(), 0, "{bad}");
        assert!(!s.diagnostics().is_empty(), "{bad}");
        assert!(!s.has_container_queries(), "{bad}");
    }
}

#[test]
fn container_blocks_nest_and_follow_following_rules() {
    let s = author(
        "@container (width > 1px) { @container (width > 2px) { a { color: red } } b { color: red } }\
         @media (min-width: 1px) { @container (width > 3px) { c { color: red } } }\
         d { color: red }",
    );
    assert_eq!(s.rule_count(), 4);
    assert!(s.diagnostics().is_empty(), "{:?}", s.diagnostics());
}

#[test]
fn counter_style_inside_container_is_dropped() {
    let s = author("@container (width > 1px) { @counter-style x { system: cyclic; symbols: a } }");
    assert_eq!(s.counter_style_count(), 0);
    assert!(!s.diagnostics().is_empty());
}

#[test]
fn container_nesting_is_capped() {
    let deep = |n: usize| {
        let mut css = String::new();
        for _ in 0..n {
            css.push_str("@container (width > 1px) {");
        }
        css.push_str("a{color:red}");
        css.push_str(&"}".repeat(n));
        css
    };
    assert_eq!(author(&deep(10)).rule_count(), 1);
    assert_eq!(author(&deep(1000)).rule_count(), 0);
    assert!(!author(&deep(1000)).diagnostics().is_empty());
    // No stack overflow on pathological nesting.
    let _ = author(&format!("@container (width > 1px) {}", "{".repeat(100_000)));
    let _ = author(&format!("@container {}", "(".repeat(100_000)));
}

// ---------- the cascade ----------

fn sizes(c: Option<(f32, f32)>, d: &Document, id: NodeId) -> ContainerSizes {
    let _ = d;
    let mut s = ContainerSizes::new();
    if let Some((w, h)) = c {
        s.insert(id, w, h);
    }
    s
}

const CSS: &str = "#c{container-type:inline-size} #t{color:black}\
    @container (min-width: 400px){#t{color:red}}";

#[test]
fn matches_against_the_recorded_width() {
    let (d, c, t, _) = tree();
    // First pass: no sizes recorded, so the rule is false.
    assert_eq!(color_of(&d, CSS, &ContainerSizes::new(), t), BLACK);
    assert_eq!(
        color_of(&d, CSS, &sizes(Some((399.0, 10.0)), &d, c), t),
        BLACK
    );
    assert_eq!(
        color_of(&d, CSS, &sizes(Some((400.0, 10.0)), &d, c), t),
        RED
    );
    assert_eq!(
        color_of(&d, CSS, &sizes(Some((900.0, 10.0)), &d, c), t),
        RED
    );
}

#[test]
fn no_container_ancestor_means_no_match() {
    let (d, c, t, u) = tree();
    // `#u` is not inside a container; neither is `#c` itself (a container never queries
    // itself).
    let css = "#c{container-type:inline-size} div{color:black}\
        @container (min-width: 0px){div{color:red}}";
    let s = sizes(Some((500.0, 10.0)), &d, c);
    assert_eq!(color_of(&d, css, &s, u), BLACK);
    assert_eq!(color_of(&d, css, &s, c), BLACK);
    assert_eq!(color_of(&d, css, &s, t), RED);
    // `container-type: normal` is not a container.
    let css = "div{color:black} @container (min-width: 0px){div{color:red}}";
    assert_eq!(color_of(&d, css, &s, t), BLACK);
    // `not` of a missing container is not true either.
    let css = "div{color:black} @container not (min-width: 999px){div{color:red}}";
    assert_eq!(color_of(&d, css, &s, t), BLACK);
}

#[test]
fn inline_size_containers_answer_only_the_inline_axis() {
    let (d, c, t, _) = tree();
    let tall = sizes(Some((300.0, 500.0)), &d, c);
    let q = |cond: &str, ty: &str| {
        format!("#c{{container-type:{ty}}} #t{{color:black}} @container {cond}{{#t{{color:red}}}}")
    };
    for (cond, inline_size, size) in [
        ("(width > 200px)", true, true),
        ("(inline-size > 200px)", true, true),
        ("(height > 200px)", false, true),
        ("(block-size > 200px)", false, true),
        // `not` of an unknown stays unknown (false)
        ("not (height > 200px)", false, false),
        ("not (height < 200px)", false, true),
        ("(height > 200px) or (width > 200px)", true, true),
        ("(height > 200px) and (width > 200px)", false, true),
        ("(aspect-ratio > 1)", false, false),
        ("(aspect-ratio < 1)", false, true),
        ("(orientation: portrait)", false, true),
        ("(orientation: landscape)", false, false),
        ("(height)", false, true),
        ("(200px < width < 400px)", true, true),
        ("(hover: hover)", false, false),
        ("style(--a: b)", false, false),
        ("scroll-state(stuck: top)", false, false),
        ("not style(--a: b)", false, false),
    ] {
        let got = |ty| color_of(&d, &q(cond, ty), &tall, t) == RED;
        assert_eq!(got("inline-size"), inline_size, "inline-size: {cond}");
        assert_eq!(got("size"), size, "size: {cond}");
    }
}

#[test]
fn names_select_the_container() {
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let body = el(&mut d, html, "body", &[]);
    let outer = el(&mut d, body, "div", &[("id", "outer")]);
    let inner = el(&mut d, outer, "div", &[("id", "inner")]);
    let leaf = el(&mut d, inner, "div", &[("id", "leaf")]);
    let mut s = ContainerSizes::new();
    s.insert(outer, 500.0, 10.0);
    s.insert(inner, 100.0, 10.0);
    let css = "#outer{container:wide / inline-size} #inner{container:narrow tiny / inline-size}\
        #leaf{color:black}";
    let leaf_red = |rule: &str| color_of(&d, &format!("{css}{rule}"), &s, leaf) == RED;
    let red = "{#leaf{color:red}}";
    // The nearest container, whatever its name.
    assert!(!leaf_red(&format!("@container (min-width: 200px){red}")));
    assert!(leaf_red(&format!("@container (max-width: 200px){red}")));
    // The nearest container with the name.
    assert!(leaf_red(&format!(
        "@container wide (min-width: 200px){red}"
    )));
    assert!(!leaf_red(&format!(
        "@container narrow (min-width: 200px){red}"
    )));
    assert!(leaf_red(&format!(
        "@container tiny (max-width: 200px){red}"
    )));
    // Names are case-sensitive; an unknown name finds nothing.
    assert!(!leaf_red(&format!(
        "@container Wide (min-width: 200px){red}"
    )));
    assert!(!leaf_red(&format!(
        "@container nope (max-width: 9999px){red}"
    )));
    // Nested blocks all have to hold, each against its own container.
    assert!(leaf_red(&format!(
        "@container wide (min-width: 200px){{@container narrow (max-width: 200px){red}}}"
    )));
    assert!(!leaf_red(&format!(
        "@container wide (min-width: 200px){{@container narrow (min-width: 200px){red}}}"
    )));
    // `@media` and `@container` combine.
    assert!(leaf_red(&format!(
        "@media (min-width: 1px){{@container wide (min-width: 200px){red}}}"
    )));
    assert!(!leaf_red(&format!(
        "@media (max-width: 1px){{@container wide (min-width: 200px){red}}}"
    )));
}

#[test]
fn lengths_use_the_containers_font() {
    let (d, c, t, _) = tree();
    let css = "#c{container-type:inline-size;font-size:20px} #t{color:black}\
        @container (min-width: 10em){#t{color:red}}";
    // 10em = 200px against the container's 20px font.
    assert_eq!(
        color_of(&d, css, &sizes(Some((199.0, 0.0)), &d, c), t),
        BLACK
    );
    assert_eq!(color_of(&d, css, &sizes(Some((200.0, 0.0)), &d, c), t), RED);
}

#[test]
fn pseudo_elements_query_their_originating_element() {
    let (d, c, _, _) = tree();
    let css = "#c{container-type:inline-size} #c::before{content:'a'}\
        @container (min-width: 100px){#c::before{content:'b'}}";
    let s = author(css);
    let content_of = |sz: &ContainerSizes| {
        let st = compute_styles_with_containers(&d, &[&s], Viewport::default(), sz);
        format!("{:?}", st.pseudo(c, PseudoElement::Before).unwrap().content)
    };
    assert!(content_of(&sizes(Some((50.0, 0.0)), &d, c)).contains('a'));
    assert!(content_of(&sizes(Some((150.0, 0.0)), &d, c)).contains('b'));
}

#[test]
fn rules_without_container_queries_never_look_at_sizes() {
    let (d, c, t, _) = tree();
    assert!(!author("#c{container-type:size} #t{color:red}").has_container_queries());
    let css = "#c{container-type:size} #t{color:red}";
    assert_eq!(color_of(&d, css, &sizes(Some((1.0, 1.0)), &d, c), t), RED);
}

#[test]
fn deep_stacks_of_named_containers_stay_fast() {
    // 5000 nested containers with distinct names and a query for a name none of them has:
    // the search for a container is capped, so this is linear in the depth.
    let mut d = Document::new();
    let root = d.root();
    let html = el(&mut d, root, "html", &[]);
    let mut cur = el(&mut d, html, "body", &[]);
    let mut s = ContainerSizes::new();
    let mut css = String::new();
    for i in 0..5000 {
        cur = el(&mut d, cur, "div", &[("class", &format!("n{i}"))]);
        s.insert(cur, 100.0, 100.0);
        css.push_str(&format!(".n{i}{{container:name{i}/size}}"));
    }
    for i in 0..50 {
        css.push_str(&format!(
            "@container nothere{i} (width > 1px){{div{{color:red}}}}"
        ));
    }
    let sheet = author(&css);
    let started = std::time::Instant::now();
    let st = compute_styles_with_containers(&d, &[&sheet], Viewport::default(), &s);
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    assert_eq!(st.get(cur).unwrap().color, BLACK);
}
