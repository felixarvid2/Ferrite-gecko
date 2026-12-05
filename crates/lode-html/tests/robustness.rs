//! Behaviour tests for the tree builder plus no-panic / bounded-work checks.

use lode_dom::{Document, NodeData};
use lode_html::{
    MAX_OPEN_ELEMENTS, ParserOptions, parse, parse_document, parse_with_options, serialize_html5lib,
};

fn dump(s: &str) -> String {
    serialize_html5lib(&parse(s))
}

fn body_text(doc: &Document) -> String {
    doc.text_content(doc.body().unwrap())
}

#[test]
fn implied_html_head_body() {
    let d = parse("x");
    assert!(d.document_element().is_some());
    assert!(d.head().is_some());
    assert!(d.body().is_some());
    assert_eq!(body_text(&d), "x");
}

#[test]
fn head_elements_stay_in_head_before_body() {
    let d = parse("<title>t</title><meta><link><p>x");
    let head = d.head().unwrap();
    let names: Vec<_> = d
        .children(head)
        .map(|c| d.element(c).unwrap().name.clone())
        .collect();
    assert_eq!(names, ["title", "meta", "link"]);
    assert_eq!(d.title().as_deref(), Some("t"));
}

#[test]
fn void_elements_have_no_children() {
    let d = parse("<br>a<img>b<hr>c");
    for id in d.descendants(d.root()) {
        if let Some(e) = d.element(id)
            && matches!(e.name.as_str(), "br" | "img" | "hr")
        {
            assert!(d.node(id).first_child().is_none());
        }
    }
    assert_eq!(body_text(&d), "abc");
}

#[test]
fn duplicate_attributes_first_wins() {
    let out = parse_document("<p id=a id=b>");
    assert!(
        out.errors
            .iter()
            .any(|e| e.message == "duplicate-attribute")
    );
    let p = out
        .document
        .elements_by_tag_name(out.document.root(), "p")
        .next()
        .unwrap();
    assert_eq!(out.document.element(p).unwrap().attr("id"), Some("a"));
}

#[test]
fn adoption_agency_reopens_formatting_elements() {
    // `</b>` closes the `b` and the `i` is reopened for `y`.
    assert_eq!(
        dump("<b><i>x</b>y"),
        "| <html>\n|   <head>\n|   <body>\n|     <b>\n|       <i>\n|         \"x\"\n|     <i>\n|       \"y\""
    );
}

#[test]
fn table_text_is_foster_parented() {
    assert_eq!(
        dump("<table>A<tr><td>B</td></tr>C</table>"),
        "| <html>\n|   <head>\n|   <body>\n|     \"AC\"\n|     <table>\n|       <tbody>\n|         <tr>\n|           <td>\n|             \"B\""
    );
}

#[test]
fn frameset_replaces_body() {
    assert_eq!(
        dump("<frameset><frame></frameset>"),
        "| <html>\n|   <head>\n|   <frameset>\n|     <frame>"
    );
}

#[test]
fn misnested_end_tag_without_match_is_ignored() {
    assert_eq!(body_text(&parse("<div>a</span>b</div>")), "ab");
}

#[test]
fn errors_are_reported_with_offsets() {
    let out = parse_document("<p>a</span>");
    let e = out
        .errors
        .iter()
        .find(|e| e.message == "unexpected-end-tag")
        .unwrap();
    assert!(e.offset <= 11);
}

#[test]
fn serializer_handles_all_node_kinds() {
    let d = parse("<!DOCTYPE html><!--c--><p a=1>t");
    let s = serialize_html5lib(&d);
    assert!(s.starts_with("| <!DOCTYPE html>\n| <!-- c -->\n| <html>"));
    assert!(s.ends_with("|     <p>\n|       a=\"1\"\n|       \"t\""));
}

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

#[test]
fn random_byte_soup_never_panics() {
    const ALPHABET: &[&str] = &[
        "<",
        ">",
        "/",
        "!",
        "-",
        "&",
        "#",
        "\"",
        "'",
        "=",
        ";",
        "a",
        "b",
        "p",
        "div",
        "table",
        "td",
        "tr",
        "li",
        "script",
        "style",
        "title",
        "textarea",
        "x",
        "1",
        "F",
        " ",
        "\n",
        "\r",
        "\0",
        "é",
        "😀",
        "<!--",
        "-->",
        "<!DOCTYPE",
        "&amp;",
        "&#x",
        "&#",
        "</",
        "<br>",
        "<p>",
        "<html>",
        "<body>",
        "<head>",
        "</body>",
        "</html>",
        "<plaintext>",
        "<select>",
        "<option>",
        "<h1>",
        "<pre>",
        "PUBLIC",
        "SYSTEM",
        "<b>",
        "</b>",
        "<a>",
        "</a>",
        "<i>",
        "<nobr>",
        "</p>",
        "<table>",
        "</table>",
        "<tr>",
        "<td>",
        "</td>",
        "<caption>",
        "<colgroup>",
        "<col>",
        "<tbody>",
        "<frameset>",
        "<frame>",
        "</frameset>",
        "<noscript>",
        "<template>",
        "</template>",
        "<form>",
        "</form>",
        "<button>",
        "<ruby>",
        "<rt>",
        "<selectedcontent>",
        "<option selected>",
        "<optgroup>",
        "</select>",
        "<input type=hidden>",
        "<object>",
        "</object>",
    ];
    let mut rng = Lcg(0x1234_5678_9abc_def0);
    for _ in 0..2000 {
        let len = (rng.next() % 200) as usize;
        let mut s = String::new();
        for _ in 0..len {
            s.push_str(ALPHABET[(rng.next() as usize) % ALPHABET.len()]);
        }
        let out = parse_document(&s);
        let _ = serialize_html5lib(&out.document);
    }
}

#[test]
fn deep_nesting_is_capped() {
    let input = "<div>".repeat(100_000);
    let d = parse(&input);
    let divs = d.elements_by_tag_name(d.root(), "div").count();
    assert_eq!(divs, 100_000);
    let max_depth = d
        .descendants(d.root())
        .map(|n| d.ancestors(n).count())
        .max()
        .unwrap();
    assert!(max_depth <= MAX_OPEN_ELEMENTS + 2, "depth {max_depth}");
    let _ = serialize_html5lib(&d);
}

#[test]
fn many_attributes_are_bounded() {
    let mut s = String::from("<div");
    for i in 0..50_000 {
        s.push_str(&format!(" a{i}=1"));
    }
    s.push('>');
    let d = parse(&s);
    let div = d.elements_by_tag_name(d.root(), "div").next().unwrap();
    assert!(d.element(div).unwrap().attrs.len() <= 512);
}

#[test]
fn unclosed_everything_terminates() {
    for s in [
        "<script>",
        "<title>",
        "<textarea>",
        "<!--",
        "<!DOCTYPE",
        "<a b='",
        "&#",
        "<p>".repeat(50_000).as_str(),
    ] {
        let d = parse(s);
        assert!(!d.is_empty());
        assert!(matches!(d.data(d.root()), NodeData::Document));
    }
}

/// `n` rounds of misnested formatting elements, blocks and stray end tags.
fn misnested_formatting(n: usize) -> String {
    let mut s = "<div>".repeat(400);
    for i in 0..n {
        s.push_str("<b><i><a><p>x");
        s.push_str(match i % 4 {
            0 => "</b>",
            1 => "</a></i>",
            2 => "</p></b><a>",
            _ => "<div></i></b>",
        });
        s.push_str("</span></a>y");
    }
    s
}

#[test]
fn adoption_agency_worst_case_is_bounded_and_linear() {
    let time = |n: usize| {
        let input = misnested_formatting(n);
        let start = std::time::Instant::now();
        let d = parse(&input);
        let elapsed = start.elapsed();
        let depth = d
            .descendants(d.root())
            .map(|id| d.ancestors(id).count())
            .max()
            .unwrap_or(0);
        assert!(depth <= MAX_OPEN_ELEMENTS + 16, "depth {depth}");
        elapsed
    };
    let small = time(2_500);
    let large = time(10_000);
    assert!(large.as_secs() < 5, "10 000 rounds took {large:?}");
    // Loose linearity check: 4x the input must not take anywhere near 16x the time.
    assert!(
        large <= small * 10 + std::time::Duration::from_millis(250),
        "2 500 rounds: {small:?}, 10 000 rounds: {large:?}"
    );
}

#[test]
fn formatting_reconstruction_is_bounded() {
    // Many distinct formatting elements, then repeatedly closed and reopened.
    let mut s = String::from("<div>");
    for i in 0..1_000 {
        s.push_str(&format!("<b class=c{i}>"));
    }
    s.push_str(&"</div><div>x".repeat(2_000));
    let d = parse(&s);
    // At most MAX_ACTIVE_FORMATTING clones per reopened `div`.
    let bs = d.elements_by_tag_name(d.root(), "b").count();
    assert!(
        bs <= 1_000 + 2_000 * lode_html::MAX_ACTIVE_FORMATTING,
        "{bs} b elements"
    );
}

#[test]
fn processing_instruction_input_is_bounded() {
    // Placement follows the spec: before html, in head, after head and in body.
    assert_eq!(
        dump("<?a b?><html><head><?c d?></head><?e f?><body><p><?g h?></p></body></html>"),
        "| <?a b?>\n| <html>\n|   <head>\n|     <?c d?>\n|   <?e f?>\n|   <body>\n|     <p>\n|       <?g h?>"
    );

    // Long target and data (bounded memory and linear time per input byte).
    let target = "t".repeat(100_000);
    let data = "d".repeat(100_000);
    let d = parse(&format!("<?{target} {data}?>"));
    let pis: Vec<_> = d
        .descendants(d.root())
        .filter(|&n| matches!(d.data(n), NodeData::ProcessingInstruction { .. }))
        .collect();
    assert_eq!(pis.len(), 1);
    match d.data(pis[0]) {
        NodeData::ProcessingInstruction {
            target: t,
            data: dat,
        } => {
            assert_eq!(t.len(), 100_000);
            assert_eq!(dat.len(), 100_000);
        }
        _ => panic!("expected a processing instruction"),
    }

    // Many instructions, each inserted as a node.
    let s = "<?x y?>".repeat(10_000);
    let d = parse(&s);
    assert_eq!(
        d.descendants(d.root())
            .filter(|&n| matches!(d.data(n), NodeData::ProcessingInstruction { .. }))
            .count(),
        10_000
    );

    // An unterminated instruction is dropped at EOF in linear time.
    let s = format!("<?a{}", "?".repeat(200_000));
    let start = std::time::Instant::now();
    let d = parse(&s);
    assert!(matches!(d.data(d.root()), NodeData::Document));
    assert!(
        !d.descendants(d.root())
            .any(|n| matches!(d.data(n), NodeData::ProcessingInstruction { .. }))
    );
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn table_and_formatting_markup_at_the_stack_cap() {
    let mut s = "<div>".repeat(MAX_OPEN_ELEMENTS + 100);
    s.push_str(
        &"<table><caption><b>c</caption><tr><td><i>x<table><tr><td>y</td></tr></table></b></i>"
            .repeat(200),
    );
    s.push_str("<select><option>o</select><frameset><p>z");
    let d = parse(&s);
    let max_depth = d
        .descendants(d.root())
        .map(|n| d.ancestors(n).count())
        .max()
        .unwrap();
    assert!(max_depth <= MAX_OPEN_ELEMENTS + 16, "depth {max_depth}");
    assert!(body_text(&d).contains('z'));
}

#[test]
fn template_contents_are_a_separate_fragment() {
    // The template's only child is its contents; the div is inside the contents.
    assert_eq!(
        dump("<template><div>x</div></template><p>y"),
        "| <html>\n|   <head>\n|     <template>\n|       content\n|         <div>\n\
         |           \"x\"\n|   <body>\n|     <p>\n|       \"y\""
    );
    let d = parse("<body><template><div>x</div></template>");
    let t = d.elements_by_tag_name(d.root(), "template").next().unwrap();
    let contents = d.template_contents(t).unwrap();
    let div = d.child_element(contents, "div").unwrap();
    assert!(d.in_template_contents(div));
    assert_eq!(d.child_element(t, "div"), None, "not a direct child");
    assert_eq!(d.text_content(t), "x");
    // Nested templates get their own contents fragment.
    assert_eq!(
        dump("<template><template><b>x</template></template>"),
        "| <html>\n|   <head>\n|     <template>\n|       content\n|         <template>\n\
         |           content\n|             <b>\n|               \"x\"\n|   <body>"
    );
}

#[test]
fn table_content_inside_a_template_is_foster_parented_into_its_contents() {
    // The `A` is foster parented into the template contents (before the table),
    // not into the table's parent (the `div` around the template).
    assert_eq!(
        dump("<div><template><table><tr><td>cell</td></tr>A</table></template></div>"),
        "| <html>\n|   <head>\n|   <body>\n|     <div>\n|       <template>\n\
         |         content\n|           \"A\"\n|           <table>\n|             <tbody>\n\
         |               <tr>\n|                 <td>\n|                   \"cell\""
    );
}

#[test]
fn templates_are_self_contained_in_every_table_mode() {
    // Switching from "in template" to each table mode and back. The second
    // `tbody` is not in table scope (the template is a boundary), so it is
    // ignored and its `tr` is inserted after the first row.
    assert_eq!(
        dump("<template><tr><td>a</td></tr><tbody><tr><td>b</td></tr></tbody></template>"),
        "| <html>\n|   <head>\n|     <template>\n|       content\n|         <tr>\n\
         |           <td>\n|             \"a\"\n|         <tr>\n|           <td>\n\
         |             \"b\"\n|   <body>"
    );
    assert_eq!(
        dump("<template><colgroup><col></colgroup></template>"),
        "| <html>\n|   <head>\n|     <template>\n|       content\n|         <colgroup>\n\
         |           <col>\n|   <body>"
    );
    assert_eq!(
        dump("<template><caption>x</caption></template>"),
        "| <html>\n|   <head>\n|     <template>\n|       content\n|         <caption>\n\
         |           \"x\"\n|   <body>"
    );
}

#[test]
fn unclosed_templates_close_at_eof() {
    // Every open template is closed at end of file, innermost first.
    assert_eq!(
        dump("<template><template><div>"),
        "| <html>\n|   <head>\n|     <template>\n|       content\n|         <template>\n\
         |           content\n|             <div>\n|   <body>"
    );
    // A very long run of open templates still terminates and stays bounded.
    let start = std::time::Instant::now();
    let n = 10_000;
    let d = parse(&"<template>".repeat(n));
    assert_eq!(d.elements_by_tag_name(d.root(), "template").count(), n);
    let max_depth = d
        .descendants(d.root())
        .map(|id| d.ancestors(id).count())
        .max()
        .unwrap();
    assert!(
        max_depth <= 2 * (MAX_OPEN_ELEMENTS + 2),
        "depth {max_depth}"
    );
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn templates_at_the_stack_cap_stay_bounded() {
    // Templates beyond the cap are inserted but not open: their contents parse
    // in body mode and their end tags are ignored.
    let mut s = "<div>".repeat(MAX_OPEN_ELEMENTS + 100);
    s.push_str(&"<template><table><tr><td><b>x</table></template>".repeat(50));
    s.push_str("<p>y");
    let d = parse(&s);
    let templates = d.elements_by_tag_name(d.root(), "template").count();
    assert_eq!(templates, 50);
    let max_depth = d
        .descendants(d.root())
        .map(|id| d.ancestors(id).count())
        .max()
        .unwrap();
    assert!(max_depth <= MAX_OPEN_ELEMENTS + 32, "depth {max_depth}");
    assert!(body_text(&d).contains('y'));
}

#[test]
fn noscript_is_raw_text_when_scripting_is_enabled() {
    let on = ParserOptions { scripting: true };
    // In head and in body: the markup inside `noscript` is text, not elements.
    assert_eq!(
        serialize_html5lib(&parse_with_options("<noscript><b>x</b></noscript>", on)),
        "| <html>\n|   <head>\n|     <noscript>\n|       \"<b>x</b>\"\n|   <body>"
    );
    assert_eq!(
        serialize_html5lib(&parse_with_options("<p><noscript><b>x</b></noscript>", on)),
        "| <html>\n|   <head>\n|   <body>\n|     <p>\n|       <noscript>\n|         \"<b>x</b>\""
    );
    // The end tag matches ASCII case-insensitively, as the spec requires.
    assert_eq!(
        serialize_html5lib(&parse_with_options("<noscript><b>x</NOSCRIPT>y", on)),
        "| <html>\n|   <head>\n|     <noscript>\n|       \"<b>x\"\n|   <body>\n|     \"y\""
    );
    // With scripting off the same input is markup; the flag is the only difference.
    assert_eq!(
        dump("<noscript><b>x</b></noscript>"),
        // Off: `b` is not allowed in head noscript, so the body starts.
        "| <html>\n|   <head>\n|     <noscript>\n|   <body>\n|     <b>\n|       \"x\""
    );
    assert_ne!(
        serialize_html5lib(&parse("<noscript><b>x</b></noscript>")),
        serialize_html5lib(&parse_with_options("<noscript><b>x</b></noscript>", on))
    );
}

#[test]
fn noscript_raw_text_is_bounded() {
    let on = ParserOptions { scripting: true };
    // A long unterminated run is one text node: its markup creates no elements.
    let d = parse_with_options(&format!("<noscript>{}", "<b>".repeat(100_000)), on);
    assert_eq!(d.elements_by_tag_name(d.root(), "b").count(), 0);
    let noscript = d.elements_by_tag_name(d.root(), "noscript").next().unwrap();
    assert_eq!(d.text_content(noscript).len(), 300_000);

    // Many raw-text elements stay shallow and parse in linear time.
    let start = std::time::Instant::now();
    let d = parse_with_options(&"<noscript><b>x</b></noscript>".repeat(10_000), on);
    assert_eq!(d.elements_by_tag_name(d.root(), "noscript").count(), 10_000);
    assert_eq!(d.elements_by_tag_name(d.root(), "b").count(), 0);
    assert!(start.elapsed().as_secs() < 5);
}
