//! Ferrite Gecko's public embedding API.
//!
//! This is the only crate an embedder (a test host, or later Ferrite) should
//! depend on. It does not expose DOM, style or layout types.
//!
//! # Threading and ownership
//!
//! [`Engine`] and [`View`] are `!Send`: create and use them on one thread (the
//! embedder's UI thread). Loading is synchronous in this milestone (local files
//! and strings only). The view never calls back into the embedder except
//! through [`EmbedderDelegate`] decision methods, and those must not call back
//! into the view. Everything else is reported as [`ViewEvent`]s that the
//! embedder drains with [`View::drain_events`] when it is ready — the same
//! "defer, then handle" model Ferrite uses for CEF callbacks.
//!
//! # Status
//!
//! Implemented: loading HTML strings, `file:` URLs (when allowed) and
//! `about:blank`; session history (back/forward/reload); resizing; vertical
//! scrolling; rendering to an RGBA frame. Not yet: networking (`http(s)` loads
//! fail with [`LoadError::UnsupportedScheme`]), pointer and keyboard input,
//! JavaScript, subresources (images, external stylesheets).

use std::collections::VecDeque;
use std::fmt;
use std::io::Read;
use std::rc::Rc;

use gecko_layout::Size;
use gecko_text::FontContext;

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
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            allow_file_urls: false,
            max_document_bytes: 16 * 1024 * 1024,
        }
    }
}

/// One engine instance: shared resources (fonts) for its views.
#[derive(Debug)]
pub struct Engine {
    config: EngineConfig,
    fonts: Rc<FontContext>,
}

impl Engine {
    pub fn new(config: EngineConfig) -> Engine {
        Engine {
            config,
            fonts: Rc::new(FontContext::with_bundled_fonts()),
        }
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    /// Creates a view (one browsing context with its own session history).
    pub fn create_view(&self, config: ViewConfig, delegate: Box<dyn EmbedderDelegate>) -> View {
        View {
            engine_config: self.config.clone(),
            fonts: Rc::clone(&self.fonts),
            delegate,
            viewport: config.sanitized(),
            history: Vec::new(),
            history_index: None,
            page: None,
            scroll_y: 0.0,
            events: VecDeque::new(),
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
pub enum LoadError {
    InvalidUrl(String),
    /// The scheme is not supported (yet), e.g. `http`, `https`, `data`.
    UnsupportedScheme(String),
    /// `file:` URLs are disabled in [`EngineConfig`].
    FileAccessDisabled,
    /// The embedder's delegate denied the navigation.
    Denied,
    /// The document is larger than [`EngineConfig::max_document_bytes`].
    TooLarge {
        limit: u64,
    },
    Io(String),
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
        }
    }
}

impl std::error::Error for LoadError {}

/// Things that happened in a view, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum ViewEvent {
    NavigationStarted {
        url: Url,
    },
    UrlChanged {
        url: Url,
    },
    TitleChanged {
        title: Option<String>,
    },
    LoadFinished {
        url: Url,
    },
    LoadFailed {
        url: String,
        error: LoadError,
    },
    /// The rendered output changed; call [`View::render`].
    FrameInvalidated,
    /// Non-fatal problems found while loading (HTML parse errors, CSS errors).
    Diagnostics {
        html_errors: usize,
        css_errors: usize,
    },
}

/// Input events. Only scrolling is handled in this milestone; pointer and
/// keyboard input arrive with hit testing.
#[derive(Copy, Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum InputEvent {
    /// Scroll by this many CSS pixels (positive = down).
    Wheel { delta_y: f32 },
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
        gecko_paint::encode_png(&gecko_paint::Image {
            width: self.width,
            height: self.height,
            rgba: self.rgba.clone(),
        })
    }
}

/// A loaded page: the full pipeline output.
struct Page {
    url: Url,
    html: Rc<str>,
    document: gecko_dom::Document,
    styles: gecko_css::StyledDocument,
    layout: gecko_layout::LayoutTree,
    display_list: gecko_paint::DisplayList,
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
}

/// One browsing context: a document, its session history and its viewport.
pub struct View {
    engine_config: EngineConfig,
    fonts: Rc<FontContext>,
    delegate: Box<dyn EmbedderDelegate>,
    viewport: ViewConfig,
    history: Vec<HistoryEntry>,
    history_index: Option<usize>,
    page: Option<Page>,
    scroll_y: f32,
    events: VecDeque<ViewEvent>,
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
    /// Navigates to `url`. Supported: `about:blank`, and `file:` when enabled.
    pub fn load_url(&mut self, url: &str) {
        match Url::parse(url) {
            Ok(u) => self.navigate(
                HistoryEntry {
                    url: u,
                    source: Source::Url,
                },
                NavigationCause::Embedder,
            ),
            Err(e) => self.events.push_back(ViewEvent::LoadFailed {
                url: url.to_string(),
                error: LoadError::InvalidUrl(e.to_string()),
            }),
        }
    }

    /// Loads `html` as a document whose URL is `base_url`.
    pub fn load_html(&mut self, html: &str, base_url: Url) {
        let entry = HistoryEntry {
            url: base_url,
            source: Source::Html(Rc::from(html)),
        };
        self.navigate(entry, NavigationCause::Embedder);
    }

    pub fn can_go_back(&self) -> bool {
        self.history_index.is_some_and(|i| i > 0)
    }

    pub fn can_go_forward(&self) -> bool {
        self.history_index
            .is_some_and(|i| i + 1 < self.history.len())
    }

    pub fn go_back(&mut self) {
        if let Some(i) = self.history_index.filter(|&i| i > 0) {
            self.traverse(i - 1, NavigationCause::BackForward);
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(i) = self.history_index.filter(|&i| i + 1 < self.history.len()) {
            self.traverse(i + 1, NavigationCause::BackForward);
        }
    }

    pub fn reload(&mut self) {
        if let Some(i) = self.history_index {
            self.traverse(i, NavigationCause::Reload);
        }
    }

    /// Stops loading. Loads are synchronous in this milestone, so there is
    /// never a load in flight when the embedder can call this; it does nothing.
    pub fn stop(&mut self) {}

    /// Changes the viewport (device pixels and scale factor) and re-lays out.
    pub fn resize(&mut self, config: ViewConfig) {
        let config = config.sanitized();
        if config == self.viewport {
            return;
        }
        self.viewport = config;
        if let Some(page) = &mut self.page {
            page.layout = gecko_layout::layout(
                &page.document,
                &page.styles,
                &self.fonts,
                self.viewport.css_size(),
            );
            page.display_list = gecko_paint::build_display_list(&page.layout);
        }
        self.clamp_scroll();
        self.events.push_back(ViewEvent::FrameInvalidated);
    }

    pub fn send_input(&mut self, event: InputEvent) {
        match event {
            InputEvent::Wheel { delta_y } => {
                if !delta_y.is_finite() {
                    return;
                }
                let before = self.scroll_y;
                self.scroll_y += delta_y;
                self.clamp_scroll();
                if self.scroll_y != before {
                    self.events.push_back(ViewEvent::FrameInvalidated);
                }
            }
        }
    }

    /// Current vertical scroll offset in CSS pixels.
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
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

    pub fn viewport(&self) -> ViewConfig {
        self.viewport
    }

    /// Takes all pending events.
    pub fn drain_events(&mut self) -> Vec<ViewEvent> {
        self.events.drain(..).collect()
    }

    /// Renders the visible part of the document (or a white frame when no
    /// document is loaded).
    pub fn render(&self) -> Frame {
        let (w, h, scale) = (
            self.viewport.width,
            self.viewport.height,
            self.viewport.scale_factor,
        );
        let image = match &self.page {
            Some(page) => {
                let list = scrolled(&page.display_list, self.scroll_y);
                gecko_paint::rasterize(&list, &self.fonts, w, h, scale)
            }
            None => {
                let list = gecko_paint::DisplayList {
                    background: gecko_css::Color::WHITE,
                    items: Vec::new(),
                };
                gecko_paint::rasterize(&list, &self.fonts, w, h, scale)
            }
        };
        Frame {
            width: image.width,
            height: image.height,
            rgba: image.rgba,
        }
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

    fn navigate(&mut self, entry: HistoryEntry, cause: NavigationCause) {
        if self.load_entry(&entry, cause) {
            let next = self.history_index.map_or(0, |i| i + 1);
            self.history.truncate(next);
            self.history.push(entry);
            self.history_index = Some(next);
        }
    }

    fn traverse(&mut self, index: usize, cause: NavigationCause) {
        let entry = self.history[index].clone();
        if self.load_entry(&entry, cause) {
            self.history_index = Some(index);
        }
    }

    /// Runs the whole load; returns whether a new page was committed.
    fn load_entry(&mut self, entry: &HistoryEntry, cause: NavigationCause) -> bool {
        let url = entry.url.clone();
        let fail = |this: &mut Self, error: LoadError| {
            this.events.push_back(ViewEvent::LoadFailed {
                url: url.to_string(),
                error,
            });
            false
        };
        let html: Rc<str> = match &entry.source {
            Source::Html(h) => Rc::clone(h),
            Source::Url => match url.scheme() {
                "about" if url.path() == "blank" => Rc::from(""),
                "file" if !self.engine_config.allow_file_urls => {
                    return fail(self, LoadError::FileAccessDisabled);
                }
                "file" => Rc::from(String::new()), // read below, after the delegate allowed it
                other => return fail(self, LoadError::UnsupportedScheme(other.to_string())),
            },
        };
        let request = NavigationRequest {
            url: url.clone(),
            cause,
        };
        if self.delegate.navigation_request(&request) == NavigationDecision::Deny {
            return fail(self, LoadError::Denied);
        }
        self.events
            .push_back(ViewEvent::NavigationStarted { url: url.clone() });
        let html = if matches!(entry.source, Source::Url) && url.scheme() == "file" {
            match read_file(&url, self.engine_config.max_document_bytes) {
                Ok(text) => Rc::from(text),
                Err(e) => return fail(self, e),
            }
        } else {
            html
        };

        let old_title = self.title();
        let page = self.build_page(url.clone(), html);
        self.page = Some(page);
        self.scroll_y = 0.0;
        self.events
            .push_back(ViewEvent::UrlChanged { url: url.clone() });
        let title = self.title();
        if title != old_title {
            self.events.push_back(ViewEvent::TitleChanged { title });
        }
        self.events.push_back(ViewEvent::FrameInvalidated);
        self.events.push_back(ViewEvent::LoadFinished { url });
        true
    }

    fn build_page(&mut self, url: Url, html: Rc<str>) -> Page {
        let parsed = gecko_html::parse_document(&html);
        let document = parsed.document;
        let author = gecko_css::author_stylesheets(&document);
        let mut sheets: Vec<&gecko_css::Stylesheet> = vec![gecko_css::user_agent_stylesheet()];
        sheets.extend(author.iter());
        let styles = gecko_css::compute_styles(&document, &sheets);
        let css_errors = author.iter().map(|s| s.diagnostics().len()).sum();
        let layout =
            gecko_layout::layout(&document, &styles, &self.fonts, self.viewport.css_size());
        let display_list = gecko_paint::build_display_list(&layout);
        let html_errors = parsed.errors.len();
        if html_errors > 0 || css_errors > 0 {
            self.events.push_back(ViewEvent::Diagnostics {
                html_errors,
                css_errors,
            });
        }
        Page {
            url,
            html,
            document,
            styles,
            layout,
            display_list,
        }
    }
}

/// Reads a `file:` URL with a size limit. Bytes are decoded as UTF-8 (invalid
/// sequences become U+FFFD); there is no encoding sniffing yet.
fn read_file(url: &Url, limit: u64) -> Result<String, LoadError> {
    let path = url
        .to_file_path()
        .map_err(|()| LoadError::InvalidUrl(url.to_string()))?;
    let file = std::fs::File::open(&path).map_err(|e| LoadError::Io(e.to_string()))?;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| LoadError::Io(e.to_string()))?;
    if bytes.len() as u64 > limit {
        return Err(LoadError::TooLarge { limit });
    }
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The display list translated by the scroll offset.
fn scrolled(list: &gecko_paint::DisplayList, scroll_y: f32) -> gecko_paint::DisplayList {
    use gecko_paint::DisplayItem;
    if scroll_y == 0.0 {
        return list.clone();
    }
    let items = list
        .items
        .iter()
        .map(|item| match item {
            DisplayItem::SolidRect { rect, color } => {
                let mut rect = *rect;
                rect.y -= scroll_y;
                DisplayItem::SolidRect {
                    rect,
                    color: *color,
                }
            }
            DisplayItem::Border {
                rect,
                widths,
                colors,
                styles,
            } => {
                let mut rect = *rect;
                rect.y -= scroll_y;
                DisplayItem::Border {
                    rect,
                    widths: *widths,
                    colors: *colors,
                    styles: *styles,
                }
            }
            DisplayItem::Text {
                origin,
                font,
                font_size,
                color,
                glyphs,
            } => {
                let mut origin = *origin;
                origin.y -= scroll_y;
                DisplayItem::Text {
                    origin,
                    font: *font,
                    font_size: *font_size,
                    color: *color,
                    glyphs: glyphs.clone(),
                }
            }
        })
        .collect();
    gecko_paint::DisplayList {
        background: list.background,
        items,
    }
}
