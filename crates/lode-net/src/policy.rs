//! URL policy: what may be requested, by whom, for which destination.
//!
//! The functions are pure. [`check_request`] composes them in this order: scheme allowlist,
//! bad ports, `file:` gating, `data:` navigation gating, mixed content. The engine runs it for
//! every request and again for every redirect hop (redirect driver: M3.3).

use std::fmt;
use std::net::IpAddr;

use url::{Host, Url};

use crate::request::Destination;

/// Why URL policy refused a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BlockReason {
    /// The scheme is not allowed for this destination (includes `javascript:`, `ftp:`, `blob:`).
    UnsupportedScheme,
    /// The port is on the Fetch "bad ports" list.
    BadPort,
    /// `file:` was requested by something other than the embedder or a `file:` document.
    FileAccess,
    /// A `data:` navigation started by page content (links, forms).
    DataNavigation,
    /// Blockable mixed content: an `http:` stylesheet on an `https:` page.
    MixedContent,
    /// The embedder vetoed a redirect hop (the `navigation_request` / `ResourcePolicy` stand-in).
    Embedder,
}

impl fmt::Display for BlockReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BlockReason::UnsupportedScheme => "unsupported scheme",
            BlockReason::BadPort => "port is blocked",
            BlockReason::FileAccess => "file: access from this initiator is not allowed",
            BlockReason::DataNavigation => "data: navigation from page content is not allowed",
            BlockReason::MixedContent => "mixed content",
            BlockReason::Embedder => "blocked by the embedder",
        })
    }
}

/// The policy decision for one request.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Verdict {
    Allow,
    /// Load this URL instead (an `http:` image upgraded to `https:`). If the upgraded load
    /// fails, the resource is not shown; there is no fallback to `http:`.
    Upgrade(Url),
    Block(BlockReason),
}

/// Who causes a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Initiator<'a> {
    /// The embedder (address bar, `load_url`, API calls).
    Embedder,
    /// A document with this URL: a link, or a subresource of the page. For
    /// `load_html(html, base_url)` documents pass the base URL (their *origin* is opaque, but
    /// their scheme still decides `file:` access and mixed content).
    Document(&'a Url),
}

/// Whether a request for `url` with `destination` may use its scheme at all.
///
/// - `Document`: `http`, `https`, `file`, `about:blank` and `data`.
/// - `Style`, `Image` and `Font`: `http`, `https`, `file` and `data`.
///
/// `data:` documents and `file:` are further gated by [`check_request`].
pub fn scheme_allowed(url: &Url, destination: Destination) -> bool {
    match url.scheme() {
        "http" | "https" | "file" | "data" => true,
        "about" => destination == Destination::Document && url.path() == "blank",
        _ => false,
    }
}

/// The Fetch Standard "bad ports": requests to them are blocked to stop cross-protocol attacks
/// (a page making an HTTP request to an SMTP or IRC port).
pub const BAD_PORTS: &[u16] = &[
    0, 1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101,
    102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427,
    465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990,
    993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667,
    6668, 6669, 6679, 6697, 10080,
];

/// Whether `port` is on the bad ports list.
pub fn is_bad_port(port: u16) -> bool {
    BAD_PORTS.contains(&port)
}

/// Whether `url` is an `http(s)` URL whose (explicit or default) port is a bad port.
pub fn has_bad_port(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.port_or_known_default().is_some_and(is_bad_port)
}

/// Potentially trustworthy URL (Secure Contexts), subset: `https`, `file`, `data`, and `http`
/// to a loopback host (`localhost`, `*.localhost`, `127.0.0.0/8`, `::1`).
pub fn is_potentially_trustworthy(url: &Url) -> bool {
    match url.scheme() {
        "https" | "file" | "data" => true,
        "http" => match url.host() {
            Some(Host::Domain(d)) => {
                let d = d.trim_end_matches('.').to_ascii_lowercase();
                d == "localhost" || d.ends_with(".localhost")
            }
            Some(Host::Ipv4(ip)) => IpAddr::V4(ip).is_loopback(),
            Some(Host::Ipv6(ip)) => IpAddr::V6(ip).is_loopback(),
            None => false,
        },
        _ => false,
    }
}

/// Mixed Content Level 2 (answered question 4): on an `https:` document, an `http:` **image** is
/// upgraded to `https:`, an `http:` **stylesheet** or **font** is blocked, and top-level navigations are not
/// subresources, so they are allowed. Requests to potentially trustworthy URLs (loopback) and
/// documents that are not `https:` are never mixed content.
pub fn mixed_content(document_url: &Url, destination: Destination, url: &Url) -> Verdict {
    if document_url.scheme() != "https" || url.scheme() != "http" || is_potentially_trustworthy(url)
    {
        return Verdict::Allow;
    }
    match destination {
        Destination::Document => Verdict::Allow,
        Destination::Image => {
            let mut upgraded = url.clone();
            // http -> https is a special-to-special change and cannot fail; an explicit port
            // (other than 80, which `url` already dropped) is kept.
            if upgraded.set_scheme("https").is_ok() {
                Verdict::Upgrade(upgraded)
            } else {
                Verdict::Block(BlockReason::MixedContent)
            }
        }
        // Style, Font and any destination added later: blockable by default.
        _ => Verdict::Block(BlockReason::MixedContent),
    }
}

/// `file:` gating: only the embedder or a `file:` document may load `file:` URLs. (Whether file
/// access is enabled at all is `EngineConfig` and the delegate's decision, not this crate's.)
pub fn file_access_allowed(url: &Url, initiator: Initiator<'_>) -> bool {
    if url.scheme() != "file" {
        return true;
    }
    match initiator {
        Initiator::Embedder => true,
        Initiator::Document(doc) => doc.scheme() == "file",
    }
}

/// Top-level `data:` navigation (answered question 7): allowed only when the embedder starts it.
pub fn data_navigation_allowed(
    url: &Url,
    destination: Destination,
    initiator: Initiator<'_>,
) -> bool {
    if url.scheme() != "data" || destination != Destination::Document {
        return true;
    }
    matches!(initiator, Initiator::Embedder)
}

/// The full policy for one request (or one redirect hop).
pub fn check_request(url: &Url, destination: Destination, initiator: Initiator<'_>) -> Verdict {
    if !scheme_allowed(url, destination) {
        return Verdict::Block(BlockReason::UnsupportedScheme);
    }
    if has_bad_port(url) {
        return Verdict::Block(BlockReason::BadPort);
    }
    if !file_access_allowed(url, initiator) {
        return Verdict::Block(BlockReason::FileAccess);
    }
    if !data_navigation_allowed(url, destination, initiator) {
        return Verdict::Block(BlockReason::DataNavigation);
    }
    match initiator {
        Initiator::Document(doc) => mixed_content(doc, destination, url),
        _ => Verdict::Allow,
    }
}
