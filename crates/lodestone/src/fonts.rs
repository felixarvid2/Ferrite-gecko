//! Web fonts: loading the faces of a page's `@font-face` rules (CSS Fonts 4 §4).
//!
//! The rules of the author sheets ([`lode_css::Stylesheet::font_faces`], so `@media`-gated ones
//! only while their query matches) are *declared* in cascade order, at most
//! [`MAX_DECLARED_FACES`] per page; later ones are ignored. A face is only fetched when some
//! computed style names its family in `font-family` (the lowercase names of
//! [`lode_css::StyledDocument::used_font_families`]), and after a restyle that starts using a
//! family its faces are requested then. Declared faces whose family nothing uses cost nothing.
//!
//! The `src` list of a rule is tried in order. An entry is skipped when its `format()` / `tech()`
//! is not one the engine supports (`woff2` and everything but `truetype`, `opentype` and `woff`)
//! and `local()` entries are skipped (installed fonts are matched through `font-family` names
//! with [`crate::EngineConfig::system_fonts`], not through `src: local()`). The first entry
//! that loads and parses as a font ([`lode_text::WebFont::parse`]) wins; an entry that is
//! blocked, cannot be read, is over a cap or is not a valid font moves on to the next one, and a
//! rule with no entry left has failed (the text stays on the fallback faces).
//!
//! Each URL is looked at like an image's, with destination `Font`:
//! - `lode_net::policy::check_request` (scheme allowlist, bad ports, `file:` only from a `file:`
//!   document, and mixed content: an `http:` font on an `https:` page is blocked, unlike an image
//!   which is upgraded);
//! - the embedder's [`ResourcePolicy`] (a block queues [`crate::ViewEvent::ResourceBlocked`] with
//!   destination `Font`; on `http(s)` every redirect hop is asked too);
//! - `data:` URLs through `lode_net::data_url`, and `file:` URLs with `lode_net::file` when
//!   [`crate::EngineConfig::allow_file_urls`] is on, both synchronously during the style pass;
//! - `http(s)` asynchronously on the worker pool, the body read under
//!   [`limits::MAX_FONT_BYTES`] and parsed on the worker, so the embedder thread only receives a
//!   validated font.
//!
//! **Font display.** There is no invisible text period: until a face arrives text uses the
//! fallback faces (the behaviour of `font-display: swap`, whatever the descriptor says; the
//! descriptor is parsed and has no other effect). When a face arrives the view lays the page out
//! again with the new face and invalidates a frame; `LoadFinished` waits for pending fonts as
//! it does for images. A face that is registered changes what `font-family` selects, so the
//! page's shaped-text cache is dropped then.
//!
//! **Scope.** Every page has its own [`FontContext`] fork: faces of one page never reach another
//! page or view. Limits: [`MAX_DECLARED_FACES`] rules, [`limits::MAX_FONT_BYTES`] per font,
//! [`limits::MAX_FONTS_TOTAL_BYTES`] of encoded font data per page, at most
//! [`limits::MAX_SUBRESOURCE_REQUESTS`] source attempts per page and
//! `MAX_CONCURRENT_FETCHES_PER_VIEW` fetches in flight (font fetches have their own slots).
//! Not supported: WOFF2, font collections, `local()`, variable font axes, `font-stretch`
//! matching, `size-adjust` and the other metric override descriptors, `font-display` timing, and
//! synthetic bold or oblique for a family that has no such face.

use std::collections::{HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use lode_css::{FontFaceRule, FontFaceStyle, FontSource, Stylesheet, Viewport};
use lode_net::limits;
use lode_net::policy::{self, Initiator, Verdict};
use lode_net::redirect::{FetchLimits, HopDecision, PolicyContext, fetch_with_redirects};
use lode_net::{CancelToken, Destination, FetchRequest, Fetcher, Origin};
use lode_text::{FontContext, WebFaceDesc, WebFont, WebStyle};
use url::Url;

use crate::net::{Job, WakeHub, WorkerPool};
use crate::{ResourceDecision, ResourcePolicy, ResourceRequest};

/// `@font-face` rules a page declares (the rest are ignored).
pub const MAX_DECLARED_FACES: usize = 256;

/// What loading the current page's web fonts did (see [`crate::View::font_stats`]).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FontStats {
    /// `@font-face` rules declared (valid, in matching `@media` blocks, up to the cap).
    pub declared: usize,
    /// Faces registered (a rule whose `src` entry loaded and parsed).
    pub loaded: usize,
    /// Rules that failed: every usable `src` entry was blocked, unreadable, over a cap or not a
    /// valid font, or there was none.
    pub failed: usize,
    /// Rules with a fetch queued or running.
    pub pending: usize,
    /// Encoded font bytes read.
    pub bytes: u64,
}

/// What a page's font loader needs from the view to fetch on the worker pool.
#[derive(Clone)]
pub(crate) struct FontNet {
    pub(crate) pool: Arc<WorkerPool>,
    pub(crate) fetcher: Option<Arc<dyn Fetcher>>,
    pub(crate) policy: Option<Arc<dyn ResourcePolicy>>,
    pub(crate) hub: Arc<WakeHub>,
    pub(crate) tx: Sender<FontResult>,
}

/// A worker's answer for one `src` entry of one rule.
pub(crate) struct FontResult {
    generation: u64,
    rule: usize,
    source: usize,
    encoded: u64,
    outcome: FontOutcome,
}

enum FontOutcome {
    Parsed(WebFont),
    Failed,
    /// The resource policy blocked the request or a redirect hop.
    Blocked,
}

#[derive(Copy, Clone, PartialEq, Eq)]
enum Status {
    Idle,
    Loading,
    Loaded,
    Failed,
}

struct Declared {
    rule: FontFaceRule,
    status: Status,
    /// The next `src` entry to try.
    next_source: usize,
}

struct QueuedFetch {
    rule: usize,
    source: usize,
    fetch_url: Url,
}

fn next_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The web fonts of one page and the [`FontContext`] they are registered in.
pub(crate) struct PageFonts {
    /// The page's fonts: the engine's faces plus this page's web faces.
    pub ctx: Arc<FontContext>,
    pub stats: FontStats,
    document_url: Url,
    allow_file: bool,
    net: Option<FontNet>,
    generation: u64,
    cancel: CancelToken,
    declared: Vec<Declared>,
    queue: VecDeque<QueuedFetch>,
    in_flight: usize,
    attempts: usize,
    blocked: Vec<Url>,
}

impl std::fmt::Debug for PageFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageFonts")
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl Drop for PageFonts {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl PageFonts {
    /// An empty loader for a page of `document_url`, with a fork of the engine's `fonts`.
    pub(crate) fn new(
        fonts: &FontContext,
        document_url: &Url,
        allow_file: bool,
        net: Option<FontNet>,
    ) -> PageFonts {
        PageFonts {
            ctx: Arc::new(fonts.fork()),
            stats: FontStats::default(),
            document_url: document_url.clone(),
            allow_file,
            net,
            generation: next_generation(),
            cancel: CancelToken::new(),
            declared: Vec::new(),
            queue: VecDeque::new(),
            in_flight: 0,
            attempts: 0,
            blocked: Vec::new(),
        }
    }

    /// Declares the `@font-face` rules of `sheets` that apply at `viewport` and starts the
    /// faces whose family is in `used` (lowercase names). Returns whether a face was registered
    /// right away (`data:` or `file:`): the caller lays the page out again.
    pub(crate) fn update(
        &mut self,
        sheets: &[&Stylesheet],
        viewport: Viewport,
        used: &HashSet<String>,
    ) -> bool {
        for sheet in sheets {
            for rule in sheet.font_faces(viewport) {
                if self.declared.len() >= MAX_DECLARED_FACES {
                    break;
                }
                if !self.declared.iter().any(|d| d.rule == *rule) {
                    self.declared.push(Declared {
                        rule: rule.clone(),
                        status: Status::Idle,
                        next_source: 0,
                    });
                }
            }
        }
        self.stats.declared = self.declared.len();
        let mut changed = false;
        for idx in 0..self.declared.len() {
            let d = &self.declared[idx];
            if d.status == Status::Idle && used.contains(&d.rule.family.to_ascii_lowercase()) {
                changed |= self.advance(idx);
            }
        }
        self.refresh();
        changed
    }

    fn refresh(&mut self) {
        self.stats.pending = self
            .declared
            .iter()
            .filter(|d| d.status == Status::Loading)
            .count();
    }

    /// Rules with a fetch queued or running.
    pub(crate) fn pending(&self) -> usize {
        self.stats.pending
    }

    /// The URLs the resource policy blocked since the last call.
    pub(crate) fn take_blocked(&mut self) -> Vec<Url> {
        std::mem::take(&mut self.blocked)
    }

    /// Gives up every pending fetch (`View::stop`); those faces stay unloaded.
    pub(crate) fn cancel_pending(&mut self) {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        self.queue.clear();
        self.in_flight = 0;
        for d in &mut self.declared {
            if d.status == Status::Loading {
                d.status = Status::Failed;
                self.stats.failed += 1;
            }
        }
        self.refresh();
    }

    /// Applies a worker's result. Returns whether a face was registered (the page must be laid
    /// out again). A result of another page or of a rule no longer waiting is ignored.
    pub(crate) fn apply(&mut self, result: FontResult) -> bool {
        let waiting = self
            .declared
            .get(result.rule)
            .is_some_and(|d| d.status == Status::Loading && d.next_source == result.source + 1);
        if result.generation != self.generation || !waiting {
            return false;
        }
        self.in_flight = self.in_flight.saturating_sub(1);
        self.stats.bytes = self.stats.bytes.saturating_add(result.encoded);
        let mut changed = false;
        let mut failed = true;
        match result.outcome {
            // The workers ran in parallel, so the budget is checked again here.
            FontOutcome::Parsed(font) if self.stats.bytes <= limits::MAX_FONTS_TOTAL_BYTES => {
                if self.register(result.rule, &font) {
                    changed = true;
                    failed = false;
                }
            }
            FontOutcome::Blocked => {
                if let Some(url) = self.source_url(result.rule, result.source) {
                    self.blocked.push(url);
                }
            }
            _ => {}
        }
        if failed {
            // Try the next `src` entry.
            self.declared[result.rule].status = Status::Idle;
            changed |= self.advance(result.rule);
        }
        self.dispatch();
        self.refresh();
        changed
    }

    fn source_url(&self, rule: usize, source: usize) -> Option<Url> {
        let FontSource::Url { url, .. } = self.declared.get(rule)?.rule.sources.get(source)? else {
            return None;
        };
        self.resolve(url)
    }

    /// The URL of a `src` entry: absolute already when the sheet was parsed with a base, else
    /// resolved against the document URL. Fragment removed.
    fn resolve(&self, url: &str) -> Option<Url> {
        let mut url = Url::parse(url)
            .or_else(|_| self.document_url.join(url))
            .ok()?;
        url.set_fragment(None);
        Some(url)
    }

    fn register(&mut self, rule: usize, font: &WebFont) -> bool {
        let r = &self.declared[rule].rule;
        let desc = WebFaceDesc {
            family: r.family.to_string(),
            weight: r.weight,
            style: match r.style {
                FontFaceStyle::Normal => WebStyle::Normal,
                FontFaceStyle::Italic => WebStyle::Italic,
                _ => WebStyle::Oblique,
            },
            unicode_ranges: r.unicode_range.clone(),
            order: u32::try_from(rule).unwrap_or(u32::MAX),
        };
        if self.ctx.add_web_face(desc, font).is_ok() {
            self.declared[rule].status = Status::Loaded;
            self.stats.loaded += 1;
            true
        } else {
            false
        }
    }

    /// Tries the next usable `src` entry of rule `idx` (status `Idle`): a `data:` or `file:` one
    /// is loaded now (the return value says a face was registered), an `http(s)` one is queued
    /// (status `Loading`); with none left the rule has failed.
    fn advance(&mut self, idx: usize) -> bool {
        loop {
            let d = &mut self.declared[idx];
            let Some(src) = d.rule.sources.get(d.next_source).cloned() else {
                d.status = Status::Failed;
                self.stats.failed += 1;
                return false;
            };
            let source = d.next_source;
            d.next_source += 1;
            let FontSource::Url { url, .. } = &src else {
                continue;
            };
            if !src.is_supported() {
                continue;
            }
            let Some(url) = self.resolve(url) else {
                continue;
            };
            if self.attempts >= limits::MAX_SUBRESOURCE_REQUESTS
                || self.stats.bytes >= limits::MAX_FONTS_TOTAL_BYTES
            {
                self.declared[idx].next_source = usize::MAX;
                continue;
            }
            self.attempts += 1;
            if matches!(url.scheme(), "http" | "https") {
                if self.start_fetch(idx, source, &url) {
                    self.declared[idx].status = Status::Loading;
                    return false;
                }
            } else if let Some(font) = self.load_local(&url)
                && self.register(idx, &font)
            {
                return true;
            }
        }
    }

    /// A `data:` or `file:` font, read and parsed now.
    fn load_local(&mut self, url: &Url) -> Option<WebFont> {
        match policy::check_request(
            url,
            Destination::Font,
            Initiator::Document(&self.document_url),
        ) {
            Verdict::Allow => {}
            _ => return None,
        }
        if let Some(policy) = self.net.as_ref().and_then(|n| n.policy.as_ref())
            && !policy_allows(policy.as_ref(), &self.document_url, url)
        {
            self.blocked.push(url.clone());
            return None;
        }
        let bytes = match url.scheme() {
            "data" => {
                lode_net::data_url::decode_data_url(url, limits::MAX_FONT_BYTES)
                    .ok()?
                    .body
            }
            "file" if self.allow_file => {
                lode_net::file::read_file(url, limits::MAX_FONT_BYTES).ok()?
            }
            _ => return None,
        };
        self.stats.bytes = self.stats.bytes.saturating_add(bytes.len() as u64);
        if self.stats.bytes > limits::MAX_FONTS_TOTAL_BYTES {
            return None;
        }
        WebFont::parse(bytes).ok()
    }

    /// Queues the fetch of an `http(s)` URL. `false` when it cannot be loaded at all (URL
    /// policy, no fetcher).
    fn start_fetch(&mut self, rule: usize, source: usize, url: &Url) -> bool {
        let fetch_url = match policy::check_request(
            url,
            Destination::Font,
            Initiator::Document(&self.document_url),
        ) {
            Verdict::Allow => url.clone(),
            Verdict::Upgrade(upgraded) => upgraded,
            _ => return false,
        };
        if self.net.as_ref().is_none_or(|n| n.fetcher.is_none()) {
            return false;
        }
        // The resource policy runs on the worker, where it may be slow.
        self.queue.push_back(QueuedFetch {
            rule,
            source,
            fetch_url,
        });
        self.declared[rule].status = Status::Loading;
        self.dispatch();
        // `dispatch` fails a rule it could not submit; report whether it is still loading.
        self.declared[rule].status == Status::Loading
    }

    /// Submits queued fetches while fewer than `MAX_CONCURRENT_FETCHES_PER_VIEW` run.
    fn dispatch(&mut self) {
        while self.in_flight < limits::MAX_CONCURRENT_FETCHES_PER_VIEW {
            let Some(net) = &self.net else { break };
            let Some(fetcher) = net.fetcher.clone() else {
                break;
            };
            let Some(next) = self.queue.pop_front() else {
                break;
            };
            let job = fetch_job(
                fetcher,
                net.policy.clone(),
                (Arc::clone(&net.hub), net.tx.clone()),
                self.cancel.clone(),
                self.generation,
                (self.document_url.clone(), next.fetch_url),
                (next.rule, next.source),
            );
            match net.pool.submit(job) {
                Ok(()) => self.in_flight += 1,
                Err(_) => {
                    // The pool is full or gone: this entry is given up, the rule tries its next
                    // one (or is retried by the next `update`).
                    self.declared[next.rule].status = Status::Idle;
                }
            }
        }
        self.refresh();
    }
}

fn policy_allows(policy: &dyn ResourcePolicy, document_url: &Url, url: &Url) -> bool {
    let request = ResourceRequest {
        url: url.clone(),
        destination: Destination::Font,
        document_url: document_url.clone(),
        initiator: Origin::of(document_url),
    };
    policy.resource_request(&request) == ResourceDecision::Allow
}

/// The job that fetches and parses one font on a worker.
fn fetch_job(
    fetcher: Arc<dyn Fetcher>,
    policy: Option<Arc<dyn ResourcePolicy>>,
    (hub, tx): (Arc<WakeHub>, Sender<FontResult>),
    cancel: CancelToken,
    generation: u64,
    (document_url, fetch_url): (Url, Url),
    (rule, source): (usize, usize),
) -> Job {
    Box::new(move || {
        // A panicking fetcher or parser must not kill the worker or leave the face pending.
        let (encoded, outcome) = catch_unwind(AssertUnwindSafe(|| {
            fetch_font(
                &*fetcher,
                policy.as_deref(),
                &document_url,
                &fetch_url,
                &cancel,
            )
        }))
        .unwrap_or((0, FontOutcome::Failed));
        // The page may be gone; a failed send is fine.
        if !cancel.is_cancelled()
            && tx
                .send(FontResult {
                    generation,
                    rule,
                    source,
                    encoded,
                    outcome,
                })
                .is_ok()
        {
            hub.wake();
        }
    })
}

/// Fetches `url` (redirects followed under the policy of every hop), reads the body under
/// `MAX_FONT_BYTES` and parses it as a font. A non-2xx status, a read error and data that is
/// not a valid font are failures; the format is by signature, the `Content-Type` is not trusted.
fn fetch_font(
    fetcher: &dyn Fetcher,
    policy: Option<&dyn ResourcePolicy>,
    document_url: &Url,
    url: &Url,
    cancel: &CancelToken,
) -> (u64, FontOutcome) {
    if let Some(policy) = policy
        && !policy_allows(policy, document_url, url)
    {
        return (0, FontOutcome::Blocked);
    }
    let mut request = FetchRequest::new(url.clone(), Destination::Font);
    request.initiator = Some(Origin::of(document_url));
    request.top_level_url = Some(document_url.clone());
    request.headers.push((
        "Accept".into(),
        "font/woff,font/ttf,font/otf,*/*;q=0.5".into(),
    ));
    let fetch_limits = FetchLimits::new(limits::MAX_FONT_BYTES, cancel.clone());
    let mut ctx = PolicyContext::new(Initiator::Document(document_url));
    ctx.referrer_source = Some(document_url);
    let mut hop_blocked = false;
    let mut hook = |hop: &lode_net::redirect::RedirectHop<'_>| match policy {
        Some(p) if !policy_allows(p, document_url, hop.to) => {
            hop_blocked = true;
            HopDecision::Deny
        }
        _ => HopDecision::Follow,
    };
    let mut response = match fetch_with_redirects(fetcher, request, ctx, &mut hook, &fetch_limits) {
        Ok(r) => r,
        Err(_) => {
            let outcome = if hop_blocked {
                FontOutcome::Blocked
            } else {
                FontOutcome::Failed
            };
            return (0, outcome);
        }
    };
    if !(200..300).contains(&response.response.status) {
        return (0, FontOutcome::Failed);
    }
    let Ok(body) = response.read_body() else {
        return (0, FontOutcome::Failed);
    };
    let encoded = body.len() as u64;
    match WebFont::parse(body) {
        Ok(font) => (encoded, FontOutcome::Parsed(font)),
        Err(_) => (encoded, FontOutcome::Failed),
    }
}
