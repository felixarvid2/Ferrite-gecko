//! `HttpFetcher`: the built-in [`Fetcher`] (cargo feature `http-client`, M3.4).
//!
//! - Transport: ureq 3, HTTP/1.1 only, no cookies, no cache, no proxy (the embedder that needs
//!   them supplies its own [`Fetcher`]; environment proxies are deliberately ignored).
//! - TLS: rustls 0.23 with the `ring` provider (no aws-lc-rs) and `rustls-platform-verifier`
//!   for certificates (the operating system's trust store; no bundled `webpki-roots`). There
//!   is no API to turn verification off or to add roots, and none is planned (decision N3).
//! - Redirects are off in ureq: 3xx responses go back to the engine's redirect driver, which
//!   re-runs URL policy per hop.
//! - Timeouts: connect 30 s, read 30 s, total 120 s ([`crate::limits`]).
//! - `Content-Encoding` `gzip`, `deflate` and `br` is decoded while streaming. The decoded
//!   bytes are what the caller's body limit counts, so a compression bomb stops at the limit.
//!   `Content-Encoding` and `Content-Length` are removed from the returned headers once the
//!   body is decoded. Unknown encodings are an error rather than undecoded bytes.
//! - Request headers come from [`FetchRequest::headers`] (`Accept`, `User-Agent`) plus
//!   `Referer`; hop-by-hop, framing and credential headers are ignored, and URL credentials
//!   are never sent.

use std::io::{self, Cursor, Read};
use std::sync::Arc;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Error as UreqError};

use crate::limits::{CONNECT_TIMEOUT, READ_TIMEOUT, TOTAL_TIMEOUT};
use crate::request::{CancelToken, FetchError, FetchRequest, FetchResponse, Fetcher};

/// Value of `Accept-Encoding`: what [`decode_body`] can decode.
const ACCEPT_ENCODING: &str = "gzip, deflate, br";
/// Most `Content-Encoding` layers decoded (a hostile server could stack thousands).
const MAX_ENCODING_LAYERS: usize = 4;
/// Brotli decoder input buffer, bytes.
const BROTLI_BUFFER: usize = 8 * 1024;
/// The `User-Agent` used when the request carries none.
const DEFAULT_USER_AGENT: &str = "Lodestone";

/// Request headers the caller may not set: framing, connection management, content coding
/// (set here) and credentials (no cookies, no ambient authentication).
const IGNORED_HEADERS: &[&str] = &[
    "host",
    "connection",
    "content-length",
    "transfer-encoding",
    "upgrade",
    "te",
    "trailer",
    "keep-alive",
    "accept-encoding",
    "cookie",
    "authorization",
    "proxy-authorization",
    "referer",
];

/// The built-in ureq [`Fetcher`]. Cloning shares the connection pool.
#[derive(Clone)]
pub struct HttpFetcher {
    agent: Agent,
}

impl std::fmt::Debug for HttpFetcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpFetcher").finish_non_exhaustive()
    }
}

impl Default for HttpFetcher {
    fn default() -> Self {
        HttpFetcher::new()
    }
}

impl HttpFetcher {
    pub fn new() -> HttpFetcher {
        // Deprecated only because ring has no post-quantum key exchange; we chose ring over
        // aws-lc-rs (D10), and classical key exchange is what servers still negotiate.
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .root_certs(RootCerts::PlatformVerifier)
            .unversioned_rustls_crypto_provider(provider)
            .build();
        let agent: Agent = Agent::config_builder()
            .tls_config(tls)
            .http_status_as_error(false)
            .max_redirects(0)
            .proxy(None)
            .user_agent(DEFAULT_USER_AGENT)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .timeout_per_read(Some(READ_TIMEOUT))
            .timeout_global(Some(TOTAL_TIMEOUT))
            .build()
            .into();
        HttpFetcher { agent }
    }
}

fn map_error(e: UreqError) -> FetchError {
    match e {
        UreqError::Timeout(_) => FetchError::TimedOut,
        other => FetchError::Network(other.to_string()),
    }
}

impl Fetcher for HttpFetcher {
    fn fetch(&self, req: &FetchRequest, cancel: &CancelToken) -> Result<FetchResponse, FetchError> {
        if cancel.is_cancelled() {
            return Err(FetchError::Cancelled);
        }
        if !matches!(req.url.scheme(), "http" | "https") {
            return Err(FetchError::Network(format!(
                "unsupported scheme {}",
                req.url.scheme()
            )));
        }
        // The fragment is never sent; credentials in the URL are never used.
        let mut url = req.url.clone();
        url.set_fragment(None);
        let _ = url.set_username("");
        let _ = url.set_password(None);

        let mut builder = self.agent.get(url.as_str());
        for (name, value) in &req.headers {
            if !IGNORED_HEADERS.iter().any(|h| name.eq_ignore_ascii_case(h)) {
                builder = builder.header(name.as_str(), value.as_str());
            }
        }
        builder = builder.header("Accept-Encoding", ACCEPT_ENCODING);
        if let Some(referrer) = &req.referrer {
            builder = builder.header("Referer", referrer.as_str());
        }
        let response = builder.call().map_err(map_error)?;
        if cancel.is_cancelled() {
            return Err(FetchError::Cancelled);
        }

        let status = response.status().as_u16();
        let mut headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .map(|(n, v)| {
                (
                    n.as_str().to_string(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        let encodings = content_encodings(&headers)?;
        let raw = CancelReader {
            inner: response.into_body().into_reader(),
            cancel: cancel.clone(),
        };
        let body: Box<dyn Read + Send> = if encodings.is_empty() {
            Box::new(raw)
        } else {
            headers.retain(|(n, _)| {
                !n.eq_ignore_ascii_case("content-encoding")
                    && !n.eq_ignore_ascii_case("content-length")
            });
            decode_body(Box::new(raw), &encodings)
        };
        Ok(FetchResponse::new(status, headers, body))
    }
}

/// A body reader that stops once the fetch is cancelled.
struct CancelReader<R> {
    inner: R,
    cancel: CancelToken,
}

impl<R: Read> Read for CancelReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("cancelled"));
        }
        self.inner.read(buf)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Gzip,
    Deflate,
    Brotli,
}

/// The codings to undo, in the order of the header (the order they were applied). `identity`
/// is skipped; anything unknown or more than [`MAX_ENCODING_LAYERS`] layers is an error.
fn content_encodings(headers: &[(String, String)]) -> Result<Vec<Encoding>, FetchError> {
    let mut out = Vec::new();
    for (_, value) in headers
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("content-encoding"))
    {
        for token in value.split(',') {
            match token.trim().to_ascii_lowercase().as_str() {
                "" | "identity" => {}
                "gzip" | "x-gzip" => out.push(Encoding::Gzip),
                "deflate" => out.push(Encoding::Deflate),
                "br" => out.push(Encoding::Brotli),
                other => {
                    return Err(FetchError::Network(format!(
                        "unsupported content-encoding {other:?}"
                    )));
                }
            }
        }
    }
    if out.len() > MAX_ENCODING_LAYERS {
        return Err(FetchError::Network(
            "too many content-encoding layers".into(),
        ));
    }
    Ok(out)
}

/// Wraps `body` in decoders, the last-applied coding outermost-first undone.
fn decode_body(body: Box<dyn Read + Send>, encodings: &[Encoding]) -> Box<dyn Read + Send> {
    let mut reader = body;
    for enc in encodings.iter().rev() {
        reader = match enc {
            Encoding::Gzip => Box::new(flate2::read::MultiGzDecoder::new(reader)),
            Encoding::Deflate => Box::new(DeflateReader::new(reader)),
            Encoding::Brotli => Box::new(brotli_decompressor::Decompressor::new(
                reader,
                BROTLI_BUFFER,
            )),
        };
    }
    reader
}

/// HTTP `deflate` is the zlib format (RFC 1950), but some servers send raw deflate (RFC 1951).
/// The first two bytes tell them apart on the first read.
struct DeflateReader {
    state: DeflateState,
}

enum DeflateState {
    Undecided(Box<dyn Read + Send>),
    Zlib(flate2::read::ZlibDecoder<Box<dyn Read + Send>>),
    Raw(flate2::read::DeflateDecoder<Box<dyn Read + Send>>),
    Failed,
}

impl DeflateReader {
    fn new(inner: Box<dyn Read + Send>) -> DeflateReader {
        DeflateReader {
            state: DeflateState::Undecided(inner),
        }
    }
}

fn is_zlib_header(head: &[u8]) -> bool {
    head.len() == 2
        && head[0] & 0x0f == 8
        && head[0] >> 4 <= 7
        && (u16::from(head[0]) << 8 | u16::from(head[1])) % 31 == 0
}

impl Read for DeflateReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let DeflateState::Undecided(_) = self.state {
            let DeflateState::Undecided(mut inner) =
                std::mem::replace(&mut self.state, DeflateState::Failed)
            else {
                unreachable!("checked above");
            };
            let mut head = Vec::with_capacity(2);
            (&mut inner).take(2).read_to_end(&mut head)?;
            let zlib = is_zlib_header(&head);
            let chained: Box<dyn Read + Send> = Box::new(Cursor::new(head).chain(inner));
            self.state = if zlib {
                DeflateState::Zlib(flate2::read::ZlibDecoder::new(chained))
            } else {
                DeflateState::Raw(flate2::read::DeflateDecoder::new(chained))
            };
        }
        match &mut self.state {
            DeflateState::Zlib(d) => d.read(buf),
            DeflateState::Raw(d) => d.read(buf),
            _ => Err(io::Error::other("deflate stream failed")),
        }
    }
}
