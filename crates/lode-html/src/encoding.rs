//! Encoding sniffing and decoding: bytes in, `String` out, for the HTML parser.
//!
//! [`decode`] follows the "determine the character encoding" steps of WHATWG HTML 13.2.3.1 as far
//! as the loader has information: a byte order mark wins and is stripped; otherwise the
//! "prescan a byte stream to determine its encoding" algorithm (13.2.3.2) looks at the first
//! 1024 bytes for `<meta charset>` / `<meta http-equiv="content-type" content="...charset=...">`;
//! otherwise the document is UTF-8.
//!
//! # Supported encodings
//! UTF-8, UTF-16LE, UTF-16BE and the WHATWG single-byte encodings: IBM866, ISO-8859-2 to -8,
//! ISO-8859-8-I, -10, -13 to -16, KOI8-R, KOI8-U, macintosh, windows-874, windows-1250 to
//! windows-1258 (windows-1252 included) and x-mac-cyrillic, and the multi-byte decoders of the
//! Encoding standard: gb18030, GBK (the same decoder), Big5, EUC-JP, ISO-2022-JP, Shift_JIS and
//! EUC-KR, plus `replacement` (any non-empty input is one U+FFFD; its labels are `iso-2022-kr`,
//! `hz-gb-2312` and so on) and `x-user-defined` (bytes 0x80..=0xFF become U+F780..=U+F7FF; a meta
//! prescan result of it becomes windows-1252, as HTML says). Labels are the full WHATWG Encoding
//! label lists ("get an encoding": ASCII whitespace trimmed, ASCII case-insensitive); for example
//! `latin2`, `cp1251`, `koi8`, `mac`, `tis-620`, and `iso-8859-9` (which the standard maps to
//! windows-1254). The decoders are the Encoding standard's: UTF-8 replaces each maximal subpart of
//! an ill-formed sequence with one U+FFFD, UTF-16 pairs surrogates and replaces lone ones (and a
//! trailing odd byte) with U+FFFD, and a single-byte decoder maps bytes below 0x80 to ASCII and the
//! others through the encoding's index; a byte the index leaves unmapped becomes U+FFFD.
//!
//! The index tables are generated into `single_byte_tables.rs` from the standard's
//! `indexes.json` by `crates/lode-html/tools/gen_single_byte.py` (regeneration command in its
//! header and in `tools/README.md`); there is no runtime file access. The multi-byte index tables
//! and the labels of those encodings are generated the same way into `multi_byte_tables.rs` by
//! `tools/gen_multi_byte.py`; the decoders are in `multi_byte.rs`.
//!
//! # Not supported
//! * Encoders (this module only decodes).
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
//! advances); decoding is linear, with output at most 3 bytes per input byte. The multi-byte
//! decoders re-read at most two bytes per error (see `multi_byte.rs`) and stay within that bound.
//! No new caps.

/// The number of leading bytes the prescan looks at (the spec's recommended 1024).
pub const PRESCAN_LIMIT: usize = 1024;

use crate::multi_byte;
use crate::multi_byte_tables;
use crate::single_byte_tables as tables;

/// An encoding this engine can decode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    /// `IBM866`
    Ibm866,
    /// `ISO-8859-2`
    Iso8859_2,
    /// `ISO-8859-3`
    Iso8859_3,
    /// `ISO-8859-4`
    Iso8859_4,
    /// `ISO-8859-5`
    Iso8859_5,
    /// `ISO-8859-6`
    Iso8859_6,
    /// `ISO-8859-7`
    Iso8859_7,
    /// `ISO-8859-8`
    Iso8859_8,
    /// `ISO-8859-8-I`
    Iso8859_8I,
    /// `ISO-8859-10`
    Iso8859_10,
    /// `ISO-8859-13`
    Iso8859_13,
    /// `ISO-8859-14`
    Iso8859_14,
    /// `ISO-8859-15`
    Iso8859_15,
    /// `ISO-8859-16`
    Iso8859_16,
    /// `KOI8-R`
    Koi8R,
    /// `KOI8-U`
    Koi8U,
    /// `macintosh`
    Macintosh,
    /// `windows-874`
    Windows874,
    /// `windows-1250`
    Windows1250,
    /// `windows-1251`
    Windows1251,
    /// `windows-1252`
    Windows1252,
    /// `windows-1253`
    Windows1253,
    /// `windows-1254`
    Windows1254,
    /// `windows-1255`
    Windows1255,
    /// `windows-1256`
    Windows1256,
    /// `windows-1257`
    Windows1257,
    /// `windows-1258`
    Windows1258,
    /// `x-mac-cyrillic`
    XMacCyrillic,
    /// `GBK` (decoded like gb18030)
    Gbk,
    /// `gb18030`
    Gb18030,
    /// `Big5`
    Big5,
    /// `EUC-JP`
    EucJp,
    /// `ISO-2022-JP`
    Iso2022Jp,
    /// `Shift_JIS`
    ShiftJis,
    /// `EUC-KR`
    EucKr,
    /// `replacement`: the whole input decodes to one U+FFFD.
    Replacement,
    /// `x-user-defined`
    XUserDefined,
}

/// The multi-byte encodings, `replacement` and `x-user-defined`; their labels are generated
/// into `multi_byte_tables::LABELS` by name.
static MULTI_BYTE: [Encoding; 9] = [
    Encoding::Gbk,
    Encoding::Gb18030,
    Encoding::Big5,
    Encoding::EucJp,
    Encoding::Iso2022Jp,
    Encoding::ShiftJis,
    Encoding::EucKr,
    Encoding::Replacement,
    Encoding::XUserDefined,
];

/// A single-byte encoding: variant, canonical name, index table (bytes 0x80..=0xFF) and labels.
type SingleByteRow = (
    Encoding,
    &'static str,
    &'static [u16; 128],
    &'static [&'static str],
);

/// Every single-byte encoding. The labels are the Encoding standard's, in lowercase.
static SINGLE_BYTE: [SingleByteRow; 28] = [
    (
        Encoding::Ibm866,
        "IBM866",
        &tables::IBM866,
        &["866", "cp866", "csibm866", "ibm866"],
    ),
    (
        Encoding::Iso8859_2,
        "ISO-8859-2",
        &tables::ISO_8859_2,
        &[
            "csisolatin2",
            "iso-8859-2",
            "iso-ir-101",
            "iso8859-2",
            "iso88592",
            "iso_8859-2",
            "iso_8859-2:1987",
            "l2",
            "latin2",
        ],
    ),
    (
        Encoding::Iso8859_3,
        "ISO-8859-3",
        &tables::ISO_8859_3,
        &[
            "csisolatin3",
            "iso-8859-3",
            "iso-ir-109",
            "iso8859-3",
            "iso88593",
            "iso_8859-3",
            "iso_8859-3:1988",
            "l3",
            "latin3",
        ],
    ),
    (
        Encoding::Iso8859_4,
        "ISO-8859-4",
        &tables::ISO_8859_4,
        &[
            "csisolatin4",
            "iso-8859-4",
            "iso-ir-110",
            "iso8859-4",
            "iso88594",
            "iso_8859-4",
            "iso_8859-4:1988",
            "l4",
            "latin4",
        ],
    ),
    (
        Encoding::Iso8859_5,
        "ISO-8859-5",
        &tables::ISO_8859_5,
        &[
            "csisolatincyrillic",
            "cyrillic",
            "iso-8859-5",
            "iso-ir-144",
            "iso8859-5",
            "iso88595",
            "iso_8859-5",
            "iso_8859-5:1988",
        ],
    ),
    (
        Encoding::Iso8859_6,
        "ISO-8859-6",
        &tables::ISO_8859_6,
        &[
            "arabic",
            "asmo-708",
            "csiso88596e",
            "csiso88596i",
            "csisolatinarabic",
            "ecma-114",
            "iso-8859-6",
            "iso-8859-6-e",
            "iso-8859-6-i",
            "iso-ir-127",
            "iso8859-6",
            "iso88596",
            "iso_8859-6",
            "iso_8859-6:1987",
        ],
    ),
    (
        Encoding::Iso8859_7,
        "ISO-8859-7",
        &tables::ISO_8859_7,
        &[
            "csisolatingreek",
            "ecma-118",
            "elot_928",
            "greek",
            "greek8",
            "iso-8859-7",
            "iso-ir-126",
            "iso8859-7",
            "iso88597",
            "iso_8859-7",
            "iso_8859-7:1987",
            "sun_eu_greek",
        ],
    ),
    (
        Encoding::Iso8859_8,
        "ISO-8859-8",
        &tables::ISO_8859_8,
        &[
            "csiso88598e",
            "csisolatinhebrew",
            "hebrew",
            "iso-8859-8",
            "iso-8859-8-e",
            "iso-ir-138",
            "iso8859-8",
            "iso88598",
            "iso_8859-8",
            "iso_8859-8:1988",
            "visual",
        ],
    ),
    (
        Encoding::Iso8859_8I,
        "ISO-8859-8-I",
        &tables::ISO_8859_8,
        &["csiso88598i", "iso-8859-8-i", "logical"],
    ),
    (
        Encoding::Iso8859_10,
        "ISO-8859-10",
        &tables::ISO_8859_10,
        &[
            "csisolatin6",
            "iso-8859-10",
            "iso-ir-157",
            "iso8859-10",
            "iso885910",
            "l6",
            "latin6",
        ],
    ),
    (
        Encoding::Iso8859_13,
        "ISO-8859-13",
        &tables::ISO_8859_13,
        &["iso-8859-13", "iso8859-13", "iso885913"],
    ),
    (
        Encoding::Iso8859_14,
        "ISO-8859-14",
        &tables::ISO_8859_14,
        &["iso-8859-14", "iso8859-14", "iso885914"],
    ),
    (
        Encoding::Iso8859_15,
        "ISO-8859-15",
        &tables::ISO_8859_15,
        &[
            "csisolatin9",
            "iso-8859-15",
            "iso8859-15",
            "iso885915",
            "iso_8859-15",
            "l9",
        ],
    ),
    (
        Encoding::Iso8859_16,
        "ISO-8859-16",
        &tables::ISO_8859_16,
        &["iso-8859-16"],
    ),
    (
        Encoding::Koi8R,
        "KOI8-R",
        &tables::KOI8_R,
        &["cskoi8r", "koi", "koi8", "koi8-r", "koi8_r"],
    ),
    (
        Encoding::Koi8U,
        "KOI8-U",
        &tables::KOI8_U,
        &["koi8-ru", "koi8-u"],
    ),
    (
        Encoding::Macintosh,
        "macintosh",
        &tables::MACINTOSH,
        &["csmacintosh", "mac", "macintosh", "x-mac-roman"],
    ),
    (
        Encoding::Windows874,
        "windows-874",
        &tables::WINDOWS_874,
        &[
            "dos-874",
            "iso-8859-11",
            "iso8859-11",
            "iso885911",
            "tis-620",
            "windows-874",
        ],
    ),
    (
        Encoding::Windows1250,
        "windows-1250",
        &tables::WINDOWS_1250,
        &["cp1250", "windows-1250", "x-cp1250"],
    ),
    (
        Encoding::Windows1251,
        "windows-1251",
        &tables::WINDOWS_1251,
        &["cp1251", "windows-1251", "x-cp1251"],
    ),
    (
        Encoding::Windows1252,
        "windows-1252",
        &tables::WINDOWS_1252,
        &[
            "ansi_x3.4-1968",
            "ascii",
            "cp1252",
            "cp819",
            "csisolatin1",
            "ibm819",
            "iso-8859-1",
            "iso-ir-100",
            "iso8859-1",
            "iso88591",
            "iso_8859-1",
            "iso_8859-1:1987",
            "l1",
            "latin1",
            "us-ascii",
            "windows-1252",
            "x-cp1252",
        ],
    ),
    (
        Encoding::Windows1253,
        "windows-1253",
        &tables::WINDOWS_1253,
        &["cp1253", "windows-1253", "x-cp1253"],
    ),
    (
        Encoding::Windows1254,
        "windows-1254",
        &tables::WINDOWS_1254,
        &[
            "cp1254",
            "csisolatin5",
            "iso-8859-9",
            "iso-ir-148",
            "iso8859-9",
            "iso88599",
            "iso_8859-9",
            "iso_8859-9:1989",
            "l5",
            "latin5",
            "windows-1254",
            "x-cp1254",
        ],
    ),
    (
        Encoding::Windows1255,
        "windows-1255",
        &tables::WINDOWS_1255,
        &["cp1255", "windows-1255", "x-cp1255"],
    ),
    (
        Encoding::Windows1256,
        "windows-1256",
        &tables::WINDOWS_1256,
        &["cp1256", "windows-1256", "x-cp1256"],
    ),
    (
        Encoding::Windows1257,
        "windows-1257",
        &tables::WINDOWS_1257,
        &["cp1257", "windows-1257", "x-cp1257"],
    ),
    (
        Encoding::Windows1258,
        "windows-1258",
        &tables::WINDOWS_1258,
        &["cp1258", "windows-1258", "x-cp1258"],
    ),
    (
        Encoding::XMacCyrillic,
        "x-mac-cyrillic",
        &tables::X_MAC_CYRILLIC,
        &["x-mac-cyrillic", "x-mac-ukrainian"],
    ),
];

impl Encoding {
    /// The canonical name from the Encoding standard (`"UTF-8"`, `"UTF-16LE"`, `"UTF-16BE"`,
    /// `"windows-1252"`, `"ISO-8859-2"`, `"KOI8-R"` ...).
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf16Le => "UTF-16LE",
            Encoding::Utf16Be => "UTF-16BE",
            Encoding::Gbk => "GBK",
            Encoding::Gb18030 => "gb18030",
            Encoding::Big5 => "Big5",
            Encoding::EucJp => "EUC-JP",
            Encoding::Iso2022Jp => "ISO-2022-JP",
            Encoding::ShiftJis => "Shift_JIS",
            Encoding::EucKr => "EUC-KR",
            Encoding::Replacement => "replacement",
            Encoding::XUserDefined => "x-user-defined",
            e => single_byte_row(e).map_or("", |r| r.1),
        }
    }

    /// "Get an encoding" (Encoding standard) restricted to the supported encodings: trims ASCII
    /// whitespace and matches the label ASCII case-insensitively. `None` for an invalid label
    /// and for labels of encodings that are not supported.
    pub fn from_label(label: &str) -> Option<Encoding> {
        from_label_bytes(label.as_bytes())
    }
}

fn single_byte_row(e: Encoding) -> Option<&'static SingleByteRow> {
    SINGLE_BYTE.iter().find(|r| r.0 == e)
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
    let label = &*lower;
    Some(match label {
        b"unicode-1-1-utf-8" | b"unicode11utf8" | b"unicode20utf8" | b"utf-8" | b"utf8"
        | b"x-unicode20utf8" => Encoding::Utf8,
        b"unicodefffe" | b"utf-16be" => Encoding::Utf16Be,
        b"csunicode" | b"iso-10646-ucs-2" | b"ucs-2" | b"unicode" | b"unicodefeff" | b"utf-16"
        | b"utf-16le" => Encoding::Utf16Le,
        _ => {
            if let Some(r) = SINGLE_BYTE
                .iter()
                .find(|r| r.3.iter().any(|l| l.as_bytes() == label))
            {
                return Some(r.0);
            }
            let (name, _) = multi_byte_tables::LABELS
                .iter()
                .find(|(_, labels)| labels.iter().any(|l| l.as_bytes() == label))?;
            return MULTI_BYTE.iter().copied().find(|e| e.name() == *name);
        }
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
        Encoding::Gbk | Encoding::Gb18030 => multi_byte::decode_gb18030(body),
        Encoding::Big5 => multi_byte::decode_big5(body),
        Encoding::EucJp => multi_byte::decode_euc_jp(body),
        Encoding::Iso2022Jp => multi_byte::decode_iso_2022_jp(body),
        Encoding::ShiftJis => multi_byte::decode_shift_jis(body),
        Encoding::EucKr => multi_byte::decode_euc_kr(body),
        Encoding::Replacement => multi_byte::decode_replacement(body),
        Encoding::XUserDefined => multi_byte::decode_x_user_defined(body),
        e => decode_single_byte(body, e),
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
/// to the first 1024 bytes). A UTF-16 result is mapped to UTF-8 and `x-user-defined` to
/// windows-1252, as the spec says.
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
                        Encoding::XUserDefined => Encoding::Windows1252,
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

/// The single-byte decoder for `encoding` (bytes below 0x80 are ASCII, the rest go through the
/// encoding's index, unmapped ones become U+FFFD). Never fails. For a non-single-byte encoding
/// it decodes as windows-1252 (the callers never pass one).
pub fn decode_single_byte(b: &[u8], encoding: Encoding) -> String {
    let table = single_byte_row(encoding).map_or(&tables::WINDOWS_1252, |r| r.2);
    b.iter()
        .map(|&byte| match byte {
            0..=0x7F => char::from(byte),
            _ => char::from_u32(u32::from(table[usize::from(byte - 0x80)])).unwrap_or('\u{FFFD}'),
        })
        .collect()
}

/// The windows-1252 decoder (never fails).
pub fn decode_windows_1252(b: &[u8]) -> String {
    decode_single_byte(b, Encoding::Windows1252)
}

pub use crate::multi_byte::{
    decode_big5, decode_euc_jp, decode_euc_kr, decode_gb18030, decode_iso_2022_jp,
    decode_replacement, decode_shift_jis, decode_x_user_defined,
};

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
            "shift_jis_",
            "euc-jp2",
            "gb2312x",
            "big-5",
            "euc_kr",
            "iso-2022-jp-2",
            "dos-866",
            "iso-8859-1x",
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

    /// Hand-checked entries of the WHATWG indexes (byte, code point), per encoding.
    type Spot = (&'static str, Encoding, &'static [(u8, u32)]);
    const SPOT: &[Spot] = &[
        (
            "ISO-8859-2",
            Encoding::Iso8859_2,
            &[(0xA1, 0x0104), (0xFF, 0x02D9)],
        ),
        (
            "ISO-8859-5",
            Encoding::Iso8859_5,
            &[(0xA1, 0x0401), (0xF0, 0x2116)],
        ),
        (
            "ISO-8859-7",
            Encoding::Iso8859_7,
            &[(0xC1, 0x0391), (0xA4, 0x20AC)],
        ),
        (
            "ISO-8859-15",
            Encoding::Iso8859_15,
            &[(0xA4, 0x20AC), (0xBE, 0x0178)],
        ),
        ("KOI8-R", Encoding::Koi8R, &[(0xC1, 0x0430), (0x80, 0x2500)]),
        ("KOI8-U", Encoding::Koi8U, &[(0xA4, 0x0454), (0xC1, 0x0430)]),
        (
            "windows-874",
            Encoding::Windows874,
            &[(0xA1, 0x0E01), (0x80, 0x20AC)],
        ),
        (
            "IBM866",
            Encoding::Ibm866,
            &[(0x80, 0x0410), (0xF0, 0x0401)],
        ),
        (
            "macintosh",
            Encoding::Macintosh,
            &[(0x80, 0x00C4), (0xDB, 0x20AC)],
        ),
        (
            "x-mac-cyrillic",
            Encoding::XMacCyrillic,
            &[(0x80, 0x0410), (0xFF, 0x20AC)],
        ),
        (
            "windows-1250",
            Encoding::Windows1250,
            &[(0x8A, 0x0160), (0xA3, 0x0141)],
        ),
        (
            "windows-1251",
            Encoding::Windows1251,
            &[(0xC0, 0x0410), (0x80, 0x0402)],
        ),
        (
            "windows-1253",
            Encoding::Windows1253,
            &[(0xC1, 0x0391), (0x80, 0x20AC)],
        ),
        (
            "windows-1254",
            Encoding::Windows1254,
            &[(0xD0, 0x011E), (0xDD, 0x0130)],
        ),
        (
            "windows-1255",
            Encoding::Windows1255,
            &[(0xA4, 0x20AA), (0xE0, 0x05D0)],
        ),
        (
            "windows-1256",
            Encoding::Windows1256,
            &[(0xC7, 0x0627), (0x80, 0x20AC)],
        ),
        (
            "windows-1257",
            Encoding::Windows1257,
            &[(0xC0, 0x0104), (0x80, 0x20AC)],
        ),
        (
            "windows-1258",
            Encoding::Windows1258,
            &[(0xA1, 0x00A1), (0xD0, 0x0110)],
        ),
    ];

    #[test]
    fn single_byte_spot_checks() {
        for &(name, enc, entries) in SPOT {
            assert_eq!(Encoding::from_label(name), Some(enc), "{name}");
            assert_eq!(enc.name(), name);
            for &(byte, cp) in entries {
                let want = char::from_u32(cp).unwrap().to_string();
                assert_eq!(decode_single_byte(&[byte], enc), want, "{name} {byte:#X}");
                // Through the sniffing entry point as well.
                let mut doc = format!("<meta charset={name}>").into_bytes();
                doc.push(byte);
                let (text, got) = decode(&doc);
                assert_eq!(got, enc);
                assert!(text.ends_with(&want), "{name} {byte:#X}");
            }
        }
    }

    #[test]
    fn single_byte_ascii_passes_through() {
        let ascii: Vec<u8> = (0..0x80).collect();
        let want: String = (0..0x80u8).map(char::from).collect();
        for (_, enc, _) in SPOT.iter().chain(&[("", Encoding::Iso8859_8I, &[][..])]) {
            assert_eq!(decode_single_byte(&ascii, *enc), want, "{enc:?}");
        }
        assert_eq!(decode_single_byte(b"", Encoding::Koi8R), "");
    }

    #[test]
    fn single_byte_unmapped_bytes_are_replacement() {
        // windows-874 leaves these unmapped; so do windows-1255 / 1253 / 1257 / ISO-8859-6/7/8 ones.
        assert_eq!(
            decode_single_byte(b"\xDB\xDC\xDD\xDE\xFC\xFD\xFE\xFF", Encoding::Windows874),
            "\u{FFFD}".repeat(4) + "\u{FFFD}".repeat(4).as_str()
        );
        assert_eq!(
            decode_single_byte(b"\xAA", Encoding::Windows1253),
            "\u{FFFD}"
        );
        assert_eq!(
            decode_single_byte(b"\xD9", Encoding::Windows1255),
            "\u{FFFD}"
        );
        assert_eq!(decode_single_byte(b"\xA1", Encoding::Iso8859_6), "\u{FFFD}");
        assert_eq!(
            decode_single_byte(b"A\xA1B", Encoding::Iso8859_6),
            "A\u{FFFD}B"
        );
        // windows-1252 keeps mapping its five "unassigned" bytes to the C1 controls.
        assert_eq!(decode_single_byte(b"\x81", Encoding::Windows1252), "\u{81}");
    }

    #[test]
    fn single_byte_label_aliases() {
        for (l, e) in [
            ("latin2", Encoding::Iso8859_2),
            ("csisolatin2", Encoding::Iso8859_2),
            ("ISO_8859-2:1987", Encoding::Iso8859_2),
            (" KOI8 ", Encoding::Koi8R),
            ("koi8_r", Encoding::Koi8R),
            ("koi8-ru", Encoding::Koi8U),
            ("cp1251", Encoding::Windows1251),
            ("x-cp1251", Encoding::Windows1251),
            ("WINDOWS-1251", Encoding::Windows1251),
            ("mac", Encoding::Macintosh),
            ("x-mac-roman", Encoding::Macintosh),
            ("866", Encoding::Ibm866),
            ("cp866", Encoding::Ibm866),
            ("csibm866", Encoding::Ibm866),
            ("tis-620", Encoding::Windows874),
            ("iso-8859-11", Encoding::Windows874),
            ("iso-8859-9", Encoding::Windows1254),
            ("latin5", Encoding::Windows1254),
            ("greek", Encoding::Iso8859_7),
            ("sun_eu_greek", Encoding::Iso8859_7),
            ("arabic", Encoding::Iso8859_6),
            ("iso-8859-6-i", Encoding::Iso8859_6),
            ("visual", Encoding::Iso8859_8),
            ("hebrew", Encoding::Iso8859_8),
            ("logical", Encoding::Iso8859_8I),
            ("iso-8859-8-i", Encoding::Iso8859_8I),
            ("l9", Encoding::Iso8859_15),
            ("iso-8859-16", Encoding::Iso8859_16),
            ("x-mac-ukrainian", Encoding::XMacCyrillic),
            ("x-cp1258", Encoding::Windows1258),
            ("\tLATIN6\n", Encoding::Iso8859_10),
        ] {
            assert_eq!(Encoding::from_label(l), Some(e), "{l:?}");
        }
        assert_eq!(Encoding::Iso8859_8I.name(), "ISO-8859-8-I");
        // Every label resolves to the encoding that lists it, and none is listed twice.
        let mut seen = std::collections::HashSet::new();
        for row in SINGLE_BYTE.iter() {
            for l in row.3 {
                assert!(seen.insert(*l), "duplicate label {l}");
                assert_eq!(Encoding::from_label(l), Some(row.0), "{l}");
                assert_eq!(l, &l.to_ascii_lowercase());
            }
        }
        assert_eq!(SINGLE_BYTE.len(), 28);
    }

    #[test]
    fn single_byte_meta_prescan() {
        let (text, enc) = dec(b"<meta charset=\"latin2\">\xA1");
        assert_eq!(enc, Encoding::Iso8859_2);
        assert!(text.ends_with('\u{0104}'));
        let (text, enc) =
            dec(b"<meta http-equiv=content-type content=\"text/html; charset=KOI8-R\">\xC1\xC2");
        assert_eq!(enc, Encoding::Koi8R);
        assert!(text.ends_with("\u{0430}\u{0431}"));
        // An unknown label is ignored, and the next usable meta wins.
        assert_eq!(
            dec(b"<meta charset=bogus><meta charset=cp1251>").1,
            Encoding::Windows1251
        );
        assert_eq!(dec(b"<meta charset=bogus>").1, Encoding::Utf8);
        // A BOM still wins.
        assert_eq!(dec(b"\xEF\xBB\xBF<meta charset=koi8-r>").1, Encoding::Utf8);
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
