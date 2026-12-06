//! Page images: resolving, loading and decoding the `<img>` elements and `background-image`
//! layers of a document (HTML §4.8.3).
//!
//! The `src` of each `<img>` is resolved against the document base URL (`<base href>`, see
//! [`crate::base_url`]) by [`resolve`], the one place that turns a reference into a URL; the
//! document URL stays the initiator of the policy checks. Then, for destination `Image`:
//! - `lode_net::policy::check_request` decides (scheme allowlist, bad ports, `file:` only from a
//!   `file:` document, mixed content: an `http:` image on an `https:` page is upgraded to
//!   `https:`, decision 4 of the design);
//! - the embedder's [`ResourcePolicy`] decides next (every scheme; a block queues
//!   [`crate::ViewEvent::ResourceBlocked`], and for `http(s)` every redirect hop is asked too);
//! - `data:` URLs go through `lode_net::data_url`, synchronously;
//! - `file:` URLs are read with `lode_net::file::read_file` when [`crate::EngineConfig`] allows
//!   `file:` URLs, synchronously, so a document the embedder gave a `file:` base URL cannot read
//!   files through its images when file access is off;
//! - `http:` and `https:` are fetched **asynchronously**: see below. Without a fetcher in the
//!   view's [`crate::ViewServices`] they stay broken images.
//!
//! # Asynchronous `http(s)` images
//! A URL that needs the network is *pending*: layout treats the image as broken (the specified
//! size only) until it arrives. The fetch runs on the engine's worker pool
//! (`lode_net::redirect::fetch_with_redirects`, destination `Image`, the body read under
//! `MAX_IMAGE_BYTES`) and the worker also decodes it ([`lode_image::decode`] is pure), so the
//! embedder thread only receives a finished [`DecodedImage`] or a failure. `View::pump` applies
//! results ([`PageImages::apply`]): the image goes into the resource map, every `<img>` that
//! waits on that URL gets it, the page is laid out again and a frame is invalidated. One fetch
//! per URL however many elements (or `background-image` layers) use it. At most
//! `MAX_CONCURRENT_FETCHES_PER_VIEW` image fetches are submitted at a time; the rest wait in
//! a queue owned by the page (a new navigation drops it). Each page has a cancel token and a
//! generation: dropping the page (a new document committed) cancels its running fetches and a
//! late result is ignored by generation. `View::stop` cancels them too and leaves the images
//! broken.
//!
//! The limits table of `docs/design/PHASE6_NETWORK_INPUT.md` section 4 bounds a page: at most
//! `MAX_SUBRESOURCE_REQUESTS` distinct URLs (pending ones count), `MAX_SUBRESOURCE_TOTAL_BYTES`
//! of encoded data (counted when a body arrives), `MAX_DECODED_IMAGES_TOTAL_BYTES` of decoded
//! pixels (a later image that would not fit fails; there is no eviction), and per image the
//! side, pixel and encoded-size limits of [`lode_image::ImageLimits`] (`MAX_IMAGE_BYTES`
//! encoded). The results live in a per-page resource map keyed by URL (fragment removed); a
//! failure is remembered too. Every `<img>` with a `src` is loaded, also one that styles hide
//! (`display: none`) or that says `loading="lazy"` (no lazy loading: there is no
//! scrolling-driven fetch to defer to).
//!
//! After a DOM mutation ([`PageImages::sync`], called from the rendering update) the images of
//! inserted or changed `<img src>` are loaded the same way, with the same caps counted over the
//! whole life of the page: the resource map is never emptied, so removing an image or changing
//! its `src` does not free budget (no eviction).
//!
//! `background-image: url()` layers are loaded by [`load_backgrounds`] after the cascade, from
//! the `url()`s of the boxes of the layout tree, through the same resource map (so the same
//! limits, the same policy, one load per URL even when an `<img>` uses it too). They are
//! absolute when they come from a style sheet (the sheet parser resolved them against the
//! sheet's URL, or the document base for `<style>`); only the relative ones of `style`
//! attributes are resolved here, against the document base URL.

use std::collections::{HashMap, HashSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;

use lode_dom::{Document, NodeId};
use lode_image::{DecodedImage, ImageLimits};
use lode_net::limits;
use lode_net::policy::{self, Initiator, Verdict};
use lode_net::redirect::{FetchLimits, HopDecision, PolicyContext, fetch_with_redirects};
use lode_net::{CancelToken, Destination, FetchRequest, Fetcher, Origin};
use url::Url;

use crate::net::{Job, WakeHub, WorkerPool};
use crate::{ResourceDecision, ResourcePolicy, ResourceRequest};

/// What the page build did about images (see [`crate::View::image_stats`]).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageStats {
    /// `<img>` elements with a `src` attribute.
    pub elements: usize,
    /// Distinct URLs looked up (the resource map's size, plus the pending ones).
    pub urls: usize,
    /// Decodes that succeeded.
    pub decoded: usize,
    /// URLs that gave no image: blocked by policy, not loadable (`http:` without a fetcher),
    /// unreadable, not a decodable image, or over a cap.
    pub failed: usize,
    /// Bytes of decoded pixels held.
    pub decoded_bytes: u64,
    /// URLs whose fetch is queued or running (they are broken images until they arrive).
    pub pending: usize,
}

/// What a page's image loader needs from the view to fetch on the worker pool.
#[derive(Clone)]
pub(crate) struct ImageNet {
    pub(crate) pool: Arc<WorkerPool>,
    pub(crate) fetcher: Option<Arc<dyn Fetcher>>,
    pub(crate) policy: Option<Arc<dyn ResourcePolicy>>,
    pub(crate) hub: Arc<WakeHub>,
    pub(crate) tx: Sender<ImageResult>,
}

/// A worker's answer for one image URL.
pub(crate) struct ImageResult {
    generation: u64,
    /// The URL as the page looked it up (before a mixed-content upgrade).
    url: Url,
    /// Bytes of the encoded body that were read (0 when the fetch failed first).
    encoded: u64,
    outcome: ImageOutcome,
}

enum ImageOutcome {
    Decoded(DecodedImage),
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

/// The images of one page.
pub(crate) struct PageImages {
    /// The decoded image of each `<img>` element that has one.
    pub by_node: lode_layout::ImageMap,
    pub stats: ImageStats,
    /// The images of `background-image: url()` layers, by the URL as written in the style (see
    /// [`lode_paint::BackgroundImages`]); a URL that gave no image is absent.
    pub backgrounds: lode_paint::BackgroundImages,
    /// The document URL: the initiator of the policy checks.
    document_url: Url,
    /// The document base URL `src` values resolve against.
    base: Url,
    allow_file: bool,
    /// Every URL looked up so far and its result; kept for the life of the page, so an already
    /// decoded URL is reused and the page-wide caps keep counting across mutations.
    resources: HashMap<Url, Option<Arc<DecodedImage>>>,
    encoded_total: u64,
    /// The URL each `<img>` node was last synced to (also for one that failed to load), to see
    /// which nodes changed. Node ids are never reused inside a document today; the sync
    /// compares against the live document anyway, so a stale entry cannot attach to a new node.
    node_urls: HashMap<NodeId, Url>,
    net: Option<ImageNet>,
    /// Identifies this page's results among those of earlier pages of the view.
    generation: u64,
    /// Cancels the running fetches; cancelled when the page is dropped.
    cancel: CancelToken,
    /// URLs queued or running (not yet in `resources`).
    loading: HashSet<Url>,
    queue: VecDeque<QueuedFetch>,
    in_flight: usize,
    /// URLs the resource policy blocked since the last [`PageImages::take_blocked`].
    blocked: Vec<Url>,
}

impl std::fmt::Debug for PageImages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageImages")
            .field("stats", &self.stats)
            .finish_non_exhaustive()
    }
}

impl Drop for PageImages {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Loads the images of `document`, whose URL is `document_url` and whose base URL is `base`. `net` is `None` for a page that cannot
/// use the network pool (unit tests).
pub(crate) fn load(
    document: &Document,
    document_url: &Url,
    base: &Url,
    allow_file: bool,
    net: Option<ImageNet>,
) -> PageImages {
    let mut out = PageImages {
        by_node: lode_layout::ImageMap::new(),
        stats: ImageStats::default(),
        document_url: document_url.clone(),
        base: base.clone(),
        allow_file,
        resources: HashMap::new(),
        encoded_total: 0,
        node_urls: HashMap::new(),
        backgrounds: lode_paint::BackgroundImages::default(),
        net,
        generation: next_generation(),
        cancel: CancelToken::new(),
        loading: HashSet::new(),
        queue: VecDeque::new(),
        in_flight: 0,
        blocked: Vec::new(),
    };
    out.sync(document);
    out
}

impl PageImages {
    /// Changes the base URL `src` values resolve against (a `<base>` changed). The caller
    /// follows with [`PageImages::sync`]. Background images are keyed by the URL as written, so
    /// they are forgotten and looked up again after the next layout.
    pub(crate) fn set_base(&mut self, base: &Url) {
        if self.base != *base {
            self.base = base.clone();
            self.backgrounds.clear();
        }
    }

    /// Brings the images in line with the document after it changed: every connected `<img>`
    /// with a `src` has the image of its current URL (loaded under the same policy and the same
    /// page-wide caps as at page build, a known URL reused; a pending one has none yet), and
    /// nodes that are gone, are no longer an `<img>` or lost their `src` have no entry.
    /// The walk is linear in the document; a flush restyles the whole document anyway.
    pub(crate) fn sync(&mut self, document: &Document) {
        let mut live: HashMap<NodeId, Url> = HashMap::new();
        let mut elements = 0;
        for id in document.descendants(document.root()) {
            let Some(el) = document.element(id) else {
                continue;
            };
            if el.name != "img" {
                continue;
            }
            let Some(src) = el.attr("src") else {
                continue;
            };
            elements += 1;
            let Some(url) = resolve(&self.base, src) else {
                continue;
            };
            if self.node_urls.get(&id) != Some(&url) {
                match self.image_of(&url) {
                    Some(image) => {
                        self.by_node.insert(id, image);
                    }
                    None => {
                        self.by_node.remove(&id);
                    }
                }
            }
            live.insert(id, url);
        }
        self.stats.elements = elements;
        self.by_node.retain(|id, _| live.contains_key(id));
        self.node_urls = live;
        self.refresh_counts();
    }

    fn refresh_counts(&mut self) {
        self.stats.urls = self.resources.len() + self.loading.len();
        self.stats.pending = self.loading.len();
    }

    /// URLs whose fetch is queued or running.
    pub(crate) fn pending(&self) -> usize {
        self.loading.len()
    }

    /// The URLs the resource policy blocked since the last call.
    pub(crate) fn take_blocked(&mut self) -> Vec<Url> {
        std::mem::take(&mut self.blocked)
    }

    /// Gives up every pending fetch (`View::stop`): running ones are cancelled, queued ones
    /// dropped, and all of them stay broken images.
    pub(crate) fn cancel_pending(&mut self) {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        self.queue.clear();
        self.in_flight = 0;
        for url in std::mem::take(&mut self.loading) {
            self.resources.insert(url, None);
            self.stats.failed += 1;
        }
        self.refresh_counts();
    }

    /// Applies a worker's result. Returns whether a new image arrived (the page must be laid out
    /// again). A result of another page or of a URL no longer pending is ignored.
    pub(crate) fn apply(&mut self, result: ImageResult) -> bool {
        if result.generation != self.generation || !self.loading.remove(&result.url) {
            return false;
        }
        self.in_flight = self.in_flight.saturating_sub(1);
        self.encoded_total = self.encoded_total.saturating_add(result.encoded);
        let url = result.url;
        let mut image = None;
        match result.outcome {
            ImageOutcome::Decoded(decoded) => {
                // The workers ran in parallel, so the budgets are checked again here.
                if self.encoded_total <= limits::MAX_SUBRESOURCE_TOTAL_BYTES
                    && self.stats.decoded_bytes.saturating_add(decoded.byte_len())
                        <= limits::MAX_DECODED_IMAGES_TOTAL_BYTES
                {
                    self.stats.decoded += 1;
                    self.stats.decoded_bytes += decoded.byte_len();
                    image = Some(Arc::new(decoded));
                }
            }
            ImageOutcome::Failed => {}
            ImageOutcome::Blocked => self.blocked.push(url.clone()),
        }
        if image.is_none() {
            self.stats.failed += 1;
        }
        self.resources.insert(url.clone(), image.clone());
        if let Some(image) = &image {
            for (node, node_url) in &self.node_urls {
                if *node_url == url {
                    self.by_node.insert(*node, Arc::clone(image));
                }
            }
        }
        self.dispatch();
        self.refresh_counts();
        image.is_some()
    }

    /// The image of `url`: from the resource map, or loaded now if the request cap allows (an
    /// `http(s)` URL starts a fetch and has no image until [`PageImages::apply`]).
    fn image_of(&mut self, url: &Url) -> Option<Arc<DecodedImage>> {
        if let Some(known) = self.resources.get(url) {
            return known.clone();
        }
        if self.loading.contains(url) {
            return None;
        }
        let over_cap =
            self.resources.len() + self.loading.len() >= limits::MAX_SUBRESOURCE_REQUESTS;
        let loaded = if over_cap {
            None
        } else if matches!(url.scheme(), "http" | "https") {
            if self.start_fetch(url) {
                // Pending: not in the resource map, not a failure.
                self.refresh_counts();
                return None;
            }
            None
        } else {
            self.load_local(url)
        };
        self.resources.insert(url.clone(), loaded.clone());
        if loaded.is_none() {
            self.stats.failed += 1;
        }
        self.refresh_counts();
        loaded
    }

    /// A `data:` or `file:` image, loaded and decoded now.
    fn load_local(&mut self, url: &Url) -> Option<Arc<DecodedImage>> {
        match policy::check_request(
            url,
            Destination::Image,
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
                lode_net::data_url::decode_data_url(url, limits::MAX_IMAGE_BYTES)
                    .ok()?
                    .body
            }
            "file" if self.allow_file => {
                lode_net::file::read_file(url, limits::MAX_IMAGE_BYTES).ok()?
            }
            _ => return None,
        };
        self.encoded_total = self.encoded_total.saturating_add(bytes.len() as u64);
        if self.encoded_total > limits::MAX_SUBRESOURCE_TOTAL_BYTES {
            return None;
        }
        let image = lode_image::decode(&bytes, &decode_limits(self.stats.decoded_bytes)).ok()?;
        self.stats.decoded += 1;
        self.stats.decoded_bytes += image.byte_len();
        Some(Arc::new(image))
    }

    /// Queues the fetch of an `http(s)` URL. `false` when it cannot be loaded at all (URL
    /// policy, no fetcher), in which case the caller records a failure.
    fn start_fetch(&mut self, url: &Url) -> bool {
        let fetch_url = match policy::check_request(
            url,
            Destination::Image,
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
        self.loading.insert(url.clone());
        self.queue.push_back(QueuedFetch {
            url: url.clone(),
            fetch_url,
        });
        self.dispatch();
        true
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
            let job = fetch_job(
                fetcher,
                net.policy.clone(),
                (Arc::clone(&net.hub), net.tx.clone()),
                self.cancel.clone(),
                self.generation,
                (self.document_url.clone(), next.url.clone(), next.fetch_url),
                decode_limits(self.stats.decoded_bytes),
            );
            match net.pool.submit(job) {
                Ok(()) => self.in_flight += 1,
                Err(_) => {
                    // The pool is full or gone: the image stays broken.
                    self.loading.remove(&next.url);
                    self.resources.insert(next.url, None);
                    self.stats.failed += 1;
                }
            }
        }
        self.refresh_counts();
    }
}

/// The decode limits for an image started now: what is left of the decoded-pixel budget limits
/// its pixels.
fn decode_limits(decoded_bytes: u64) -> ImageLimits {
    let left = limits::MAX_DECODED_IMAGES_TOTAL_BYTES.saturating_sub(decoded_bytes);
    ImageLimits {
        max_encoded_bytes: limits::MAX_IMAGE_BYTES,
        max_side: limits::MAX_IMAGE_SIDE,
        max_pixels: limits::MAX_IMAGE_PIXELS.min(left / 4),
        ..ImageLimits::DEFAULT
    }
}

fn policy_allows(policy: &dyn ResourcePolicy, document_url: &Url, url: &Url) -> bool {
    let request = ResourceRequest {
        url: url.clone(),
        destination: Destination::Image,
        document_url: document_url.clone(),
        initiator: Origin::of(document_url),
    };
    policy.resource_request(&request) == ResourceDecision::Allow
}

/// The job that fetches and decodes one image on a worker. `urls` is the document URL, the URL
/// the page looked up and the URL to fetch (upgraded for mixed content).
fn fetch_job(
    fetcher: Arc<dyn Fetcher>,
    policy: Option<Arc<dyn ResourcePolicy>>,
    (hub, tx): (Arc<WakeHub>, Sender<ImageResult>),
    cancel: CancelToken,
    generation: u64,
    (document_url, url, fetch_url): (Url, Url, Url),
    decode: ImageLimits,
) -> Job {
    Box::new(move || {
        // A panicking fetcher or decoder must not kill the worker or leave the image pending.
        let (encoded, outcome) = catch_unwind(AssertUnwindSafe(|| {
            fetch_image(
                &*fetcher,
                policy.as_deref(),
                &document_url,
                &fetch_url,
                &cancel,
                &decode,
            )
        }))
        .unwrap_or((0, ImageOutcome::Failed));
        // The page may be gone; a failed send is fine.
        if !cancel.is_cancelled()
            && tx
                .send(ImageResult {
                    generation,
                    url,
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
/// `MAX_IMAGE_BYTES` and decodes it. A non-2xx status, a read error and an undecodable body
/// (a non-image, a corrupt or oversized image) are failures; the type is by signature, the
/// `Content-Type` is not trusted.
fn fetch_image(
    fetcher: &dyn Fetcher,
    policy: Option<&dyn ResourcePolicy>,
    document_url: &Url,
    url: &Url,
    cancel: &CancelToken,
    decode: &ImageLimits,
) -> (u64, ImageOutcome) {
    if let Some(policy) = policy
        && !policy_allows(policy, document_url, url)
    {
        return (0, ImageOutcome::Blocked);
    }
    let mut request = FetchRequest::new(url.clone(), Destination::Image);
    request.initiator = Some(Origin::of(document_url));
    request.top_level_url = Some(document_url.clone());
    request.headers.push((
        "Accept".into(),
        "image/png,image/jpeg,image/gif,image/webp,image/*;q=0.8,*/*;q=0.5".into(),
    ));
    let fetch_limits = FetchLimits::new(limits::MAX_IMAGE_BYTES, cancel.clone());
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
                ImageOutcome::Blocked
            } else {
                ImageOutcome::Failed
            };
            return (0, outcome);
        }
    };
    if !(200..300).contains(&response.response.status) {
        return (0, ImageOutcome::Failed);
    }
    let Ok(body) = response.read_body() else {
        return (0, ImageOutcome::Failed);
    };
    let encoded = body.len() as u64;
    match lode_image::decode(&body, decode) {
        Ok(image) => (encoded, ImageOutcome::Decoded(image)),
        Err(_) => (encoded, ImageOutcome::Failed),
    }
}

/// Loads the images of the `background-image: url()` layers of `tree` (absolute, or resolved
/// against the document base URL) into [`PageImages::backgrounds`]. Safe to call again after a
/// restyle: URLs already looked up are not fetched again, and one that arrived since is picked up.
pub(crate) fn load_backgrounds(images: &mut PageImages, tree: &lode_layout::LayoutTree) {
    for style_url in lode_layout::background_urls(tree, limits::MAX_SUBRESOURCE_REQUESTS) {
        if images.backgrounds.contains_key(&style_url) {
            continue;
        }
        let Some(url) = resolve(&images.base, &style_url) else {
            continue;
        };
        if let Some(image) = images.image_of(&url) {
            images.backgrounds.insert(style_url, image);
        }
    }
}

/// Whether the mutations in `batch` can change the page's images: an overflowed log, a child
/// list change, or an attribute change of `src` (the element is checked by the sync).
pub(crate) fn affects(batch: &lode_dom::MutationBatch) -> bool {
    batch.overflowed
        || batch.records.iter().any(|m| match m {
            lode_dom::Mutation::Attribute { name, .. } => name == "src",
            lode_dom::Mutation::Text { .. } => false,
            // `Children` and any kind added later.
            _ => true,
        })
}

/// Resolves an `src` or `url()` value (leading and trailing ASCII white space removed) against
/// the document base URL, fragment removed. `None` for an empty or invalid reference. The one
/// place image references are resolved.
fn resolve(base: &Url, src: &str) -> Option<Url> {
    let src = src.trim_matches(|c: char| c.is_ascii_whitespace());
    if src.is_empty() {
        return None;
    }
    let mut url = base.join(src).ok()?;
    url.set_fragment(None);
    Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn src_resolves_against_the_document() {
        let base = Url::parse("file:///a/b/page.html").unwrap();
        assert_eq!(
            resolve(&base, " img/x.png#frag ").unwrap().as_str(),
            "file:///a/b/img/x.png"
        );
        assert_eq!(
            resolve(&base, "/root.png").unwrap().as_str(),
            "file:///root.png"
        );
        assert!(resolve(&base, "   ").is_none());
        assert!(resolve(&base, "http://[bad").is_none());
    }

    /// A 1x1 PNG whose pixel is `(r, g, b)`, as a `data:` URL.
    fn tiny(r: u8, g: u8, b: u8) -> String {
        fn crc(bytes: &[u8]) -> u32 {
            let mut c = 0xFFFF_FFFFu32;
            for &x in bytes {
                c ^= u32::from(x);
                for _ in 0..8 {
                    c = if c & 1 != 0 {
                        0xEDB8_8320 ^ (c >> 1)
                    } else {
                        c >> 1
                    };
                }
            }
            !c
        }
        fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            let mut body = kind.to_vec();
            body.extend_from_slice(data);
            out.extend_from_slice(&body);
            out.extend_from_slice(&crc(&body).to_be_bytes());
        }
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        chunk(&mut png, b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]);
        // zlib: stored block of the 4 bytes (filter 0, r, g, b).
        let raw = [0u8, r, g, b];
        let mut adler = (1u32, 0u32);
        for &x in &raw {
            adler.0 = (adler.0 + u32::from(x)) % 65521;
            adler.1 = (adler.1 + adler.0) % 65521;
        }
        let mut z = vec![0x78, 0x01, 0x01, 4, 0, !4, 0xFF];
        z.extend_from_slice(&raw);
        z.extend_from_slice(&((adler.1 << 16) | adler.0).to_be_bytes());
        chunk(&mut png, b"IDAT", &z);
        chunk(&mut png, b"IEND", &[]);
        let mut url = String::from("data:image/png;base64,");
        let t = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        for c in png.chunks(3) {
            let n = (u32::from(c[0]) << 16)
                | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
                | u32::from(*c.get(2).unwrap_or(&0));
            for k in 0..4 {
                url.push(if k <= c.len() {
                    t[(n >> (18 - 6 * k) & 63) as usize] as char
                } else {
                    '='
                });
            }
        }
        url
    }

    fn img_ids(doc: &Document) -> Vec<NodeId> {
        doc.descendants(doc.root())
            .filter(|&n| doc.is_element(n, "img"))
            .collect()
    }

    #[test]
    fn sync_follows_inserted_changed_and_removed_images() {
        let base = Url::parse("https://example.test/").unwrap();
        let a = tiny(255, 0, 0);
        let b = tiny(0, 0, 255);
        let mut doc = lode_html::parse(&format!("<body><img id=x src=\"{a}\">"));
        let mut imgs = load(&doc, &base, &base, false, None);
        let x = img_ids(&doc)[0];
        assert_eq!(imgs.by_node.len(), 1);
        let first = imgs.by_node[&x].clone();

        // Changed src: the node gets the new image.
        doc.set_attribute(x, "src", b.clone());
        imgs.sync(&doc);
        assert_eq!(imgs.by_node.len(), 1);
        assert!(!Arc::ptr_eq(&imgs.by_node[&x], &first));
        assert_eq!((imgs.stats.urls, imgs.stats.decoded), (2, 2));

        // Back to a known URL: reused, not decoded again.
        doc.set_attribute(x, "src", a.clone());
        imgs.sync(&doc);
        assert!(Arc::ptr_eq(&imgs.by_node[&x], &first));
        assert_eq!((imgs.stats.urls, imgs.stats.decoded), (2, 2));

        // Inserted: a second image.
        let n = doc.create_element("img", Vec::new());
        doc.set_attribute(n, "src", b.clone());
        let body = doc
            .children(doc.root())
            .next()
            .and_then(|h| doc.children(h).nth(1));
        doc.append_child(body.unwrap_or(doc.root()), n).unwrap();
        imgs.sync(&doc);
        assert_eq!(imgs.by_node.len(), 2);
        assert_eq!(imgs.stats.elements, 2);

        // `src` removed: the entry goes. A broken `src` too.
        doc.remove_attribute(x, "src");
        imgs.sync(&doc);
        assert!(!imgs.by_node.contains_key(&x));
        assert_eq!(imgs.stats.elements, 1);
        doc.set_attribute(n, "src", "data:image/png;base64,AAAA");
        imgs.sync(&doc);
        assert!(imgs.by_node.is_empty());

        // Removed node: its entry is gone even though the node still exists detached.
        doc.set_attribute(n, "src", a);
        imgs.sync(&doc);
        assert!(imgs.by_node.contains_key(&n));
        doc.detach(n);
        imgs.sync(&doc);
        assert!(imgs.by_node.is_empty());
        assert_eq!(imgs.stats.elements, 0);
    }

    #[test]
    fn the_request_cap_holds_across_syncs() {
        let base = Url::parse("https://example.test/").unwrap();
        let mut doc = lode_html::parse("<body>");
        let mut imgs = load(&doc, &base, &base, false, None);
        let body = doc
            .descendants(doc.root())
            .find(|&n| doc.is_element(n, "body"))
            .unwrap();
        let total = limits::MAX_SUBRESOURCE_REQUESTS + 5;
        for i in 0..total {
            let n = doc.create_element("img", Vec::new());
            doc.set_attribute(n, "src", tiny((i % 256) as u8, (i / 256) as u8, 7));
            doc.append_child(body, n).unwrap();
            if i % 300 == 0 {
                imgs.sync(&doc);
            }
        }
        imgs.sync(&doc);
        // Looked-up URLs include the 5 refused ones (remembered as failures).
        assert_eq!(imgs.stats.urls, total);
        assert_eq!(imgs.stats.decoded, limits::MAX_SUBRESOURCE_REQUESTS);
        assert_eq!(imgs.stats.failed, 5);
        assert_eq!(imgs.by_node.len(), limits::MAX_SUBRESOURCE_REQUESTS);
        assert_eq!(imgs.stats.elements, total);
    }
}
