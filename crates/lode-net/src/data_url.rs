//! `data:` URL decoding: the Fetch Standard "data: URL processor", with the MIME type parser of
//! the MIME Sniffing Standard.
//!
//! Deviations: none known in the algorithm; the output is bounded by a caller-supplied limit
//! (the decoded body may not exceed it), which the specification does not have.

use std::fmt;

use url::Url;

/// A parsed MIME type (MIME Sniffing "parse a MIME type"). Type, subtype and parameter names are
/// ASCII lower-case; parameters keep their first occurrence and source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MimeType {
    pub type_: String,
    pub subtype: String,
    pub parameters: Vec<(String, String)>,
}

impl MimeType {
    /// `type/subtype`.
    pub fn essence(&self) -> String {
        format!("{}/{}", self.type_, self.subtype)
    }

    /// The value of the parameter `name`, if present.
    pub fn parameter(&self, name: &str) -> Option<&str> {
        self.parameters
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn fallback() -> MimeType {
        MimeType {
            type_: "text".into(),
            subtype: "plain".into(),
            parameters: vec![("charset".into(), "US-ASCII".into())],
        }
    }
}

/// MIME type serialization (MIME Sniffing "serialize a MIME type").
impl fmt::Display for MimeType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.type_, self.subtype)?;
        for (n, v) in &self.parameters {
            write!(f, ";{n}=")?;
            if v.is_empty() || !v.chars().all(is_token_char) {
                f.write_str("\"")?;
                for c in v.chars() {
                    if c == '"' || c == '\\' {
                        f.write_str("\\")?;
                    }
                    write!(f, "{c}")?;
                }
                f.write_str("\"")?;
            } else {
                f.write_str(v)?;
            }
        }
        Ok(())
    }
}

fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c)
}

fn is_quoted_string_token_char(c: char) -> bool {
    matches!(c, '\t' | ' '..='~' | '\u{80}'..='\u{FF}')
}

/// HTTP whitespace: tab, LF, CR, space.
fn is_http_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | ' ')
}

/// Parses a MIME type. `None` is the spec's failure.
pub fn parse_mime_type(input: &str) -> Option<MimeType> {
    let input = input.trim_matches(is_http_ws);
    let (type_, rest) = input.split_once('/')?;
    if type_.is_empty() || !type_.chars().all(is_token_char) {
        return None;
    }
    let (subtype, mut rest) = match rest.find(';') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let subtype = subtype.trim_end_matches(is_http_ws);
    if subtype.is_empty() || !subtype.chars().all(is_token_char) {
        return None;
    }
    let mut mime = MimeType {
        type_: type_.to_ascii_lowercase(),
        subtype: subtype.to_ascii_lowercase(),
        parameters: Vec::new(),
    };
    while !rest.is_empty() {
        // rest starts with ';'
        rest = rest[1..].trim_start_matches(is_http_ws);
        let name_end = rest.find([';', '=']).unwrap_or(rest.len());
        let name = rest[..name_end].to_ascii_lowercase();
        rest = &rest[name_end..];
        if rest.starts_with(';') {
            continue;
        }
        if rest.is_empty() {
            break;
        }
        rest = &rest[1..]; // '='
        if rest.is_empty() {
            break;
        }
        let value: String;
        if let Some(quoted) = rest.strip_prefix('"') {
            let (v, after) = collect_quoted(quoted);
            value = v;
            // Discard anything up to the next ';'.
            rest = match after.find(';') {
                Some(i) => &after[i..],
                None => "",
            };
        } else {
            let end = rest.find(';').unwrap_or(rest.len());
            value = rest[..end].trim_end_matches(is_http_ws).to_string();
            rest = &rest[end..];
            if value.is_empty() {
                continue;
            }
        }
        if !name.is_empty()
            && name.chars().all(is_token_char)
            && value.chars().all(is_quoted_string_token_char)
            && !mime.parameters.iter().any(|(n, _)| *n == name)
        {
            mime.parameters.push((name, value));
        }
    }
    Some(mime)
}

/// Collects an HTTP quoted string body (after the opening quote) and returns it with the rest
/// after the closing quote.
fn collect_quoted(s: &str) -> (String, &str) {
    let mut out = String::new();
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return (out, &s[i + 1..]),
            '\\' => match chars.next() {
                Some((_, n)) => out.push(n),
                None => {
                    out.push('\\');
                    return (out, "");
                }
            },
            _ => out.push(c),
        }
    }
    (out, "")
}

/// Why a `data:` URL could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DataUrlError {
    /// The URL's scheme is not `data`.
    NotDataUrl,
    /// There is no `,` separating the media type from the body.
    NoComma,
    /// `;base64` with a body that is not valid forgiving-base64.
    InvalidBase64,
    /// The decoded body would exceed the limit.
    TooLarge { limit: u64 },
}

impl fmt::Display for DataUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DataUrlError::NotDataUrl => f.write_str("not a data: URL"),
            DataUrlError::NoComma => f.write_str("data: URL has no comma"),
            DataUrlError::InvalidBase64 => f.write_str("data: URL has invalid base64"),
            DataUrlError::TooLarge { limit } => {
                write!(f, "data: URL body larger than {limit} bytes")
            }
        }
    }
}

impl std::error::Error for DataUrlError {}

/// A decoded `data:` URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataUrl {
    pub mime: MimeType,
    pub body: Vec<u8>,
}

/// The data: URL processor. The decoded body is at most `limit` bytes.
pub fn decode_data_url(url: &Url, limit: u64) -> Result<DataUrl, DataUrlError> {
    if url.scheme() != "data" {
        return Err(DataUrlError::NotDataUrl);
    }
    let mut no_fragment = url.clone();
    no_fragment.set_fragment(None);
    let input = no_fragment.as_str();
    let input = input.get("data:".len()..).ok_or(DataUrlError::NotDataUrl)?;
    decode_data_url_input(input, limit)
}

/// Decodes the part of a data: URL after `data:` (fragment already removed).
pub fn decode_data_url_input(input: &str, limit: u64) -> Result<DataUrl, DataUrlError> {
    let (mime_str, encoded) = input.split_once(',').ok_or(DataUrlError::NoComma)?;
    let mut mime_str = mime_str.trim_matches(is_ascii_ws).to_string();
    // For base64 the percent-decoded text is longer than the body (4 characters per 3 bytes,
    // plus ignorable whitespace), so only the decoded body is bounded by `limit`; the
    // intermediate is at most the size of the input, which the caller already holds.
    let body = if strip_base64_suffix(&mut mime_str) {
        let text = percent_decode(encoded.as_bytes(), u64::MAX)?;
        forgiving_base64_decode(&text, limit)?
    } else {
        percent_decode(encoded.as_bytes(), limit)?
    };
    if mime_str.starts_with(';') {
        mime_str.insert_str(0, "text/plain");
    }
    let mime = parse_mime_type(&mime_str).unwrap_or_else(MimeType::fallback);
    Ok(DataUrl { mime, body })
}

/// ASCII whitespace: tab, LF, FF, CR, space.
fn is_ascii_ws(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{c}' | '\r' | ' ')
}

/// If `mime` ends with `;`, spaces and `base64` (ASCII case-insensitive), removes that suffix
/// and returns true.
fn strip_base64_suffix(mime: &mut String) -> bool {
    let bytes = mime.as_bytes();
    if bytes.len() < 6 || !bytes[bytes.len() - 6..].eq_ignore_ascii_case(b"base64") {
        return false;
    }
    let mut end = bytes.len() - 6;
    while end > 0 && bytes[end - 1] == b' ' {
        end -= 1;
    }
    if end == 0 || bytes[end - 1] != b';' {
        return false;
    }
    mime.truncate(end - 1);
    true
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decoding (URL Standard): `%` followed by two hex digits becomes the byte; anything
/// else is copied. Stops with `TooLarge` as soon as the output exceeds `limit`.
fn percent_decode(input: &[u8], limit: u64) -> Result<Vec<u8>, DataUrlError> {
    // Output is never larger than the input, so a small input needs no check per byte.
    let mut out = Vec::with_capacity(input.len().min(limit as usize).min(1 << 20));
    let mut i = 0;
    while i < input.len() {
        let b = input[i];
        if b == b'%'
            && let (Some(h), Some(l)) = (
                input.get(i + 1).copied().and_then(hex),
                input.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(h * 16 + l);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
        if out.len() as u64 > limit {
            return Err(DataUrlError::TooLarge { limit });
        }
    }
    Ok(out)
}

/// Forgiving-base64 decode (Infra Standard), bounded by `limit` output bytes.
///
/// ASCII whitespace is removed; if the length is a multiple of 4, one or two trailing `=` are
/// removed; a remaining length of 1 mod 4, or any character outside the standard alphabet
/// (including `=`), fails. Unused trailing bits are discarded without being checked.
pub fn forgiving_base64_decode(input: &[u8], limit: u64) -> Result<Vec<u8>, DataUrlError> {
    let mut data: Vec<u8> = input
        .iter()
        .copied()
        .filter(|b| !matches!(b, b'\t' | b'\n' | 0x0c | b'\r' | b' '))
        .collect();
    if data.len().is_multiple_of(4) {
        for _ in 0..2 {
            if data.last() == Some(&b'=') {
                data.pop();
            }
        }
    }
    if data.len() % 4 == 1 {
        return Err(DataUrlError::InvalidBase64);
    }
    // Decoded size: 3 bytes per full group of 4, 1 or 2 bytes for a remainder of 2 or 3.
    let decoded_len = data.len() as u64 / 4 * 3
        + match data.len() % 4 {
            2 => 1,
            3 => 2,
            _ => 0,
        };
    if decoded_len > limit {
        return Err(DataUrlError::TooLarge { limit });
    }
    let mut out = Vec::with_capacity(decoded_len as usize);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for &c in &data {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(DataUrlError::InvalidBase64),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Ok(out)
}
