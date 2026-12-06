//! Networking services of a view (phase 6, M3.2): the services an embedder supplies, the fixed
//! worker pool, the document fetch that runs on it and the thread-safe waker.
//!
//! Threads: everything the embedder can observe (`View`, the delegate, events, history, the
//! page) stays on the embedder thread. Workers only run a [`Fetcher`] and read its body under
//! the limits; they hold clones of `Arc`s (fetcher, cancel token, result sender, wake hub) and
//! never the view. A worker's result goes through the view's `mpsc` channel and is applied by
//! `View::pump`.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};

use lode_net::redirect::{FetchLimits, HopDecision, PolicyContext, fetch_with_redirects};
use lode_net::sniff::{DocumentType, sniff_document};
use lode_net::{
    CancelToken, Destination, FetchError, FetchRequest, Fetcher, Initiator, Origin, Url,
};

use crate::{EmbedderDelegate, Encoding, LoadError, NavigationId, Waker};

/// What an embedder supplies for a view, see [`crate::Engine::create_view_with`].
pub struct ViewServices {
    /// Navigation decisions, on the embedder thread.
    pub delegate: Box<dyn EmbedderDelegate>,
    /// Transport for `http(s)` (one fetcher is one network context). Without one, `http(s)`
    /// navigations fail with [`LoadError::UnsupportedScheme`].
    pub fetcher: Option<Arc<dyn Fetcher>>,
    /// Decides subresource requests. `None` allows everything. Images ask it on worker threads
    /// (`http(s)`, every redirect hop) or on the embedder thread (`data:` and `file:`); external
    /// stylesheets the same ([`crate::LoadMode::Immediate`] fetches `http(s)` sheets on the
    /// embedder thread). Documents never go through it.
    pub policy: Option<Arc<dyn ResourcePolicy>>,
}

impl ViewServices {
    /// Services with `delegate` only: no fetcher, no resource policy.
    pub fn new(delegate: Box<dyn EmbedderDelegate>) -> ViewServices {
        ViewServices {
            delegate,
            fetcher: None,
            policy: None,
        }
    }
}

impl fmt::Debug for ViewServices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ViewServices")
            .field("fetcher", &self.fetcher.is_some())
            .field("policy", &self.policy.is_some())
            .finish_non_exhaustive()
    }
}

/// A subresource request for [`ResourcePolicy`] (the `(url, source_url, request_type)` triple of
/// an ad blocker).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ResourceRequest {
    pub url: Url,
    pub destination: Destination,
    /// The URL of the document that wants the resource.
    pub document_url: Url,
    /// The origin of that document.
    pub initiator: Origin,
}

/// A [`ResourcePolicy`] decision.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ResourceDecision {
    Allow,
    Block,
}

/// Decides subresource requests (the ad-block hook). Meant for worker threads (`data:`/`file:` subresources and, in
/// [`crate::LoadMode::Immediate`], `http(s)` stylesheets call it on the embedder thread), once per hop, so
/// it must be `Send + Sync` and fast, and must not call into the view or block on the embedder
/// thread. Documents are decided by [`EmbedderDelegate::navigation_request`] instead.
pub trait ResourcePolicy: Send + Sync {
    fn resource_request(&self, request: &ResourceRequest) -> ResourceDecision;
}

/// Worker threads of an engine's pool (the design's `network_threads`).
pub(crate) const NETWORK_THREADS: usize = 4;
/// Jobs that may wait for a free worker. A full queue fails the navigation ("network busy")
/// instead of growing: with at most one live navigation per view this only fills when many views
/// start loads while every worker is stuck.
pub(crate) const QUEUE_CAPACITY: usize = 16;

pub(crate) type Job = Box<dyn FnOnce() + Send>;

/// A fixed pool of named threads (`lode-net-0` ...) started on the first job, so an engine that
/// never loads over the network never spawns a thread. No async runtime. Workers exit when the
/// last handle to the pool (the engine and its views) is dropped; they are never joined, because
/// one may be blocked in a transport read.
pub(crate) struct WorkerPool {
    sender: SyncSender<Job>,
    receiver: Arc<Mutex<Receiver<Job>>>,
    started: Mutex<Option<usize>>,
}

impl fmt::Debug for WorkerPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WorkerPool").finish_non_exhaustive()
    }
}

impl WorkerPool {
    pub(crate) fn new() -> WorkerPool {
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        WorkerPool {
            sender,
            receiver: Arc::new(Mutex::new(receiver)),
            started: Mutex::new(None),
        }
    }

    fn ensure_started(&self) -> usize {
        let Ok(mut started) = self.started.lock() else {
            return 0;
        };
        *started.get_or_insert_with(|| {
            let mut n = 0;
            for i in 0..NETWORK_THREADS {
                let rx = Arc::clone(&self.receiver);
                let spawned = std::thread::Builder::new()
                    .name(format!("lode-net-{i}"))
                    .spawn(move || worker_loop(&rx));
                if spawned.is_ok() {
                    n += 1;
                }
            }
            n
        })
    }

    /// Queues `job`; `Err` with a message if there is no worker or the queue is full.
    pub(crate) fn submit(&self, job: Job) -> Result<(), String> {
        if self.ensure_started() == 0 {
            return Err("could not start a network thread".into());
        }
        self.sender.try_send(job).map_err(|e| match e {
            TrySendError::Full(_) => "network busy: too many queued requests".to_string(),
            TrySendError::Disconnected(_) => "network workers stopped".to_string(),
        })
    }
}

fn worker_loop(rx: &Mutex<Receiver<Job>>) {
    loop {
        // The lock is held only while waiting for a job, not while running it.
        let job = match rx.lock() {
            Ok(guard) => guard.recv(),
            Err(_) => return,
        };
        match job {
            Ok(job) => job(),
            Err(_) => return, // every sender is gone: the pool was dropped
        }
    }
}

/// The waker, shared with workers: a result is queued, then the waker is called once until the
/// next `pump()` clears the flag (coalescing).
pub(crate) struct WakeHub {
    waker: Mutex<Option<Waker>>,
    sent: AtomicBool,
}

impl WakeHub {
    fn new() -> WakeHub {
        WakeHub {
            waker: Mutex::new(None),
            sent: AtomicBool::new(false),
        }
    }

    fn set(&self, waker: Waker) {
        if let Ok(mut w) = self.waker.lock() {
            *w = Some(waker);
        }
    }

    /// Calls the waker unless it was called since the last [`WakeHub::rearm`]. The waker runs
    /// outside the lock.
    pub(crate) fn wake(&self) {
        let waker = self.waker.lock().ok().and_then(|w| w.clone());
        if let Some(w) = waker
            && !self.sent.swap(true, Ordering::AcqRel)
        {
            w();
        }
    }

    /// `pump()` starts: the next result or edit wakes again.
    pub(crate) fn rearm(&self) {
        self.sent.store(false, Ordering::Release);
    }
}

/// A fetched document body, before decoding.
#[derive(Debug)]
pub(crate) struct FetchedDocument {
    /// The URL of the final response (after redirects, fragment inherited): the page URL.
    pub url: Url,
    /// What the response is, after sniffing.
    pub kind: DocumentType,
    pub body: Vec<u8>,
}

/// A worker's answer for navigation `nav`.
pub(crate) struct NetResult {
    pub nav: NavigationId,
    pub outcome: Result<FetchedDocument, LoadError>,
}

/// The per-view networking state.
pub(crate) struct NetState {
    pool: Arc<WorkerPool>,
    pub fetcher: Option<Arc<dyn Fetcher>>,
    pub policy: Option<Arc<dyn ResourcePolicy>>,
    pub hub: Arc<WakeHub>,
    results_tx: Sender<NetResult>,
    results_rx: Receiver<NetResult>,
    image_tx: Sender<crate::images::ImageResult>,
    image_rx: Receiver<crate::images::ImageResult>,
    sheet_tx: Sender<crate::stylesheets::SheetResult>,
    sheet_rx: Receiver<crate::stylesheets::SheetResult>,
    font_tx: Sender<crate::fonts::FontResult>,
    font_rx: Receiver<crate::fonts::FontResult>,
}

impl NetState {
    pub(crate) fn new(
        pool: Arc<WorkerPool>,
        fetcher: Option<Arc<dyn Fetcher>>,
        policy: Option<Arc<dyn ResourcePolicy>>,
    ) -> NetState {
        let (results_tx, results_rx) = mpsc::channel();
        let (image_tx, image_rx) = mpsc::channel();
        let (sheet_tx, sheet_rx) = mpsc::channel();
        let (font_tx, font_rx) = mpsc::channel();
        NetState {
            pool,
            fetcher,
            policy,
            hub: Arc::new(WakeHub::new()),
            results_tx,
            results_rx,
            image_tx,
            image_rx,
            sheet_tx,
            sheet_rx,
            font_tx,
            font_rx,
        }
    }

    /// The handle a page's image loader uses to fetch on the pool.
    pub(crate) fn image_net(&self) -> crate::images::ImageNet {
        crate::images::ImageNet {
            pool: Arc::clone(&self.pool),
            fetcher: self.fetcher.clone(),
            policy: self.policy.clone(),
            hub: Arc::clone(&self.hub),
            tx: self.image_tx.clone(),
        }
    }

    /// The handle a page's stylesheet loader uses to fetch on the pool.
    pub(crate) fn sheet_net(&self) -> crate::stylesheets::SheetNet {
        crate::stylesheets::SheetNet {
            pool: Arc::clone(&self.pool),
            fetcher: self.fetcher.clone(),
            policy: self.policy.clone(),
            hub: Arc::clone(&self.hub),
            tx: self.sheet_tx.clone(),
        }
    }

    /// The next stylesheet result a worker queued, if any.
    pub(crate) fn try_recv_sheet(&self) -> Option<crate::stylesheets::SheetResult> {
        self.sheet_rx.try_recv().ok()
    }

    /// The handle a page's font loader uses to fetch on the pool.
    pub(crate) fn font_net(&self) -> crate::fonts::FontNet {
        crate::fonts::FontNet {
            pool: Arc::clone(&self.pool),
            fetcher: self.fetcher.clone(),
            policy: self.policy.clone(),
            hub: Arc::clone(&self.hub),
            tx: self.font_tx.clone(),
        }
    }

    /// The next font result a worker queued, if any.
    pub(crate) fn try_recv_font(&self) -> Option<crate::fonts::FontResult> {
        self.font_rx.try_recv().ok()
    }

    /// The next image result a worker queued, if any.
    pub(crate) fn try_recv_image(&self) -> Option<crate::images::ImageResult> {
        self.image_rx.try_recv().ok()
    }

    pub(crate) fn set_waker(&self, waker: Waker) {
        self.hub.set(waker);
    }

    /// The next result a worker queued, if any.
    pub(crate) fn try_recv(&self) -> Option<NetResult> {
        self.results_rx.try_recv().ok()
    }

    /// Runs the document fetch for `nav` on a pool worker; the result arrives through
    /// [`NetState::try_recv`] and the waker is called after it was queued.
    pub(crate) fn spawn_document_fetch(
        &self,
        nav: NavigationId,
        fetcher: Arc<dyn Fetcher>,
        request: FetchRequest,
        limit: u64,
        cancel: CancelToken,
    ) -> Result<(), LoadError> {
        let tx = self.results_tx.clone();
        let hub = Arc::clone(&self.hub);
        let job: Job = Box::new(move || {
            // A panicking fetcher must not kill the worker or leave the navigation waiting.
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                fetch_document(&*fetcher, &request, limit, &cancel)
            }))
            .unwrap_or_else(|_| Err(LoadError::Network("the fetcher panicked".into())));
            // The view may be gone; a failed send is fine.
            if !cancel.is_cancelled() && tx.send(NetResult { nav, outcome }).is_ok() {
                hub.wake();
            }
        });
        self.pool.submit(job).map_err(LoadError::Network)
    }
}

/// Fetches a document through the redirect driver ([`fetch_with_redirects`]) and reads its body
/// under `limit`, the total deadline and `cancel`. Runs on a worker (deferred loads) or inline
/// (`LoadMode::Immediate`).
///
/// URL policy runs on every hop (scheme, bad ports, `file:`/`data:` gating, mixed content) with
/// destination `Document`, 20 hops at most. The delegate is `!Send`, so it cannot be asked per
/// hop on a worker: it decides the first URL before the fetch and the final URL after it (see
/// `View::finish_fetched`). The type is sniffed ([`sniff_document`]) from the final response.
pub(crate) fn fetch_document(
    fetcher: &dyn Fetcher,
    request: &FetchRequest,
    limit: u64,
    cancel: &CancelToken,
) -> Result<FetchedDocument, LoadError> {
    let limits = FetchLimits::new(limit, cancel.clone());
    let mut response = fetch_with_redirects(
        fetcher,
        request.clone(),
        PolicyContext::new(Initiator::Embedder),
        &mut |_hop| HopDecision::Follow,
        &limits,
    )
    .map_err(load_error_of_fetch)?;
    let body = response.read_body().map_err(load_error_of_fetch)?;
    let kind = sniff_document(response.content_type(), response.nosniff(), &body);
    Ok(FetchedDocument {
        url: response.url.clone(),
        kind,
        body,
    })
}

pub(crate) fn load_error_of_fetch(e: FetchError) -> LoadError {
    match e {
        FetchError::Cancelled => LoadError::Aborted,
        FetchError::TimedOut => LoadError::TimedOut,
        FetchError::TooLarge { limit } => LoadError::TooLarge { limit },
        FetchError::Network(m) => LoadError::Network(m),
        FetchError::Io(m) => LoadError::Io(m),
        FetchError::Blocked(r) => LoadError::Blocked(r.to_string()),
        FetchError::TooManyRedirects => LoadError::TooManyRedirects,
        FetchError::BadRedirect(m) => LoadError::Network(format!("bad redirect: {m}")),
        other => LoadError::Network(other.to_string()),
    }
}

/// Plain text as a document: `text/plain` is rendered as the HTML Standard's "plain text file"
/// does, a `<pre>` with the text. This is built as an escaped HTML string that goes through the
/// normal parser (not as a hand-built DOM), so every later step is the same as for HTML. A
/// leading line feed is doubled because the parser drops the first one after `<pre>`. Long lines
/// wrap (`pre-wrap`), as in browsers.
pub(crate) fn plain_text_document(text: &str) -> String {
    let mut html = String::with_capacity(text.len() + 256);
    html.push_str(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <style>pre{margin:0;white-space:pre-wrap;overflow-wrap:break-word}</style></head><body><pre>",
    );
    if text.starts_with(['\n', '\r']) {
        html.push('\n');
    }
    escape_html_into(text, &mut html);
    html.push_str("</pre></body></html>");
    html
}

/// Escapes `&`, `<`, `>`, `"` and `'`.
pub(crate) fn escape_html_into(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
}

/// The built-in error page (decision 5): no subresources, no script, every dynamic value escaped
/// as text.
pub(crate) fn error_page_html(failed_url: &str, error: &LoadError) -> String {
    let mut html = String::from(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><title>Page failed to load</title>\
         <style>body{font-family:sans-serif;margin:48px auto;max-width:640px;color:#333}\
         h1{font-size:24px}code{word-break:break-all}</style></head>\
         <body><h1>This page could not be loaded</h1><p><code>",
    );
    escape_html_into(failed_url, &mut html);
    html.push_str("</code></p><p>");
    escape_html_into(&error.to_string(), &mut html);
    html.push_str("</p></body></html>");
    html
}

/// Decodes a fetched document by its sniffed type: HTML renders as is, plain text becomes a
/// `<pre>` document, everything else (images as documents included) is `NotRenderable`. The
/// charset parameter of the header is not used yet: the encoding is sniffed from the bytes (BOM,
/// then `<meta>` prescan, then UTF-8) as for `file:`.
pub(crate) fn decode_document(doc: &FetchedDocument) -> Result<(String, Encoding), LoadError> {
    match &doc.kind {
        DocumentType::Html => Ok(lode_html::decode(&doc.body)),
        DocumentType::PlainText => {
            let (text, encoding) = lode_html::decode(&doc.body);
            Ok((plain_text_document(&text), encoding))
        }
        DocumentType::Other(mime) if mime == "application/xhtml+xml" => {
            Ok(lode_html::decode(&doc.body))
        }
        DocumentType::Other(mime) => Err(LoadError::NotRenderable { mime: mime.clone() }),
        // `DocumentType` is non_exhaustive.
        _ => Err(LoadError::NotRenderable {
            mime: "unknown".into(),
        }),
    }
}
