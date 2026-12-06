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
use std::time::Instant;

use lode_net::limits::TOTAL_TIMEOUT;
use lode_net::{CancelToken, Destination, FetchError, FetchRequest, Fetcher, Origin, Url};

use crate::{EmbedderDelegate, Encoding, LoadError, NavigationId, Waker};

/// What an embedder supplies for a view, see [`crate::Engine::create_view_with`].
pub struct ViewServices {
    /// Navigation decisions, on the embedder thread.
    pub delegate: Box<dyn EmbedderDelegate>,
    /// Transport for `http(s)` (one fetcher is one network context). Without one, `http(s)`
    /// navigations fail with [`LoadError::UnsupportedScheme`].
    pub fetcher: Option<Arc<dyn Fetcher>>,
    /// Decides subresource requests on worker threads. `None` allows everything. Nothing
    /// consults it for external stylesheets (documents never go through it); `<img>` does not
    /// ask it yet.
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

/// Decides subresource requests (the ad-block hook). Meant for worker threads (external stylesheets
/// currently call it on the embedder thread, during the page build), once per hop, so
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

type Job = Box<dyn FnOnce() + Send>;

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
    fn submit(&self, job: Job) -> Result<(), String> {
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
    pub content_type: Option<String>,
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
}

impl NetState {
    pub(crate) fn new(
        pool: Arc<WorkerPool>,
        fetcher: Option<Arc<dyn Fetcher>>,
        policy: Option<Arc<dyn ResourcePolicy>>,
    ) -> NetState {
        let (results_tx, results_rx) = mpsc::channel();
        NetState {
            pool,
            fetcher,
            policy,
            hub: Arc::new(WakeHub::new()),
            results_tx,
            results_rx,
        }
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

/// REDIRECT DRIVER PLUG-IN POINT (M3.3): the one place a document request is performed. Today it
/// is a single `fetcher.fetch` and a 3xx response is returned to the caller unfollowed, where
/// [`fetch_document`] fails it with [`LoadError::RedirectNotSupported`]. The redirect driver
/// (`lode_net::fetch_with_redirects`, with the per-hop policy and `navigation_request` checks)
/// replaces the body of this function.
fn fetch_document_response(
    fetcher: &dyn Fetcher,
    request: &FetchRequest,
    cancel: &CancelToken,
) -> Result<lode_net::FetchResponse, FetchError> {
    fetcher.fetch(request, cancel)
}

/// Fetches a document and reads its body under `limit`, the total deadline and `cancel`. Runs on
/// a worker (deferred loads) or inline (`LoadMode::Immediate`).
pub(crate) fn fetch_document(
    fetcher: &dyn Fetcher,
    request: &FetchRequest,
    limit: u64,
    cancel: &CancelToken,
) -> Result<FetchedDocument, LoadError> {
    let deadline = Instant::now() + TOTAL_TIMEOUT;
    let mut response =
        fetch_document_response(fetcher, request, cancel).map_err(load_error_of_fetch)?;
    if (300..400).contains(&response.status) {
        return Err(LoadError::RedirectNotSupported {
            status: response.status,
        });
    }
    let content_type = response.header("content-type").map(str::to_owned);
    let body = response
        .read_limited(limit, deadline, cancel)
        .map_err(load_error_of_fetch)?;
    Ok(FetchedDocument { content_type, body })
}

pub(crate) fn load_error_of_fetch(e: FetchError) -> LoadError {
    match e {
        FetchError::Cancelled => LoadError::Aborted,
        FetchError::TimedOut => LoadError::TimedOut,
        FetchError::TooLarge { limit } => LoadError::TooLarge { limit },
        FetchError::Network(m) => LoadError::Network(m),
        FetchError::Io(m) => LoadError::Io(m),
        FetchError::Blocked(r) => LoadError::Blocked(r.to_string()),
        other => LoadError::Network(other.to_string()),
    }
}

/// Decodes a fetched document. Only `text/html` and `application/xhtml+xml` (or no
/// `Content-Type`) render for now; sniffing and `text/plain` are M3.3. The charset parameter of
/// the header is not used yet: the encoding is sniffed from the bytes as for `file:`.
pub(crate) fn decode_document(doc: &FetchedDocument) -> Result<(String, Encoding), LoadError> {
    if let Some(ct) = &doc.content_type {
        let essence = ct
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if essence != "text/html" && essence != "application/xhtml+xml" {
            return Err(LoadError::NotRenderable { mime: essence });
        }
    }
    Ok(lode_html::decode(&doc.body))
}
