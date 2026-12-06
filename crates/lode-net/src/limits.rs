//! The limits table of `docs/design/PHASE6_NETWORK_INPUT.md` section 4, as constants.
//! Documented in `docs/SECURITY_MODEL.md`. Embedders may configure lower values later; these are
//! the defaults and upper bounds the engine is designed for.

use std::time::Duration;

/// Document body, bytes (the existing `EngineConfig::max_document_bytes` default).
pub const MAX_DOCUMENT_BYTES: u64 = 16 * 1024 * 1024;
/// One stylesheet body, bytes.
pub const MAX_STYLESHEET_BYTES: u64 = 4 * 1024 * 1024;
/// One web font (`@font-face`) body, bytes.
pub const MAX_FONT_BYTES: u64 = 16 * 1024 * 1024;
/// Encoded web font bytes one page loads in total.
pub const MAX_FONTS_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// One encoded image body, bytes.
pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;
/// All subresource bodies of one document together, bytes.
pub const MAX_SUBRESOURCE_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
/// Subresource requests per document.
pub const MAX_SUBRESOURCE_REQUESTS: usize = 1024;
/// Concurrent fetches per view.
pub const MAX_CONCURRENT_FETCHES_PER_VIEW: usize = 6;
/// Decoded image side, pixels (checked from the header before allocating; used by M3.7).
pub const MAX_IMAGE_SIDE: u32 = 16384;
/// Decoded image area, pixels (2^25).
pub const MAX_IMAGE_PIXELS: u64 = 1 << 25;
/// Decoded images of one document together, bytes.
pub const MAX_DECODED_IMAGES_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// Redirect hops before `TooManyRedirects` (used by the redirect driver, M3.3).
pub const MAX_REDIRECTS: u32 = 20;
/// Connect timeout for transports that can honour it.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Per-read timeout for transports that can honour it.
pub const READ_TIMEOUT: Duration = Duration::from_secs(30);
/// Total time for one fetch including body.
pub const TOTAL_TIMEOUT: Duration = Duration::from_secs(120);
/// Chunk size of [`crate::body::read_body`]: cancellation and the deadline are checked per chunk.
pub const BODY_CHUNK_BYTES: usize = 16 * 1024;
/// Decoded `data:` URL body, bytes (equal to the largest body any destination accepts).
pub const MAX_DATA_URL_BYTES: u64 = MAX_DOCUMENT_BYTES;
/// Longest `Referer` value, bytes; longer values are reduced to the origin (Referrer Policy).
pub const MAX_REFERRER_BYTES: usize = 4096;
