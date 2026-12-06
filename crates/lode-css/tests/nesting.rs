//! CSS Nesting Module 1: nested style rules, `&`, relative selectors, declarations after nested
//! rules, nested conditional group rules, invalid input and the resource caps.

use std::time::{Duration, Instant};

use lode_css::*;
use lode_dom::{Attribute, Document, NodeId};

/// `html > body > div#outer.a > (p#p1.b > span#s1.c, p#p2.d, p#p3.e)` and `body > div#z.z`.
fn doc() -> (Document, Vec<(&'static str, NodeId)>) {
    let mut d = Document::new();
    let root = d.root();
    let mut ids = Vec::new();
    let mut add = |d: &mut Document, parent: NodeId, tag: &str, id: &'static str, class: &str| {
        let n = d.create_element(
            tag,
            vec![Attribute::new("id", id), Attribute::new("class", class)],
        );
        d.append_child(parent, n).unwrap();
        ids.push((id, n));
        n
    };
    let html = d.create_element("html", Vec::new());
    d.append_child(root, html).unwrap();
    let body = d.create_element("body", Vec::new());
    d.append_child(html, body).unwrap();
    let outer = add(&mut d, body, "div", "outer", "a");
    let p1 = add(&mut d, outer, "p", "p1", "b");
    add(&mut d, p1, "span", "s1", "c");
    add(&mut d, outer, "p", "p2", "d");
    add(&mut d, outer, "p", "p3", "e");
    add(&mut d, body, "div", "z", "z");
    (d, ids)
}

fn widths(css: &str, viewport_w: f32) -> Vec<(&'static str, Option<f32>)> {
    let (d, ids) = doc();
    let sheet = parse_stylesheet(css, Origin::Author);
    let st = compute_styles_with_viewport(
        &d,
        &[&sheet],
        Viewport {
            width: viewport_w,
            height: 600.0,
            device_pixel_ratio: 1.0,
        },
    );
    ids.into_iter()
        .map(|(id, n)| {
            let w = match st.get(n).unwrap().width {
                LengthPercentageAuto::Px(v) => Some(v),
                _ => None,
            };
            (id, w)
        })
        .collect()
}

/// The width of the element with `id`, `None` when it is `auto`.
fn w(css: &str, id: &str) -> Option<f32> {
    widths(css, 800.0)
        .into_iter()
        .find(|(i, _)| *i == id)
        .unwrap()
        .1
}

fn diags(css: &str) -> Vec<String> {
    parse_stylesheet(css, Origin::Author).diagnostics().to_vec()
}

#[test]
fn ampersand_descendant_and_implicit_relative_form() {
    assert_eq!(w(".a { & .b { width: 1px } }", "p1"), Some(1.0));
    assert_eq!(w(".a { .b { width: 1px } }", "p1"), Some(1.0));
    assert_eq!(w(".a { .c { width: 1px } }", "s1"), Some(1.0));
    // Not the parent itself, not a sibling branch.
    assert_eq!(w(".a { .b { width: 1px } }", "outer"), None);
    assert_eq!(w(".a { .b { width: 1px } }", "p2"), None);
    // The relative form without `&` is a descendant selector, also when it has a type.
    assert_eq!(w("div { p { width: 4px } }", "p3"), Some(4.0));
}

#[test]
fn leading_combinators() {
    assert_eq!(w(".a { > .b { width: 1px } }", "p1"), Some(1.0));
    // `>` is the child combinator: the span is a grandchild.
    assert_eq!(w(".a { > .c { width: 1px } }", "s1"), None);
    assert_eq!(w(".b { + .d { width: 2px } }", "p2"), Some(2.0));
    assert_eq!(w(".b { + .e { width: 2px } }", "p3"), None);
    assert_eq!(w(".b { ~ .e { width: 3px } }", "p3"), Some(3.0));
    assert_eq!(w(".b { ~ .e, ~ .d { width: 3px } }", "p2"), Some(3.0));
    // Also `& >` written out.
    assert_eq!(w(".a { & > .b { width: 1px } }", "p1"), Some(1.0));
}

#[test]
fn ampersand_in_any_position() {
    // Compound: `&.b` is the parent when it also has `.b`.
    assert_eq!(w(".a { &.a { width: 1px } }", "outer"), Some(1.0));
    assert_eq!(w(".b { &.c { width: 1px } }", "p1"), None);
    assert_eq!(w("p { &.b { width: 5px } }", "p1"), Some(5.0));
    assert_eq!(w("p { &.b { width: 5px } }", "p2"), None);
    // `.a &`: the parent preceded by an ancestor `.a`.
    assert_eq!(w(".b { .a & { width: 2px } }", "p1"), Some(2.0));
    assert_eq!(w(".b { .zzz & { width: 2px } }", "p1"), None);
    assert_eq!(w(".b { :not(&) { width: 2px } }", "p2"), Some(2.0));
    // `& + &`: an element that is a `p` preceded by a sibling `p`.
    assert_eq!(w("p { & + & { width: 6px } }", "p2"), Some(6.0));
    assert_eq!(w("p { & + & { width: 6px } }", "p1"), None);
    // `&` is not tied to the leftmost position and may be repeated.
    assert_eq!(w(".a { .c & & { width: 7px } }", "p1"), None);
    assert_eq!(w("div { p & { width: 7px } }", "outer"), None);
}

#[test]
fn selector_lists_on_both_levels() {
    let css = ".b, .d { .c, & { width: 1px } }";
    assert_eq!(w(css, "s1"), Some(1.0));
    assert_eq!(w(css, "p1"), Some(1.0));
    assert_eq!(w(css, "p2"), Some(1.0));
    assert_eq!(w(css, "p3"), None);
    // `& span` with two parents: only `.b` has a span.
    assert_eq!(w(".b, .d { span { width: 2px } }", "s1"), Some(2.0));
    // Commas inside `:is()` do not split the nested list.
    assert_eq!(w(".a { :is(.b, .d) { width: 3px } }", "p2"), Some(3.0));
}

#[test]
fn ampersand_is_is_of_the_parent_list() {
    // `& p` over `.a, #nomatch` has the specificity of `:is(.a, #nomatch) p` = (1,0,1), the
    // largest of the list, although only `.a` matches. It beats `.a p.b` (0,2,1) at any
    // source position.
    let css = ".a, #nomatch { & p { width: 1px } } .a p.b { width: 2px }";
    assert_eq!(w(css, "p1"), Some(1.0));
    let css = ".a p.b { width: 2px } .a, #nomatch { & p { width: 1px } }";
    assert_eq!(w(css, "p1"), Some(1.0));
    // With a single parent selector the specificity is that selector's: `div.a p` (0,1,2)
    // beats `.a p` (0,1,1) written later.
    let css = "div.a { & p { width: 1px } } .a p { width: 2px }";
    assert_eq!(w(css, "p1"), Some(1.0));
    // A bare relative selector counts the parent like `&` does.
    let css = "div.a { p { width: 1px } } .a p { width: 2px }";
    assert_eq!(w(css, "p2"), Some(1.0));
    // `&` repeated counts the parent each time: `.a & &` (0,3,0)... vs a lone `.a` id-less.
    // `.a &` over `.b` is `.a :is(.b)` (0,2,0), equal to `.a .b`: the later one wins.
    let css = ".b { .a & { width: 1px } } .a .b { width: 2px }";
    assert_eq!(w(css, "p1"), Some(2.0));
    let css = ".a .b { width: 2px } .b { .a & { width: 1px } }";
    assert_eq!(w(css, "p1"), Some(1.0));
}

#[test]
fn top_level_ampersand_is_root() {
    // `&` outside a nested rule is `:scope`, the root of a stylesheet.
    let (d, ids) = doc();
    let sheet = parse_stylesheet("& { width: 9px } &.a { width: 8px }", Origin::Author);
    let st = compute_styles(&d, &[&sheet]);
    let html = d.children(d.root()).next().unwrap();
    assert_eq!(st.get(html).unwrap().width, LengthPercentageAuto::Px(9.0));
    let outer = ids.iter().find(|(i, _)| *i == "outer").unwrap().1;
    assert_eq!(st.get(outer).unwrap().width, LengthPercentageAuto::Auto);
}

#[test]
fn declarations_after_nested_rules_keep_their_place() {
    // Before a nested rule of lower specificity... the declaration order is source order.
    // `& { }` has the parent's specificity, so the later declaration wins (3px).
    assert_eq!(
        w("p.b { width: 1px; & { width: 2px } width: 3px }", "p1"),
        Some(3.0)
    );
    // The declaration before the nested rule loses to it ...
    assert_eq!(w("p.b { width: 1px; & { width: 2px } }", "p1"), Some(2.0));
    // ... and a nested rule with higher specificity beats declarations that follow it:
    // CSSNestedDeclarations has the specificity of the parent, not of the nested rule.
    assert_eq!(
        w("p { &.b { width: 2px } width: 3px }", "p1"),
        Some(2.0),
        "(0,1,1) vs (0,0,1)"
    );
    // Declarations after a nested rule still apply to the parent.
    assert_eq!(w("p { .c { width: 2px } width: 3px }", "p2"), Some(3.0));
    // Two runs, with a rule between them.
    assert_eq!(
        w(
            "p { width: 1px; .c { width: 2px } width: 4px; .c { height: 1px } }",
            "p3"
        ),
        Some(4.0)
    );
    // `!important` still wins whatever the order.
    assert_eq!(
        w(
            "p.b { width: 1px !important; & { width: 2px } width: 3px }",
            "p1"
        ),
        Some(1.0)
    );
    // The parent's selector list is used for the later declarations as `:is(list)`.
    assert_eq!(w(".b, .d { & { width: 2px } width: 3px }", "p2"), Some(3.0));
}

#[test]
fn declaration_order_with_a_selector_list_parent() {
    // The later declarations of `.b, #zz { ... }` take the specificity of `:is(.b, #zz)`: the
    // id's (1,0,0), which beats the `p.b` rule (0,1,1) written after the nested one.
    let css = ".b, #zz { & span { height: 1px } width: 3px } p.b { width: 9px }";
    assert_eq!(w(css, "p1"), Some(3.0));
}

#[test]
fn nested_media() {
    let css =
        "p { @media (min-width: 500px) { width: 5px } @media (max-width: 100px) { width: 6px } }";
    assert_eq!(widths(css, 800.0)[1].1, Some(5.0));
    assert_eq!(widths(css, 50.0)[1].1, Some(6.0));
    assert_eq!(widths(css, 300.0)[1].1, None);
    // A nested rule inside the nested @media.
    let css = ".a { @media (min-width: 500px) { .b { width: 5px } } }";
    assert_eq!(widths(css, 800.0)[1].1, Some(5.0));
    assert_eq!(widths(css, 300.0)[1].1, None);
    // @media inside @media inside a style rule; both must hold.
    let css = ".b { @media (min-width: 500px) { @media (max-width: 900px) { width: 7px } } }";
    assert_eq!(widths(css, 800.0)[1].1, Some(7.0));
    assert_eq!(widths(css, 1000.0)[1].1, None);
    // Declarations after the @media keep their order: the @media rule has the parent's
    // specificity, so the later declaration wins.
    let css = "p.b { @media (min-width: 500px) { width: 5px } width: 8px }";
    assert_eq!(widths(css, 800.0)[1].1, Some(8.0));
    let css = "p.b { width: 8px; @media (min-width: 500px) { width: 5px } }";
    assert_eq!(widths(css, 800.0)[1].1, Some(5.0));
}

#[test]
fn nested_supports_and_layer() {
    assert_eq!(
        w("p.b { @supports (display: grid) { width: 5px } }", "p1"),
        Some(5.0)
    );
    assert_eq!(
        w("p.b { @supports (nonsense: 1) { width: 5px } }", "p1"),
        None
    );
    assert_eq!(
        w(
            "p.b { @supports (display: grid) { .c { width: 5px } } } span { width: 1px }",
            "s1"
        ),
        Some(5.0)
    );
    // @layer inside a style rule: the declarations are layered, so an unlayered rule wins.
    let css = "p.b { @layer base { width: 5px } } p { width: 2px }";
    assert_eq!(w(css, "p1"), Some(2.0));
    let css = "@layer a, b; p.b { @layer a { width: 5px } @layer b { width: 6px } }";
    assert_eq!(w(css, "p1"), Some(6.0));
    // An `@layer` statement is not allowed inside a style rule.
    assert!(
        diags("p { @layer a, b; width: 1px; .x { } }")
            .iter()
            .any(|d| d.contains("@layer statement"))
    );
}

#[test]
fn deep_nesting_up_to_the_cap() {
    let mut css = String::new();
    for _ in 0..15 {
        css.push_str("div, p, span, section { ");
    }
    css.push_str("& { width: 3px }");
    css.push_str(&"}".repeat(15));
    // 16 levels of rules (the cap), all with a list parent: `:is()` nesting would exceed
    // `MAX_NESTING` for the nested rule, which is dropped with a diagnostic, never a panic.
    let _ = widths(&css, 800.0);
    // A chain of single selectors stays flat and works deep.
    let mut css = String::from(".a { ");
    for _ in 0..10 {
        css.push_str("& > p, & > div, ");
        css.push_str("> .b { ");
    }
    css.push_str("width: 2px");
    css.push_str(&"}".repeat(10));
    css.push('}');
    let _ = widths(&css, 800.0);
}

#[test]
fn flat_chain_of_single_selectors() {
    let mut css = String::new();
    for _ in 0..12 {
        css.push_str("div { ");
    }
    css.push_str("p { width: 4px }");
    css.push_str(&"}".repeat(12));
    // `div div ... div p` needs 12 nested divs: there is one, so nothing matches, no error.
    assert_eq!(w(&css, "p1"), None);
    let mut css = String::new();
    for _ in 0..3 {
        css.push_str("div, section { ");
    }
    css.push_str("p { width: 4px }");
    css.push_str(&"}".repeat(3));
    assert_eq!(w(&css, "p1"), None);
}

#[test]
fn nested_depth_cap_drops_the_inner_rules() {
    let mut css = String::new();
    for _ in 0..20 {
        css.push_str(".a { ");
    }
    css.push_str("width: 1px");
    css.push_str(&"}".repeat(20));
    assert!(
        diags(&css)
            .iter()
            .any(|d| d.contains("nested deeper than 16"))
    );
}

#[test]
fn invalid_nested_selector_drops_only_that_rule() {
    let css = ".a { :unknown-pseudo { width: 9px } p { width: 1px } }";
    assert_eq!(w(css, "p1"), Some(1.0));
    assert!(diags(css).iter().any(|d| d.contains("nested rule dropped")));
    // One bad selector in a list invalidates that nested rule only.
    let css = ".a { .b, ::bogus { width: 9px } .d { width: 2px } }";
    assert_eq!(w(css, "p1"), None);
    assert_eq!(w(css, "p2"), Some(2.0));
    // The outer rule keeps its own declarations.
    let css = ".a { width: 5px; !!! { width: 9px } & p { width: 1px } }";
    assert_eq!(w(css, "outer"), Some(5.0));
    // A lone combinator is not a selector.
    assert!(
        diags(".a { > { width: 9px } }")
            .iter()
            .any(|d| d.contains("nested rule dropped"))
    );
}

#[test]
fn other_at_rules_inside_a_style_rule_are_dropped() {
    for at in [
        "@font-face { font-family: x }",
        "@keyframes k { from { width: 1px } to { width: 2px } }",
        "@counter-style c { system: cyclic; symbols: a }",
        "@property --x { syntax: '*'; inherits: false }",
        "@unknown foo;",
    ] {
        let css = format!(".b {{ {at} width: 4px; .zz {{ }} }}");
        let sheet = parse_stylesheet(&css, Origin::Author);
        assert_eq!(sheet.counter_style_count(), 0, "{at}");
        assert_eq!(sheet.property_rule_count(), 0, "{at}");
        assert!(
            sheet
                .diagnostics()
                .iter()
                .any(|d| d.contains("inside a style rule dropped")),
            "{at}: {:?}",
            sheet.diagnostics()
        );
        assert_eq!(w(&css, "p1"), Some(4.0), "{at}");
    }
}

#[test]
fn custom_property_values_with_braces_are_not_rules() {
    let css = ".b { --x: { a: b }; width: 4px; .c { width: 1px } }";
    assert_eq!(w(css, "p1"), Some(4.0));
    assert_eq!(w(css, "s1"), Some(1.0));
}

#[test]
fn pseudo_element_parents_match_nothing_through_ampersand() {
    // `&` cannot represent `::before`; the nested rule `& span` matches nothing, but the
    // outer rule is fine and `.a .b` still works.
    let css = ".a::before { & span { width: 9px } } .b { width: 3px }";
    assert_eq!(w(css, "s1"), None);
    assert_eq!(w(css, "p1"), Some(3.0));
}

#[test]
fn hostile_expansion_is_bounded_in_time() {
    // `.a, .b, .c, .d { & &, & & & & { ... } }` repeated: each `&` expands to the parent
    // list, which would grow exponentially without the caps.
    let start = Instant::now();
    let mut css = String::new();
    for _ in 0..16 {
        css.push_str(".a, .b, .c, .d { & &, & & & & { ");
    }
    css.push_str("width: 1px");
    css.push_str(&"} }".repeat(16));
    let sheet = parse_stylesheet(&css, Origin::Author);
    assert!(sheet.rule_count() < 100);
    let (d, _) = doc();
    let _ = compute_styles(&d, &[&sheet]);
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );

    // Many wide rules whose `&` repetitions are individually small: the sheet-wide budget
    // for expanded compounds stops them.
    let start = Instant::now();
    let mut css = String::new();
    for _ in 0..4000 {
        css.push_str(".a, .b, .c, .d, .e, .f, .g, .h { & &, & & &, & & & & { width: 1px } } ");
    }
    let sheet = parse_stylesheet(&css, Origin::Author);
    assert!(
        sheet
            .diagnostics()
            .iter()
            .any(|d| d.contains("nested rule(s) dropped") && d.contains("`&` expands")),
        "{:?}",
        sheet.diagnostics().iter().take(3).collect::<Vec<_>>()
    );
    let (d, _) = doc();
    let _ = compute_styles(&d, &[&sheet]);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );

    // Pathological nesting with unbalanced braces and `&` runs never panics.
    let css = format!(".a {{ {} ", "& ".repeat(5000));
    let _ = parse_stylesheet(&css, Origin::Author);
    let css = format!(".a {{ {}{} }}", "& ".repeat(600), "{ width: 1px }");
    assert!(
        parse_stylesheet(&css, Origin::Author)
            .diagnostics()
            .iter()
            .any(|d| d.contains("nested rule dropped"))
    );
}
