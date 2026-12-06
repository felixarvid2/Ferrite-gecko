//! `parse_stylesheet_with_base`: `url()` in a sheet resolves against the sheet's URL while
//! parsing, so computed styles hold absolute URLs.

use lode_css::*;
use lode_dom::{Attribute, Document};

fn urls(css: &str, base: Option<&str>) -> Vec<Option<String>> {
    let mut d = Document::new();
    let root = d.root();
    let html = d.create_element("html", vec![]);
    d.append_child(root, html).unwrap();
    let body = d.create_element("body", vec![]);
    d.append_child(html, body).unwrap();
    let div = d.create_element("div", vec![Attribute::new("class", "a")]);
    d.append_child(body, div).unwrap();
    let base = base.map(|b| url::Url::parse(b).unwrap());
    let sheet = parse_stylesheet_with_base(css, Origin::Author, &[], base.as_ref());
    let styles = compute_styles(&d, &[&sheet]);
    styles
        .get(div)
        .unwrap()
        .background_urls
        .iter()
        .map(|u| u.as_deref().map(str::to_string))
        .collect()
}

fn a(s: &str) -> Option<String> {
    Some(s.to_string())
}

#[test]
fn urls_resolve_against_the_base() {
    let base = Some("http://x.test/css/s.css");
    for decl in [
        "background-image:url(img/p.png)",
        "background-image:url(\"img/p.png\")",
        "background-image:URL( 'img/p.png' )",
        "background:url(img/p.png) no-repeat",
    ] {
        assert_eq!(
            urls(&format!(".a{{{decl}}}"), base),
            vec![a("http://x.test/css/img/p.png")],
            "{decl}"
        );
    }
    assert_eq!(
        urls(
            ".a{background-image:url(../p.png), url(/r.png), url(data:image/png;base64,AA==)}",
            base
        ),
        vec![
            a("http://x.test/p.png"),
            a("http://x.test/r.png"),
            a("data:image/png;base64,AA==")
        ]
    );
}

#[test]
fn without_a_base_urls_stay_as_written_and_empty_stays_invalid() {
    assert_eq!(
        urls(".a{background-image:url(img/p.png)}", None),
        vec![a("img/p.png")]
    );
    // An empty `url()` stays invalid with a base, too.
    assert_eq!(
        urls(
            ".a{background-image:url(\"\")}",
            Some("http://x.test/s.css")
        ),
        Vec::<Option<String>>::new()
    );
}
