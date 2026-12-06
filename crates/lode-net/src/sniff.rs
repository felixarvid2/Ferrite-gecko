//! MIME sniffing, a subset of the WHATWG MIME Sniffing Standard (M3.3).
//!
//! Implemented:
//! - `X-Content-Type-Options: nosniff` ([`has_nosniff`]): no sniffing at all; stylesheets must
//!   be `text/css` ([`stylesheet_allowed`]).
//! - Documents ([`sniff_document`]): `text/html` and `text/plain` are taken as declared (a
//!   `text/plain` document is never sniffed as HTML); a missing or unknown type
//!   (`unknown/unknown`, `application/unknown`, `*/*`, unparsable) is sniffed: HTML
//!   signatures, then image signatures, then "text if no binary bytes", else binary.
//! - Images ([`sniff_image`]): PNG, JPEG, GIF, WebP and BMP signatures.
//!
//! Not implemented: the audio/video/font/archive signatures, `text/xml` and PDF detection, the
//! "apache bug" rule, UTF-16 BOM text detection beyond the BOM check, and quirks-mode
//! leniency for stylesheets (a stylesheet needs `text/css` or no type at all). Only the first
//! [`SNIFF_BYTES`] bytes are examined.

/// How many leading bytes the sniffer looks at (the resource header length of the standard).
pub const SNIFF_BYTES: usize = 1445;

/// The effective type of a document response.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DocumentType {
    /// Render as HTML.
    Html,
    /// Render as text (a synthesized `<pre>` document).
    PlainText,
    /// Not renderable by the engine; the essence (`image/png`, `application/octet-stream`).
    Other(String),
}

/// Raster image formats the signature sniffer knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageKind {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
}

impl ImageKind {
    pub fn mime(self) -> &'static str {
        match self {
            ImageKind::Png => "image/png",
            ImageKind::Jpeg => "image/jpeg",
            ImageKind::Gif => "image/gif",
            ImageKind::Webp => "image/webp",
            ImageKind::Bmp => "image/bmp",
        }
    }
}

/// The lowercase `type/subtype` of a `Content-Type` value, parameters dropped; `None` if it is
/// not of that form.
pub fn mime_essence(content_type: &str) -> Option<String> {
    let essence = content_type.split(';').next()?.trim();
    let (ty, sub) = essence.split_once('/')?;
    let token = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
    };
    (token(ty) && token(sub)).then(|| essence.to_ascii_lowercase())
}

/// Whether the headers carry `X-Content-Type-Options: nosniff` (the first value of the first
/// such header, ASCII case-insensitive).
pub fn has_nosniff(headers: &[(String, String)]) -> bool {
    headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("x-content-type-options"))
        .and_then(|(_, v)| v.split(',').next())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("nosniff"))
}

/// Whether a stylesheet response may be used: `text/css`, or (without `nosniff`) no usable
/// type at all. Everything else, including `text/plain`, is refused.
pub fn stylesheet_allowed(content_type: Option<&str>, nosniff: bool) -> bool {
    match content_type.and_then(mime_essence) {
        Some(e) => e == "text/css",
        None => !nosniff && content_type.is_none_or(|c| c.trim().is_empty()),
    }
}

fn is_unknown_type(essence: Option<&str>) -> bool {
    matches!(
        essence,
        None | Some("unknown/unknown" | "application/unknown" | "*/*")
    )
}

const WS: &[u8] = b"\t\n\x0c\r ";

fn is_html_signature(data: &[u8]) -> bool {
    let start = data
        .iter()
        .position(|b| !WS.contains(b))
        .unwrap_or(data.len());
    let d = &data[start..];
    if d.len() >= 4 && d[..4] == *b"<!--" {
        return true;
    }
    const TAGS: &[&[u8]] = &[
        b"<!DOCTYPE HTML",
        b"<HTML",
        b"<HEAD",
        b"<SCRIPT",
        b"<IFRAME",
        b"<H1",
        b"<DIV",
        b"<FONT",
        b"<TABLE",
        b"<A",
        b"<STYLE",
        b"<TITLE",
        b"<B",
        b"<BODY",
        b"<BR",
        b"<P",
    ];
    TAGS.iter().any(|tag| {
        d.len() > tag.len()
            && d[..tag.len()].eq_ignore_ascii_case(tag)
            && matches!(d[tag.len()], b' ' | b'>')
    })
}

/// The image kind whose signature starts `data`.
fn image_signature(data: &[u8]) -> Option<ImageKind> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageKind::Png)
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some(ImageKind::Jpeg)
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some(ImageKind::Gif)
    } else if data.len() >= 14 && data.starts_with(b"RIFF") && &data[8..14] == b"WEBPVP" {
        Some(ImageKind::Webp)
    } else if data.starts_with(b"BM") {
        Some(ImageKind::Bmp)
    } else {
        None
    }
}

/// Text-or-binary: no binary data byte (0x00-0x08, 0x0B, 0x0E-0x1A, 0x1C-0x1F), or a BOM.
fn looks_like_text(data: &[u8]) -> bool {
    if data.starts_with(b"\xef\xbb\xbf")
        || data.starts_with(b"\xfe\xff")
        || data.starts_with(b"\xff\xfe")
    {
        return true;
    }
    !data
        .iter()
        .any(|&b| matches!(b, 0x00..=0x08 | 0x0b | 0x0e..=0x1a | 0x1c..=0x1f))
}

/// The effective type of a document response. `body` is the start of the body (more than
/// [`SNIFF_BYTES`] bytes are ignored).
pub fn sniff_document(content_type: Option<&str>, nosniff: bool, body: &[u8]) -> DocumentType {
    let essence = content_type.and_then(mime_essence);
    match essence.as_deref() {
        Some("text/html") => return DocumentType::Html,
        Some("text/plain") => return DocumentType::PlainText,
        _ => {}
    }
    if !is_unknown_type(essence.as_deref()) {
        return DocumentType::Other(essence.unwrap_or_default());
    }
    let octet = || DocumentType::Other("application/octet-stream".to_string());
    if nosniff {
        return octet();
    }
    let head = &body[..body.len().min(SNIFF_BYTES)];
    if is_html_signature(head) {
        DocumentType::Html
    } else if let Some(kind) = image_signature(head) {
        DocumentType::Other(kind.mime().to_string())
    } else if looks_like_text(head) {
        DocumentType::PlainText
    } else {
        octet()
    }
}

/// The image format of an image response, or `None` if it must not be decoded.
///
/// The signature decides, as in browsers (a mislabelled PNG is a PNG). With `nosniff` the
/// declared type must additionally be an `image/*` type and agree with the signature.
pub fn sniff_image(content_type: Option<&str>, nosniff: bool, body: &[u8]) -> Option<ImageKind> {
    let kind = image_signature(&body[..body.len().min(SNIFF_BYTES)])?;
    if nosniff {
        let essence = content_type.and_then(mime_essence)?;
        let declared = if essence == "image/jpg" {
            "image/jpeg"
        } else {
            essence.as_str()
        };
        if declared != kind.mime() {
            return None;
        }
    }
    Some(kind)
}
