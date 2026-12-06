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
//! Loading (M3.6, asynchronous part): `data:` and `file:` sheets are read on the embedder thread
//! during the build, as before. An `http(s)` sheet depends on the view's [`crate::LoadMode`]:
//!
//! * [`FetchMode::Async`] ([`crate::LoadMode::Deferred`], the mode of an embedder with an event
//!   loop): the sheet is fetched on the engine's worker pool (cancel token and generation as for
//!   images, at most `limits::MAX_CONCURRENT_FETCHES_PER_VIEW` at a time) and the embedder thread
//!   never waits for it. A pending sheet contributes nothing to the cascade yet. When a result
//!   arrives `View::pump` marks the sheets dirty and the page restyles: the author sheets are
//!   collected again from the document in tree order, so a sheet that arrives late sits at its
//!   document position (not at the end), and a late sheet's `@import`s are discovered at that
//!   point, load asynchronously in turn and keep their place in the import tree. Rendering waits
//!   for the sheets pending at the build, see `View::pump` and [`BLOCKING_TIMEOUT`].
//! * [`FetchMode::Inline`] ([`crate::LoadMode::Immediate`], the default, used by tests and
//!   `load_html`): deterministic, the fetches run one after the other on the calling thread
//!   inside the build with [`BLOCKING_TIMEOUT`] as the budget of all of them together. A sheet
//!   that has not been started when the budget is gone is fetched asynchronously instead (it
//!   restyles the page when it arrives); one that times out mid-fetch fails.
//!
//! A `<link>` inserted, or whose `href` changed, after the load follows the same mode.
//! Sheets are collected again on every restyle that follows a `<link>` or `<style>` change or
//! an arrival (each collection parses every sheet again: bounded by [`MAX_SHEETS_PER_PAGE`] and
//! the byte budget, and arrivals of one pump are coalesced into one collection).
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
//! not fetch again. Pending fetches are cancelled when the page is dropped (a new navigation
//! committed) or by `View::stop` (they count as failed); a result of an earlier page or of a
//! cancelled fetch is dropped by its generation.

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use lode_css::{MediaCondition, Origin, Stylesheet};
use lode_dom::{Document, NodeId};
use lode_net::limits;
use lode_net::policy::{self, Initiator, Verdict};
use lode_net::redirect::{FetchLimits, HopDecision, PolicyContext, fetch_with_redirects};
use lode_net::{CancelToken, Destination, FetchRequest, Fetcher};
use url::Url;

use crate::net::{Job, ResourceDecision, ResourcePolicy, ResourceRequest, WakeHub, WorkerPool};

/// Deepest `@import` nesting loaded: a `<link>` sheet is level 0, what it imports level 1.
pub const MAX_IMPORT_DEPTH: usize = 8;
/// Most external sheets (links and imports, every use counted) applied to one page.
pub const MAX_SHEETS_PER_PAGE: usize = 256;
/// Time all inline network sheet fetches of one page build may take together
/// ([`FetchMode::Inline`]), and how long the first paint of a page waits for the sheets that
/// were pending at the build ([`FetchMode::Async`]), measured from the start of the build.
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
    /// loadable (no fetcher, file access off), failed, too large, out of budget, cancelled or
    /// of the wrong type.
    pub failed: usize,
    /// The part of `failed` that the embedder's [`ResourcePolicy`] blocked.
    pub blocked: usize,
    /// Sheets (links or imports) not loaded because of a cycle, a depth over
    /// [`MAX_IMPORT_DEPTH`] or the [`MAX_SHEETS_PER_PAGE`] cap.
    pub imports_skipped: usize,
    /// Bytes of sheet text held.
    pub bytes: u64,
    /// Distinct sheet URLs still being fetched (or waiting for a fetch slot) on the worker
    /// pool; they are not part of the cascade until they arrive.
    pub pending: usize,
}

/// How `http(s)` sheets are fetched during one collection, see the module documentation.
#[derive(Copy, Clone, Debug)]
pub(crate) enum FetchMode {
    /// On the calling thread, one after the other, within this budget.
    Inline(Duration),
    /// On the worker pool.
    Async,
}

/// The outcome of fetching one URL.
#[derive(Clone, Debug)]
enum Fetched {
    Text(Arc<str>),
    Failed,
    Blocked,
    /// On the worker pool, not arrived yet (never stored in the results).
    Pending,
}

/// What a worker needs to fetch sheets, cloned from the view's network state.
#[derive(Clone)]
pub(crate) struct SheetNet {
    pub(crate) pool: Arc<WorkerPool>,
    pub(crate) fetcher: Option<Arc<dyn Fetcher>>,
    pub(crate) policy: Option<Arc<dyn ResourcePolicy>>,
    pub(crate) hub: Arc<WakeHub>,
    pub(crate) tx: Sender<SheetResult>,
}

/// A worker's answer for one sheet URL.
pub(crate) struct SheetResult {
    generation: u64,
    /// The URL as the page looked it up (before a mixed-content upgrade).
    url: Url,
    outcome: SheetOutcome,
}

enum SheetOutcome {
    Bytes(Vec<u8>),
    Failed,
    /// The resource policy blocked the request or a redirect hop.
    Blocked,
}

/// A fetch waiting for a free slot.
struct QueuedFetch {
    url: Url,
    fetch_url: Url,
}

fn next_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Fetch results of one page by URL (fragment removed), kept across rebuilds of its sheets, and
/// the sheets still being fetched.
pub(crate) struct SheetCache {
    results: HashMap<Url, Fetched>,
    bytes: u64,
    /// URLs the resource policy blocked and that [`author_sheets`] has not reported yet.
    blocked: Vec<Url>,
    /// The document URL: the initiator of worker requests.
    document_url: Url,
    net: Option<SheetNet>,
    /// Identifies this page's results among those of earlier pages of the view.
    generation: u64,
    /// Cancels the running fetches; cancelled when the page is dropped.
    cancel: CancelToken,
    /// URLs queued or running (not yet in `results`).
    pending: HashSet<Url>,
    queue: VecDeque<QueuedFetch>,
    in_flight: usize,
}

impl std::fmt::Debug for SheetCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SheetCache")
            .field("results", &self.results.len())
            .field("pending", &self.pending.len())
            .finish_non_exhaustive()
    }
}

impl Drop for SheetCache {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl SheetCache {
    /// An empty cache for the document at `document_url`; `net` is `None` for a page that
    /// cannot use the worker pool (unit tests).
    pub(crate) fn new(document_url: &Url, net: Option<SheetNet>) -> SheetCache {
        SheetCache {
            results: HashMap::new(),
            bytes: 0,
            blocked: Vec::new(),
            document_url: document_url.clone(),
            net,
            generation: next_generation(),
            cancel: CancelToken::new(),
            pending: HashSet::new(),
            queue: VecDeque::new(),
            in_flight: 0,
        }
    }

    /// Distinct URLs queued or running.
    pub(crate) fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Gives up every pending fetch (`View::stop`): running ones are cancelled, queued ones
    /// dropped, and all of them count as failed. Returns whether there were any.
    pub(crate) fn cancel_pending(&mut self) -> bool {
        let any = !self.pending.is_empty();
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        self.queue.clear();
        self.in_flight = 0;
        for url in std::mem::take(&mut self.pending) {
            self.results.insert(url, Fetched::Failed);
        }
        any
    }

    /// Applies a worker's result. Returns whether it settled a pending URL (the sheets must be
    /// collected again); a result of another page, or of a URL no longer pending, is ignored.
    pub(crate) fn apply(&mut self, result: SheetResult) -> bool {
        if result.generation != self.generation || !self.pending.remove(&result.url) {
            return false;
        }
        self.in_flight = self.in_flight.saturating_sub(1);
        let fetched = match result.outcome {
            // The workers ran in parallel, so the page budget is checked here.
            SheetOutcome::Bytes(bytes)
                if self.bytes.saturating_add(bytes.len() as u64)
                    <= limits::MAX_SUBRESOURCE_TOTAL_BYTES =>
            {
                self.bytes += bytes.len() as u64;
                Fetched::Text(decode(&bytes))
            }
            SheetOutcome::Bytes(_) | SheetOutcome::Failed => Fetched::Failed,
            SheetOutcome::Blocked => {
                self.blocked.push(result.url.clone());
                Fetched::Blocked
            }
        };
        self.results.insert(result.url, fetched);
        self.dispatch();
        true
    }

    /// Queues the fetch of an `http(s)` URL; `Failed` when it cannot be loaded at all.
    fn start(&mut self, url: &Url, fetch_url: Url) -> Fetched {
        if self.net.as_ref().is_none_or(|n| n.fetcher.is_none()) {
            return Fetched::Failed;
        }
        // The resource policy runs on the worker, where it may be slow.
        self.pending.insert(url.clone());
        self.queue.push_back(QueuedFetch {
            url: url.clone(),
            fetch_url,
        });
        self.dispatch();
        // A full or stopped pool settles the URL as failed right away.
        self.results.get(url).cloned().unwrap_or(Fetched::Pending)
    }

    /// Submits queued fetches while fewer than `MAX_CONCURRENT_FETCHES_PER_VIEW` run.
    fn dispatch(&mut self) {
        while self.in_flight < limits::MAX_CONCURRENT_FETCHES_PER_VIEW {
            let Some(net) = &self.net else {
                break;
            };
            let Some(fetcher) = net.fetcher.clone() else {
                break;
            };
            let Some(next) = self.queue.pop_front() else {
                break;
            };
            let job = sheet_job(
                fetcher,
                net.policy.clone(),
                (Arc::clone(&net.hub), net.tx.clone()),
                self.cancel.clone(),
                self.generation,
                (self.document_url.clone(), next.url.clone(), next.fetch_url),
            );
            match net.pool.submit(job) {
                Ok(()) => self.in_flight += 1,
                Err(_) => {
                    // The pool is full or gone: the sheet fails.
                    self.pending.remove(&next.url);
                    self.results.insert(next.url, Fetched::Failed);
                }
            }
        }
    }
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
    /// URLs the [`ResourcePolicy`] blocked for the first time since the last collection.
    pub newly_blocked: Vec<Url>,
}

/// The `<style>` and `<link>` sheets of `document`, in tree order. Pending sheets are left out.
pub(crate) fn author_sheets(
    document: &Document,
    services: &SheetServices<'_>,
    cache: &mut SheetCache,
    mode: FetchMode,
) -> PageSheets {
    let deadline = match mode {
        FetchMode::Inline(timeout) => Some(Instant::now() + timeout),
        FetchMode::Async => None,
    };
    let loader = Loader {
        services,
        cache,
        deadline,
        stats: StylesheetStats::default(),
        pending_uses: 0,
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
    loader.stats.pending = loader.cache.pending.len();
    PageSheets {
        sheets,
        stats: loader.stats,
        newly_blocked: std::mem::take(&mut loader.cache.blocked),
    }
}

struct Loader<'a, 'b> {
    services: &'a SheetServices<'a>,
    cache: &'b mut SheetCache,
    /// The end of the inline budget; `None` in [`FetchMode::Async`].
    deadline: Option<Instant>,
    stats: StylesheetStats,
    /// Uses (links and imports) of sheets that are pending, counted against the page cap.
    pending_uses: usize,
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
    /// `stack` holds the URLs of the import chain above, for cycle detection. A pending sheet
    /// adds nothing, and neither do its imports (they are unknown until it arrives).
    fn load_sheet(
        &mut self,
        url: &Url,
        gates: &[MediaCondition],
        depth: usize,
        stack: &mut Vec<Url>,
        out: &mut Vec<Stylesheet>,
    ) {
        if stack.contains(url) || self.stats.applied + self.pending_uses >= MAX_SHEETS_PER_PAGE {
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
            Fetched::Pending => {
                self.pending_uses += 1;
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
        if self.cache.pending.contains(url) {
            return Fetched::Pending;
        }
        let result = self.fetch_uncached(url);
        match &result {
            Fetched::Text(t) => self.cache.bytes += t.len() as u64,
            Fetched::Blocked => self.cache.blocked.push(url.clone()),
            Fetched::Failed => {}
            // Recorded in `pending`, not in the results.
            Fetched::Pending => return result,
        }
        self.cache.results.insert(url.clone(), result.clone());
        result
    }

    fn fetch_uncached(&mut self, url: &Url) -> Fetched {
        let doc = self.services.document_url;
        let fetch_url =
            match policy::check_request(url, Destination::Style, Initiator::Document(doc)) {
                Verdict::Allow => url.clone(),
                Verdict::Upgrade(upgraded) => upgraded,
                _ => return Fetched::Failed,
            };
        let network = matches!(fetch_url.scheme(), "http" | "https");
        // Inline fetches need budget left; without it (or in async mode) the sheet goes to the
        // pool, where the resource policy is asked too.
        let inline_end = self.deadline.filter(|d| Instant::now() < *d);
        if network && inline_end.is_none() {
            return self.cache.start(url, fetch_url);
        }
        let policy = self.services.policy.map(|p| &**p);
        if !policy_allows(policy, doc, &fetch_url) {
            return Fetched::Blocked;
        }
        let bytes = match fetch_url.scheme() {
            "data" => {
                match lode_net::data_url::decode_data_url(&fetch_url, limits::MAX_STYLESHEET_BYTES)
                {
                    Ok(d) => d.body,
                    Err(_) => return Fetched::Failed,
                }
            }
            "file" if self.services.allow_file => {
                match lode_net::file::read_file(&fetch_url, limits::MAX_STYLESHEET_BYTES) {
                    Ok(b) => b,
                    Err(_) => return Fetched::Failed,
                }
            }
            "http" | "https" => {
                let (Some(fetcher), Some(end)) = (self.services.fetcher, inline_end) else {
                    return Fetched::Failed;
                };
                let remaining = end.saturating_duration_since(Instant::now());
                match fetch_network_body(
                    fetcher.as_ref(),
                    policy,
                    doc,
                    &fetch_url,
                    Some(remaining),
                    CancelToken::new(),
                ) {
                    Ok(b) => b,
                    Err(true) => return Fetched::Blocked,
                    Err(false) => return Fetched::Failed,
                }
            }
            _ => return Fetched::Failed,
        };
        if self.cache.bytes.saturating_add(bytes.len() as u64) > limits::MAX_SUBRESOURCE_TOTAL_BYTES
        {
            return Fetched::Failed;
        }
        Fetched::Text(decode(&bytes))
    }
}

/// Whether the embedder's resource policy lets the page load `url`.
fn policy_allows(policy: Option<&dyn ResourcePolicy>, document_url: &Url, url: &Url) -> bool {
    let Some(policy) = policy else {
        return true;
    };
    let request = ResourceRequest {
        url: url.clone(),
        destination: Destination::Style,
        document_url: document_url.clone(),
        initiator: lode_net::Origin::of(document_url),
    };
    policy.resource_request(&request) == ResourceDecision::Allow
}

/// The job that fetches one sheet on a worker. `urls` is the document URL, the URL the page
/// looked up and the URL to fetch (upgraded for mixed content).
fn sheet_job(
    fetcher: Arc<dyn Fetcher>,
    policy: Option<Arc<dyn ResourcePolicy>>,
    (hub, tx): (Arc<WakeHub>, Sender<SheetResult>),
    cancel: CancelToken,
    generation: u64,
    (document_url, url, fetch_url): (Url, Url, Url),
) -> Job {
    Box::new(move || {
        // A panicking fetcher or policy must not kill the worker or leave the sheet pending.
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            if !policy_allows(policy.as_deref(), &document_url, &fetch_url) {
                return SheetOutcome::Blocked;
            }
            match fetch_network_body(
                &*fetcher,
                policy.as_deref(),
                &document_url,
                &fetch_url,
                None,
                cancel.clone(),
            ) {
                Ok(bytes) => SheetOutcome::Bytes(bytes),
                Err(true) => SheetOutcome::Blocked,
                Err(false) => SheetOutcome::Failed,
            }
        }))
        .unwrap_or(SheetOutcome::Failed);
        // The page may be gone; a failed send is fine.
        let result = SheetResult {
            generation,
            url,
            outcome,
        };
        if !cancel.is_cancelled() && tx.send(result).is_ok() {
            hub.wake();
        }
    })
}

/// Fetches an `http(s)` sheet through `fetcher` (redirects followed, `policy` asked for every
/// hop). `timeout` replaces the default total timeout. `Err(true)` when the resource policy
/// blocked a redirect hop, `Err(false)` for any other failure (status, type, size, network).
fn fetch_network_body(
    fetcher: &dyn Fetcher,
    policy: Option<&dyn ResourcePolicy>,
    doc: &Url,
    url: &Url,
    timeout: Option<Duration>,
    cancel: CancelToken,
) -> Result<Vec<u8>, bool> {
    if timeout.is_some_and(|t| t.is_zero()) {
        return Err(false);
    }
    let mut request = FetchRequest::new(url.clone(), Destination::Style);
    request.initiator = Some(lode_net::Origin::of(doc));
    request.top_level_url = Some(doc.clone());
    request
        .headers
        .push(("Accept".into(), "text/css,*/*;q=0.1".into()));
    let mut limits = FetchLimits::new(limits::MAX_STYLESHEET_BYTES, cancel);
    if let Some(t) = timeout {
        limits.timeout = t;
    }
    let mut ctx = PolicyContext::new(Initiator::Document(doc));
    ctx.referrer_source = Some(doc);
    let mut hop_blocked = false;
    let mut hook = |hop: &lode_net::redirect::RedirectHop<'_>| {
        if policy_allows(policy, doc, hop.to) {
            HopDecision::Follow
        } else {
            hop_blocked = true;
            HopDecision::Deny
        }
    };
    let mut response = match fetch_with_redirects(fetcher, request, ctx, &mut hook, &limits) {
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
        let page = author_sheets(
            &document,
            &services,
            &mut SheetCache::new(&doc_url, None),
            FetchMode::Inline(Duration::from_millis(100)),
        );
        // First fetch ran (the budget was left when it started) but its sleep outlasted the
        // deadline inside the driver; either way the second must not be applied.
        assert!(page.stats.applied <= 1, "{:?}", page.stats);
        assert!(page.stats.failed >= 1, "{:?}", page.stats);
        // A roomy budget loads both.
        let page = author_sheets(
            &document,
            &services,
            &mut SheetCache::new(&doc_url, None),
            FetchMode::Inline(Duration::from_secs(10)),
        );
        assert_eq!(page.stats.applied, 2, "{:?}", page.stats);
    }
}
