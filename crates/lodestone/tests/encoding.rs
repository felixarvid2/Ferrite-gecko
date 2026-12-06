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
        ..EngineConfig::default()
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
    let mut v = load_bytes(&bytes);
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
fn http_equiv_meta_default_bom_and_unknown_label() {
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

    // Unknown label: UTF-8.
    let v = load_bytes(b"<meta charset=shift_jis_x><title>a</title>");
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

    // An unknown label stays UTF-8.
    let v = load_bytes(b"<meta charset=bogus><title>a</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Utf8));
}

#[test]
fn multi_byte_pages_render_the_right_text() {
    // "日本語" in Shift_JIS, EUC-JP, Big5, GBK (a plain GB2312 pair is enough: 0xB0 0xA1 is
    // U+554A), EUC-KR ("한" is 0xC7 0xD1) and ISO-2022-JP.
    let cases: [(&str, &[u8], Encoding, &str); 6] = [
        (
            "shift_jis",
            b"\x93\xFA\x96\x7B\x8C\xEA",
            Encoding::ShiftJis,
            "日本語",
        ),
        (
            "euc-jp",
            b"\xC6\xFC\xCB\xDC\xB8\xEC",
            Encoding::EucJp,
            "日本語",
        ),
        (
            "big5",
            b"\xA4\xE9\xA5\xBB\xBB\x79",
            Encoding::Big5,
            "日本語",
        ),
        ("gbk", b"\xB0\xA1", Encoding::Gbk, "啊"),
        ("euc-kr", b"\xC7\xD1", Encoding::EucKr, "한"),
        (
            "iso-2022-jp",
            b"\x1B$B$\"$$\x1B(B",
            Encoding::Iso2022Jp,
            "あい",
        ),
    ];
    for (label, text, enc, expected) in cases {
        let mut bytes = format!("<!DOCTYPE html><meta charset={label}><title>").into_bytes();
        bytes.extend_from_slice(text);
        bytes.extend_from_slice(b"</title><p>");
        bytes.extend_from_slice(text);
        let v = load_bytes(&bytes);
        assert_eq!(v.document_encoding(), Some(enc), "{label}");
        assert_eq!(v.title().as_deref(), Some(expected), "{label}");
        let source = v.html_source().unwrap();
        assert!(
            source.ends_with(&format!("<p>{expected}")),
            "{label}: {source}"
        );
    }

    // The prescan turns x-user-defined into windows-1252; `replacement` labels give U+FFFD.
    let v = load_bytes(b"<meta charset=x-user-defined><title>\x80</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Windows1252));
    assert_eq!(v.title().as_deref(), Some("\u{20AC}"));
    let v = load_bytes(b"<meta charset=iso-2022-kr><title>a</title>");
    assert_eq!(v.document_encoding(), Some(Encoding::Replacement));
    assert_eq!(v.html_source(), Some("\u{FFFD}"));
}
