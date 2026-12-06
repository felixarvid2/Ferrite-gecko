//! The redirect driver (M3.3): follows 301/302/303/307/308 with URL policy re-run on every hop.
//!
//! The [`Fetcher`] never follows redirects; this driver does, so a redirect to `file:`, to a bad
//! port or to mixed content is caught by the same code as a direct request. Per hop it
//! 1. resolves `Location` against the current URL (a missing, empty or unparsable `Location` is
//!    [`FetchError::BadRedirect`]; the Fetch Standard would hand the 3xx back as is, but the
//!    engine has no use for a redirect status without a target),
//! 2. carries the fragment of the previous URL over if `Location` has none (Fetch Standard),
//! 3. refuses non-`http(s)` targets (Fetch: a redirect may only lead to `http` or `https`; a
//!    redirect to `file:` is [`BlockReason::FileAccess`], whatever the initiator),
//! 4. runs [`check_request`] (scheme, bad ports, `file:`/`data:` gating, mixed content: an
//!    `Upgrade` verdict replaces the URL, a `Block` verdict fails the fetch),
//! 5. asks the embedder's hook, which can veto the hop ([`BlockReason::Embedder`]),
//! 6. recomputes `Referer` from the original referrer source ([`referrer_for`]).
//!
//! `GET` is the only method, so 303 (which turns other methods into `GET`) changes nothing.
//! After [`FetchLimits::max_redirects`] followed hops the next redirect response is
//! [`FetchError::TooManyRedirects`]; this cap is also the loop detector.

use std::time::{Duration, Instant};

use url::Url;

use crate::limits;
use crate::policy::{BlockReason, Initiator, Verdict, check_request};
use crate::referrer::referrer_for;
use crate::request::{CancelToken, Destination, FetchError, FetchRequest, FetchResponse, Fetcher};
use crate::sniff;

/// Who the request is for, from the engine's point of view.
#[derive(Clone, Copy, Debug)]
pub struct PolicyContext<'a> {
    /// Who causes the request (input of [`check_request`]).
    pub initiator: Initiator<'a>,
    /// The document whose `Referer` is computed per hop. `None` keeps the request's own
    /// `referrer` for the first request and tightens it (never widens) for later hops.
    pub referrer_source: Option<&'a Url>,
}

impl<'a> PolicyContext<'a> {
    pub fn new(initiator: Initiator<'a>) -> PolicyContext<'a> {
        PolicyContext {
            initiator,
            referrer_source: None,
        }
    }
}

/// Limits of one [`fetch_with_redirects`] call.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct FetchLimits {
    /// Redirect hops followed before [`FetchError::TooManyRedirects`].
    pub max_redirects: u32,
    /// Body limit applied by [`FinalResponse::read_body`].
    pub max_body_bytes: u64,
    /// Total time for all hops and the body ([`FinalResponse::read_body`] uses the same deadline).
    pub timeout: Duration,
    /// Checked before every hop and every body chunk.
    pub cancel: CancelToken,
}

impl FetchLimits {
    /// The design defaults: 20 hops, 120 s, the given body limit.
    pub fn new(max_body_bytes: u64, cancel: CancelToken) -> FetchLimits {
        FetchLimits {
            max_redirects: limits::MAX_REDIRECTS,
            max_body_bytes,
            timeout: limits::TOTAL_TIMEOUT,
            cancel,
        }
    }
}

/// One redirect hop, shown to the embedder hook before it is followed.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct RedirectHop<'a> {
    /// The URL that answered with a redirect.
    pub from: &'a Url,
    /// The next URL, after fragment inheritance and a mixed-content upgrade.
    pub to: &'a Url,
    pub status: u16,
    /// 1 for the first redirect.
    pub hop: u32,
    pub destination: Destination,
}

/// The embedder's answer for a hop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HopDecision {
    Follow,
    /// Fails the fetch with [`BlockReason::Embedder`].
    Deny,
}

/// The embedder hook (stand-in for `ResourcePolicy::resource_request` and `navigation_request`).
pub type HopHook<'a> = dyn FnMut(&RedirectHop<'_>) -> HopDecision + 'a;

/// The final, non-redirect response with where it came from.
#[non_exhaustive]
pub struct FinalResponse {
    /// Status and headers are final; the body is not read yet.
    pub response: FetchResponse,
    /// The URL that produced `response`, with the inherited fragment.
    pub url: Url,
    /// The URLs requested before `url`, in order (the first is the original request URL, after
    /// a possible upgrade). Empty without redirects.
    pub chain: Vec<Url>,
    max_body_bytes: u64,
    deadline: Instant,
    cancel: CancelToken,
}

impl std::fmt::Debug for FinalResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FinalResponse")
            .field("url", &self.url)
            .field("chain", &self.chain)
            .field("response", &self.response)
            .finish_non_exhaustive()
    }
}

impl FinalResponse {
    /// Whether any redirect was followed.
    pub fn redirected(&self) -> bool {
        !self.chain.is_empty()
    }

    /// The raw `Content-Type` header.
    pub fn content_type(&self) -> Option<&str> {
        self.response.header("content-type")
    }

    /// Whether `X-Content-Type-Options: nosniff` is set.
    pub fn nosniff(&self) -> bool {
        sniff::has_nosniff(&self.response.headers)
    }

    /// Reads the body under the limits of the fetch (size, remaining time, cancel token).
    pub fn read_body(&mut self) -> Result<Vec<u8>, FetchError> {
        self.response
            .read_limited(self.max_body_bytes, self.deadline, &self.cancel)
    }
}

fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

/// Applies the URL policy verdict: the URL to use, or the error.
fn apply_policy(
    url: Url,
    destination: Destination,
    initiator: Initiator<'_>,
) -> Result<Url, FetchError> {
    match check_request(&url, destination, initiator) {
        Verdict::Allow => Ok(url),
        Verdict::Upgrade(upgraded) => Ok(upgraded),
        Verdict::Block(reason) => Err(FetchError::Blocked(reason)),
    }
}

/// Fetches `request`, following redirects. See the module docs for the per-hop checks.
///
/// URL policy also runs on the first URL (an `Upgrade` verdict replaces it); the hook runs for
/// redirect hops only, because the first request is the embedder's own decision.
pub fn fetch_with_redirects(
    fetcher: &dyn Fetcher,
    request: FetchRequest,
    policy_ctx: PolicyContext<'_>,
    hooks: &mut HopHook<'_>,
    limits: &FetchLimits,
) -> Result<FinalResponse, FetchError> {
    let deadline = Instant::now() + limits.timeout;
    let destination = request.destination;
    let referrer_source = policy_ctx
        .referrer_source
        .or(request.referrer.as_ref())
        .cloned();
    let mut req = request;
    let mut chain: Vec<Url> = Vec::new();

    req.url = apply_policy(req.url.clone(), destination, policy_ctx.initiator)?;
    if let Some(src) = policy_ctx.referrer_source {
        req.referrer = referrer_for(src, &req.url);
    }

    let mut hops: u32 = 0;
    loop {
        if limits.cancel.is_cancelled() {
            return Err(FetchError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(FetchError::TimedOut);
        }
        let response = fetcher.fetch(&req, &limits.cancel)?;
        if !is_redirect_status(response.status) {
            return Ok(FinalResponse {
                response,
                url: req.url,
                chain,
                max_body_bytes: limits.max_body_bytes,
                deadline,
                cancel: limits.cancel.clone(),
            });
        }
        let status = response.status;
        let location = response
            .header("location")
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        drop(response);
        let Some(location) = location else {
            return Err(FetchError::BadRedirect(format!(
                "status {status} without a Location header"
            )));
        };
        if hops >= limits.max_redirects {
            return Err(FetchError::TooManyRedirects);
        }
        let mut next = req.url.join(&location).map_err(|e| {
            FetchError::BadRedirect(format!("unparsable Location {location:?}: {e}"))
        })?;
        if next.fragment().is_none() {
            next.set_fragment(req.url.fragment());
        }
        // Fetch: a redirect can only lead to http(s). `file:` gets its own reason.
        match next.scheme() {
            "http" | "https" => {}
            "file" => return Err(FetchError::Blocked(BlockReason::FileAccess)),
            _ => return Err(FetchError::Blocked(BlockReason::UnsupportedScheme)),
        }
        let next = apply_policy(next, destination, policy_ctx.initiator)?;
        hops += 1;
        let hop = RedirectHop {
            from: &req.url,
            to: &next,
            status,
            hop: hops,
            destination,
        };
        if hooks(&hop) == HopDecision::Deny {
            return Err(FetchError::Blocked(BlockReason::Embedder));
        }
        req.referrer = referrer_source
            .as_ref()
            .and_then(|src| referrer_for(src, &next));
        chain.push(std::mem::replace(&mut req.url, next));
    }
}
