//! Behaviour tests for the tree builder plus no-panic / bounded-work checks.

use gecko_dom::{Document, NodeData};
use gecko_html::{MAX_OPEN_ELEMENTS, parse, parse_document, serialize_html5lib};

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
fn formatting_elements_are_plain_elements_without_adoption_agency() {
    // Documented simplification: `<b><i>x</b>y` yields b>i>x then y in body
    // (browsers would reopen the `i`).
    assert_eq!(
        dump("<b><i>x</b>y"),
        "| <html>\n|   <head>\n|   <body>\n|     <b>\n|       <i>\n|         \"x\"\n|     \"y\""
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
