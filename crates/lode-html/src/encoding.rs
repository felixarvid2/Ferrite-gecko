//! Encoding sniffing and decoding: bytes in, `String` out, for the HTML parser.
//!
//! [`decode`] follows the "determine the character encoding" steps of WHATWG HTML 13.2.3.1 as far
//! as the loader has information: a byte order mark wins and is stripped; otherwise the
//! "prescan a byte stream to determine its encoding" algorithm (13.2.3.2) looks at the first
//! 1024 bytes for `<meta charset>` / `<meta http-equiv="content-type" content="...charset=...">`;
//! otherwise the document is UTF-8.
//!
//! # Supported encodings
//! UTF-8, UTF-16LE, UTF-16BE and windows-1252, with the full WHATWG Encoding label lists for
//! those four ("get an encoding": ASCII whitespace trimmed, ASCII case-insensitive). The decoders
//! are the Encoding standard's: UTF-8 replaces each maximal subpart of an ill-formed sequence with
//! one U+FFFD, UTF-16 pairs surrogates and replaces lone ones (and a trailing odd byte) with
//! U+FFFD, windows-1252 uses the standard's 0x80-0x9F table.
//!
//! # Not supported
//! * Every other encoding (Shift_JIS, GBK, EUC-KR, ISO-8859-2 ...). A meta label that is not one
//!   of the four supported encodings' labels is treated like an invalid label: the prescan ignores
//!   that `<meta>` and goes on, and without a usable meta the result is UTF-8. The text of such a
//!   page is therefore decoded as UTF-8 (non-ASCII bytes usually become U+FFFD); it is not
//!   reported as supported. `x-user-defined` is likewise unsupported.
//! * The default without BOM and meta is UTF-8; real browsers use a locale-dependent default or
//!   statistical detection.
//! * An HTTP `Content-Type` charset (it would take precedence over the prescan): the engine has
//!   no networking, and `file:` loads have no headers.
//! * The "change the encoding" algorithm for a `<meta charset>` found after the first 1024 bytes
//!   during parsing; such a meta is ignored (the document stays in the encoding chosen here).
//! * Per spec, a UTF-16 label found by the prescan means UTF-8 (the bytes are evidently ASCII
//!   compatible), so UTF-16 is only chosen by a BOM.
//!
//! # Robustness
//! The prescan reads at most [`PRESCAN_LIMIT`] bytes with a single forward pass (every loop
//! advances); decoding is linear, with output at most 3 bytes per input byte.

/// The number of leading bytes the prescan looks at (the spec's recommended 1024).
pub const PRESCAN_LIMIT: usize = 1024;

/// An encoding this engine can decode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

impl Encoding {
    /// The canonical name from the Encoding standard (`"UTF-8"`, `"UTF-16LE"`, `"UTF-16BE"`,
    /// `"windows-1252"`).
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf16Le => "UTF-16LE",
            Encoding::Utf16Be => "UTF-16BE",
            Encoding::Windows1252 => "windows-1252",
        }
    }

    /// "Get an encoding" (Encoding standard) restricted to the supported encodings: trims ASCII
    /// whitespace and matches the label ASCII case-insensitively. `None` for an invalid label
    /// and for labels of encodings that are not supported.
    pub fn from_label(label: &str) -> Option<Encoding> {
        from_label_bytes(label.as_bytes())
    }
}

fn is_ws(b: u8) -> bool {
    matches!(b, 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

fn from_label_bytes(label: &[u8]) -> Option<Encoding> {
    let start = label.iter().position(|&b| !is_ws(b))?;
    let end = label.iter().rposition(|&b| !is_ws(b))? + 1;
    let label = &label[start..end];
    if label.len() > 32 {
        return None; // longer than every label
    }
    let mut buf = [0u8; 32];
    let lower = &mut buf[..label.len()];
    lower.copy_from_slice(label);
    lower.make_ascii_lowercase();
    Some(match &*lower {
        b"unicode-1-1-utf-8" | b"unicode11utf8" | b"unicode20utf8" | b"utf-8" | b"utf8"
        | b"x-unicode20utf8" => Encoding::Utf8,
        b"unicodefffe" | b"utf-16be" => Encoding::Utf16Be,
        b"csunicode" | b"iso-10646-ucs-2" | b"ucs-2" | b"unicode" | b"unicodefeff" | b"utf-16"
        | b"utf-16le" => Encoding::Utf16Le,
        b"ansi_x3.4-1968" | b"ascii" | b"cp1252" | b"cp819" | b"csisolatin1" | b"ibm819"
        | b"iso-8859-1" | b"iso-ir-100" | b"iso8859-1" | b"iso88591" | b"iso_8859-1"
        | b"iso_8859-1:1987" | b"l1" | b"latin1" | b"us-ascii" | b"windows-1252" | b"x-cp1252" => {
            Encoding::Windows1252
        }
        _ => return None,
    })
}

/// Decodes `bytes` as an HTML document: BOM, then meta prescan, then UTF-8. Returns the text and
/// the encoding that was used. Never fails: malformed input becomes U+FFFD.
pub fn decode(bytes: &[u8]) -> (String, Encoding) {
    let (encoding, bom_len) = sniff(bytes);
    let body = &bytes[bom_len..];
    let text = match encoding {
        Encoding::Utf8 => decode_utf8(body),
        Encoding::Utf16Le => decode_utf16(body, false),
        Encoding::Utf16Be => decode_utf16(body, true),
        Encoding::Windows1252 => decode_windows_1252(body),
    };
    (text, encoding)
}

/// The encoding for `bytes` and the length of the BOM to skip (0 when there is none).
pub fn sniff(bytes: &[u8]) -> (Encoding, usize) {
    match bytes {
        [0xEF, 0xBB, 0xBF, ..] => (Encoding::Utf8, 3),
        [0xFF, 0xFE, ..] => (Encoding::Utf16Le, 2),
        [0xFE, 0xFF, ..] => (Encoding::Utf16Be, 2),
        _ => (
            prescan(&bytes[..bytes.len().min(PRESCAN_LIMIT)]).unwrap_or(Encoding::Utf8),
            0,
        ),
    }
}

/// What the `charset` variable of the prescan holds.
#[derive(Copy, Clone)]
enum Charset {
    Null,
    Failure,
    Enc(Encoding),
}

enum Attr {
    /// A name and value (both lowercased, as the algorithm builds them).
    Got(Vec<u8>, Vec<u8>),
    /// The tag ended (`>`); the position is at it.
    End,
    /// The input ended.
    Eof,
}

/// "Get an attribute" (13.2.3.2).
fn get_attribute(b: &[u8], pos: &mut usize) -> Attr {
    while b.get(*pos).is_some_and(|&c| is_ws(c) || c == b'/') {
        *pos += 1;
    }
    match b.get(*pos) {
        None => return Attr::Eof,
        Some(b'>') => return Attr::End,
        _ => {}
    }
    let mut name = Vec::new();
    let mut value = Vec::new();
    loop {
        let Some(&c) = b.get(*pos) else {
            return Attr::Eof;
        };
        match c {
            b'=' if !name.is_empty() => {
                *pos += 1;
                break;
            }
            c if is_ws(c) => {
                while b.get(*pos).is_some_and(|&c| is_ws(c)) {
                    *pos += 1;
                }
                match b.get(*pos) {
                    None => return Attr::Eof,
                    Some(b'=') => {
                        *pos += 1;
                        break;
                    }
                    Some(_) => return Attr::Got(name, value),
                }
            }
            b'/' | b'>' => return Attr::Got(name, value),
            c => {
                name.push(c.to_ascii_lowercase());
                *pos += 1;
            }
        }
    }
    // The value.
    while b.get(*pos).is_some_and(|&c| is_ws(c)) {
        *pos += 1;
    }
    let Some(&first) = b.get(*pos) else {
        return Attr::Eof;
    };
    match first {
        b'"' | b'\'' => {
            *pos += 1;
            loop {
                let Some(&c) = b.get(*pos) else {
                    return Attr::Eof;
                };
                *pos += 1;
                if c == first {
                    return Attr::Got(name, value);
                }
                value.push(c.to_ascii_lowercase());
            }
        }
        b'>' => Attr::Got(name, value),
        _ => loop {
            let Some(&c) = b.get(*pos) else {
                return Attr::Eof;
            };
            if is_ws(c) || c == b'>' {
                return Attr::Got(name, value);
            }
            value.push(c.to_ascii_lowercase());
            *pos += 1;
        },
    }
}

/// "Algorithm for extracting a character encoding from a meta element" (HTML 4.2.5.4).
fn extract_from_meta(s: &[u8]) -> Option<Encoding> {
    let mut pos = 0;
    loop {
        let found = s
            .get(pos..)?
            .windows(7)
            .position(|w| w.eq_ignore_ascii_case(b"charset"))?;
        pos += found + 7;
        while s.get(pos).is_some_and(|&c| is_ws(c)) {
            pos += 1;
        }
        if s.get(pos) != Some(&b'=') {
            continue;
        }
        pos += 1;
        while s.get(pos).is_some_and(|&c| is_ws(c)) {
            pos += 1;
        }
        let value = match *s.get(pos)? {
            q @ (b'"' | b'\'') => {
                let rest = &s[pos + 1..];
                &rest[..rest.iter().position(|&c| c == q)?]
            }
            _ => {
                let rest = &s[pos..];
                let end = rest
                    .iter()
                    .position(|&c| is_ws(c) || c == b';')
                    .unwrap_or(rest.len());
                &rest[..end]
            }
        };
        return from_label_bytes(value);
    }
}

/// "Prescan a byte stream to determine its encoding" (13.2.3.2) over `b` (the caller limits it
/// to the first 1024 bytes). A UTF-16 result is mapped to UTF-8 as the spec says.
pub fn prescan(b: &[u8]) -> Option<Encoding> {
    let mut pos = 0;
    while pos < b.len() {
        if b[pos] == b'<' {
            let rest = &b[pos..];
            let alpha_at = |i: usize| rest.get(i).is_some_and(u8::is_ascii_alphabetic);
            if rest.starts_with(b"<!--") {
                // The two dashes of `<!--` may be the ones of `-->`.
                let mut j = pos + 4;
                loop {
                    if j >= b.len() {
                        return None;
                    }
                    if b[j] == b'>' && b[j - 1] == b'-' && b[j - 2] == b'-' {
                        break;
                    }
                    j += 1;
                }
                pos = j;
            } else if rest.len() > 5
                && rest[..5].eq_ignore_ascii_case(b"<meta")
                && (is_ws(rest[5]) || rest[5] == b'/')
            {
                pos += 5;
                let mut seen: Vec<Vec<u8>> = Vec::new();
                let mut got_pragma = false;
                let mut need_pragma: Option<bool> = None;
                let mut charset = Charset::Null;
                loop {
                    match get_attribute(b, &mut pos) {
                        Attr::Eof => return None,
                        Attr::End => break,
                        Attr::Got(name, value) => {
                            if seen.contains(&name) {
                                continue;
                            }
                            match &*name {
                                b"http-equiv" => got_pragma |= value == b"content-type",
                                b"content" => {
                                    if matches!(charset, Charset::Null)
                                        && let Some(e) = extract_from_meta(&value)
                                    {
                                        charset = Charset::Enc(e);
                                        need_pragma = Some(true);
                                    }
                                }
                                b"charset" => {
                                    charset = from_label_bytes(&value)
                                        .map_or(Charset::Failure, Charset::Enc);
                                    need_pragma = Some(false);
                                }
                                _ => {}
                            }
                            seen.push(name);
                        }
                    }
                }
                let usable = match need_pragma {
                    None => false,
                    Some(need) => !need || got_pragma,
                };
                if usable && let Charset::Enc(e) = charset {
                    return Some(match e {
                        Encoding::Utf16Le | Encoding::Utf16Be => Encoding::Utf8,
                        e => e,
                    });
                }
            } else if alpha_at(1) || (rest.get(1) == Some(&b'/') && alpha_at(2)) {
                pos += 1;
                while b.get(pos).is_some_and(|&c| !is_ws(c) && c != b'>') {
                    pos += 1;
                }
                loop {
                    match get_attribute(b, &mut pos) {
                        Attr::Eof => return None,
                        Attr::End => break,
                        Attr::Got(..) => {}
                    }
                }
            } else if matches!(rest.get(1), Some(b'!' | b'/' | b'?')) {
                pos += rest.iter().position(|&c| c == b'>')?;
            }
        }
        pos += 1;
    }
    None
}

/// The WHATWG UTF-8 decoder: each maximal subpart of an ill-formed sequence becomes one U+FFFD.
pub fn decode_utf8(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    let (mut needed, mut seen, mut cp) = (0u8, 0u8, 0u32);
    let (mut lower, mut upper) = (0x80u8, 0xBFu8);
    let mut i = 0;
    while i < b.len() {
        let byte = b[i];
        if needed == 0 {
            i += 1;
            match byte {
                0x00..=0x7F => out.push(char::from(byte)),
                0xC2..=0xDF => {
                    needed = 1;
                    cp = u32::from(byte & 0x1F);
                }
                0xE0..=0xEF => {
                    if byte == 0xE0 {
                        lower = 0xA0;
                    }
                    if byte == 0xED {
                        upper = 0x9F;
                    }
                    needed = 2;
                    cp = u32::from(byte & 0x0F);
                }
                0xF0..=0xF4 => {
                    if byte == 0xF0 {
                        lower = 0x90;
                    }
                    if byte == 0xF4 {
                        upper = 0x8F;
                    }
                    needed = 3;
                    cp = u32::from(byte & 0x07);
                }
                _ => out.push('\u{FFFD}'),
            }
        } else if !(lower..=upper).contains(&byte) {
            // Error; the byte is reprocessed as a fresh start.
            (needed, seen, cp) = (0, 0, 0);
            (lower, upper) = (0x80, 0xBF);
            out.push('\u{FFFD}');
        } else {
            (lower, upper) = (0x80, 0xBF);
            cp = (cp << 6) | u32::from(byte & 0x3F);
            seen += 1;
            i += 1;
            if seen == needed {
                out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                (needed, seen, cp) = (0, 0, 0);
            }
        }
    }
    if needed != 0 {
        out.push('\u{FFFD}');
    }
    out
}

/// The WHATWG UTF-16LE/BE decoder.
pub fn decode_utf16(b: &[u8], big_endian: bool) -> String {
    let mut out = String::with_capacity(b.len() / 2);
    let mut lead: Option<u16> = None;
    let chunks = b.chunks_exact(2);
    let odd = !chunks.remainder().is_empty();
    for pair in chunks {
        let u = if big_endian {
            u16::from_be_bytes([pair[0], pair[1]])
        } else {
            u16::from_le_bytes([pair[0], pair[1]])
        };
        if let Some(l) = lead.take() {
            if (0xDC00..=0xDFFF).contains(&u) {
                let cp = 0x10000 + ((u32::from(l) - 0xD800) << 10) + (u32::from(u) - 0xDC00);
                out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                continue;
            }
            out.push('\u{FFFD}');
        }
        match u {
            0xD800..=0xDBFF => lead = Some(u),
            0xDC00..=0xDFFF => out.push('\u{FFFD}'),
            _ => out.push(char::from_u32(u32::from(u)).unwrap_or('\u{FFFD}')),
        }
    }
    if lead.is_some() || odd {
        out.push('\u{FFFD}');
    }
    out
}

/// The windows-1252 index for 0x80..=0x9F (the Encoding standard's table; the five unassigned
/// bytes map to the C1 control with the same value).
const WINDOWS_1252_C1: [char; 32] = [
    '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}', '\u{017D}', '\u{008F}',
    '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}', '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
];

/// The windows-1252 decoder (never fails).
pub fn decode_windows_1252(b: &[u8]) -> String {
    b.iter()
        .map(|&byte| match byte {
            0x80..=0x9F => WINDOWS_1252_C1[usize::from(byte - 0x80)],
            b => char::from(b),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(b: &[u8]) -> (String, Encoding) {
        decode(b)
    }

    #[test]
    fn boms() {
        assert_eq!(dec(b"\xEF\xBB\xBFhi"), ("hi".into(), Encoding::Utf8));
        assert_eq!(dec(b"\xFF\xFEh\0i\0"), ("hi".into(), Encoding::Utf16Le));
        assert_eq!(dec(b"\xFE\xFF\0h\0i"), ("hi".into(), Encoding::Utf16Be));
        // The BOM wins over a meta.
        assert_eq!(
            dec(b"\xEF\xBB\xBF<meta charset=latin1>\xC3\xA9").1,
            Encoding::Utf8
        );
        assert_eq!(dec(b"\xFF\xFE"), (String::new(), Encoding::Utf16Le));
        // A partial BOM is not a BOM.
        assert_eq!(dec(b"\xEF\xBB"), ("\u{FFFD}".into(), Encoding::Utf8));
    }

    #[test]
    fn empty_and_default() {
        assert_eq!(dec(b""), (String::new(), Encoding::Utf8));
        assert_eq!(dec(b"plain"), ("plain".into(), Encoding::Utf8));
        assert_eq!(dec("é".as_bytes()), ("é".into(), Encoding::Utf8));
    }

    #[test]
    fn prescan_meta_charset_forms() {
        let w = Some(Encoding::Windows1252);
        assert_eq!(prescan(b"<meta charset=latin1>"), w);
        assert_eq!(prescan(b"<meta charset=\"latin1\">"), w);
        assert_eq!(prescan(b"<meta charset='ISO-8859-1'>"), w);
        assert_eq!(prescan(b"<META CHARSET = \" Latin1 \" >"), w);
        assert_eq!(prescan(b"<meta/charset=latin1>"), w);
        assert_eq!(
            prescan(b"<html><head><meta charset=utf-8>"),
            Some(Encoding::Utf8)
        );
        // http-equiv form.
        assert_eq!(
            prescan(
                b"<meta http-equiv=\"Content-Type\" content=\"text/html; charset=windows-1252\">"
            ),
            w
        );
        assert_eq!(
            prescan(b"<meta content='text/html;charset = \"cp1252\"' http-equiv=content-type>"),
            w
        );
        assert_eq!(
            prescan(b"<meta http-equiv=content-type content=text/html;charset=latin1>"),
            w
        );
        // content without the pragma is ignored; a charset attribute needs no pragma.
        assert_eq!(
            prescan(b"<meta content=\"text/html; charset=latin1\">"),
            None
        );
        assert_eq!(
            prescan(b"<meta http-equiv=refresh content=\"text/html; charset=latin1\">"),
            None
        );
        assert_eq!(
            prescan(b"<meta content=\"charset=latin1\" charset=utf-8>"),
            Some(Encoding::Utf8)
        );
        // Duplicate attributes: the first wins.
        assert_eq!(prescan(b"<meta charset=latin1 charset=utf-8>"), w);
        // A bad charset attribute is not overridden by content.
        assert_eq!(
            prescan(b"<meta charset=bogus content=\"charset=latin1\" http-equiv=content-type>"),
            None
        );
    }

    #[test]
    fn prescan_comments_and_other_tags() {
        let w = Some(Encoding::Windows1252);
        assert_eq!(
            prescan(b"<!-- <meta charset=utf-8> --><meta charset=latin1>"),
            w
        );
        // `<!-->` is a complete comment.
        assert_eq!(prescan(b"<!--><meta charset=latin1>"), w);
        assert_eq!(prescan(b"<!---><meta charset=latin1>"), w);
        // An unterminated comment ends the prescan.
        assert_eq!(prescan(b"<!-- <meta charset=latin1>"), None);
        assert_eq!(
            prescan(b"<!DOCTYPE html><title a=\">\"></title><meta charset=latin1>"),
            w
        );
        assert_eq!(prescan(b"<?xml version='1.0'?><meta charset=latin1>"), w);
        assert_eq!(prescan(b"</p x=y><meta charset=latin1>"), w);
        // A quoted `<meta` in another tag's attribute is not a meta.
        assert_eq!(prescan(b"<a title=\"<meta charset=latin1>\">"), None);
        // `<metadata>` is not a meta.
        assert_eq!(prescan(b"<metadata charset=latin1>"), None);
        // A truncated tag yields nothing.
        assert_eq!(prescan(b"<meta charset=latin1"), None);
        assert_eq!(prescan(b"<meta charset=\"latin1"), None);
    }

    #[test]
    fn prescan_limit() {
        let mut inside = vec![b' '; 1000];
        inside.extend_from_slice(b"<meta charset=latin1>");
        assert_eq!(dec(&inside).1, Encoding::Windows1252);
        let mut straddling = vec![b' '; 1010];
        straddling.extend_from_slice(b"<meta charset=latin1>");
        assert_eq!(dec(&straddling).1, Encoding::Utf8);
        let mut far = vec![b'x'; 2000];
        far.extend_from_slice(b"<meta charset=latin1>");
        assert_eq!(dec(&far).1, Encoding::Utf8);
    }

    #[test]
    fn invalid_unsupported_and_utf16_labels() {
        assert_eq!(dec(b"<meta charset=bogus>").1, Encoding::Utf8);
        assert_eq!(dec(b"<meta charset=>").1, Encoding::Utf8);
        assert_eq!(dec(b"<meta charset=\"\">").1, Encoding::Utf8);
        // Valid labels of unsupported encodings: UTF-8, not silently "supported".
        let (text, enc) = dec(b"<meta charset=shift_jis>\x82\xA0");
        assert_eq!(enc, Encoding::Utf8);
        assert!(text.ends_with('\u{FFFD}'));
        // UTF-16 labels in a meta mean UTF-8.
        assert_eq!(dec(b"<meta charset=utf-16>").1, Encoding::Utf8);
        assert_eq!(dec(b"<meta charset=utf-16be>").1, Encoding::Utf8);
        assert_eq!(
            dec(b"<meta charset=utf-16le>caf\xC3\xA9").0,
            "<meta charset=utf-16le>café"
        );
        // An unusable meta does not stop the prescan.
        assert_eq!(
            dec(b"<meta charset=bogus><meta charset=latin1>").1,
            Encoding::Windows1252
        );
    }

    #[test]
    fn labels() {
        for l in [
            "iso-8859-1",
            "latin1",
            "us-ascii",
            "ascii",
            "cp1252",
            "windows-1252",
            "l1",
            "ISO_8859-1:1987",
            "x-cp1252",
            "ansi_x3.4-1968",
            "cp819",
            "csisolatin1",
            "ibm819",
            "iso-ir-100",
            "iso8859-1",
            "iso88591",
            "iso_8859-1",
            "  Latin1\t\n",
        ] {
            assert_eq!(Encoding::from_label(l), Some(Encoding::Windows1252), "{l}");
        }
        for l in [
            "utf-8",
            "UTF8",
            "unicode-1-1-utf-8",
            "unicode11utf8",
            "unicode20utf8",
            "x-unicode20utf8",
        ] {
            assert_eq!(Encoding::from_label(l), Some(Encoding::Utf8), "{l}");
        }
        for l in [
            "utf-16",
            "utf-16le",
            "unicode",
            "ucs-2",
            "csunicode",
            "iso-10646-ucs-2",
            "unicodefeff",
        ] {
            assert_eq!(Encoding::from_label(l), Some(Encoding::Utf16Le), "{l}");
        }
        for l in ["utf-16be", "unicodefffe"] {
            assert_eq!(Encoding::from_label(l), Some(Encoding::Utf16Be), "{l}");
        }
        let long = "a".repeat(100);
        for l in [
            "",
            " ",
            "utf 8",
            "latin2",
            "shift_jis",
            "x-user-defined",
            "latin1\u{0B}",
            &long,
        ] {
            assert_eq!(Encoding::from_label(l), None, "{l:?}");
        }
        assert_eq!(Encoding::Windows1252.name(), "windows-1252");
        assert_eq!(Encoding::Utf8.name(), "UTF-8");
    }

    #[test]
    fn utf8_invalid_sequences() {
        let f = "\u{FFFD}";
        assert_eq!(decode_utf8(b"a\xFFb"), format!("a{f}b"));
        assert_eq!(decode_utf8(b"\x80"), f);
        assert_eq!(decode_utf8(b"\xC0\xAF"), format!("{f}{f}")); // overlong
        assert_eq!(decode_utf8(b"\xC3"), f); // truncated
        assert_eq!(decode_utf8(b"\xC3("), format!("{f}(")); // bad continuation reprocessed
        assert_eq!(decode_utf8(b"\xE2\x82"), f); // maximal subpart: one U+FFFD
        assert_eq!(decode_utf8(b"\xE2\x82("), format!("{f}("));
        assert_eq!(decode_utf8(b"\xED\xA0\x80"), format!("{f}{f}{f}")); // surrogate
        assert_eq!(decode_utf8(b"\xF4\x90\x80\x80"), format!("{f}{f}{f}{f}")); // > U+10FFFF
        assert_eq!(decode_utf8(b"\xF0\x80\x80\x80"), format!("{f}{f}{f}{f}"));
        assert_eq!(decode_utf8(b"\xF0\x9F\x98"), f);
        assert_eq!(decode_utf8(b"\xF0\x9F\x98\x80"), "\u{1F600}");
        assert_eq!(decode_utf8("aé€😀".as_bytes()), "aé€😀");
    }

    #[test]
    fn utf8_matches_std_lossy_on_every_short_input() {
        // std's lossy conversion also uses the maximal-subpart rule: compare exhaustively over
        // an alphabet of boundary bytes.
        let alphabet = [
            0x41u8, 0x7F, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xC2, 0xDF, 0xE0, 0xED, 0xEF,
            0xF0, 0xF4, 0xF5, 0xFF,
        ];
        let mut buf = [0u8; 4];
        for len in 0..=4usize {
            let total = alphabet.len().pow(len as u32);
            for n in 0..total {
                let mut k = n;
                for slot in buf.iter_mut().take(len) {
                    *slot = alphabet[k % alphabet.len()];
                    k /= alphabet.len();
                }
                assert_eq!(
                    decode_utf8(&buf[..len]),
                    String::from_utf8_lossy(&buf[..len]),
                    "{:02X?}",
                    &buf[..len]
                );
            }
        }
    }

    #[test]
    fn utf16_surrogates() {
        let f = "\u{FFFD}";
        // U+1F600 as D83D DE00.
        assert_eq!(decode_utf16(&[0x3D, 0xD8, 0x00, 0xDE], false), "\u{1F600}");
        assert_eq!(decode_utf16(&[0xD8, 0x3D, 0xDE, 0x00], true), "\u{1F600}");
        // Lone lead, lone trail, lead then non-trail, lead then lead, trailing lead.
        assert_eq!(decode_utf16(&[0x3D, 0xD8], false), f);
        assert_eq!(decode_utf16(&[0x00, 0xDE], false), f);
        assert_eq!(
            decode_utf16(&[0x3D, 0xD8, 0x41, 0x00], false),
            format!("{f}A")
        );
        assert_eq!(
            decode_utf16(&[0x3D, 0xD8, 0x3D, 0xD8, 0x00, 0xDE], false),
            format!("{f}\u{1F600}")
        );
        // Odd trailing byte.
        assert_eq!(decode_utf16(&[0x41, 0x00, 0x42], false), format!("A{f}"));
        assert_eq!(decode_utf16(&[0x42], true), f);
        // Lead surrogate plus odd byte is one error.
        assert_eq!(decode_utf16(&[0x3D, 0xD8, 0x00], false), f);
        assert_eq!(decode_utf16(&[], false), "");
    }

    #[test]
    fn windows_1252_table() {
        assert_eq!(decode_windows_1252(b"\x80"), "\u{20AC}");
        assert_eq!(decode_windows_1252(b"\x9F"), "\u{0178}");
        assert_eq!(
            decode_windows_1252(b"\x81\x8D\x8F\x90\x9D"),
            "\u{81}\u{8D}\u{8F}\u{90}\u{9D}"
        );
        assert_eq!(decode_windows_1252(b"\x93q\x94"), "\u{201C}q\u{201D}");
        assert_eq!(
            decode_windows_1252(b"\xE9\xFF\xA0\x7F"),
            "é\u{FF}\u{A0}\u{7F}"
        );
        assert_eq!(decode_windows_1252(b""), "");
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(decode_windows_1252(&all).chars().count(), 256);
        assert_eq!(
            dec(b"<meta charset=latin1>\xE9"),
            ("<meta charset=latin1>é".into(), Encoding::Windows1252)
        );
    }

    #[test]
    fn hostile_input_terminates() {
        let mut v = b"<meta ".repeat(500);
        v.extend_from_slice(b"<!--");
        let _ = decode(&v);
        let _ = decode(&b"<a ".repeat(2000));
        let _ = decode(&b"<!-".repeat(2000));
        let _ = decode(&[0xFF; 5000]);
        let _ = decode(&b"<meta charset=".repeat(300));
    }
}
