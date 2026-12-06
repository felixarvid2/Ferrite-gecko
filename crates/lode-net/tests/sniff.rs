use lode_net::sniff::{
    DocumentType, ImageKind, has_nosniff, mime_essence, sniff_document, sniff_image,
    stylesheet_allowed,
};

fn h(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect()
}

fn other(s: &str) -> DocumentType {
    DocumentType::Other(s.to_string())
}

#[test]
fn essence_parsing() {
    assert_eq!(
        mime_essence("Text/HTML; charset=utf-8").as_deref(),
        Some("text/html")
    );
    assert_eq!(mime_essence(" text/css ").as_deref(), Some("text/css"));
    assert_eq!(mime_essence("text"), None);
    assert_eq!(mime_essence(""), None);
    assert_eq!(mime_essence("te xt/html"), None);
    assert_eq!(mime_essence("/html"), None);
}

#[test]
fn nosniff_header() {
    assert!(has_nosniff(&h(&[("X-Content-Type-Options", "nosniff")])));
    assert!(has_nosniff(&h(&[(
        "x-content-type-options",
        " NoSniff , other"
    )])));
    assert!(!has_nosniff(&h(&[(
        "X-Content-Type-Options",
        "other, nosniff"
    )])));
    assert!(!has_nosniff(&h(&[("X-Content-Type-Options", "no-sniff")])));
    assert!(!has_nosniff(&h(&[])));
}

#[test]
fn stylesheet_must_be_text_css_under_nosniff() {
    assert!(stylesheet_allowed(Some("text/css"), true));
    assert!(stylesheet_allowed(Some("text/css; charset=utf-8"), true));
    assert!(!stylesheet_allowed(Some("text/plain"), true));
    assert!(!stylesheet_allowed(Some("text/html"), true));
    assert!(!stylesheet_allowed(None, true));
    assert!(!stylesheet_allowed(Some("application/octet-stream"), true));
}

#[test]
fn stylesheet_without_nosniff() {
    assert!(stylesheet_allowed(Some("text/css"), false));
    assert!(stylesheet_allowed(None, false));
    assert!(stylesheet_allowed(Some(""), false));
    assert!(!stylesheet_allowed(Some("text/plain"), false));
    assert!(!stylesheet_allowed(Some("text/html"), false));
    assert!(!stylesheet_allowed(Some("image/png"), false));
}

#[test]
fn declared_html_and_text_are_taken_as_declared() {
    assert_eq!(
        sniff_document(Some("text/html; charset=utf-8"), false, b"plain words"),
        DocumentType::Html
    );
    // text/plain with HTML in it is not sniffed, with or without nosniff.
    assert_eq!(
        sniff_document(Some("text/plain"), false, b"<!DOCTYPE html><html>"),
        DocumentType::PlainText
    );
    assert_eq!(
        sniff_document(Some("text/plain; charset=utf-8"), true, b"<html><body>"),
        DocumentType::PlainText
    );
    assert_eq!(
        sniff_document(Some("application/json"), false, b"<html>"),
        other("application/json")
    );
    assert_eq!(
        sniff_document(Some("image/png"), false, b"\x89PNG\r\n\x1a\n"),
        other("image/png")
    );
}

#[test]
fn missing_or_unknown_type_sniffs_html() {
    let types = [
        None,
        Some(""),
        Some("unknown/unknown"),
        Some("application/unknown"),
        Some("*/*"),
        Some("garbage"),
    ];
    let bodies: [&[u8]; 9] = [
        b"<!DOCTYPE html><title>x</title>",
        b"  \n\t<html lang=en>",
        b"<HTML>",
        b"<!-- c --><p>",
        b"<script>1</script>",
        b"<body bgcolor=red>",
        b"<P>text",
        b"<a href=x>",
        b"<br>",
    ];
    for ct in types {
        for body in bodies {
            assert_eq!(
                sniff_document(ct, false, body),
                DocumentType::Html,
                "{ct:?} {body:?}"
            );
        }
    }
}

#[test]
fn html_signature_needs_a_tag_terminator() {
    assert_eq!(
        sniff_document(None, false, b"<HTMLX>"),
        DocumentType::PlainText
    );
    assert_eq!(
        sniff_document(None, false, b"<pre>x</pre>"),
        DocumentType::PlainText
    );
    assert_eq!(
        sniff_document(None, false, b"<?xml version=1?><a/>"),
        DocumentType::PlainText
    );
}

#[test]
fn missing_type_text_or_binary() {
    assert_eq!(
        sniff_document(None, false, b"hello\nworld\r\n"),
        DocumentType::PlainText
    );
    assert_eq!(sniff_document(None, false, b""), DocumentType::PlainText);
    assert_eq!(
        sniff_document(None, false, b"\xef\xbb\xbfhello"),
        DocumentType::PlainText
    );
    assert_eq!(
        sniff_document(None, false, b"ab\x00cd"),
        other("application/octet-stream")
    );
    assert_eq!(
        sniff_document(None, false, b"\x01\x02\x03"),
        other("application/octet-stream")
    );
    assert_eq!(
        sniff_document(None, false, b"\x89PNG\r\n\x1a\n\x00\x00"),
        other("image/png")
    );
}

#[test]
fn nosniff_disables_document_sniffing() {
    assert_eq!(
        sniff_document(None, true, b"<!DOCTYPE html>"),
        other("application/octet-stream")
    );
    assert_eq!(
        sniff_document(Some("unknown/unknown"), true, b"<html>"),
        other("application/octet-stream")
    );
    // A declared type is still honoured.
    assert_eq!(
        sniff_document(Some("text/html"), true, b"x"),
        DocumentType::Html
    );
}

#[test]
fn only_the_head_of_the_body_is_sniffed() {
    let mut body = vec![b'a'; 2000];
    body.push(0);
    assert_eq!(sniff_document(None, false, &body), DocumentType::PlainText);
}

#[test]
fn image_signatures() {
    let cases: [(&[u8], ImageKind); 7] = [
        (b"\x89PNG\r\n\x1a\n....", ImageKind::Png),
        (b"\xff\xd8\xff\xe0\x00\x10JFIF", ImageKind::Jpeg),
        (b"GIF87a....", ImageKind::Gif),
        (b"GIF89a....", ImageKind::Gif),
        (b"RIFF\x24\x00\x00\x00WEBPVP8 ", ImageKind::Webp),
        (b"BM\x36\x00\x00\x00", ImageKind::Bmp),
        (b"\xff\xd8\xff", ImageKind::Jpeg),
    ];
    for (data, kind) in cases {
        assert_eq!(sniff_image(None, false, data), Some(kind));
        // The signature wins over a wrong declared type.
        assert_eq!(sniff_image(Some("text/plain"), false, data), Some(kind));
    }
    assert_eq!(ImageKind::Webp.mime(), "image/webp");
}

#[test]
fn non_images_are_rejected() {
    assert_eq!(sniff_image(Some("image/png"), false, b"<html>"), None);
    assert_eq!(sniff_image(Some("image/png"), false, b""), None);
    assert_eq!(sniff_image(None, false, b"\x89PNG"), None);
    assert_eq!(
        sniff_image(None, false, b"RIFF\x00\x00\x00\x00WAVEfmt "),
        None
    );
    assert_eq!(sniff_image(None, false, b"GIF86a"), None);
}

#[test]
fn nosniff_images_must_declare_a_matching_type() {
    let png = b"\x89PNG\r\n\x1a\n";
    assert_eq!(
        sniff_image(Some("image/png"), true, png),
        Some(ImageKind::Png)
    );
    assert_eq!(
        sniff_image(Some("IMAGE/PNG; x=y"), true, png),
        Some(ImageKind::Png)
    );
    assert_eq!(sniff_image(Some("image/gif"), true, png), None);
    assert_eq!(sniff_image(Some("text/html"), true, png), None);
    assert_eq!(sniff_image(None, true, png), None);
    assert_eq!(
        sniff_image(Some("image/jpg"), true, b"\xff\xd8\xff\xe0"),
        Some(ImageKind::Jpeg)
    );
}
