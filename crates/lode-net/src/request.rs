//! Request and response types, the [`Fetcher`] trait and cancellation.

use std::fmt;
use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use url::Url;

use crate::body::read_body;
use crate::origin::Origin;
use crate::policy::BlockReason;

/// What a request is for. Policy (schemes, mixed content, size limits) depends on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Destination {
    /// A top-level navigation.
    Document,
    /// A `<link rel=stylesheet>`.
    Style,
    /// An `<img>`.
    Image,
    /// A web font (`@font-face` `src: url()`).
    Font,
}

/// The request method. Only `GET` exists: the engine has no forms or script yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Method {
    Get,
}

/// A request handed to a [`Fetcher`]. Build it with [`FetchRequest::new`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct FetchRequest {
    pub url: Url,
    pub method: Method,
    pub destination: Destination,
    /// The origin that caused the request; `None` when the embedder started it.
    pub initiator: Option<Origin>,
    /// The URL of the top-level document the request belongs to.
    pub top_level_url: Option<Url>,
    /// The already-computed `Referer` value (see [`crate::referrer`]).
    pub referrer: Option<Url>,
    /// Extra headers (`Accept`, `User-Agent`).
    pub headers: Vec<(String, String)>,
}

impl FetchRequest {
    /// A `GET` for `url` with no initiator, referrer or headers.
    pub fn new(url: Url, destination: Destination) -> FetchRequest {
        FetchRequest {
            url,
            method: Method::Get,
            destination,
            initiator: None,
            top_level_url: None,
            referrer: None,
            headers: Vec::new(),
        }
    }
}

/// A response. Redirects (3xx) are returned as they are: the engine follows them.
#[non_exhaustive]
pub struct FetchResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read + Send>,
}

impl FetchResponse {
    pub fn new(status: u16, headers: Vec<(String, String)>, body: Box<dyn Read + Send>) -> Self {
        FetchResponse {
            status,
            headers,
            body,
        }
    }

    /// The first header called `name` (ASCII case-insensitive).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Reads the whole body under `limit`, a deadline and a cancel token. A `Content-Length`
    /// larger than `limit` fails at once without reading. See [`read_body`].
    pub fn read_limited(
        &mut self,
        limit: u64,
        deadline: Instant,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>, FetchError> {
        if let Some(len) = self
            .header("content-length")
            .and_then(|v| v.trim().parse::<u64>().ok())
            && len > limit
        {
            return Err(FetchError::TooLarge { limit });
        }
        read_body(&mut self.body, limit, deadline, cancel)
    }
}

impl fmt::Debug for FetchResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FetchResponse")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}

/// Why a fetch failed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FetchError {
    /// URL policy refused the request.
    Blocked(BlockReason),
    Cancelled,
    TimedOut,
    /// The body is larger than `limit` bytes.
    TooLarge {
        limit: u64,
    },
    /// A transport failure (DNS, connection, TLS, protocol).
    Network(String),
    /// More than the allowed number of redirect hops ([`crate::limits::MAX_REDIRECTS`]).
    TooManyRedirects,
    /// A redirect response with a missing, empty or unparsable `Location`.
    BadRedirect(String),
    /// A local I/O failure.
    Io(String),
}

impl fmt::Display for FetchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FetchError::Blocked(r) => write!(f, "blocked: {r}"),
            FetchError::Cancelled => f.write_str("cancelled"),
            FetchError::TimedOut => f.write_str("timed out"),
            FetchError::TooLarge { limit } => write!(f, "body larger than {limit} bytes"),
            FetchError::Network(e) => write!(f, "network error: {e}"),
            FetchError::TooManyRedirects => f.write_str("too many redirects"),
            FetchError::BadRedirect(e) => write!(f, "bad redirect: {e}"),
            FetchError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

impl std::error::Error for FetchError {}

/// A cloneable cancellation flag. Cancelling is sticky and visible to all clones.
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    pub fn new() -> CancelToken {
        CancelToken::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Transport, supplied by the embedder: one fetcher is one network context.
///
/// The engine runs URL policy before calling it and follows redirects itself, so an
/// implementation never needs to enforce the policy again. It is called from worker threads.
pub trait Fetcher: Send + Sync {
    /// Performs one request. Must not follow redirects: 3xx responses go back to the engine.
    /// Should return [`FetchError::Cancelled`] soon after `cancel` is set.
    fn fetch(&self, req: &FetchRequest, cancel: &CancelToken) -> Result<FetchResponse, FetchError>;
}
