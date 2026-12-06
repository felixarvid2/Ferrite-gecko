//! The document base URL (HTML §2.4.1 and the `<base>` element, §4.2.3).
//!
//! The base is the first `<base>` element in tree order that has an `href` attribute (a `<base>`
//! inside `<template>` contents is inert and not counted), resolved against the document URL
//! (the fallback base URL). It is used for `<img src>`, `<link href>`, `<a href>` and the
//! `@import` and `url()` of `<style>` elements and `style` attributes. When that `href` does not
//! parse, or its scheme is `data` or `javascript`, the base is the document URL: later `<base>`
//! elements are not tried. The `target` attribute of `<base>` is not used. The fragment of the
//! base is dropped by URL resolution.
//!
//! The base is recomputed by the rendering update when a mutation can change it (a child list
//! change, an `href` change or an overflowed log); a change re-resolves the images and rebuilds
//! the sheets in that update. Sheets that were already loaded by URL are kept (see
//! [`crate::stylesheets`]).
//!
//! `url()` in an external sheet resolves against that sheet's URL, not against the base: the
//! sheet parser gets the sheet URL and makes the `url()`s absolute (see
//! `lode_css::parse_stylesheet_with_base`).

use lode_dom::{Document, Mutation, MutationBatch};
use url::Url;

/// The document base URL of `doc`, whose URL is `document_url`.
pub(crate) fn document_base(doc: &Document, document_url: &Url) -> Url {
    for n in doc.descendants(doc.root()) {
        if doc.in_template_contents(n) || !doc.is_element(n, "base") {
            continue;
        }
        let Some(href) = doc.element(n).and_then(|e| e.attr("href")) else {
            continue;
        };
        // The first `<base href>` decides, whatever its value.
        let href = href.trim_matches(|c: char| c.is_ascii_whitespace());
        return match document_url.join(href) {
            Ok(url) if !matches!(url.scheme(), "data" | "javascript") => url,
            _ => document_url.clone(),
        };
    }
    document_url.clone()
}

/// Whether the mutations in `batch` can change the document base URL.
pub(crate) fn affects(batch: &MutationBatch) -> bool {
    batch.overflowed
        || batch.records.iter().any(|m| match m {
            Mutation::Attribute { name, .. } => name == "href",
            Mutation::Text { .. } | Mutation::State { .. } => false,
            // `Children` and any kind added later.
            _ => true,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "http://example.com/a/b/page.html?q#f";

    fn base_of(html: &str) -> String {
        let doc = lode_html::parse_document(html).document;
        document_base(&doc, &Url::parse(DOC).unwrap()).to_string()
    }

    #[test]
    fn first_base_with_href_wins() {
        assert_eq!(
            base_of("<base target=x><base href='/one/'><base href='/two/'>"),
            "http://example.com/one/"
        );
    }

    #[test]
    fn relative_base_resolves_against_the_document() {
        assert_eq!(base_of("<base href='sub/'>"), "http://example.com/a/b/sub/");
        assert_eq!(
            base_of("<base href=' ../up/ '>"),
            "http://example.com/a/up/"
        );
    }

    #[test]
    fn rejected_bases_fall_back_to_the_document_url() {
        for html in [
            "<base href='http://[bad'><base href='/second/'>",
            "<base href='javascript:alert(1)'>",
            "<base href='data:text/plain,x'>",
        ] {
            assert_eq!(base_of(html), DOC, "{html}");
        }
    }

    #[test]
    fn no_base_is_the_document_url() {
        assert_eq!(base_of("<p>x"), DOC);
    }

    #[test]
    fn template_contents_are_inert() {
        assert_eq!(
            base_of("<template><base href='/t/'></template><base href='/real/'>"),
            "http://example.com/real/"
        );
    }
}
