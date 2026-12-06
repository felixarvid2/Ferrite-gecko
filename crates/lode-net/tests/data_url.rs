use lode_net::Url;
use lode_net::data_url::{
    DataUrlError, decode_data_url, decode_data_url_input, forgiving_base64_decode, parse_mime_type,
};
use lode_net::limits::MAX_DATA_URL_BYTES;

fn dec(s: &str) -> Result<(String, Vec<u8>), DataUrlError> {
    let url = Url::parse(s).unwrap();
    decode_data_url(&url, MAX_DATA_URL_BYTES).map(|d| (d.mime.to_string(), d.body))
}

fn ok(s: &str, mime: &str, body: &[u8]) {
    let (m, b) = dec(s).unwrap_or_else(|e| panic!("{s}: {e}"));
    assert_eq!(m, mime, "{s}");
    assert_eq!(b, body, "{s}");
}

const FALLBACK: &str = "text/plain;charset=US-ASCII";

/// Cases of the web-platform-tests `data-urls.json` that follow from the specification text.
#[test]
fn wpt_vectors() {
    ok("data://test/,X", FALLBACK, b"X");
    ok("data:,X", FALLBACK, b"X");
    ok("data:,X#X", FALLBACK, b"X");
    ok("data:,%FF", FALLBACK, &[0xFF]);
    ok("data:text/plain,X", "text/plain", b"X");
    ok("data:TEXT/PLAIN,X", "text/plain", b"X");
    ok("data:text/plain;charset=x,X", "text/plain;charset=x", b"X");
    ok(
        "data:text/plain ;charset=x ;charset=y,X",
        "text/plain;charset=x",
        b"X",
    );
    ok(
        "data:application/javascript,X",
        "application/javascript",
        b"X",
    );
    ok("data:;charset=x,X", "text/plain;charset=x", b"X");
    ok("data:;base64,WA", FALLBACK, b"X");
    ok("data:;base64;base64,WA", "text/plain", b"X");
    ok("data:text/plain;base64,WA==", "text/plain", b"X");
    ok("data:text/plain;BASE64,WA==", "text/plain", b"X");
    ok("data:text/plain;  base64,WA==", "text/plain", b"X");
    ok("data:text/plain;base64,W A\n=\t=", "text/plain", b"X");
    ok("data:text/plain;base64,%57%41%3D%3D", "text/plain", b"X");
    ok("data:;base64,%2B%2F", FALLBACK, &[0xFB]);
    ok(
        "data:text/plain;charset=\"x\",X",
        "text/plain;charset=x",
        b"X",
    );
    ok(
        "data:text/plain;charset=\"x y\",X",
        "text/plain;charset=\"x y\"",
        b"X",
    );
    // Only the last `;base64` is the marker; the earlier one stays a (valueless, dropped) parameter.
    ok("data:text/plain;base64;base64,WA", "text/plain", b"X");
    // The query belongs to the data, the fragment does not.
    ok("data:,a?b=c#d", FALLBACK, b"a?b=c");
}

#[test]
fn empty_and_missing_parts() {
    ok("data:,", FALLBACK, b"");
    ok("data:text/html,", "text/html", b"");
    ok("data:;base64,", FALLBACK, b"");
    assert_eq!(dec("data:"), Err(DataUrlError::NoComma));
    assert_eq!(dec("data:text/plain"), Err(DataUrlError::NoComma));
    assert_eq!(dec("data:text/plain;base64"), Err(DataUrlError::NoComma));
    // A body "," with a comma inside the body keeps it.
    ok("data:,a,b", FALLBACK, b"a,b");
}

#[test]
fn invalid_media_types_fall_back() {
    for s in [
        "data:text,X",
        "data:/plain,X",
        "data:te xt/plain,X",
        "data:text/pl ain,X",
        "data:text/,X",
        "data:text/plain/x,X",
    ] {
        ok(s, FALLBACK, b"X");
    }
}

#[test]
fn invalid_base64() {
    for s in [
        "data:;base64,W",
        "data:;base64,WAAAA",
        "data:;base64,@@@@",
        "data:;base64,AA=",
        "data:;base64,A=A=",
        "data:;base64,====",
        "data:;base64,=",
        "data:;base64,AA===",
        "data:;base64,AAA-",
        "data:;base64,AAA_",
        "data:;base64,AA\u{e9}A",
    ] {
        assert_eq!(dec(s), Err(DataUrlError::InvalidBase64), "{s}");
    }
    // Valid despite unused trailing bits (forgiving).
    ok("data:;base64,WB==", FALLBACK, b"X");
    ok("data:;base64,AA==", FALLBACK, &[0]);
    ok("data:;base64,AAA=", FALLBACK, &[0, 0]);
    ok("data:;base64,AAAA", FALLBACK, &[0, 0, 0]);
    ok("data:;base64,AAA", FALLBACK, &[0, 0]);
    ok("data:;base64,/+/+", FALLBACK, &[0xFF, 0xEF, 0xFE]);
    ok(
        "data:;base64,SGVsbG8sIFdvcmxkIQ==",
        FALLBACK,
        b"Hello, World!",
    );
}

#[test]
fn base64_decoder_direct() {
    assert_eq!(forgiving_base64_decode(b"", 0), Ok(vec![]));
    assert_eq!(forgiving_base64_decode(b" \t\n ", 0), Ok(vec![]));
    assert_eq!(forgiving_base64_decode(b"TWFu", 3), Ok(b"Man".to_vec()));
    assert_eq!(forgiving_base64_decode(b"TWE=", 2), Ok(b"Ma".to_vec()));
    assert_eq!(forgiving_base64_decode(b"TQ==", 1), Ok(b"M".to_vec()));
    assert_eq!(
        forgiving_base64_decode(b"TWFu", 2),
        Err(DataUrlError::TooLarge { limit: 2 })
    );
    // A non-ASCII byte and a NUL are rejected, not skipped.
    assert_eq!(
        forgiving_base64_decode(&[b'A', b'A', 0xC3, 0xA9], 100),
        Err(DataUrlError::InvalidBase64)
    );
    assert_eq!(
        forgiving_base64_decode(&[b'A', b'A', 0, b'A'], 100),
        Err(DataUrlError::InvalidBase64)
    );
}

#[test]
fn size_limit() {
    let url = Url::parse("data:text/plain,0123456789").unwrap();
    assert_eq!(decode_data_url(&url, 10).unwrap().body.len(), 10);
    assert_eq!(
        decode_data_url(&url, 9),
        Err(DataUrlError::TooLarge { limit: 9 })
    );
    assert_eq!(
        decode_data_url(&url, 0),
        Err(DataUrlError::TooLarge { limit: 0 })
    );
    // Percent escapes count by decoded size.
    let esc = Url::parse("data:,%41%41%41").unwrap();
    assert_eq!(decode_data_url(&esc, 3).unwrap().body, b"AAA");
    assert!(decode_data_url(&esc, 2).is_err());

    // A huge declared payload is rejected by the limit, whatever its encoding.
    let big = format!("data:;base64,{}", "A".repeat(4_000_000));
    let url = Url::parse(&big).unwrap();
    assert_eq!(
        decode_data_url(&url, 1000),
        Err(DataUrlError::TooLarge { limit: 1000 })
    );
    assert_eq!(
        decode_data_url(&url, 3_000_000).unwrap().body.len(),
        3_000_000
    );
    let pct = format!("data:,{}", "%41".repeat(100_000));
    let url = Url::parse(&pct).unwrap();
    assert_eq!(
        decode_data_url(&url, 10),
        Err(DataUrlError::TooLarge { limit: 10 })
    );
    // Whitespace padding cannot hide size: it is counted before removal only as input, and the
    // decoded size is what the limit bounds.
    let spaced = format!("data:;base64,{}", "AAAA ".repeat(1000));
    let url = Url::parse(&spaced).unwrap();
    assert_eq!(decode_data_url(&url, 3000).unwrap().body.len(), 3000);
    assert!(decode_data_url(&url, 2999).is_err());
}

#[test]
fn non_ascii() {
    // The URL parser percent-encodes non-ASCII to UTF-8 bytes; the body is those bytes.
    ok(
        "data:text/plain;charset=utf-8,é€",
        "text/plain;charset=utf-8",
        "é€".as_bytes(),
    );
    ok("data:,\u{1F600}", FALLBACK, "\u{1F600}".as_bytes());
    // Non-ASCII in the media type is not a token (after URL encoding it is `%C3%A9`, whose
    // percent sign is a token character, so it parses as a (useless) type, never as a panic).
    let (m, _) = dec("data:é/plain,x").unwrap();
    assert_eq!(m, "%c3%a9/plain");
    // The processor on raw strings (no URL parser in front): non-ASCII media types fail to parse.
    let d = decode_data_url_input("é/plain,x", 10).unwrap();
    assert_eq!(d.mime.to_string(), FALLBACK);
    // Lone `%` and bad escapes are copied.
    ok("data:,%", FALLBACK, b"%");
    ok("data:,%zz%4", FALLBACK, b"%zz%4");
    ok("data:,100%25", FALLBACK, b"100%");
}

#[test]
fn not_data() {
    let url = Url::parse("https://a.test/,x").unwrap();
    assert_eq!(decode_data_url(&url, 10), Err(DataUrlError::NotDataUrl));
    let url = Url::parse("about:blank").unwrap();
    assert_eq!(decode_data_url(&url, 10), Err(DataUrlError::NotDataUrl));
}

#[test]
fn mime_parser() {
    let m = parse_mime_type("  Text/HTML ; Charset=UTF-8 ; a=\"b\\\"c\\\\d\" ; Charset=ignored ")
        .unwrap();
    assert_eq!(m.essence(), "text/html");
    assert_eq!(m.parameter("charset"), Some("UTF-8"));
    assert_eq!(m.parameter("a"), Some("b\"c\\d"));
    assert_eq!(m.parameters.len(), 2);
    assert_eq!(m.to_string(), "text/html;charset=UTF-8;a=\"b\\\"c\\\\d\"");
    // Round trip.
    assert_eq!(parse_mime_type(&m.to_string()).as_ref(), Some(&m));

    for bad in [
        "",
        "text",
        "text/",
        "/x",
        "a b/c",
        "a/b c",
        "a/b/c",
        "t\u{e9}/x",
    ] {
        assert_eq!(parse_mime_type(bad), None, "{bad:?}");
    }
    // Parameter oddities: empty names/values, missing '=', stray ';', unterminated quote.
    assert_eq!(parse_mime_type("a/b;;;").unwrap().to_string(), "a/b");
    assert_eq!(parse_mime_type("a/b;x").unwrap().to_string(), "a/b");
    assert_eq!(parse_mime_type("a/b;x=").unwrap().to_string(), "a/b");
    assert_eq!(parse_mime_type("a/b;=x").unwrap().to_string(), "a/b");
    assert_eq!(
        parse_mime_type("a/b;x= ;y=1").unwrap().to_string(),
        "a/b;y=1"
    );
    assert_eq!(parse_mime_type("a/b;x=\"y").unwrap().to_string(), "a/b;x=y");
    assert_eq!(
        parse_mime_type("a/b;x=\"\"").unwrap().to_string(),
        "a/b;x=\"\""
    );
    assert_eq!(
        parse_mime_type("a/b;x=\"y\"z;w=1").unwrap().to_string(),
        "a/b;x=y;w=1"
    );
    // A value with a character outside the quoted-string token set is dropped.
    assert_eq!(parse_mime_type("a/b;x=\u{100}").unwrap().to_string(), "a/b");
    assert_eq!(
        parse_mime_type("a/b;x=\"\u{100}\"").unwrap().to_string(),
        "a/b"
    );
}
