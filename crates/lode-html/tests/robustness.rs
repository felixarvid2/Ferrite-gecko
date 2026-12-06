//! Behaviour tests for the tree builder plus no-panic / bounded-work checks.

use lode_dom::{Document, NodeData};
use lode_html::{
    MAX_OPEN_ELEMENTS, ParserOptions, parse, parse_document, parse_fragment,
    parse_fragment_with_options, parse_with_options, serialize_html5lib,
    serialize_html5lib_fragment,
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

// ---- fragment parsing (section 13.4) ----

fn dump_fragment(context: &str, s: &str) -> String {
    serialize_html5lib_fragment(&parse_fragment(context, s).document)
}

#[test]
fn fragment_context_sets_the_insertion_mode() {
    // A table context starts in "in table": a `tr` implies a `tbody`.
    assert_eq!(
        dump_fragment("table", "<tr><td>x"),
        "| <tbody>\n|   <tr>\n|     <td>\n|       \"x\""
    );
    // A row context starts in "in row": the stray end tag is ignored.
    assert_eq!(dump_fragment("tr", "</tr><td>x"), "| <td>\n|   \"x\"");
    // A cell context starts in "in cell": the stray `</table>` is ignored.
    assert_eq!(dump_fragment("td", "</table><div>x"), "| <div>\n|   \"x\"");
    // A body context starts in "in body".
    assert_eq!(dump_fragment("body", "<body><p>x"), "| <p>\n|   \"x\"");
    // A `div` context starts in "in body" and a `body` start tag is ignored.
    assert_eq!(dump_fragment("div", "<span><body>"), "| <span>");
    // An `html` context starts "before head", so the implied head and body exist.
    assert_eq!(
        dump_fragment("html", "<body>x"),
        "| <head>\n| <body>\n|   \"x\""
    );
}

#[test]
fn fragment_context_sets_the_tokenizer_state() {
    // RCDATA: tags are text.
    assert_eq!(dump_fragment("title", "a<b>c"), "| \"a<b>c\"");
    assert_eq!(dump_fragment("textarea", "<em>c</em>"), "| \"<em>c</em>\"");
    // RAWTEXT: character references are not decoded.
    assert_eq!(dump_fragment("style", "a&amp;b"), "| \"a&amp;b\"");
    assert_eq!(dump_fragment("xmp", "a<b>"), "| \"a<b>\"");
    // Script data: without a `<script>` start tag the end tag is only text.
    assert_eq!(dump_fragment("script", "a</script>b"), "| \"a</script>b\"");
    // PLAINTEXT: even its end tag is text.
    assert_eq!(
        dump_fragment("plaintext", "</plaintext>x"),
        "| \"</plaintext>x\""
    );
    // Anything else starts in the data state.
    assert_eq!(dump_fragment("div", "a<b>c"), "| \"a\"\n| <b>\n|   \"c\"");
}

#[test]
fn fragment_context_select_ignores_input_and_select() {
    // "Fragment case": `input` and `select` start tags are ignored, but other
    // start tags are inserted (13.2.6.4.7).
    assert_eq!(dump_fragment("select", "<input><option>"), "| <option>");
    assert_eq!(dump_fragment("select", "<select><option>"), "| <option>");
    assert_eq!(
        dump_fragment("select", "<keygen><textarea><option>"),
        "| <keygen>\n| <textarea>\n|   \"<option>\""
    );
}

#[test]
fn fragment_context_form_sets_the_form_element_pointer() {
    // The context element is the form element pointer, so a nested form is a
    // parse error and is ignored.
    assert_eq!(
        dump_fragment("form", "<form><input name=q>"),
        "| <input>\n|   name=\"q\""
    );
}

#[test]
fn fragment_context_template_keeps_nested_forms() {
    // The parser is parsing template contents, so form start tags do not set the
    // form element pointer: a nested form is kept.
    assert_eq!(
        dump_fragment("template", "<form><form>"),
        "| <form>\n|   <form>"
    );
    // A template in the input is inserted with its contents (the context itself
    // is not part of the fragment output).
    assert_eq!(
        dump_fragment("template", "<template><div>x</div></template>"),
        "| <template>\n|   content\n|     <div>\n|       \"x\""
    );
}

#[test]
fn fragment_context_annotation_xml_integration_point() {
    // A MathML `annotation-xml` context element without an `encoding`
    // attribute is not an HTML integration point: `figure` is not a breakout
    // tag, so it becomes a MathML element.
    assert_eq!(
        dump_fragment("math annotation-xml", "<figure></figure>"),
        "| <math figure>"
    );
    // With `encoding="text/html"` or `"application/xhtml+xml"` it is one, so
    // the start tag is inserted in the HTML namespace.
    assert_eq!(
        dump_fragment(
            r#"math annotation-xml encoding="text/html""#,
            "<figure></figure>"
        ),
        "| <figure>"
    );
    assert_eq!(
        dump_fragment(
            "math annotation-xml encoding=application/xhtml+xml",
            "<figure></figure>"
        ),
        "| <figure>"
    );
    // The value is matched ASCII case-insensitively; surrounding whitespace
    // makes it something else.
    assert_eq!(
        dump_fragment(
            r#"math annotation-xml encoding="Text/htmL""#,
            "<figure></figure>"
        ),
        "| <figure>"
    );
    assert_eq!(
        dump_fragment(
            r#"math annotation-xml encoding=" text/html ""#,
            "<figure></figure>"
        ),
        "| <math figure>"
    );
    // Any other encoding value does not make it an integration point.
    assert_eq!(
        dump_fragment(
            r#"math annotation-xml encoding="application/svg+xml""#,
            "<figure></figure>"
        ),
        "| <math figure>"
    );
    // The attribute only matters on a MathML `annotation-xml` context: other
    // foreign contexts keep the foreign rules.
    assert_eq!(
        dump_fragment(r#"math math encoding="text/html""#, "<figure></figure>"),
        "| <math figure>"
    );
    assert_eq!(
        dump_fragment(r#"svg path encoding="text/html""#, "<figure></figure>"),
        "| <svg figure>"
    );
}

#[test]
fn fragment_context_attributes_follow_start_tag_syntax() {
    // Unquoted and single-quoted values are accepted.
    assert_eq!(
        dump_fragment("math annotation-xml encoding=text/html", "<figure>"),
        "| <figure>"
    );
    assert_eq!(
        dump_fragment("math annotation-xml encoding='text/html'", "<figure>"),
        "| <figure>"
    );
    // Character references in the value are decoded as in a start tag.
    assert_eq!(
        dump_fragment(
            r#"math annotation-xml encoding="text&#x2F;html""#,
            "<figure>"
        ),
        "| <figure>"
    );
    // The first of two `encoding` attributes wins (HTML drops duplicates).
    assert_eq!(
        dump_fragment(
            r#"math annotation-xml encoding="text/html" encoding="application/svg+xml""#,
            "<figure>"
        ),
        "| <figure>"
    );
    assert_eq!(
        dump_fragment(
            r#"math annotation-xml encoding="application/svg+xml" encoding="text/html""#,
            "<figure>"
        ),
        "| <math figure>"
    );
    // Other attributes and leading whitespace before the local name are fine.
    assert_eq!(
        dump_fragment(
            "math \tannotation-xml class=x encoding=\"text/html\"",
            "<figure>"
        ),
        "| <figure>"
    );
}

#[test]
fn fragment_context_attributes_are_bounded() {
    let start = std::time::Instant::now();
    // The first 512 attributes are kept: an `encoding` among them counts.
    let context = format!(
        r#"math annotation-xml encoding="text/html"{}"#,
        " a=b".repeat(100_000)
    );
    assert_eq!(dump_fragment(&context, "<figure>"), "| <figure>");
    // Beyond the cap the tokenizer drops the attribute, so it does not count.
    let attrs: String = (0..100_000).map(|i| format!(" a{i}=b")).collect();
    let context = format!(r#"math annotation-xml{attrs} encoding="text/html""#);
    assert_eq!(dump_fragment(&context, "<figure>"), "| <math figure>");
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn fragment_null_characters() {
    // "In body" ignores U+0000 NULLs in a run.
    assert_eq!(dump_fragment("div", "\0a\0b"), "| \"ab\"");
    // RCDATA and RAWTEXT replace them with U+FFFD.
    assert_eq!(dump_fragment("textarea", "\0a"), "| \"\u{fffd}a\"");
    assert_eq!(dump_fragment("style", "\0a"), "| \"\u{fffd}a\"");
}

#[test]
fn fragment_scripting_option() {
    // `noscript` is raw text only when scripting is enabled.
    let on = ParserOptions { scripting: true };
    let raw = serialize_html5lib_fragment(
        &parse_fragment_with_options("noscript", "<b>x</b>", on).document,
    );
    assert_eq!(raw, "| \"<b>x</b>\"");
    let parsed = serialize_html5lib_fragment(&parse_fragment("noscript", "<b>x</b>").document);
    assert_eq!(parsed, "| <b>\n|   \"x\"");
}

#[test]
fn fragment_deep_and_wide_input_is_bounded() {
    // A very deep run of `div` start tags stays within the open-element cap and
    // completes in bounded time.
    let start = std::time::Instant::now();
    let deep = "<div>".repeat(MAX_OPEN_ELEMENTS * 4);
    let d = parse_fragment("div", &deep).document;
    let max_depth = d
        .descendants(d.root())
        .map(|id| d.ancestors(id).count())
        .max()
        .unwrap_or(0);
    assert!(max_depth <= MAX_OPEN_ELEMENTS + 4, "depth {max_depth}");

    // A long unterminated raw-text run is one text node and creates no elements.
    let raw = format!("<title>{}", "<b>".repeat(100_000));
    let d = parse_fragment("title", &raw).document;
    assert_eq!(d.elements_by_tag_name(d.root(), "b").count(), 0);
    assert_eq!(d.text_content(d.document_element().unwrap()).len(), 300_007);

    // Wide input: 10 000 rows in a table context, all appended in order.
    let wide = "<tr><td>x".repeat(10_000);
    let d = parse_fragment("table", &wide).document;
    assert_eq!(d.elements_by_tag_name(d.root(), "tr").count(), 10_000);
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn fragment_stray_end_tags_do_not_panic() {
    // End tags for elements that are not open, in every insertion mode, are
    // recoverable parse errors, not panics.
    for context in [
        "div",
        "table",
        "tbody",
        "tr",
        "td",
        "caption",
        "colgroup",
        "select",
        "head",
        "body",
        "html",
        "frameset",
        "template",
        "form",
        "textarea",
        "title",
        "plaintext",
        "xmp",
    ] {
        let input = "</table></tbody></tr></td></caption></colgroup></html></body></p></b></form>\
                     </template></select></frameset>x";
        let out = parse_fragment(context, input);
        assert!(
            out.errors.len() <= 1000,
            "{context}: {} errors",
            out.errors.len()
        );
    }
}

#[test]
fn foreign_content_is_bounded_and_does_not_panic() {
    let start = std::time::Instant::now();

    // Deep SVG nesting stays within the open-element cap.
    let deep = format!("<svg>{}", "<g>".repeat(MAX_OPEN_ELEMENTS * 4));
    let d = parse(&deep);
    let depth = d
        .elements_by_tag_name(d.root(), "g")
        .map(|id| d.ancestors(id).count())
        .max()
        .unwrap_or(0);
    assert!(depth <= MAX_OPEN_ELEMENTS + 2, "depth {depth}");

    // Every breakout `p` pops back out of foreign content and is inserted.
    let breakout = format!("<svg><g>{}", "<p>".repeat(10_000));
    let d = parse(&breakout);
    assert_eq!(d.elements_by_tag_name(d.root(), "p").count(), 10_000);
    assert_eq!(d.elements_by_tag_name(d.root(), "g").count(), 1);

    // Unclosed CDATA sections and MathML/SVG end tags are recoverable.
    for input in [
        "<svg><![CDATA[",
        "<svg><![CDATA[a]]",
        "<svg><![CDATA[a]]]]>",
        "<math><mi></math>",
        "<svg><foreignObject><p></svg></p>",
        "<math><annotation-xml><svg><desc></math>",
        "<svg><template><template>",
        "<svg><lineargradient><foreignobject></svg>",
    ] {
        let out = parse_document(input);
        assert!(out.errors.len() <= 1000);
    }

    // A huge foreign attribute set is capped by the tokenizer.
    let attrs = " xlink:href=a".repeat(2_000);
    let out = parse_document(&format!("<svg{attrs}>"));
    assert!(out.errors.len() <= 2000, "{} errors", out.errors.len());

    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn foreign_content_adjustments() {
    // SVG tag-name adjustments and namespace prefixes in the dump.
    assert_eq!(
        dump("<svg><lineargradient></lineargradient></svg>"),
        "| <html>\n|   <head>\n|   <body>\n|     <svg svg>\n|       <svg linearGradient>"
    );
    // The MathML `definitionurl` adjustment, then the foreign attributes.
    assert_eq!(
        dump("<math definitionurl=a xlink:href=b>"),
        "| <html>\n|   <head>\n|   <body>\n|     <math math>\n|       definitionURL=\"a\"\n|       xlink href=\"b\""
    );
    // HTML integration points: a start tag in an SVG `foreignObject` is HTML.
    assert_eq!(
        dump("<svg><foreignObject><div></div></foreignObject></svg>"),
        "| <html>\n|   <head>\n|   <body>\n|     <svg svg>\n|       <svg foreignObject>\n|         <div>"
    );
    // A MathML text integration point lets `p` in as HTML.
    assert_eq!(
        dump("<math><mtext><p></p></mtext></math>"),
        "| <html>\n|   <head>\n|   <body>\n|     <math math>\n|       <math mtext>\n|         <p>"
    );
}
