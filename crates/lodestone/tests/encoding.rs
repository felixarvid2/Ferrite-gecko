//! Encoding sniffing through the public API: `file:` documents are decoded by BOM, then the
//! `<meta>` prescan, then UTF-8, and the chosen encoding is reported.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use lodestone::{AllowAll, Encoding, Engine, EngineConfig, Url, View, ViewConfig};

fn temp_file(bytes: &[u8]) -> PathBuf {
    static N: AtomicU32 = AtomicU32::new(0);
    let path = std::env::temp_dir().join(format!(
        "lodestone-enc-test-{}-{}.html",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, bytes).unwrap();
    path
}

fn new_view() -> View {
    let engine = Engine::new(EngineConfig {
        allow_file_urls: true,
        max_document_bytes: 1 << 20,
    });
    engine.create_view(
        ViewConfig {
            width: 200,
            height: 80,
            scale_factor: 1.0,
        },
        Box::new(AllowAll),
    )
}

fn load_bytes(bytes: &[u8]) -> View {
    let path = temp_file(bytes);
    let mut v = new_view();
    v.load_url(Url::from_file_path(&path).unwrap().as_str());
    let _ = std::fs::remove_file(path);
    v
}

#[test]
fn windows_1252_page_renders_the_right_text() {
    let mut bytes = b"<!DOCTYPE html><meta charset=windows-1252><title>caf".to_vec();
    bytes.push(0xE9);
    bytes.extend_from_slice(b"</title><p>caf");
    bytes.push(0xE9);
    bytes.push(0x80); // euro sign
    let v = load_bytes(&bytes);
    assert_eq!(v.document_encoding(), Some(Encoding::Windows1252));
    assert_eq!(v.document_encoding().unwrap().name(), "windows-1252");
    assert_eq!(v.title().as_deref(), Some("café"));
    assert!(v.html_source().unwrap().ends_with("<p>café\u{20AC}"));

    // The same document as an already decoded string paints identically.
    let mut reference = new_view();
    reference.load_html(
        "<!DOCTYPE html><meta charset=windows-1252><title>café</title><p>café\u{20AC}",
        Url::parse("file:///reference.html").unwrap(),
    );
    assert_eq!(reference.document_encoding(), Some(Encoding::Utf8));
    assert_eq!(v.render().rgba, reference.render().rgba);
}

#[test]
fn http_equiv_meta_default_bom_and_unsupported_label() {
    let v = load_bytes(
        b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=ISO-8859-1\"><title>\xE9</title>",
    );
    assert_eq!(v.document_encoding(), Some(Encoding::Windows1252));
    assert_eq!(v.title().as_deref(), Some("é"));

    // No BOM, no meta: UTF-8 (invalid bytes become U+FFFD).
    let v = load_bytes(b"<title>\xC3\xA9\xE9</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Utf8));
    assert_eq!(v.title().as_deref(), Some("é\u{FFFD}"));

    // A BOM wins over a conflicting meta and is stripped.
    let v = load_bytes(b"\xEF\xBB\xBF<meta charset=latin1><title>\xC3\xA9</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Utf8));
    assert_eq!(v.title().as_deref(), Some("é"));

    // UTF-16LE with a BOM.
    let mut utf16 = vec![0xFF, 0xFE];
    for u in "<title>é😀</title>".encode_utf16() {
        utf16.extend_from_slice(&u.to_le_bytes());
    }
    let v = load_bytes(&utf16);
    assert_eq!(v.document_encoding(), Some(Encoding::Utf16Le));
    assert_eq!(v.title().as_deref(), Some("é😀"));

    // Unsupported label: UTF-8, not claimed as supported.
    let v = load_bytes(b"<meta charset=shift_jis><title>a</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Utf8));
}

#[test]
fn string_documents_report_utf8_and_no_document_reports_none() {
    let mut v = new_view();
    assert_eq!(v.document_encoding(), None);
    v.load_html("<title>x</title>", Url::parse("about:blank").unwrap());
    assert_eq!(v.document_encoding(), Some(Encoding::Utf8));
}

#[test]
fn single_byte_pages_decode_by_meta_label() {
    // KOI8-R: a Russian word in the title and body.
    let koi8 = [0xD0, 0xD2, 0xC9, 0xD7, 0xC5, 0xD4];
    let mut bytes = b"<!DOCTYPE html><meta charset=koi8-r><title>".to_vec();
    bytes.extend_from_slice(&koi8);
    bytes.extend_from_slice(b"</title><p>");
    bytes.extend_from_slice(&koi8);
    let v = load_bytes(&bytes);
    assert_eq!(v.document_encoding(), Some(Encoding::Koi8R));
    assert_eq!(v.document_encoding().unwrap().name(), "KOI8-R");
    assert_eq!(v.title().as_deref(), Some("привет"));
    assert!(v.html_source().unwrap().ends_with("<p>привет"));

    // ISO-8859-2 through an alias and http-equiv: 0xA1 is U+0104.
    let v = load_bytes(
        b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=latin2\"><title>\xA1</title>",
    );
    assert_eq!(v.document_encoding(), Some(Encoding::Iso8859_2));
    assert_eq!(v.title().as_deref(), Some("\u{0104}"));

    // windows-1251 (0xC6 is U+0416) and windows-874 (0xA1 is U+0E01).
    let v = load_bytes(b"<meta charset=cp1251><title>\xC6</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Windows1251));
    assert_eq!(v.title().as_deref(), Some("\u{0416}"));
    let v = load_bytes(b"<meta charset=dos-874><title>\xA1</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Windows874));
    assert_eq!(v.title().as_deref(), Some("\u{0E01}"));

    // A multi-byte label stays unsupported.
    let v = load_bytes(b"<meta charset=gbk><title>a</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Utf8));
}
