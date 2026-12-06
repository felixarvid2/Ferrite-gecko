//! Lodestone's public embedding API.
//!
//! This is the only crate an embedder (a test host, or later Ferrite) should
//! depend on. It does not expose DOM, style or layout types.
//!
//! # Threading and ownership
//!
//! [`Engine`] and [`View`] are deliberately `!Send`: the embedding model is
//! single-threaded, so create and use them on one thread (the embedder's UI
//! thread). The shared font context is an `Arc` and is itself thread-safe, so
//! this restriction can be lifted later without changing its ownership. The view never calls
//! back into the embedder except through [`EmbedderDelegate`] decision methods (and the optional
//! waker, see below), and those must not call back into the view. Everything else is reported
//! as [`ViewEvent`]s that the embedder drains with [`View::drain_events`] when it is ready, the
//! same "defer, then handle" model Ferrite uses for CEF callbacks.
//!
//! # Event loop: `pump`, `render` and the waker
//!
//! [`View::pump`] is the engine's turn: it performs queued navigations and runs the one
//! coalesced rendering update for everything that changed since the last turn (document
//! mutations, see [`View::mutate`]). It never blocks and returns a [`PumpStatus`]. An embedder
//! that wants to be told when to call it sets a waker with [`View::set_waker`]. [`View::render`]
//! runs the same rendering update first, so a frame always shows the latest document even if
//! the embedder never pumped.
//!
//! `load_url`, `load_html`, `reload`, `go_back` and `go_forward` queue a navigation and
//! return its [`NavigationId`], every navigation event carries that id, and a navigation that
//! was superseded is dropped (its only event is `LoadFailed` with [`LoadError::Aborted`]).
//! [`LoadMode`] decides when a queued navigation runs: by default ([`LoadMode::Immediate`]) the
//! load request itself runs it before returning, which is what simple embedders and the tests
//! want (an `http(s)` load then blocks until the response was read); with
//! [`LoadMode::Deferred`] only `pump()` runs it, and an `http(s)` document is fetched on a
//! worker thread of the engine's fixed pool and committed by the `pump()` that finds its
//! result (the waker is called when it is ready). `file:` and `about:blank` loads and
//! `load_html` stay synchronous inside `pump()`.
//! Everything that reads the document ([`View::title`], [`View::hit_test`],
//! [`View::document_height`], ...) shows the state of the last navigation or rendering update,
//! so in deferred mode call `pump()` (or `render()`) first.
//!
//! Networking is transport-free: an embedder passes an `Arc<dyn Fetcher>` in [`ViewServices`]
//! ([`Engine::create_view_with`]); without one `http(s)` fails with
//! [`LoadError::UnsupportedScheme`]. A new navigation, [`View::stop`] and dropping the view set
//! the cancel token of the load in flight. Document redirects are followed by the redirect
//! driver of `lode-net` (20 hops, URL policy per hop, a redirect to `file:` or a blocked scheme
//! fails with [`LoadError::Blocked`]); the final URL becomes the page URL and the history entry.
//! The response type is sniffed: `text/html` renders, `text/plain` renders as a `<pre>`
//! document, anything else fails with [`LoadError::NotRenderable`].
//!
//! # Status
//!
//! Implemented: loading HTML strings, `file:` URLs (when allowed) and
//! `about:blank`; session history (back/forward/reload); resizing; vertical
//! scrolling; rendering to an RGBA frame; hit testing ([`View::hit_test`]); `http(s)` documents through
//! an embedder [`Fetcher`] (with redirects and MIME sniffing), an optional built-in error page
//! ([`EngineConfig::error_pages`]), pointer input (hover, cursor, link clicks; see
//! [`InputEvent`]). keyboard input (scroll keys, focus, Tab, Enter on links). Not yet: event dispatch, text input, JavaScript. Subresources: `<img>` (`data:`, `file:`) and external stylesheets
//! (`<link rel=stylesheet>`, `@import`; `data:`, `file:` and the fetcher; `http(s)` sheets load on the worker pool in deferred mode,
//! see `docs/design/PHASE6_NETWORK_INPUT.md` M3.6).

mod base_url;
mod fonts;
mod fragment;
mod images;
mod keyboard;
mod pointer;
mod scroll;
mod stylesheets;

use std::collections::VecDeque;
use std::fmt;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

mod dirty;
mod net;
use dirty::DirtySet;
pub use lode_net::{
    CancelToken, Destination, FetchError, FetchRequest, FetchResponse, Fetcher, Origin,
};
use net::{NetState, WorkerPool};
pub use net::{ResourceDecision, ResourcePolicy, ResourceRequest, ViewServices};

use lode_layout::Size;
use lode_text::FontContext;

pub use fonts::FontStats;
pub use images::ImageStats;
pub use keyboard::Key;
pub use lode_html::Encoding;
pub use lode_layout::LayoutTimings;
pub use pointer::{Cursor, Modifiers, OpenDisposition, PointerButton};
pub use stylesheets::StylesheetStats;
pub use url::Url;

/// Engine-wide configuration.
#[derive(Clone, Debug)]
pub struct EngineConfig {
    /// Whether `file:` URLs may be loaded at all. Off by default: an embedder
    /// must opt in. Even when on, every navigation still goes through
    /// [`EmbedderDelegate::navigation_request`].
    pub allow_file_urls: bool,
    /// Largest document (in bytes) that will be loaded from a file.
    pub max_document_bytes: u64,
    /// Whether `font-family` names are matched against the operating system's fonts, loaded
    /// lazily (at most `lode_text::MAX_SYSTEM_FACES` faces, none from a file over
    /// `lode_text::MAX_FONT_FILE_BYTES`). Off by default: text then uses only the bundled
    /// faces and renders the same on every machine. The generic families keep their bundled
    /// faces; system fonts are tried for named families and for characters no loaded face has.
    pub system_fonts: bool,
    /// Whether a failed top-level navigation shows the built-in error page (a document that
    /// names the failed URL and the reason, no subresources, no script) in place of the current
    /// page. `LoadFailed` is queued either way. Off by default: the current document then stays,
    /// as before. Not shown for `Aborted` (superseded or stopped), `Denied` (the embedder's own
    /// decision) or an unparsable URL. The page takes the failed URL and a history entry whose
    /// reload retries the real URL; no `LoadFinished` is queued for it.
    pub error_pages: bool,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            allow_file_urls: false,
            max_document_bytes: 16 * 1024 * 1024,
            system_fonts: false,
            error_pages: false,
        }
    }
}

/// One engine instance: shared resources (fonts) for its views.
#[derive(Debug)]
pub struct Engine {
    config: EngineConfig,
    fonts: Arc<FontContext>,
    /// The worker pool shared by this engine's views (threads start on the first network load).
    pool: Arc<WorkerPool>,
    /// Keeps the engine `!Send` on purpose (single-threaded embedding model).
    _not_send: PhantomData<Rc<()>>,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Engine {
        let fonts = if config.system_fonts {
            FontContext::with_system_fonts()
        } else {
            FontContext::with_bundled_fonts()
        };
        Engine {
            config,
            fonts: Arc::new(fonts),
            pool: Arc::new(WorkerPool::new()),
            _not_send: PhantomData,
        }
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// Creates a view (one browsing context with its own session history).
    pub fn create_view(&self, config: ViewConfig, delegate: Box<dyn EmbedderDelegate>) -> View {
        self.create_view_with(config, ViewServices::new(delegate))
    }

    /// Creates a view with the given [`ViewServices`] (delegate, fetcher, resource policy).
    pub fn create_view_with(&self, config: ViewConfig, services: ViewServices) -> View {
        let ViewServices {
            delegate,
            fetcher,
            policy,
        } = services;
        View {
            engine_config: self.config.clone(),
            fonts: Arc::clone(&self.fonts),
            delegate,
            viewport: config.sanitized(),
            history: Vec::new(),
            history_index: None,
            next_document: 1,
            page: None,
            scroll_y: 0.0,
            events: VecDeque::new(),
            load_mode: LoadMode::default(),
            pending: Vec::new(),
            next_navigation: 1,
            net: NetState::new(Arc::clone(&self.pool), fetcher, policy),
            inflight: None,
            frame_wanted: false,
            load_finished_waiting: None,
            counters: DebugCounters::default(),
            pointer: pointer::PointerState::default(),
            _not_send: PhantomData,
        }
    }
}

/// Wall-clock time of each pipeline stage for one run, and the sizes it produced.
/// See [`Engine::time_pipeline`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PipelineTimings {
    pub parse: std::time::Duration,
    pub style: std::time::Duration,
    pub layout: std::time::Duration,
    /// Display-list construction plus the culling index.
    pub paint: std::time::Duration,
    /// Rasterizing the viewport at scroll position 0.
    pub raster: std::time::Duration,
    /// Nodes in the DOM (elements, text, comments and the document).
    pub dom_nodes: usize,
    pub display_items: usize,
}

impl Engine {
    /// Runs the same pipeline as a load plus one [`View::render`] (parse, style,
    /// layout, display list, raster) on `html` and times each stage with
    /// [`std::time::Instant`]. The result is discarded; no view state changes.
    /// For benchmarking tools such as `lode-shell --bench`.
    pub fn time_pipeline(&self, html: &str, viewport: ViewConfig) -> PipelineTimings {
        use std::time::Instant;
        let viewport = viewport.sanitized();
        let t = Instant::now();
        let parsed = lode_html::parse_document(html);
        let parse = t.elapsed();
        let document = parsed.document;

        let author = lode_css::author_stylesheets(&document);
        let mut sheets: Vec<&lode_css::Stylesheet> = vec![lode_css::user_agent_stylesheet()];
        sheets.extend(author.iter());
        let (_styles, layout, style, layout_time) = style_and_layout(
            &document,
            &sheets,
            &self.fonts,
            viewport.style_viewport(),
            viewport.css_size(),
            None,
            (
                &lode_layout::LayoutCache::new(),
                &lode_layout::ImageMap::new(),
            ),
        );

        let t = Instant::now();
        // Sticky boxes are placed for the top of the page.
        let display_list = if lode_layout::has_sticky(&layout) {
            let top = lode_layout::Point { x: 0.0, y: 0.0 };
            lode_paint::build_display_list(&lode_layout::apply_sticky(&layout, top))
        } else {
            lode_paint::build_display_list(&layout)
        };
        let display_index = lode_paint::DisplayIndex::build(&display_list);
        let paint = t.elapsed();

        let t = Instant::now();
        let image = lode_paint::rasterize_viewport_indexed(
            &display_list,
            &display_index,
            &self.fonts,
            viewport.width,
            viewport.height,
            viewport.scale_factor,
            lode_layout::Point { x: 0.0, y: 0.0 },
        );
        let raster = t.elapsed();
        std::hint::black_box(&image);

        PipelineTimings {
            parse,
            style,
            layout: layout_time,
            paint,
            raster,
            dom_nodes: document.len(),
            display_items: display_list.items.len(),
        }
    }
}

/// Timings of one style + layout + display-list pass, see [`Engine::time_resize`].
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct PassTimings {
    pub style: std::time::Duration,
    /// Layout by stage (see [`lode_layout::LayoutTimings`]); sums every container-query pass.
    pub layout: lode_layout::LayoutTimings,
    /// Display list plus hit map plus culling index, as a view rebuilds them after layout.
    pub paint: std::time::Duration,
}

impl PassTimings {
    /// Style + layout + paint.
    pub fn total(&self) -> std::time::Duration {
        self.style + self.layout.total + self.paint
    }
}

/// Timings of a full load and of a resize, see [`Engine::time_resize`].
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ResizeTimings {
    pub parse: std::time::Duration,
    /// The first style + layout + paint at the initial width.
    pub full: PassTimings,
    /// The same pass after a width change, as [`View::resize`] runs it.
    pub resize: PassTimings,
    pub dom_nodes: usize,
    pub display_items: usize,
    /// Entries and estimated bytes of the layout cache after both passes, and whether it
    /// reached its cap ([`lode_layout::MAX_CACHE_BYTES`]) and stopped storing.
    pub cache_entries: usize,
    pub cache_bytes: usize,
    pub cache_full: bool,
}

impl Engine {
    /// Times a full pipeline run at `viewport` and then a resize to `resized_width` (device
    /// pixels, same height), each by stage, mirroring what [`View::load_html`] and
    /// [`View::resize`] do (a resize recomputes styles, lays out again and rebuilds the display
    /// list). The result is discarded. For `lode-shell --timings`.
    pub fn time_resize(
        &self,
        html: &str,
        viewport: ViewConfig,
        resized_width: u32,
    ) -> ResizeTimings {
        use std::time::Instant;
        let viewport = viewport.sanitized();
        let t = Instant::now();
        let parsed = lode_html::parse_document(html);
        let parse = t.elapsed();
        let document = parsed.document;
        let author = lode_css::author_stylesheets(&document);
        let mut sheets: Vec<&lode_css::Stylesheet> = vec![lode_css::user_agent_stylesheet()];
        sheets.extend(author.iter());
        // One cache for both passes, as a view keeps one for the life of its document.
        let cache = lode_layout::LayoutCache::new();
        let pass = |config: ViewConfig| {
            let mut stages = lode_layout::LayoutTimings::default();
            let (_styles, layout, style, _) = style_and_layout(
                &document,
                &sheets,
                &self.fonts,
                config.style_viewport(),
                config.css_size(),
                Some(&mut stages),
                (&cache, &lode_layout::ImageMap::new()),
            );
            let t = Instant::now();
            let (list, _hits) = lode_paint::build_display_list_with_hits(&layout);
            let index = lode_paint::DisplayIndex::build(&list);
            let paint = t.elapsed();
            std::hint::black_box(&index);
            let timings = PassTimings {
                style,
                layout: stages,
                paint,
            };
            (timings, list.items.len())
        };
        let (full, _) = pass(viewport);
        let (resize, display_items) = pass(
            ViewConfig {
                width: resized_width,
                ..viewport
            }
            .sanitized(),
        );
        ResizeTimings {
            parse,
            full,
            resize,
            dom_nodes: document.len(),
            display_items,
            cache_entries: cache.len(),
            cache_bytes: cache.bytes(),
            cache_full: cache.is_full(),
        }
    }
}

/// Viewport of a view, in device pixels, plus the device scale factor
/// (device pixels per CSS pixel).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ViewConfig {
    pub width: u32,
    pub height: u32,
    pub scale_factor: f32,
}

impl Default for ViewConfig {
    fn default() -> Self {
        ViewConfig {
            width: 800,
            height: 600,
            scale_factor: 1.0,
        }
    }
}

impl ViewConfig {
    fn sanitized(self) -> ViewConfig {
        let scale = if self.scale_factor.is_finite() && self.scale_factor > 0.0 {
            self.scale_factor.clamp(0.25, 8.0)
        } else {
            1.0
        };
        ViewConfig {
            width: self.width.clamp(1, 16384),
            height: self.height.clamp(1, 16384),
            scale_factor: scale,
        }
    }

    fn style_viewport(&self) -> lode_css::Viewport {
        let size = self.css_size();
        lode_css::Viewport {
            width: size.width,
            height: size.height,
            device_pixel_ratio: self.scale_factor,
        }
    }

    fn css_size(&self) -> Size {
        Size {
            width: self.width as f32 / self.scale_factor,
            height: self.height as f32 / self.scale_factor,
        }
    }
}

/// Why a navigation is happening.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NavigationCause {
    /// [`View::load_url`] or [`View::load_html`] from the embedder.
    Embedder,
    BackForward,
    Reload,
    /// A click on a link in the document (see [`InputEvent::PointerUp`]).
    LinkClick,
}

#[derive(Clone, Debug)]
pub struct NavigationRequest {
    pub url: Url,
    pub cause: NavigationCause,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NavigationDecision {
    Allow,
    Deny,
}

/// Decisions the engine asks the embedder for. Implementations must not call
/// back into the [`View`]. Resource and permission decisions will be added
/// when subresource loading and permission-gated APIs exist.
pub trait EmbedderDelegate {
    fn navigation_request(&self, _request: &NavigationRequest) -> NavigationDecision {
        NavigationDecision::Allow
    }
}

/// A delegate that allows every navigation the engine configuration permits.
#[derive(Debug, Default)]
pub struct AllowAll;

impl EmbedderDelegate for AllowAll {}

/// Why a load failed.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LoadError {
    InvalidUrl(String),
    /// The scheme is not supported, e.g. `ftp`, `data`, or `http(s)` without a fetcher.
    UnsupportedScheme(String),
    /// `file:` URLs are disabled in [`EngineConfig`].
    FileAccessDisabled,
    /// The embedder's delegate denied the navigation.
    Denied,
    /// The document is larger than [`EngineConfig::max_document_bytes`].
    TooLarge {
        limit: u64,
    },
    /// An I/O failure. Non-regular `file:` targets (directories, devices,
    /// FIFOs) fail with the message `not a regular file` without being opened.
    Io(String),
    /// The navigation was cancelled: a newer navigation was requested (before this one ran or
    /// while it was loading), or [`View::stop`] was called.
    Aborted,
    /// URL policy refused the request (bad port, ...); the text says why.
    Blocked(String),
    /// A transport failure (DNS, connection, TLS, protocol), or the network queue was full.
    Network(String),
    /// The load did not finish within the total time limit (120 s).
    TimedOut,
    /// The response is not a document the engine renders (`mime` is the `Content-Type` essence).
    NotRenderable {
        mime: String,
    },
    /// More than 20 redirects (a loop, or a very long chain).
    TooManyRedirects,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::InvalidUrl(e) => write!(f, "invalid URL: {e}"),
            LoadError::UnsupportedScheme(s) => write!(f, "unsupported URL scheme: {s}"),
            LoadError::FileAccessDisabled => f.write_str("file: URLs are disabled"),
            LoadError::Denied => f.write_str("navigation denied by the embedder"),
            LoadError::TooLarge { limit } => write!(f, "document larger than {limit} bytes"),
            LoadError::Io(e) => write!(f, "I/O error: {e}"),
            LoadError::Aborted => f.write_str("cancelled"),
            LoadError::Blocked(why) => write!(f, "blocked: {why}"),
            LoadError::Network(e) => write!(f, "network error: {e}"),
            LoadError::TimedOut => f.write_str("timed out"),
            LoadError::NotRenderable { mime } => write!(f, "cannot render content of type {mime}"),
            LoadError::TooManyRedirects => f.write_str("too many redirects (limit 20)"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Identifies one navigation request (a `load_*`, `reload`, `go_back` or `go_forward` call). Ids
/// are unique within a view and increase in request order. Every navigation event carries the id
/// of the request that caused it, so an embedder can tell the events of a superseded or older
/// navigation from the current one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NavigationId(u64);

impl NavigationId {
    /// The numeric value, for logging.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// Things that happened in a view, in order. A successful load emits
/// `NavigationStarted`, `UrlChanged`, `TitleChanged` (only if the title
/// changed), `Diagnostics` (only if there were problems), `FrameInvalidated`
/// and `LoadFinished`, in that order; the navigation events carry the
/// [`NavigationId`] of the request. A later change of the title by a document
/// mutation emits `TitleChanged` too, and a rendering update that changed the
/// output emits `FrameInvalidated`.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewEvent {
    NavigationStarted {
        nav: NavigationId,
        url: Url,
    },
    UrlChanged {
        nav: NavigationId,
        url: Url,
    },
    TitleChanged {
        title: Option<String>,
    },
    LoadFinished {
        nav: NavigationId,
        url: Url,
    },
    LoadFailed {
        nav: NavigationId,
        url: String,
        error: LoadError,
    },
    /// The embedder's [`ResourcePolicy`] blocked a subresource of the page (an external
    /// stylesheet or a sheet it imports), once per URL and page. `nav` is the navigation that
    /// created the page. Sent after `TitleChanged` and before `Diagnostics`, or, for a sheet
    /// first requested by a later DOM change, when that change is rendered.
    ResourceBlocked {
        nav: NavigationId,
        url: Url,
        destination: Destination,
    },
    /// The rendered output changed; call [`View::render`].
    FrameInvalidated,
    /// The cursor under the pointer changed (never [`Cursor::Auto`]); see [`InputEvent`].
    CursorChanged {
        cursor: Cursor,
    },
    /// The link under the pointer changed: its URL (resolved against the document URL), or
    /// `None` when the pointer left the link. Only followable links are reported.
    HoveredLinkChanged {
        url: Option<Url>,
    },
    /// A click asked for a new view instead of navigating this one (Ctrl, Meta or middle click,
    /// or `target="_blank"`). The embedder decides what to do; nothing happens in this view.
    OpenInNewViewRequested {
        url: Url,
        disposition: OpenDisposition,
    },
    /// Non-fatal problems found while loading (HTML parse errors, CSS errors).
    Diagnostics {
        html_errors: usize,
        css_errors: usize,
    },
}

/// Input events. Pointer positions are CSS pixels relative to the top-left of the viewport (the
/// space of [`View::hit_test`]; the scroll offset is added by the view). See the `pointer`
/// module documentation for what they cause; keyboard input is described in the `keyboard` module.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum InputEvent {
    /// Scroll the page (the viewport) by this many CSS pixels (positive = down), whatever is
    /// under the pointer; scroll containers are not involved (see [`InputEvent::WheelAt`]).
    Wheel { delta_y: f32 },
    /// A wheel or touchpad scroll at the viewport point `(x, y)` (CSS px, like pointer events)
    /// by `delta_x` and `delta_y` CSS px (positive = right and down). Each axis scrolls the
    /// innermost scroll container under the point whose `overflow` lets the user scroll it
    /// (`auto` or `scroll`, not `hidden`) and that can still move in that direction, then its
    /// ancestors (scroll chaining), and finally the page, which scrolls vertically only. A
    /// point outside the viewport, or not finite, scrolls the page by `delta_y`; a non-finite
    /// delta is ignored. See the `scroll` module documentation.
    WheelAt {
        x: f32,
        y: f32,
        delta_x: f32,
        delta_y: f32,
    },
    /// The pointer moved: updates `:hover`, the cursor and the hovered link. A position outside
    /// the viewport, or not finite, counts as [`InputEvent::PointerLeave`].
    PointerMove { x: f32, y: f32 },
    /// The pointer left the view.
    PointerLeave,
    /// A button went down: starts a click and (primary) sets `:active`.
    PointerDown {
        x: f32,
        y: f32,
        button: PointerButton,
        modifiers: Modifiers,
    },
    /// A button went up: completes a click when it is over the link the press started on.
    PointerUp {
        x: f32,
        y: f32,
        button: PointerButton,
        modifiers: Modifiers,
    },
    /// A key went down (`pressed`) or up: scrolling keys, Tab focus navigation and Enter on a
    /// focused link; see the `keyboard` module documentation. Releases are ignored.
    Key {
        key: Key,
        modifiers: Modifiers,
        pressed: bool,
    },
}

/// A rendered frame: straight-alpha RGBA8, row-major, device pixels.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Frame({}x{})", self.width, self.height)
    }
}

impl Frame {
    /// Encodes the frame as PNG.
    pub fn to_png(&self) -> Vec<u8> {
        lode_paint::encode_png(&lode_paint::Image {
            width: self.width,
            height: self.height,
            rgba: self.rgba.clone(),
        })
    }
}

/// A loaded page: the full pipeline output.
struct Page {
    url: Url,
    /// The document base URL (see [`base_url`]): what relative links, images and sheets resolve
    /// against.
    base: Url,
    html: Rc<str>,
    /// The encoding the source was decoded with.
    encoding: Encoding,
    document: lode_dom::Document,
    /// The document's `<style>` and `<link>` sheets (and their imports) in cascade order, kept to recompute styles when the viewport changes
    /// (viewport units depend on its size).
    author: Vec<lode_css::Stylesheet>,
    styles: lode_css::StyledDocument,
    layout: lode_layout::LayoutTree,
    /// The decoded images of the page's `<img>` elements (see [`images`]).
    images: images::PageImages,
    /// The page's web fonts and the font context they live in (see [`fonts`]); every layout
    /// and paint of the page uses `fonts.ctx`.
    fonts: fonts::PageFonts,
    /// Fetched external stylesheets by URL, kept so that rebuilding `author` does not fetch
    /// again (see [`stylesheets`]).
    sheet_cache: stylesheets::SheetCache,
    sheet_stats: StylesheetStats,
    /// The first paint waits for the sheets that were pending at the build until this time (see
    /// [`View::pump`]); `None` once released or if nothing was pending.
    render_block: Option<Instant>,
    /// The navigation that created the page, for `ResourceBlocked` events of later rebuilds.
    nav: Option<NavigationId>,
    /// Sheets the resource policy blocked while the page was built, reported by the commit.
    blocked_at_build: Vec<Url>,
    /// Shaped text kept across relayouts of this document (a resize); dropped with the page, so
    /// a rebuild starts empty.
    layout_cache: lode_layout::LayoutCache,
    display_list: lode_paint::DisplayList,
    /// Spatial index of `display_list`, rebuilt with it.
    display_index: lode_paint::DisplayIndex,
    /// Hit targets in paint order, rebuilt with `display_list`.
    hit_map: lode_paint::HitMap,
    /// The layout has `position: sticky` boxes: `layout` holds them in flow and the display
    /// list, index and hit map are rebuilt from [`lode_layout::apply_sticky`] when the scroll
    /// position changes, so painting and hit testing see the same geometry.
    has_sticky: bool,
    /// The scroll containers of `layout` by element, see [`scroll`].
    scrollers: std::collections::HashMap<lode_dom::NodeId, lode_layout::ScrollContainer>,
    /// The scroll offset of each scrolled container (never zero, never past its maximum), kept
    /// across restyles and relayouts and dropped with the page on navigation.
    offsets: std::collections::HashMap<lode_dom::NodeId, (f32, f32)>,
    /// An author sheet has a rule that mentions `:hover` or `:active`: only then is the pointer's
    /// position stored in the document (and restyles the page).
    pointer_rules: bool,
    /// Changes since the last rendering update, from the document's mutation log.
    dirty: DirtySet,
    /// The title last reported (or loaded), to emit `TitleChanged` when a mutation changes it.
    title: Option<String>,
    /// The document's origin: that of its URL, but opaque for HTML given to
    /// [`View::load_html`] and for error pages (see [`View::document_origin`]).
    origin: Origin,
}

impl Page {
    /// Rebuilds the display list, its index and the hit map for the viewport scrolled to
    /// `scroll_y`.
    fn rebuild_paint(&mut self, scroll_y: f32) {
        // Scrolled containers first (their content moves), then the sticky boxes, whose
        // scrollports are the (stationary) padding boxes.
        let scrolled = (!self.offsets.is_empty())
            .then(|| lode_layout::apply_scroll(&self.layout, &self.offsets));
        let tree = scrolled.as_ref().unwrap_or(&self.layout);
        (self.display_list, self.hit_map) = if self.has_sticky {
            let at = lode_layout::Point {
                x: 0.0,
                y: scroll_y,
            };
            lode_paint::build_display_list_with_images(
                &lode_layout::apply_sticky(tree, at),
                &self.images.backgrounds,
            )
        } else {
            lode_paint::build_display_list_with_images(tree, &self.images.backgrounds)
        };
        self.display_index = lode_paint::DisplayIndex::build(&self.display_list);
    }
}

/// An opaque handle to a DOM element of the current document, as returned by
/// [`View::hit_test`]. It is only meaningful for the document it came from: loading another
/// document invalidates it (compare handles only within one load).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct NodeHandle(u32);

impl NodeHandle {
    /// Position of the element in the document's node arena (document order of creation).
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl NodeHandle {
    fn of(id: lode_dom::NodeId) -> NodeHandle {
        NodeHandle(id.index() as u32)
    }
}

/// Edits the document of a view, see [`View::mutate`]. Every successful change is recorded in
/// the document's mutation log and applied by the next rendering update.
///
/// Handles are not generation-checked yet: a handle that is out of range for the document, or
/// belongs to a node of another document at the same index, is the caller's responsibility, but
/// no method panics on one. Methods taking a handle fail (`false`, `None`, empty) when it does
/// not name a node.
pub struct DomEditor<'a> {
    doc: &'a mut lode_dom::Document,
}

impl fmt::Debug for DomEditor<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DomEditor").finish_non_exhaustive()
    }
}

impl DomEditor<'_> {
    fn id(&self, h: NodeHandle) -> Option<lode_dom::NodeId> {
        self.doc.id_at(h.index())
    }

    /// The first element with this `id` attribute in tree order.
    pub fn element_by_id(&self, id: &str) -> Option<NodeHandle> {
        let root = self.doc.root();
        self.doc
            .descendants(root)
            .find(|&n| self.doc.element(n).and_then(|e| e.id()) == Some(id))
            .map(NodeHandle::of)
    }

    /// Every element named `tag` (ASCII case-insensitive) in tree order.
    pub fn elements_by_tag(&self, tag: &str) -> Vec<NodeHandle> {
        let root = self.doc.root();
        self.doc
            .elements_by_tag_name(root, tag)
            .map(NodeHandle::of)
            .collect()
    }

    /// The children of `node` in order (empty for a bad handle).
    pub fn children(&self, node: NodeHandle) -> Vec<NodeHandle> {
        match self.id(node) {
            Some(n) => self.doc.children(n).map(NodeHandle::of).collect(),
            None => Vec::new(),
        }
    }

    /// The concatenated text of `node`'s descendants (empty for a bad handle).
    pub fn text_content(&self, node: NodeHandle) -> String {
        self.id(node)
            .map(|n| self.doc.text_content(n))
            .unwrap_or_default()
    }

    /// A new, detached HTML element.
    pub fn create_element(&mut self, tag: &str) -> NodeHandle {
        NodeHandle::of(self.doc.create_element(tag, Vec::new()))
    }

    /// A new, detached text node.
    pub fn create_text(&mut self, text: &str) -> NodeHandle {
        NodeHandle::of(self.doc.create_text(text))
    }

    /// Sets an attribute (name lower-cased). False if `node` is not an element.
    pub fn set_attribute(&mut self, node: NodeHandle, name: &str, value: &str) -> bool {
        self.id(node)
            .is_some_and(|n| self.doc.set_attribute(n, name, value))
    }

    /// Removes an attribute. False if there was none or `node` is not an element.
    pub fn remove_attribute(&mut self, node: NodeHandle, name: &str) -> bool {
        self.id(node)
            .is_some_and(|n| self.doc.remove_attribute(n, name))
    }

    /// Replaces the data of a text or comment node. False for any other node.
    pub fn set_text(&mut self, node: NodeHandle, text: &str) -> bool {
        self.id(node).is_some_and(|n| self.doc.set_text(n, text))
    }

    /// Appends `child` to `parent` (moving it if it is attached). False if a handle is bad, the
    /// child is the document node or the move would make a node its own ancestor.
    pub fn append_child(&mut self, parent: NodeHandle, child: NodeHandle) -> bool {
        self.insert_before(parent, child, None)
    }

    /// Inserts `child` before `reference` (at the end for `None`). False under the conditions of
    /// [`DomEditor::append_child`], or when `reference` is not a child of `parent`.
    pub fn insert_before(
        &mut self,
        parent: NodeHandle,
        child: NodeHandle,
        reference: Option<NodeHandle>,
    ) -> bool {
        let (Some(p), Some(c)) = (self.id(parent), self.id(child)) else {
            return false;
        };
        let r = match reference {
            Some(h) => match self.id(h) {
                Some(r) => Some(r),
                None => return false,
            },
            None => None,
        };
        self.doc.insert_before(p, c, r).is_ok()
    }

    /// Removes `node` from its parent (it stays valid and can be inserted again).
    pub fn detach(&mut self, node: NodeHandle) {
        if let Some(n) = self.id(node) {
            self.doc.detach(n);
        }
    }
}

/// The element found by [`View::hit_test`].
#[derive(Clone, Debug, PartialEq)]
pub struct HitTestResult {
    /// The topmost element under the point.
    pub node: NodeHandle,
    /// Its lower-case tag name, e.g. `"div"`.
    pub tag: String,
    /// Its `id` attribute, if any.
    pub id: Option<String>,
    /// The point relative to the top-left of the box area that was hit, in CSS px: the border box
    /// of a block-level box, the fragment of an inline element, or the slice of its line for a
    /// text hit. Inside a transformed element this is in the element's own untransformed
    /// coordinates (the point is mapped through the inverse transform). `(0, 0)` for the
    /// root-element fallback (no box was hit).
    pub x: f32,
    pub y: f32,
    /// The point is over text (`node` is then the text's parent element).
    pub text: bool,
    /// The nearest `<a href>` ancestor-or-self of `node`, resolved against the document URL, if
    /// it is a link the engine follows (`http`, `https`, `file`; see [`InputEvent`]).
    pub link: Option<Url>,
}

/// Where a history entry's content comes from.
#[derive(Clone, Debug)]
enum Source {
    Url,
    /// HTML supplied by the embedder (kept so back/forward/reload work).
    Html(Rc<str>),
}

#[derive(Clone, Debug)]
struct HistoryEntry {
    url: Url,
    source: Source,
    /// The document this entry shows: entries that only differ in their fragment share it, and
    /// traversing between them does not rebuild the page (see the `fragment` module).
    doc: u64,
    /// The scroll position when the entry was left, restored by back and forward.
    scroll: f32,
}

impl HistoryEntry {
    /// A not yet committed entry; `record_history` assigns its document.
    fn new(url: Url, source: Source) -> HistoryEntry {
        HistoryEntry {
            url,
            source,
            doc: 0,
            scroll: 0.0,
        }
    }
}

/// When a queued navigation runs, see [`View::set_load_mode`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum LoadMode {
    /// `load_url`, `load_html`, `reload`, `go_back` and `go_forward` run the navigation before they
    /// return (as if `pump()` had been called right after), so the events, the title and the
    /// frame are there at once. The default: this is how loading worked before `pump()`
    /// existed, and what a test host or a simple tool wants.
    #[default]
    Immediate,
    /// A navigation only runs inside [`View::pump`]. Navigations requested before the next
    /// pump supersede each other: only the last one runs, the others end with
    /// `LoadFailed { error: LoadError::Aborted }`. This is the contract for an embedder with an
    /// event loop, and the only mode that will exist once loading is asynchronous.
    Deferred,
}

/// What [`View::pump`] reports.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PumpStatus {
    /// When the engine wants to be pumped again even if nothing else happens (a timer), or
    /// `None`. Today only the end of the first-paint wait for pending stylesheets (see
    /// [`View::pump`]); there are no other timers until phase 7.
    pub next_wakeup: Option<Instant>,
    /// A frame is wanted: the output changed since the last [`View::render`].
    pub wants_frame: bool,
}

/// Called when the engine has work for [`View::pump`] (a navigation was queued in
/// [`LoadMode::Deferred`], or the document was mutated). It may be called from inside any `View`
/// method that queues work, with the view borrowed, so it must only schedule a pump (post a
/// task, signal an event loop) and must not call back into the view. Calls are coalesced: after
/// one call there is no other until the next `pump()`.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// How often the rendering pipeline ran for a view, for tests and tools: proof that several
/// changes were coalesced into one update, and that a no-op update did nothing. They only
/// count work the view itself did for a document (a load, a resize, a rendering update).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct DebugCounters {
    /// Full cascades (style computation over the whole document).
    pub restyles: u64,
    /// Layout runs (after a restyle, or alone when only text changed).
    pub relayouts: u64,
    /// Display list builds.
    pub display_list_builds: u64,
}

/// A navigation request waiting for [`View::pump`] (or, in [`LoadMode::Immediate`], for the end of
/// the request call).
struct PendingNavigation {
    id: NavigationId,
    cause: NavigationCause,
    target: NavTarget,
}

/// A navigation committed by `pump()` when its worker result arrives.
struct InFlight {
    id: NavigationId,
    cause: NavigationCause,
    target: NavTarget,
    cancel: CancelToken,
}

/// What `load_entry` did.
enum LoadOutcome {
    /// A page was committed; this is its URL (the final URL after redirects), which becomes the
    /// history entry's URL.
    Committed(Url),
    /// The load failed; the caller reports it ([`View::fail_navigation`]).
    Failed(LoadError),
    /// The document is being fetched on a worker.
    InFlight(CancelToken),
}

enum NavTarget {
    /// A new history entry.
    Push(HistoryEntry),
    /// An existing entry (back, forward, reload).
    Traverse { index: usize, entry: HistoryEntry },
    /// The request itself was invalid (`load_url` with an unparsable string).
    Invalid { url: String, error: LoadError },
}

impl NavTarget {
    fn url(&self) -> String {
        match self {
            NavTarget::Push(e) | NavTarget::Traverse { entry: e, .. } => e.url.to_string(),
            NavTarget::Invalid { url, .. } => url.clone(),
        }
    }
}

impl PendingNavigation {
    fn url(&self) -> String {
        self.target.url()
    }
}

/// One browsing context: a document, its session history and its viewport.
pub struct View {
    engine_config: EngineConfig,
    fonts: Arc<FontContext>,
    delegate: Box<dyn EmbedderDelegate>,
    viewport: ViewConfig,
    history: Vec<HistoryEntry>,
    history_index: Option<usize>,
    /// Source of `HistoryEntry::doc` numbers.
    next_document: u64,
    page: Option<Page>,
    scroll_y: f32,
    events: VecDeque<ViewEvent>,
    load_mode: LoadMode,
    /// Navigations requested and not run yet, oldest first.
    pending: Vec<PendingNavigation>,
    next_navigation: u64,
    /// Fetcher, resource policy, worker pool handle, result channel and the shared waker.
    net: NetState,
    /// The navigation whose document is being fetched on a worker (at most one per view).
    inflight: Option<InFlight>,
    /// The output changed since the last `render()`.
    frame_wanted: bool,
    /// `LoadFinished` of the committed page, held back while its `http(s)` images are pending
    /// (see [`View::pending_subresources`]).
    load_finished_waiting: Option<(NavigationId, Url)>,
    counters: DebugCounters,
    /// Hover, press, cursor and hovered link (see the `pointer` module).
    pointer: pointer::PointerState,
    /// Keeps the view `!Send` on purpose (single-threaded embedding model).
    _not_send: PhantomData<Rc<()>>,
}

impl Drop for View {
    /// Cancels the navigation being fetched. Workers hold no reference to the view; a worker
    /// stuck in a transport read finishes (or times out) by itself and its result is discarded.
    fn drop(&mut self) {
        if let Some(f) = self.inflight.take() {
            f.cancel.cancel();
        }
    }
}

impl fmt::Debug for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("View")
            .field("viewport", &self.viewport)
            .field("url", &self.url().map(Url::as_str))
            .field("history_len", &self.history.len())
            .finish_non_exhaustive()
    }
}

impl View {
    /// Navigates to `url`. Supported: `about:blank`, and `file:` when enabled. Returns the
    /// request's id; see [`LoadMode`] for when the navigation runs. An unparsable `url` is
    /// reported as `LoadFailed` with [`LoadError::InvalidUrl`] when the request runs.
    pub fn load_url(&mut self, url: &str) -> NavigationId {
        let target = match Url::parse(url) {
            Ok(u) => NavTarget::Push(HistoryEntry::new(u, Source::Url)),
            Err(e) => NavTarget::Invalid {
                url: url.to_string(),
                error: LoadError::InvalidUrl(e.to_string()),
            },
        };
        self.request(NavigationCause::Embedder, target)
    }

    /// Loads `html` as a document whose URL is `base_url`. Returns the request's id; see
    /// [`LoadMode`].
    pub fn load_html(&mut self, html: &str, base_url: Url) -> NavigationId {
        let entry = HistoryEntry::new(base_url, Source::Html(Rc::from(html)));
        self.request(NavigationCause::Embedder, NavTarget::Push(entry))
    }

    pub fn can_go_back(&self) -> bool {
        self.history_index.is_some_and(|i| i > 0)
    }

    pub fn can_go_forward(&self) -> bool {
        self.history_index
            .is_some_and(|i| i + 1 < self.history.len())
    }

    /// Goes back one entry; `None` if there is none. The entry's page is fetched and rebuilt
    /// again (no cache), unless it only differs from the current one in its fragment (then
    /// nothing is rebuilt and only the scroll changes); the scroll position the entry had when it
    /// was left is restored. The target is chosen when this is called, from the entries committed
    /// so far.
    pub fn go_back(&mut self) -> Option<NavigationId> {
        let i = self.history_index.filter(|&i| i > 0)?;
        Some(self.request_traverse(i - 1, NavigationCause::BackForward))
    }

    /// Goes forward one entry; `None` if there is none. Like [`View::go_back`] it restores the
    /// entry's scroll position.
    pub fn go_forward(&mut self) -> Option<NavigationId> {
        let i = self.history_index.filter(|&i| i + 1 < self.history.len())?;
        Some(self.request_traverse(i + 1, NavigationCause::BackForward))
    }

    /// Reloads the current entry (`None` without one); the page is rebuilt and the scroll position
    /// is the top, or the URL's fragment target (not the position before the reload).
    pub fn reload(&mut self) -> Option<NavigationId> {
        let i = self.history_index?;
        Some(self.request_traverse(i, NavigationCause::Reload))
    }

    /// Stops loading: cancels the navigation being fetched (its cancel token is set, so the
    /// worker stops at its next check) and drops the queued ones. Each ends with `LoadFailed {
    /// error: LoadError::Aborted }` once; the current page, the history and the scroll position
    /// do not change, and a result that arrives late is dropped. Nothing happens when no
    /// navigation is waiting. (Subresources do not exist yet.)
    pub fn stop(&mut self) {
        self.abort_inflight();
        let mut released = false;
        // The document's pending images are given up and stay broken; the load counts as
        // finished (`LoadFinished` is queued if it was waiting for them).
        if let Some(page) = &mut self.page {
            page.images.cancel_pending();
            page.fonts.cancel_pending();
            // Pending stylesheets are given up too: they count as failed and the page paints
            // with the sheets that arrived.
            if page.sheet_cache.cancel_pending() {
                page.dirty.sheets_changed();
                released = true;
            }
            released |= page.render_block.take().is_some();
        }
        if released {
            self.invalidate_frame();
        }
        self.release_load_finished();
        for stale in std::mem::take(&mut self.pending) {
            self.events.push_back(ViewEvent::LoadFailed {
                nav: stale.id,
                url: stale.url(),
                error: LoadError::Aborted,
            });
        }
    }

    /// Sets when queued navigations run (default [`LoadMode::Immediate`]).
    pub fn set_load_mode(&mut self, mode: LoadMode) {
        self.load_mode = mode;
    }

    pub fn load_mode(&self) -> LoadMode {
        self.load_mode
    }

    /// Sets the waker (see [`Waker`]). Replaces a previous one. It is also called, from a worker
    /// thread, when the result of a network load is ready for `pump()`.
    pub fn set_waker(&mut self, waker: Waker) {
        self.net.set_waker(waker);
    }

    /// One turn of the engine, never blocking: runs the queued navigation (only the newest;
    /// older ones are dropped with `LoadFailed { error: LoadError::Aborted }` first), then the
    /// one coalesced rendering update for all document mutations since the last turn
    /// (restyle and relayout at most once, nothing at all if nothing changed). `now` is the
    /// embedder's clock reading (the same clock as `Instant::now()`): it ends the first-paint wait
    /// for external stylesheets (see below). Events are queued for [`View::drain_events`].
    ///
    /// Stylesheets (`LoadMode::Deferred`): results of `http(s)` `<link rel=stylesheet>` fetches
    /// that arrived are applied (the page is restyled and laid out again, and `FrameInvalidated`
    /// queued). A page whose build left sheets pending is not painted until they have arrived,
    /// or 2 s (`stylesheets::BLOCKING_TIMEOUT`) from the start of the build has passed: until
    /// then [`View::render`] returns a blank (white) frame, no `FrameInvalidated` is queued and
    /// `next_wakeup` is that deadline. Sheets that arrive after the deadline restyle the page
    /// then.
    pub fn pump(&mut self, now: Instant) -> PumpStatus {
        self.net.hub.rearm();
        self.apply_net_results();
        self.apply_image_results();
        self.apply_sheet_results();
        self.apply_font_results();
        self.run_pending_navigations();
        self.flush_rendering(true);
        // The first paint of a page waits for its pending sheets, but not past the deadline.
        let mut next_wakeup = None;
        if let Some(page) = &mut self.page
            && let Some(deadline) = page.render_block
        {
            if page.sheet_cache.pending() == 0 || now >= deadline {
                page.render_block = None;
                self.invalidate_frame();
            } else {
                next_wakeup = Some(deadline);
            }
        }
        // `LoadFinished` follows the rendering update of the last arrival.
        if self.pending_subresources() == 0 {
            self.release_load_finished();
        }
        PumpStatus {
            next_wakeup,
            wants_frame: self.frame_wanted,
        }
    }

    /// How often the pipeline ran so far, see [`DebugCounters`].
    pub fn debug_counters(&self) -> DebugCounters {
        self.counters
    }

    /// Edits the current document with `f` (`None` if there is no document). The changes are
    /// recorded in the document's mutation log, the view is marked dirty and the waker is
    /// called; nothing is restyled or laid out until the next `pump()` or `render()`, which
    /// apply all edits made in between in one rendering update.
    ///
    /// This is the embedder-and-test interface for what scripts will do in phase 7. The
    /// [`NodeHandle`]s the editor takes are not checked against the document's generation yet
    /// (`docs/design/INVALIDATION_AND_NODE_IDS.md`, step 4): a handle from before a navigation
    /// is the caller's responsibility, and the editor only guarantees that a bad one never
    /// panics (the call fails, or acts on whatever node has that index).
    pub fn mutate<R>(&mut self, f: impl FnOnce(&mut DomEditor<'_>) -> R) -> Option<R> {
        let page = self.page.as_mut()?;
        let r = f(&mut DomEditor {
            doc: &mut page.document,
        });
        if page.document.has_pending_mutations() {
            self.wake();
        }
        Some(r)
    }

    /// Changes the viewport (device pixels and scale factor) and re-lays out.
    pub fn resize(&mut self, config: ViewConfig) {
        let config = config.sanitized();
        if config == self.viewport {
            return;
        }
        // Edits that are still waiting apply at the old size first, so the pass below starts
        // from a document whose sheets, styles and dirty bits are current.
        self.flush_rendering(false);
        self.viewport = config;
        if let Some(page) = &mut self.page {
            // Viewport units resolve against the new size, so styles are recomputed first.
            let mut sheets: Vec<&lode_css::Stylesheet> = vec![lode_css::user_agent_stylesheet()];
            sheets.extend(page.author.iter());
            (page.styles, page.layout, _, _) = style_and_layout(
                &page.document,
                &sheets,
                &page.fonts.ctx,
                self.viewport.style_viewport(),
                self.viewport.css_size(),
                None,
                (&page.layout_cache, &page.images.by_node),
            );
            // A `@media`-gated `@font-face` may apply at the new size.
            if page.fonts.update(
                &sheets,
                self.viewport.style_viewport(),
                &page.styles.used_font_families(),
            ) {
                page.layout_cache = lode_layout::LayoutCache::new();
                (page.styles, page.layout, _, _) = style_and_layout(
                    &page.document,
                    &sheets,
                    &page.fonts.ctx,
                    self.viewport.style_viewport(),
                    self.viewport.css_size(),
                    None,
                    (&page.layout_cache, &page.images.by_node),
                );
            }
            page.refresh_scroll();
            self.counters.restyles += 1;
            self.counters.relayouts += 1;
        }
        self.clamp_scroll();
        let scroll_y = self.scroll_y;
        if let Some(page) = &mut self.page {
            page.rebuild_paint(scroll_y);
            self.counters.display_list_builds += 1;
        }
        self.invalidate_frame();
    }

    pub fn send_input(&mut self, event: InputEvent) {
        match event {
            InputEvent::Wheel { delta_y } => self.scroll_page_by(delta_y),
            InputEvent::WheelAt {
                x,
                y,
                delta_x,
                delta_y,
            } => self.wheel_at(x, y, delta_x, delta_y),
            InputEvent::Key {
                key,
                modifiers,
                pressed,
            } => self.key_input(key, modifiers, pressed),
            other => self.pointer_input(other),
        }
    }

    /// Scrolls the page by `delta_y` (ignored unless finite), clamped to the document.
    pub(crate) fn scroll_page_by(&mut self, delta_y: f32) {
        if !delta_y.is_finite() {
            return;
        }
        let before = self.scroll_y;
        self.scroll_y += delta_y;
        self.clamp_scroll();
        if self.scroll_y != before {
            let scroll_y = self.scroll_y;
            if let Some(page) = self.page.as_mut().filter(|p| p.has_sticky) {
                page.rebuild_paint(scroll_y);
                self.counters.display_list_builds += 1;
            }
            self.invalidate_frame();
        }
    }

    /// Current vertical scroll offset in CSS pixels.
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    /// The topmost element under the viewport point `(x, y)` (CSS px, origin at the top-left of
    /// the viewport, the same unit as [`View::scroll_y`]); `None` when no document is loaded, the
    /// point is outside the viewport or not finite.
    ///
    /// The document point is `(x, y + scroll_y)`. Topmost means last painted, so the display
    /// list's order decides (z-index, positioned boxes, later siblings, inline-blocks); a point
    /// outside an `overflow` clip does not hit the clipped content, and a point in a rounded
    /// corner that `border-radius` cuts off does not hit the box (descendants are still clipped
    /// to the padding-box rectangle only, as when painting). `visibility: hidden` boxes and text
    /// are skipped but their visible descendants are hit. Text resolves to its parent element,
    /// and an inline element is hit through the text and the background or border fragments it
    /// has on its lines. A point that hits nothing (the canvas, or margins around the root box)
    /// returns the root element (`<html>`).
    ///
    /// `pointer-events: none` removes an element's own boxes and fragments from the targets (the
    /// point falls through to what is painted below; a descendant with `pointer-events: auto`
    /// is still hit). Not supported: hits on box shadows, outlines and list markers (not
    /// targets), elements with `opacity: 0` and their subtrees (not painted, so not hit;
    /// browsers still hit them). No event is dispatched; see [`InputEvent`] for pointer input.
    ///
    /// Transforms: a transformed element and its descendants are hit where they are painted (2D
    /// transforms, nested ones included; a clip outside the element applies in the outer space,
    /// a clip inside it in the element's own space). A box whose transform is not invertible
    /// paints nothing and is not hit.
    pub fn hit_test(&self, x: f32, y: f32) -> Option<HitTestResult> {
        let (node, local, text) = self.locate(x, y)?;
        let page = self.page.as_ref()?;
        let el = page.document.element(node)?;
        Some(HitTestResult {
            link: page.link_of(node).map(|(_, url)| url),
            text,
            node: NodeHandle(node.index() as u32),
            tag: el.name.clone(),
            id: el.id().map(str::to_owned),
            x: local.0,
            y: local.1,
        })
    }

    /// The element under the viewport point and the point in its box; the flag says the point
    /// is over text (the element is then the text's parent).
    fn locate(&self, x: f32, y: f32) -> Option<(lode_dom::NodeId, (f32, f32), bool)> {
        let page = self.page.as_ref()?;
        let size = self.viewport.css_size();
        if !(x.is_finite() && y.is_finite())
            || x < 0.0
            || y < 0.0
            || x >= size.width
            || y >= size.height
        {
            return None;
        }
        let (dx, dy) = (x, y + self.scroll_y);
        let doc = &page.document;
        let (mut node, mut local) = match page.hit_map.hit(dx, dy) {
            Some(r) => (Some(r.node), (r.point.x - r.rect.x, r.point.y - r.rect.y)),
            None => (None, (0.0, 0.0)),
        };
        // A text node hits as its parent element.
        let mut text = false;
        while let Some(n) = node {
            if doc.element(n).is_some() {
                break;
            }
            text = true;
            node = doc.node(n).parent();
        }
        let node = match node {
            Some(n) => n,
            None => {
                local = (0.0, 0.0);
                doc.document_element()?
            }
        };
        Some((node, local, text))
    }

    /// Height of the laid-out document in CSS pixels (0 with no document).
    pub fn document_height(&self) -> f32 {
        self.page.as_ref().map_or(0.0, |p| p.layout.document_height)
    }

    pub fn url(&self) -> Option<&Url> {
        self.page.as_ref().map(|p| &p.url)
    }

    pub fn title(&self) -> Option<String> {
        self.page.as_ref().and_then(|p| p.document.title())
    }

    /// The encoding the current document was decoded with. `file:` documents are sniffed (BOM,
    /// then `<meta>` prescan of the first 1024 bytes, default UTF-8; see
    /// [`lode_html::encoding`] for the supported encodings and limits); documents loaded from a
    /// string (`load_html`, `about:blank`) are already text and report UTF-8.
    pub fn document_encoding(&self) -> Option<Encoding> {
        self.page.as_ref().map(|p| p.encoding)
    }

    pub fn viewport(&self) -> ViewConfig {
        self.viewport
    }

    /// Takes all pending events.
    pub fn drain_events(&mut self) -> Vec<ViewEvent> {
        self.events.drain(..).collect()
    }

    /// Renders the visible part of the document (or a white frame when no
    /// document is loaded). Applies pending document edits first (the same rendering update
    /// as [`View::pump`], without its event), so the frame shows the latest state even when
    /// the embedder did not pump; it does not run queued navigations.
    pub fn render(&mut self) -> Frame {
        self.flush_rendering(false);
        self.frame_wanted = false;
        let (w, h, scale) = (
            self.viewport.width,
            self.viewport.height,
            self.viewport.scale_factor,
        );
        let image = match &self.page {
            Some(page) if page.render_block.is_none() => lode_paint::rasterize_viewport_indexed(
                &page.display_list,
                &page.display_index,
                &page.fonts.ctx,
                w,
                h,
                scale,
                lode_layout::Point {
                    x: 0.0,
                    y: self.scroll_y,
                },
            ),
            // No document, or its first paint is waiting for stylesheets: a blank page.
            _ => {
                let list = lode_paint::DisplayList {
                    background: lode_css::Color::WHITE,
                    items: Vec::new(),
                };
                lode_paint::rasterize(&list, &self.fonts, w, h, scale)
            }
        };
        Frame {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        }
    }

    /// What loading the current page's `<img>` images did (all zero without a page): how many
    /// elements, distinct URLs, successful decodes and failures, and the decoded bytes held. A
    /// URL used by several `<img>` elements counts once.
    pub fn image_stats(&self) -> ImageStats {
        self.page
            .as_ref()
            .map(|p| p.images.stats)
            .unwrap_or_default()
    }

    /// How many `http(s)` image and stylesheet URLs of the current page are still being fetched
    /// or wait for a free fetch slot (0 without a page). Those images are broken, and those
    /// sheets not applied, until `pump()` applies them. `LoadFinished` is queued once this
    /// reaches 0, so an embedder or test that pumps until it is 0 knows the subresources have
    /// settled (arrived, failed or were blocked).
    pub fn pending_subresources(&self) -> usize {
        self.page
            .as_ref()
            .map_or(0, |p| p.images.pending() + p.sheet_cache.pending() + p.fonts.pending())
    }

    /// What loading the current page's `@font-face` fonts did (all zero without a page): rules
    /// declared, faces loaded, failed and still pending, and the encoded bytes read. Pending
    /// fonts count in [`View::pending_subresources`] too.
    pub fn font_stats(&self) -> FontStats {
        self.page
            .as_ref()
            .map(|p| p.fonts.stats)
            .unwrap_or_default()
    }

    /// What loading the current page's external stylesheets (`<link rel=stylesheet>` and
    /// `@import`) did (all zero without a page).
    pub fn stylesheet_stats(&self) -> StylesheetStats {
        self.page
            .as_ref()
            .map(|p| p.sheet_stats)
            .unwrap_or_default()
    }

    /// The source of the current document, if any (for view-source style tooling).
    pub fn html_source(&self) -> Option<&str> {
        self.page.as_ref().map(|p| &*p.html)
    }

    // ---- internals ----

    fn clamp_scroll(&mut self) {
        let max = (self.document_height() - self.viewport.css_size().height).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max);
    }

    fn invalidate_frame(&mut self) {
        // The first paint waits for the stylesheets pending at the build: nothing to show yet.
        if self.page.as_ref().is_some_and(|p| p.render_block.is_some()) {
            return;
        }
        self.frame_wanted = true;
        self.events.push_back(ViewEvent::FrameInvalidated);
    }

    /// Calls the waker unless it was called since the last `pump()`.
    fn wake(&self) {
        self.net.hub.wake();
    }

    /// Cancels the navigation being fetched, if any, and reports `Aborted` for it once.
    fn abort_inflight(&mut self) {
        if let Some(f) = self.inflight.take() {
            f.cancel.cancel();
            self.events.push_back(ViewEvent::LoadFailed {
                nav: f.id,
                url: f.target.url(),
                error: LoadError::Aborted,
            });
        }
    }

    /// Applies the results workers queued: the one for the in-flight navigation commits (or
    /// fails) it; any other is for a cancelled navigation, which was already reported, and is
    /// dropped.
    fn apply_net_results(&mut self) {
        while let Some(result) = self.net.try_recv() {
            if self.inflight.as_ref().is_none_or(|f| f.id != result.nav) {
                continue;
            }
            let Some(InFlight {
                id, cause, target, ..
            }) = self.inflight.take()
            else {
                continue;
            };
            let outcome = match &target {
                NavTarget::Push(e) | NavTarget::Traverse { entry: e, .. } => {
                    self.finish_fetched(id, &e.url.clone(), cause, result.outcome)
                }
                NavTarget::Invalid { .. } => continue,
            };
            match outcome {
                LoadOutcome::Committed(url) => self.record_history(target, Some(url), Some(cause)),
                LoadOutcome::Failed(error) => self.fail_navigation(id, target, error),
                LoadOutcome::InFlight(_) => {}
            }
        }
    }

    /// Applies the image results workers queued: a new image lays the page out again (the next
    /// `flush_rendering` does it and invalidates the frame); results of an earlier page are
    /// ignored. Queues `ResourceBlocked` for blocked images and the held `LoadFinished` once
    /// nothing is pending.
    fn apply_image_results(&mut self) {
        let mut arrived = false;
        while let Some(result) = self.net.try_recv_image() {
            if let Some(page) = &mut self.page {
                arrived |= page.images.apply(result);
            }
        }
        if arrived && let Some(page) = &mut self.page {
            page.dirty.relayout(&page.document);
        }
        self.queue_blocked_images();
    }

    /// Applies the stylesheet results workers queued: an arrived (or failed) sheet makes the
    /// next `flush_rendering` collect the author sheets again, which puts it at its document
    /// position. Results of an earlier page are ignored.
    fn apply_sheet_results(&mut self) {
        while let Some(result) = self.net.try_recv_sheet() {
            if let Some(page) = &mut self.page
                && page.sheet_cache.apply(result)
            {
                page.dirty.sheets_changed();
            }
        }
    }

    /// Applies the font results workers queued: a face that arrived is registered, and the page
    /// is laid out again with it (shaped text is dropped; the next `flush_rendering` lays out
    /// and invalidates the frame). Results of an earlier page are ignored. Releases the held
    /// `LoadFinished` once nothing is pending.
    fn apply_font_results(&mut self) {
        let mut arrived = false;
        while let Some(result) = self.net.try_recv_font() {
            if let Some(page) = &mut self.page {
                arrived |= page.fonts.apply(result);
            }
        }
        if arrived && let Some(page) = &mut self.page {
            page.layout_cache = lode_layout::LayoutCache::new();
            page.dirty.relayout(&page.document);
        }
        self.queue_blocked_images();
        if self.pending_subresources() == 0 {
            self.release_load_finished();
        }
    }

    /// Queues `LoadFinished` if it was held back for images.
    fn release_load_finished(&mut self) {
        if let Some((nav, url)) = self.load_finished_waiting.take() {
            self.events.push_back(ViewEvent::LoadFinished { nav, url });
        }
    }

    /// Queues `ResourceBlocked` for each image the resource policy blocked since the last call.
    fn queue_blocked_images(&mut self) {
        let Some(page) = &mut self.page else {
            return;
        };
        let (nav, blocked) = (page.nav, page.images.take_blocked());
        let blocked_fonts = page.fonts.take_blocked();
        let Some(nav) = nav else {
            return;
        };
        for url in blocked {
            self.events.push_back(ViewEvent::ResourceBlocked {
                nav,
                url,
                destination: Destination::Image,
            });
        }
        for url in blocked_fonts {
            self.events.push_back(ViewEvent::ResourceBlocked {
                nav,
                url,
                destination: Destination::Font,
            });
        }
    }

    /// Queues `LoadFailed`; always returns false (not committed).
    fn fail_load(&mut self, nav: NavigationId, url: String, error: LoadError) -> bool {
        self.events
            .push_back(ViewEvent::LoadFailed { nav, url, error });
        false
    }

    /// Adds the committed navigation to the session history. `final_url` is the URL the page was
    /// committed under when redirects changed it: the entry stores that, not the requested URL.
    ///
    /// Also sets the scroll position of the committed page: back and forward restore the entry's
    /// saved one, anything else starts at the top or at the URL's fragment target.
    fn record_history(
        &mut self,
        target: NavTarget,
        final_url: Option<Url>,
        cause: Option<NavigationCause>,
    ) {
        let doc = self.next_document;
        self.next_document += 1;
        let restore = match target {
            NavTarget::Push(mut entry) => {
                if let Some(url) = final_url {
                    entry.url = url;
                }
                entry.doc = doc;
                let next = self.history_index.map_or(0, |i| i + 1);
                self.history.truncate(next);
                self.history.push(entry);
                self.history_index = Some(next);
                None
            }
            NavTarget::Traverse { index, .. } => {
                let index = index.min(self.history.len().saturating_sub(1));
                if let Some(entry) = self.history.get_mut(index) {
                    if let Some(url) = final_url {
                        entry.url = url;
                    }
                    // The page was rebuilt: its same-document entries now share the new one.
                    let old = entry.doc;
                    for e in self.history.iter_mut().filter(|e| e.doc == old) {
                        e.doc = doc;
                    }
                }
                self.history_index = Some(index);
                (cause == Some(NavigationCause::BackForward))
                    .then(|| self.history.get(index).map_or(0.0, |e| e.scroll))
            }
            NavTarget::Invalid { .. } => return,
        };
        let y = restore.unwrap_or_else(|| self.fragment_scroll_y());
        self.set_scroll(y);
    }

    fn request_traverse(&mut self, index: usize, cause: NavigationCause) -> NavigationId {
        let entry = self.history[index].clone();
        self.request(cause, NavTarget::Traverse { index, entry })
    }

    /// Queues a navigation; in [`LoadMode::Immediate`] runs it right away.
    fn request(&mut self, cause: NavigationCause, target: NavTarget) -> NavigationId {
        let id = NavigationId(self.next_navigation);
        self.next_navigation += 1;
        // A new navigation cancels the one being fetched.
        self.abort_inflight();
        self.pending.push(PendingNavigation { id, cause, target });
        match self.load_mode {
            LoadMode::Immediate => self.run_pending_navigations(),
            LoadMode::Deferred => self.wake(),
        }
        id
    }

    /// Runs the newest queued navigation and drops the older ones.
    fn run_pending_navigations(&mut self) {
        let mut pending = std::mem::take(&mut self.pending);
        let Some(newest) = pending.pop() else { return };
        // Stale: superseded before it ran. Nothing of it is performed (no delegate call, no
        // history entry, no page); the embedder is told once.
        for stale in pending {
            self.events.push_back(ViewEvent::LoadFailed {
                nav: stale.id,
                url: stale.url(),
                error: LoadError::Aborted,
            });
        }
        let PendingNavigation { id, cause, target } = newest;
        match target {
            NavTarget::Invalid { url, error } => {
                self.events.push_back(ViewEvent::LoadFailed {
                    nav: id,
                    url,
                    error,
                });
            }
            target @ (NavTarget::Push(_) | NavTarget::Traverse { .. }) => {
                if self.try_same_document(id, cause, &target) {
                    return;
                }
                let (NavTarget::Push(entry) | NavTarget::Traverse { entry, .. }) = &target else {
                    return;
                };
                match self.load_entry(id, entry, cause) {
                    LoadOutcome::Committed(url) => {
                        self.record_history(target, Some(url), Some(cause));
                    }
                    LoadOutcome::Failed(error) => self.fail_navigation(id, target, error),
                    LoadOutcome::InFlight(cancel) => {
                        self.inflight = Some(InFlight {
                            id,
                            cause,
                            target,
                            cancel,
                        });
                    }
                }
            }
        }
    }

    /// Starts the load of one navigation. `file:`, `about:blank` and `load_html` documents are
    /// read and committed right here (synchronously, also inside `pump()`; they are local and
    /// bounded by `max_document_bytes`). An `http(s)` document is fetched through the
    /// [`Fetcher`]: on a pool worker in [`LoadMode::Deferred`] (the result is committed by a
    /// later `pump()`), inline in [`LoadMode::Immediate`] (the call blocks until the response is
    /// read or fails, which is what synchronous callers expect).
    fn load_entry(
        &mut self,
        nav: NavigationId,
        entry: &HistoryEntry,
        cause: NavigationCause,
    ) -> LoadOutcome {
        let url = entry.url.clone();
        // Strings are already text: UTF-8. Files are decoded below.
        let mut encoding = Encoding::Utf8;
        let mut network: Option<Arc<dyn Fetcher>> = None;
        let html: Rc<str> = match &entry.source {
            Source::Html(h) => Rc::clone(h),
            Source::Url => match url.scheme() {
                "about" if url.path() == "blank" => Rc::from(""),
                "file" if !self.engine_config.allow_file_urls => {
                    return LoadOutcome::Failed(LoadError::FileAccessDisabled);
                }
                "file" => Rc::from(String::new()), // read below, after the delegate allowed it
                scheme @ ("http" | "https") => {
                    let Some(fetcher) = self.net.fetcher.clone() else {
                        return LoadOutcome::Failed(LoadError::UnsupportedScheme(
                            scheme.to_string(),
                        ));
                    };
                    // Pure and instant, so it runs here and a refused request never reaches the
                    // pool or the fetcher.
                    match lode_net::policy::check_request(
                        &url,
                        Destination::Document,
                        lode_net::Initiator::Embedder,
                    ) {
                        lode_net::Verdict::Allow => {}
                        lode_net::Verdict::Block(reason) => {
                            return LoadOutcome::Failed(LoadError::Blocked(reason.to_string()));
                        }
                        other => {
                            return LoadOutcome::Failed(LoadError::Blocked(format!("{other:?}")));
                        }
                    }
                    network = Some(fetcher);
                    Rc::from(String::new()) // fetched below, after the delegate allowed it
                }
                other => {
                    return LoadOutcome::Failed(LoadError::UnsupportedScheme(other.to_string()));
                }
            },
        };
        let request = NavigationRequest {
            url: url.clone(),
            cause,
        };
        if self.delegate.navigation_request(&request) == NavigationDecision::Deny {
            return LoadOutcome::Failed(LoadError::Denied);
        }
        self.events.push_back(ViewEvent::NavigationStarted {
            nav,
            url: url.clone(),
        });
        if let Some(fetcher) = network {
            let mut fetch = FetchRequest::new(url.clone(), Destination::Document);
            fetch.top_level_url = Some(url.clone());
            fetch.headers.push((
                "Accept".into(),
                "text/html,application/xhtml+xml;q=0.9,*/*;q=0.8".into(),
            ));
            let limit = self.engine_config.max_document_bytes;
            let cancel = CancelToken::new();
            return match self.load_mode {
                LoadMode::Immediate => {
                    let outcome = net::fetch_document(&*fetcher, &fetch, limit, &cancel);
                    self.finish_fetched(nav, &url, cause, outcome)
                }
                LoadMode::Deferred => {
                    match self
                        .net
                        .spawn_document_fetch(nav, fetcher, fetch, limit, cancel.clone())
                    {
                        Ok(()) => LoadOutcome::InFlight(cancel),
                        Err(e) => LoadOutcome::Failed(e),
                    }
                }
            };
        }
        let html = if matches!(entry.source, Source::Url) && url.scheme() == "file" {
            match read_file(&url, self.engine_config.max_document_bytes) {
                Ok((text, enc)) => {
                    encoding = enc;
                    Rc::from(text)
                }
                Err(e) => return LoadOutcome::Failed(e),
            }
        } else {
            html
        };
        self.commit_load(nav, url.clone(), html, encoding);
        if matches!(entry.source, Source::Html(_)) {
            self.mark_opaque();
        }
        LoadOutcome::Committed(url)
    }

    /// The end of a network load: asks the delegate about the final URL if redirects led
    /// elsewhere (the delegate cannot be asked per hop: the fetch ran on a worker), decodes the
    /// body (HTML, plain text as a `<pre>` document, else `NotRenderable`) and commits the page
    /// under the final URL.
    fn finish_fetched(
        &mut self,
        nav: NavigationId,
        requested: &Url,
        cause: NavigationCause,
        outcome: Result<net::FetchedDocument, LoadError>,
    ) -> LoadOutcome {
        let doc = match outcome {
            Ok(doc) => doc,
            Err(e) => return LoadOutcome::Failed(e),
        };
        if doc.url != *requested {
            let request = NavigationRequest {
                url: doc.url.clone(),
                cause,
            };
            if self.delegate.navigation_request(&request) == NavigationDecision::Deny {
                return LoadOutcome::Failed(LoadError::Denied);
            }
        }
        match net::decode_document(&doc) {
            Ok((text, encoding)) => {
                self.commit_load(nav, doc.url.clone(), Rc::from(text), encoding);
                LoadOutcome::Committed(doc.url)
            }
            Err(e) => LoadOutcome::Failed(e),
        }
    }

    /// Reports a failed navigation: queues `LoadFailed`, and with
    /// [`EngineConfig::error_pages`] commits the built-in error page for the failed URL (the
    /// history entry keeps the real URL, so reload retries it).
    fn fail_navigation(&mut self, nav: NavigationId, target: NavTarget, error: LoadError) {
        let url = target.url();
        self.fail_load(nav, url.clone(), error.clone());
        let shown = self.engine_config.error_pages
            && !matches!(
                error,
                LoadError::Aborted | LoadError::Denied | LoadError::InvalidUrl(_)
            );
        if let (true, NavTarget::Push(e) | NavTarget::Traverse { entry: e, .. }) = (shown, &target)
        {
            let page_url = e.url.clone();
            let html = net::error_page_html(&url, &error);
            self.commit_page(nav, page_url, Rc::from(html), Encoding::Utf8, false);
            self.mark_opaque();
            self.record_history(target, None, None);
        }
    }

    /// Builds and installs the page for `nav` and queues the commit events, ending with
    /// `LoadFinished`.
    fn commit_load(&mut self, nav: NavigationId, url: Url, html: Rc<str>, encoding: Encoding) {
        self.commit_page(nav, url, html, encoding, true);
    }

    /// [`View::commit_load`]; `finished` is false for an error page, which is not a finished
    /// load.
    fn commit_page(
        &mut self,
        nav: NavigationId,
        url: Url,
        html: Rc<str>,
        encoding: Encoding,
        finished: bool,
    ) {
        let old_title = self.title();
        self.save_scroll();
        let (mut page, mut html_errors, css_errors) = self.build_page(url.clone(), html, encoding);
        page.nav = Some(nav);
        let blocked = std::mem::take(&mut page.blocked_at_build);
        // Browsers create about:blank without running the HTML parser, so the
        // parser's missing-doctype error for the empty source is not reported.
        if url.scheme() == "about" && url.path() == "blank" {
            html_errors = 0;
        }
        self.page = Some(page);
        self.pointer.reset();
        self.scroll_y = 0.0;
        self.events.push_back(ViewEvent::UrlChanged {
            nav,
            url: url.clone(),
        });
        let title = self.title();
        if title != old_title {
            self.events.push_back(ViewEvent::TitleChanged { title });
        }
        self.queue_blocked(nav, blocked);
        self.queue_blocked_images();
        if html_errors > 0 || css_errors > 0 {
            self.events.push_back(ViewEvent::Diagnostics {
                html_errors,
                css_errors,
            });
        }
        self.invalidate_frame();
        // A load held back for the previous page's images never finishes.
        self.load_finished_waiting = None;
        if finished {
            // `LoadFinished` waits for the page's pending `http(s)` images, as the design says:
            // `apply_image_results` queues it once they arrived, failed or were blocked.
            if self.pending_subresources() > 0 {
                self.load_finished_waiting = Some((nav, url));
            } else {
                self.events.push_back(ViewEvent::LoadFinished { nav, url });
            }
        }
    }

    /// How `http(s)` sheets are fetched: inline in `LoadMode::Immediate`, on the pool otherwise.
    fn sheet_fetch_mode(&self) -> stylesheets::FetchMode {
        match self.load_mode {
            LoadMode::Immediate => stylesheets::FetchMode::Inline(stylesheets::BLOCKING_TIMEOUT),
            LoadMode::Deferred => stylesheets::FetchMode::Async,
        }
    }

    /// Queues a `ResourceBlocked` event for each stylesheet the resource policy blocked.
    fn queue_blocked(&mut self, nav: NavigationId, urls: Vec<Url>) {
        for url in urls {
            self.events.push_back(ViewEvent::ResourceBlocked {
                nav,
                url,
                destination: Destination::Style,
            });
        }
    }

    /// Builds the page; also returns the (HTML, CSS) diagnostic counts.
    fn build_page(&mut self, url: Url, html: Rc<str>, encoding: Encoding) -> (Page, usize, usize) {
        let parsed = lode_html::parse_document(&html);
        let mut document = parsed.document;
        // The parser built the tree without a log; from here on every change is recorded.
        document.enable_mutation_log();
        let base = base_url::document_base(&document, &url);
        let started = Instant::now();
        let mut sheet_cache = stylesheets::SheetCache::new(&url, Some(self.net.sheet_net()));
        let sheet_mode = self.sheet_fetch_mode();
        let loaded = stylesheets::author_sheets(
            &document,
            &stylesheets::SheetServices {
                document_url: &url,
                base_url: &base,
                allow_file: self.engine_config.allow_file_urls,
                fetcher: self.net.fetcher.as_ref(),
                policy: self.net.policy.as_ref(),
            },
            &mut sheet_cache,
            sheet_mode,
        );
        let author = loaded.sheets;
        let mut sheets: Vec<&lode_css::Stylesheet> = vec![lode_css::user_agent_stylesheet()];
        sheets.extend(author.iter());
        let mut images = images::load(
            &document,
            &url,
            &base,
            self.engine_config.allow_file_urls,
            Some(self.net.image_net()),
        );
        let mut fonts = fonts::PageFonts::new(
            &self.fonts,
            &url,
            self.engine_config.allow_file_urls,
            Some(self.net.font_net()),
        );
        // A new document starts with an empty cache: nothing is kept across a rebuild.
        let mut layout_cache = lode_layout::LayoutCache::new();
        let (mut styles, mut layout, _, _) = style_and_layout(
            &document,
            &sheets,
            &fonts.ctx,
            self.viewport.style_viewport(),
            self.viewport.css_size(),
            None,
            (&layout_cache, &images.by_node),
        );
        // Web fonts of the families the text uses: `data:` and `file:` faces are there for the
        // first layout, `http(s)` ones arrive later (see [`fonts`]).
        if fonts.update(
            &sheets,
            self.viewport.style_viewport(),
            &styles.used_font_families(),
        ) {
            layout_cache = lode_layout::LayoutCache::new();
            (styles, layout, _, _) = style_and_layout(
                &document,
                &sheets,
                &fonts.ctx,
                self.viewport.style_viewport(),
                self.viewport.css_size(),
                None,
                (&layout_cache, &images.by_node),
            );
        }
        images::load_backgrounds(&mut images, &layout);
        let css_errors = author.iter().map(|s| s.diagnostics().len()).sum();
        let has_sticky = lode_layout::has_sticky(&layout);
        let pointer_rules = author.iter().any(|s| s.uses_pointer_state());
        let html_errors = parsed.errors.len();
        let title = document.title();
        let origin = Origin::of(&url);
        let mut page = Page {
            url,
            base,
            html,
            encoding,
            document,
            author,
            styles,
            layout,
            images,
            fonts,
            sheet_cache,
            sheet_stats: loaded.stats,
            render_block: None,
            nav: None,
            blocked_at_build: Vec::new(),
            layout_cache,
            display_list: lode_paint::DisplayList {
                background: lode_css::Color::WHITE,
                items: Vec::new(),
            },
            display_index: lode_paint::DisplayIndex::default(),
            hit_map: lode_paint::HitMap::default(),
            has_sticky,
            scrollers: Default::default(),
            offsets: Default::default(),
            pointer_rules,
            dirty: DirtySet::default(),
            title,
            origin,
        };
        page.blocked_at_build = loaded.newly_blocked;
        page.refresh_scroll();
        if page.sheet_cache.pending() > 0 {
            page.render_block = Some(started + stylesheets::BLOCKING_TIMEOUT);
        }
        page.rebuild_paint(0.0);
        self.counters.restyles += 1;
        self.counters.relayouts += 1;
        self.counters.display_list_builds += 1;
        (page, html_errors, css_errors)
    }

    /// The one coalesced rendering update: turns the document's mutation log into dirty bits and,
    /// if anything that renders changed, restyles (only if a style bit is set), lays out and
    /// rebuilds the display list, once however many mutations arrived. Does nothing at all when
    /// nothing changed. `notify` queues `FrameInvalidated` (not wanted when the caller renders
    /// right after).
    ///
    /// There is no incremental restyle yet (step 6): any style bit restyles the whole document.
    /// A change that only touches text keeps the styles and runs layout alone. The layout cache is
    /// kept: its entries are verified by text equality (see [`lode_layout::LayoutCache`]), so a
    /// stale one can never be used; only the entries of nodes whose text changed are dropped,
    /// to free their memory.
    fn flush_rendering(&mut self, notify: bool) {
        self.flush_rendering_inner(notify);
        // Images the update looked up may have been blocked by the resource policy.
        self.queue_blocked_images();
    }

    fn flush_rendering_inner(&mut self, notify: bool) {
        let Some(page) = self.page.as_mut() else {
            return;
        };
        if page.document.has_pending_mutations() {
            let batch = page.document.take_mutations();
            page.dirty.absorb(&page.document, &batch);
            // A `<base>` that changed re-resolves images, sheets (dirtied with the `<base>`
            // mutation itself) and links.
            let mut base_changed = false;
            if base_url::affects(&batch) {
                let base = base_url::document_base(&page.document, &page.url);
                if base != page.base {
                    page.images.set_base(&base);
                    page.base = base;
                    base_changed = true;
                }
            }
            // An inserted or removed subtree or a changed `src` may change which images the
            // page shows; the layout that follows is already requested by the dirty bits.
            if base_changed || images::affects(&batch) {
                page.images.sync(&page.document);
            }
            let title = page.document.title();
            if title != page.title {
                page.title = title.clone();
                self.events.push_back(ViewEvent::TitleChanged { title });
            }
        }
        if page.dirty.is_clean() {
            return;
        }
        page.layout_cache.forget_nodes(&page.dirty.take_text());
        let mut blocked = Vec::new();
        if page.dirty.sheets_dirty() {
            let sheet_mode = match self.load_mode {
                LoadMode::Immediate => {
                    stylesheets::FetchMode::Inline(stylesheets::BLOCKING_TIMEOUT)
                }
                LoadMode::Deferred => stylesheets::FetchMode::Async,
            };
            let loaded = stylesheets::author_sheets(
                &page.document,
                &stylesheets::SheetServices {
                    document_url: &page.url,
                    base_url: &page.base,
                    allow_file: self.engine_config.allow_file_urls,
                    fetcher: self.net.fetcher.as_ref(),
                    policy: self.net.policy.as_ref(),
                },
                &mut page.sheet_cache,
                sheet_mode,
            );
            page.author = loaded.sheets;
            page.sheet_stats = loaded.stats;
            blocked = loaded.newly_blocked;
            let rules = page.author.iter().any(|s| s.uses_pointer_state());
            if rules != page.pointer_rules {
                // The sheets started (or stopped) using `:hover` / `:active`: store the
                // pointer's position in the document (or forget it) and take that change in too.
                page.pointer_rules = rules;
                let (hover, active) = if rules {
                    (self.pointer.hover, self.pointer.active)
                } else {
                    (None, None)
                };
                page.document.set_hover(hover);
                page.document.set_active(active);
                let batch = page.document.take_mutations();
                page.dirty.absorb(&page.document, &batch);
            }
        }
        if let (Some(nav), false) = (page.nav, blocked.is_empty()) {
            self.queue_blocked(nav, blocked);
        }
        let Some(page) = self.page.as_mut() else {
            return;
        };
        let restyle = page.dirty.needs_restyle();
        page.dirty.clear();
        let mut sheets: Vec<&lode_css::Stylesheet> = vec![lode_css::user_agent_stylesheet()];
        sheets.extend(page.author.iter());
        // Container queries restyle against the sizes of the layout before them, so a layout
        // alone is only enough for a document without any.
        if restyle || lode_css::needs_container_pass(&page.document, &sheets) {
            (page.styles, page.layout, _, _) = style_and_layout(
                &page.document,
                &sheets,
                &page.fonts.ctx,
                self.viewport.style_viewport(),
                self.viewport.css_size(),
                None,
                (&page.layout_cache, &page.images.by_node),
            );
            // A restyle may start using a family that has a declared `@font-face`.
            if page.fonts.update(
                &sheets,
                self.viewport.style_viewport(),
                &page.styles.used_font_families(),
            ) {
                page.layout_cache = lode_layout::LayoutCache::new();
                (page.styles, page.layout, _, _) = style_and_layout(
                    &page.document,
                    &sheets,
                    &page.fonts.ctx,
                    self.viewport.style_viewport(),
                    self.viewport.css_size(),
                    None,
                    (&page.layout_cache, &page.images.by_node),
                );
            }
            self.counters.restyles += 1;
        } else {
            page.layout = lode_layout::layout_with_images(
                &page.document,
                &page.styles,
                &page.fonts.ctx,
                self.viewport.css_size(),
                Some(&page.layout_cache),
                &page.images.by_node,
            )
            .0;
        }
        self.counters.relayouts += 1;
        images::load_backgrounds(&mut page.images, &page.layout);
        page.refresh_scroll();
        self.clamp_scroll();
        let scroll_y = self.scroll_y;
        if let Some(page) = self.page.as_mut() {
            page.rebuild_paint(scroll_y);
            self.counters.display_list_builds += 1;
        }
        if notify {
            self.invalidate_frame();
        }
    }
}

/// Most style + layout passes for one document with `@container` rules or container query
/// length units (`cqw` ...). Both need
/// the container sizes, which only exist after layout, so the first pass runs with no sizes
/// (every `@container` rule is false, the units fall back to the viewport), and each further pass restyles with the container
/// sizes of the pass before and lays out again. The loop stops as soon as the sizes stop
/// changing; when they still change after the last pass (queries that resize their own
/// containers' ancestors can oscillate) the final pass wins: its styles and layout are used as
/// they are. A document without `@container` rules or `cq` units (see
/// [`lode_css::needs_container_pass`]) always takes exactly one pass.
pub const MAX_STYLE_LAYOUT_PASSES: usize = 4;

/// Computes styles and layout, repeating for container queries (see
/// [`MAX_STYLE_LAYOUT_PASSES`]). Also returns the total style and layout times.
fn style_and_layout(
    document: &lode_dom::Document,
    sheets: &[&lode_css::Stylesheet],
    fonts: &FontContext,
    viewport: lode_css::Viewport,
    size: Size,
    mut stages: Option<&mut lode_layout::LayoutTimings>,
    (cache, images): (&lode_layout::LayoutCache, &lode_layout::ImageMap),
) -> (
    lode_css::StyledDocument,
    lode_layout::LayoutTree,
    std::time::Duration,
    std::time::Duration,
) {
    use std::time::Instant;
    let (mut style_time, mut layout_time) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    let queries = lode_css::needs_container_pass(document, sheets);
    let mut sizes = lode_css::ContainerSizes::new();
    let mut pass = 0;
    loop {
        pass += 1;
        let t = Instant::now();
        let styles = lode_css::compute_styles_with_containers(document, sheets, viewport, &sizes);
        style_time += t.elapsed();
        let t = Instant::now();
        let (layout, timings) =
            lode_layout::layout_with_images(document, &styles, fonts, size, Some(cache), images);
        if let Some(acc) = stages.as_deref_mut() {
            acc.accumulate(&timings);
        }
        layout_time += t.elapsed();
        if !queries || pass >= MAX_STYLE_LAYOUT_PASSES {
            return (styles, layout, style_time, layout_time);
        }
        let mut next = lode_css::ContainerSizes::new();
        for (node, w, h) in lode_layout::container_sizes(&layout) {
            next.insert(node, w, h);
        }
        if next == sizes {
            return (styles, layout, style_time, layout_time);
        }
        sizes = next;
    }
}

/// Reads a `file:` URL with a size limit ([`lode_net::file::read_file`]) and decodes it with
/// [`lode_html::decode`] (BOM, then the `<meta>` prescan, then UTF-8; invalid sequences become
/// U+FFFD).
fn read_file(url: &Url, limit: u64) -> Result<(String, Encoding), LoadError> {
    use lode_net::file::{FileError, read_file};
    let bytes = read_file(url, limit).map_err(|e| match e {
        FileError::InvalidUrl => LoadError::InvalidUrl(url.to_string()),
        FileError::NotRegularFile => LoadError::Io("not a regular file".into()),
        FileError::TooLarge { limit } => LoadError::TooLarge { limit },
        FileError::Io(e) => LoadError::Io(e),
        // `FileError` is non_exhaustive.
        other => LoadError::Io(other.to_string()),
    })?;
    Ok(lode_html::decode(&bytes))
}
