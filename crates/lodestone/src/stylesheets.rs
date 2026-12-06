//! External stylesheets (phase 6, M3.6): `<link rel=stylesheet>` and `@import`.
//!
//! The author sheets of a page are the `<style>` elements and the `<link>` elements in tree
//! order (`lode_css::author_stylesheets_with`). A usable link (HTML §4.6.7) has a `rel` with the
//! `stylesheet` token (ASCII case-insensitive) and without `alternate`, no `disabled` attribute,
//! a `type` that is empty or `text/css`, and a non-empty `href`. Its `media` attribute gates the
//! sheet like an `@media` block around it: the sheet is loaded and parsed whatever the query says
//! and the cascade evaluates the query against the current viewport, so a resize or a changed
//! window applies it without a reload.
//!
//! A loaded sheet contributes its `@import` sheets first (in rule order, each gated by the
//! media list of its import and of everything above it), then its own rules, so the cascade
//! order of a link is the order of the flattened import tree. Imports nest at most
//! [`MAX_IMPORT_DEPTH`] levels deep, a page loads at most [`MAX_SHEETS_PER_PAGE`] external sheets
//! (links and imports, each use counted), and a sheet that imports a sheet of its own import
//! chain (a cycle) is skipped at the repeat.
//!
//! Loading is synchronous inside the page build (and again, for URLs not seen before, when a
//! mutation changes a `<link>`): the design's asynchronous loading with a 2 s render block is
//! not implemented. Instead the same 2 s ([`BLOCKING_TIMEOUT`]) is the budget of all network
//! fetches of one build; a sheet that does not arrive in time is dropped, not applied late.
//! Because every sheet sits in its document slot, the cascade order cannot depend on arrival.
//!
//! Per URL, for destination `Style`: `lode_net::policy::check_request` (schemes, bad ports,
//! `file:` only from a `file:` document, an `http:` sheet on an `https:` page is blocked), then
//! the embedder's [`ResourcePolicy`] if any (on the embedder thread here, and once per redirect
//! hop for `http(s)`); a policy block queues [`crate::ViewEvent::ResourceBlocked`]. Then `data:`
//! (`lode_net::data_url`), `file:` (when [`crate::EngineConfig`] allows it) or, for `http(s)`,
//! the view's [`Fetcher`] through `lode_net::redirect::fetch_with_redirects`. A network response
//! must be 2xx and, if it names a type, `text/css`. Sheets are at most
//! `limits::MAX_STYLESHEET_BYTES`, and the sheets of one page at most
//! `limits::MAX_SUBRESOURCE_TOTAL_BYTES` together. The text is UTF-8 (a BOM is removed, bad
//! bytes become U+FFFD); the HTTP charset and `@charset` are not used.
//!
//! Results (text or failure) are kept per page by URL, so a restyle after a DOM mutation does
//! not fetch again.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lode_css::{MediaCondition, Origin, Stylesheet};
use lode_dom::{Document, NodeId};
use lode_net::limits;
use lode_net::policy::{self, Initiator, Verdict};
use lode_net::redirect::{FetchLimits, HopDecision, PolicyContext, fetch_with_redirects};
use lode_net::{CancelToken, Destination, FetchRequest, Fetcher};
use url::Url;

use crate::net::{ResourceDecision, ResourcePolicy, ResourceRequest};

/// Deepest `@import` nesting loaded: a `<link>` sheet is level 0, what it imports level 1.
pub const MAX_IMPORT_DEPTH: usize = 8;
/// Most external sheets (links and imports, every use counted) applied to one page.
pub const MAX_SHEETS_PER_PAGE: usize = 256;
/// Time all network sheet fetches of one page build may take together.
pub const BLOCKING_TIMEOUT: Duration = Duration::from_secs(2);

/// What loading the external stylesheets of the current page did, see
/// [`crate::View::stylesheet_stats`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct StylesheetStats {
    /// `<link>` elements that are stylesheet links (rel, type, `disabled` and `href` checked).
    pub links: usize,
    /// External sheets applied, links and imports, each use counted.
    pub applied: usize,
    /// Sheets that could not be applied: blocked by URL policy or [`ResourcePolicy`], not
    /// loadable (no fetcher, file access off), failed, too large, late or of the wrong type.
    pub failed: usize,
    /// The part of `failed` that the embedder's [`ResourcePolicy`] blocked.
    pub blocked: usize,
    /// Sheets (links or imports) not loaded because of a cycle, a depth over
    /// [`MAX_IMPORT_DEPTH`] or the [`MAX_SHEETS_PER_PAGE`] cap.
    pub imports_skipped: usize,
    /// Bytes of sheet text held.
    pub bytes: u64,
}

/// The outcome of fetching one URL.
#[derive(Clone, Debug)]
enum Fetched {
    Text(Arc<str>),
    Failed,
    Blocked,
}

/// Fetch results of one page by URL (fragment removed), kept across rebuilds of its sheets.
#[derive(Debug, Default)]
pub(crate) struct SheetCache {
    results: HashMap<Url, Fetched>,
    bytes: u64,
}

/// What the loader may use, borrowed from the view.
pub(crate) struct SheetServices<'a> {
    /// The document's URL: the initiator of requests (policy, mixed content, `file:` rule).
    pub document_url: &'a Url,
    /// The document base URL (`<base href>`, see `crate::base_url`): what `<link href>`, the
    /// `@import` of `<style>` elements and the `url()` of `<style>` elements resolve against.
    pub base_url: &'a Url,
    pub allow_file: bool,
    pub fetcher: Option<&'a Arc<dyn Fetcher>>,
    pub policy: Option<&'a Arc<dyn ResourcePolicy>>,
}

/// The author sheets of a page, in cascade order.
#[derive(Debug, Default)]
pub(crate) struct PageSheets {
    pub sheets: Vec<Stylesheet>,
    pub stats: StylesheetStats,
    /// URLs the [`ResourcePolicy`] blocked for the first time in this build.
    pub newly_blocked: Vec<Url>,
}

/// The `<style>` and `<link>` sheets of `document`, in tree order.
pub(crate) fn author_sheets(
    document: &Document,
    services: &SheetServices<'_>,
    cache: &mut SheetCache,
) -> PageSheets {
    author_sheets_within(document, services, cache, BLOCKING_TIMEOUT)
}

fn author_sheets_within(
    document: &Document,
    services: &SheetServices<'_>,
    cache: &mut SheetCache,
    timeout: Duration,
) -> PageSheets {
    let loader = Loader {
        services,
        cache,
        deadline: Instant::now() + timeout,
        stats: StylesheetStats::default(),
        newly_blocked: Vec::new(),
    };
    let base = services.base_url;
    // The loader is used by both callbacks, one after the other, never at the same time.
    let loader = std::cell::RefCell::new(loader);
    let sheets = lode_css::author_stylesheets_with_base(
        document,
        Some(base),
        |node| loader.borrow_mut().link(document, node),
        |sheet| loader.borrow_mut().style_imports(sheet),
    );
    let mut loader = loader.into_inner();
    loader.stats.bytes = loader.cache.bytes;
    PageSheets {
        sheets,
        stats: loader.stats,
        newly_blocked: loader.newly_blocked,
    }
}

struct Loader<'a, 'b> {
    services: &'a SheetServices<'a>,
    cache: &'b mut SheetCache,
    deadline: Instant,
    stats: StylesheetStats,
    newly_blocked: Vec<Url>,
}

/// Whether the `rel` value has the `stylesheet` token and not `alternate`.
fn rel_is_stylesheet(rel: &str) -> bool {
    let mut stylesheet = false;
    for token in rel.split(|c: char| c.is_ascii_whitespace()) {
        if token.eq_ignore_ascii_case("alternate") {
            return false;
        }
        stylesheet |= token.eq_ignore_ascii_case("stylesheet");
    }
    stylesheet
}

/// Resolves a reference (surrounding ASCII white space removed) against `base`, fragment
/// removed. `None` for an empty or invalid reference.
fn resolve(base: &Url, reference: &str) -> Option<Url> {
    let reference = reference.trim_matches(|c: char| c.is_ascii_whitespace());
    if reference.is_empty() {
        return None;
    }
    let mut url = base.join(reference).ok()?;
    url.set_fragment(None);
    Some(url)
}

impl Loader<'_, '_> {
    /// The sheets of one `<link>` element (none if it is not a usable stylesheet link).
    fn link(&mut self, document: &Document, node: NodeId) -> Vec<Stylesheet> {
        let Some(el) = document.element(node) else {
            return Vec::new();
        };
        if !el.attr("rel").is_some_and(rel_is_stylesheet) || el.attr("disabled").is_some() {
            return Vec::new();
        }
        if let Some(ty) = el.attr("type") {
            let ty = ty.trim_matches(|c: char| c.is_ascii_whitespace());
            if !ty.is_empty() && !ty.eq_ignore_ascii_case("text/css") {
                return Vec::new();
            }
        }
        let Some(url) = el
            .attr("href")
            .and_then(|h| resolve(self.services.base_url, h))
        else {
            return Vec::new();
        };
        self.stats.links += 1;
        let gates = vec![MediaCondition::parse(el.attr("media").unwrap_or(""))];
        let mut out = Vec::new();
        self.load_sheet(&url, &gates, 0, &mut Vec::new(), &mut out);
        out
    }

    /// The sheets the `@import` rules of a `<style>` sheet load, resolved against the document
    /// base URL; the imports are level 1 of the import tree (the `<style>` is level 0).
    fn style_imports(&mut self, sheet: &Stylesheet) -> Vec<Stylesheet> {
        let mut out = Vec::new();
        let mut stack = Vec::new();
        for import in sheet.imports() {
            let Some(target) = resolve(self.services.base_url, &import.href) else {
                continue;
            };
            let gates = [import.media.clone()];
            self.load_sheet(&target, &gates, 1, &mut stack, &mut out);
        }
        out
    }

    /// Loads `url`, then its imports, and appends the sheets in cascade order (imports first).
    /// `stack` holds the URLs of the import chain above, for cycle detection.
    fn load_sheet(
        &mut self,
        url: &Url,
        gates: &[MediaCondition],
        depth: usize,
        stack: &mut Vec<Url>,
        out: &mut Vec<Stylesheet>,
    ) {
        if stack.contains(url) || self.stats.applied >= MAX_SHEETS_PER_PAGE {
            self.stats.imports_skipped += 1;
            return;
        }
        let text = match self.fetch(url) {
            Fetched::Text(t) => t,
            Fetched::Failed => {
                self.stats.failed += 1;
                return;
            }
            Fetched::Blocked => {
                self.stats.failed += 1;
                self.stats.blocked += 1;
                return;
            }
        };
        self.stats.applied += 1;
        // `url()` in the sheet resolves against the sheet's own URL.
        let sheet = lode_css::parse_stylesheet_with_base(&text, Origin::Author, gates, Some(url));
        stack.push(url.clone());
        for import in sheet.imports() {
            let Some(target) = resolve(url, &import.href) else {
                continue;
            };
            if depth >= MAX_IMPORT_DEPTH {
                self.stats.imports_skipped += 1;
                continue;
            }
            let mut nested = gates.to_vec();
            nested.push(import.media.clone());
            self.load_sheet(&target, &nested, depth + 1, stack, out);
        }
        stack.pop();
        out.push(sheet);
    }

    fn fetch(&mut self, url: &Url) -> Fetched {
        if let Some(known) = self.cache.results.get(url) {
            return known.clone();
        }
        let result = self.fetch_uncached(url);
        match &result {
            Fetched::Text(t) => self.cache.bytes += t.len() as u64,
            Fetched::Blocked => self.newly_blocked.push(url.clone()),
            Fetched::Failed => {}
        }
        self.cache.results.insert(url.clone(), result.clone());
        result
    }

    /// Whether the embedder's resource policy lets the page load `url`.
    fn policy_allows(&self, url: &Url) -> bool {
        let Some(policy) = self.services.policy else {
            return true;
        };
        let request = ResourceRequest {
            url: url.clone(),
            destination: Destination::Style,
            document_url: self.services.document_url.clone(),
            initiator: lode_net::Origin::of(self.services.document_url),
        };
        policy.resource_request(&request) == ResourceDecision::Allow
    }

    fn fetch_uncached(&mut self, url: &Url) -> Fetched {
        let doc = self.services.document_url;
        let url = match policy::check_request(url, Destination::Style, Initiator::Document(doc)) {
            Verdict::Allow => url.clone(),
            Verdict::Upgrade(upgraded) => upgraded,
            _ => return Fetched::Failed,
        };
        if !self.policy_allows(&url) {
            return Fetched::Blocked;
        }
        let bytes = match url.scheme() {
            "data" => {
                match lode_net::data_url::decode_data_url(&url, limits::MAX_STYLESHEET_BYTES) {
                    Ok(d) => d.body,
                    Err(_) => return Fetched::Failed,
                }
            }
            "file" if self.services.allow_file => {
                match lode_net::file::read_file(&url, limits::MAX_STYLESHEET_BYTES) {
                    Ok(b) => b,
                    Err(_) => return Fetched::Failed,
                }
            }
            "http" | "https" => match self.fetch_network(&url) {
                Ok(b) => b,
                Err(blocked) => {
                    return if blocked {
                        Fetched::Blocked
                    } else {
                        Fetched::Failed
                    };
                }
            },
            _ => return Fetched::Failed,
        };
        if self.cache.bytes.saturating_add(bytes.len() as u64) > limits::MAX_SUBRESOURCE_TOTAL_BYTES
        {
            return Fetched::Failed;
        }
        Fetched::Text(decode(&bytes))
    }

    /// Fetches an `http(s)` sheet through the view's fetcher. `Err(true)` when the resource
    /// policy blocked a redirect hop, `Err(false)` for any other failure.
    fn fetch_network(&self, url: &Url) -> Result<Vec<u8>, bool> {
        let Some(fetcher) = self.services.fetcher else {
            return Err(false);
        };
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(false);
        }
        let doc = self.services.document_url;
        let mut request = FetchRequest::new(url.clone(), Destination::Style);
        request.initiator = Some(lode_net::Origin::of(doc));
        request.top_level_url = Some(doc.clone());
        request
            .headers
            .push(("Accept".into(), "text/css,*/*;q=0.1".into()));
        let mut limits = FetchLimits::new(limits::MAX_STYLESHEET_BYTES, CancelToken::new());
        limits.timeout = remaining;
        let mut ctx = PolicyContext::new(Initiator::Document(doc));
        ctx.referrer_source = Some(doc);
        let mut hop_blocked = false;
        let mut hook = |hop: &lode_net::redirect::RedirectHop<'_>| {
            if self.policy_allows(hop.to) {
                HopDecision::Follow
            } else {
                hop_blocked = true;
                HopDecision::Deny
            }
        };
        let mut response =
            match fetch_with_redirects(fetcher.as_ref(), request, ctx, &mut hook, &limits) {
                Ok(r) => r,
                Err(_) => return Err(hop_blocked),
            };
        if !(200..300).contains(&response.response.status) {
            return Err(false);
        }
        if let Some(ct) = response.content_type() {
            let essence = ct.split(';').next().unwrap_or("").trim();
            if !essence.eq_ignore_ascii_case("text/css") {
                return Err(false);
            }
        }
        response.read_body().map_err(|_| false)
    }
}

/// Sheet bytes as text: UTF-8 without a BOM, bad sequences replaced.
fn decode(bytes: &[u8]) -> Arc<str> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    Arc::from(String::from_utf8_lossy(bytes).as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_tokens() {
        assert!(rel_is_stylesheet("stylesheet"));
        assert!(rel_is_stylesheet("  StyleSheet "));
        assert!(rel_is_stylesheet("preload STYLESHEET"));
        assert!(!rel_is_stylesheet("alternate stylesheet"));
        assert!(!rel_is_stylesheet("stylesheets"));
        assert!(!rel_is_stylesheet(""));
        assert!(!rel_is_stylesheet("icon"));
    }

    #[test]
    fn references_resolve_against_the_base() {
        let base = Url::parse("file:///a/b/page.html").unwrap();
        assert_eq!(
            resolve(&base, " s/x.css#f ").unwrap().as_str(),
            "file:///a/b/s/x.css"
        );
        assert!(resolve(&base, "  ").is_none());
    }

    #[test]
    fn decode_removes_the_bom_and_replaces_bad_bytes() {
        assert_eq!(&*decode(b"\xEF\xBB\xBFa{}"), "a{}");
        assert_eq!(&*decode(b"a\xFF{}"), "a\u{FFFD}{}");
    }

    /// A fetcher that sleeps, to test the blocking budget without a network.
    struct Slow(Duration);
    impl Fetcher for Slow {
        fn fetch(
            &self,
            _request: &FetchRequest,
            _cancel: &CancelToken,
        ) -> Result<lode_net::FetchResponse, lode_net::FetchError> {
            std::thread::sleep(self.0);
            Ok(lode_net::FetchResponse::new(
                200,
                vec![("Content-Type".into(), "text/css".into())],
                Box::new(std::io::Cursor::new(b"p{color:red}".to_vec())),
            ))
        }
    }

    #[test]
    fn network_sheets_share_one_time_budget() {
        let html = "<link rel=stylesheet href=http://a.test/1.css>\
                    <link rel=stylesheet href=http://a.test/2.css>";
        let document = lode_html::parse_document(html).document;
        let doc_url = Url::parse("http://a.test/").unwrap();
        let fetcher: Arc<dyn Fetcher> = Arc::new(Slow(Duration::from_millis(150)));
        let services = SheetServices {
            document_url: &doc_url,
            base_url: &doc_url,
            allow_file: false,
            fetcher: Some(&fetcher),
            policy: None,
        };
        // The budget covers the first fetch and is gone for the second.
        let page = author_sheets_within(
            &document,
            &services,
            &mut SheetCache::default(),
            Duration::from_millis(100),
        );
        // First fetch ran (the budget was left when it started) but its sleep outlasted the
        // deadline inside the driver; either way the second must not be applied.
        assert!(page.stats.applied <= 1, "{:?}", page.stats);
        assert!(page.stats.failed >= 1, "{:?}", page.stats);
        // A roomy budget loads both.
        let page = author_sheets_within(
            &document,
            &services,
            &mut SheetCache::default(),
            Duration::from_secs(10),
        );
        assert_eq!(page.stats.applied, 2, "{:?}", page.stats);
    }
}
