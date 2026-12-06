# Phase 6 design: networking, navigation, input, hit testing

Status: **Accepted** (2026-12-06, D10 and D12 in [../DECISIONS.md](../DECISIONS.md)); M3.0 to M3.4 are **implemented**, M3.5 (see the milestone table), the rest is not. The answered owner questions are at the end. Changes to the CONTRACT types of
`lode-layout`, `lode-paint` and `lode-css` need the architect's agreement.

## Decisions

| # | Topic | Decision |
|---|---|---|
| N1 | Crate | Add `lode-net`: URL policy, origins, request/response types, `Fetcher` trait, redirect driver, limits, MIME sniffing subset, `data:`/`file:` loaders. No cookies, no HTTP cache. |
| N2 | Boundary | The embedder supplies transport: `Arc<dyn Fetcher>` per view (one fetcher = one network context). A built-in `ureq` fetcher sits behind cargo feature `http-client`. |
| N3 | TLS | rustls + `rustls-platform-verifier`. No API to disable verification, now or later. |
| N4 | Async | Internal worker threads, `mpsc` results applied in a new `View::pump()`, embedder-supplied waker. No async runtime. |
| N5 | Delegate | `navigation_request` stays sync on the embedder thread (also per redirect hop). New `Send + Sync` `ResourcePolicy` decides subresources on workers (ad-block hook). Permissions: request objects answered later. |
| N6 | Identity | `NavigationId` on navigation events; stale results dropped; `stop()` cancels for real. |
| N7 | Origins | Tuple for http(s); opaque for `data:`, `file:`, embedder `about:blank`, and by default `load_html`. |
| N8 | Subresources | `<link rel=stylesheet>`, `<img>` (PNG/JPEG/GIF via `image`, no default features), decoded off-thread under limits; relayout on arrival. |
| N9 | Hit testing | On the layout tree; contract adds `InlineFragment { node, rect }` per inline element per line and `LayoutBox.overflow`. |
| N10 | Input | Pointer move/down/up, link activation (`LinkClick`), cursor/hover events, Tab focus over links, keyboard scroll. Selection and scroll containers deferred. |
| N11 | Display list | Flat list + `Image` items + vertical bin index. Clip/scroll tables designed, not built. CPU raster stays. |

## 1. Crate structure and embedder boundary

Options:

1. **Built-in client owning cookies, cache, proxies.** Rejected. Ferrite already owns cookies per
   request context (normal, private, AI: `State::context_for_kind` in Ferrite's
   `app/src/browser/mod.rs`), DNT/GPC headers and an ad blocker; the engine would duplicate them and
   still need hooks for each.
2. **hyper + tokio** (or `reqwest::blocking`, which hides tokio). Rejected: Ferrite's architecture
   says the browser "must not link an async runtime" (Ferrite `docs/ARCHITECTURE.md`, MCP section).
3. **Embedder fetcher trait with a built-in default** (chosen). The engine owns *policy* (what may
   be requested, by whom, with which limits; redirects; MIME handling). The fetcher owns *transport*
   (DNS, TLS, connections, cookies, cache, proxy).

`lode-net` owns: scheme allowlist per destination; the Fetch "bad ports" list; mixed-content
blocking (an https document never loads http subresources, no auto-upgrade); `file:` gating;
`Origin` (newtype over `url::Origin`) and site computation; the `Fetcher` trait; the redirect driver
(20 hops, policy re-run per hop); size/time limits; cancel tokens; MIME sniffing; `data:` decoding;
the `file:` loader moved from `read_file` in `crates/lodestone/src/lib.rs` (keeping the
regular-file check and saturating limit). Navigation, history and pool integration stay in
`lodestone`.

```rust
pub trait Fetcher: Send + Sync {
    /// Must not follow redirects: 3xx responses go back to the engine.
    fn fetch(&self, req: &FetchRequest, cancel: &CancelToken) -> Result<FetchResponse, FetchError>;
}
#[non_exhaustive] pub struct FetchRequest {
    pub url: Url, pub method: Method /* GET only */, pub destination: Destination,
    pub initiator: Option<Origin>, pub top_level_url: Option<Url>, pub referrer: Option<Url>,
    pub headers: Vec<(String, String)>,   // Accept, User-Agent from EngineConfig
}
pub struct FetchResponse { pub status: u16, pub headers: Vec<(String, String)>,
                           pub body: Box<dyn std::io::Read + Send> }
#[non_exhaustive] pub enum Destination { Document, Style, Image }
```

`Engine::create_view` takes `ViewServices { delegate, fetcher, policy }`; a missing fetcher means
the built-in client (or `UnsupportedScheme` without `http-client`), a missing policy allows all.
The engine follows redirects, so each hop passes URL policy, `ResourcePolicy` and (for documents)
`navigation_request`: a redirect to `file:` or to a tracker is caught by the same code as a direct
request. Bodies are read through `take(limit + 1)` with a deadline and cancel check every 16 KiB.
`Referer` uses `strict-origin-when-cross-origin`, computed by the engine.

**Built-in client** (`http-client`): `ureq` 3 with rustls and `rustls-platform-verifier`, the stack
Ferrite already uses for filter lists (Ferrite `core/Cargo.toml`). ureq and rustls are MIT OR
Apache-2.0 and maintained. The crypto provider (ring: Apache-2.0 AND ISC, contains C/asm) must pass
`cargo deny`; the platform verifier avoids `webpki-roots` (CDLA-Permissive-2.0, not on our
allowlist). Our `unsafe_code = "forbid"` is unaffected; dependency C code is accepted under D9 with
this reason. Costs: HTTP/1.1 only, no cookies, no cache, and a blocking read cannot be interrupted,
so cancellation waits for the next chunk or a timeout (connect 30 s, read 30 s, total 120 s). The
shell gets `--allow-network`, off by default.

## 2. Async model and delegate

- `Engine` owns a pool: `network_threads` (default 4) plus one decode thread (images; HTML parsing
  later). Workers never touch a `View`; they send `LoadResult { nav, payload }` on the view's
  `mpsc::Sender`.
- `Engine::set_waker(Arc<dyn Fn() + Send + Sync>)` is called when a result is queued, coalesced by
  an `AtomicBool` that `pump()` clears. The shell uses winit's `EventLoopProxy`; Ferrite would post
  a UI-thread task that calls `pump()`.
- `View::pump() -> PumpStatus` (non-blocking): drains results, commits navigations, parses,
  attaches sheets and images, runs at most one coalesced restyle/relayout, queues `ViewEvent`s.
  Dropping a `View` sets all its cancel tokens; dropping the `Engine` sets a shutdown flag and does
  not join (a worker blocked in a read would hang the embedder).
- The document is fetched whole (up to `max_document_bytes`) before parsing; the tokenizer is not
  resumable, so streaming parsing is deferred.

**Ids and cancellation.** `load_*`, `go_back`, `go_forward`, `reload` return `NavigationId(u64)`.
`NavigationStarted`, `Redirected { from, to }`, `UrlChanged` (commit), `LoadFinished` and
`LoadFailed` carry `nav`. Results for a `nav` that is neither pending nor committed are dropped. A
new navigation cancels the pending one (`LoadFailed { error: Aborted }`). `stop()` cancels the
pending navigation and the current document's in-flight subresources; the document stays.
`LoadFinished` fires once the document and all subresources finished, failed or were blocked.

| Decision | Thread | Shape | Ferrite analogue |
|---|---|---|---|
| Navigation, incl. document redirect hops | Embedder, inside `pump()`/`load_*` | sync `navigation_request(&NavigationRequest) -> NavigationDecision` | `on_before_browse` (UI thread, sync, `is_redirect`) |
| Subresource, per hop | Worker | `ResourcePolicy: Send + Sync`, sync `resource_request(&ResourceRequest) -> ResourceDecision` | `on_before_resource_load` (IO thread, `Arc<Blocker>` behind an `RwLock`) |
| Permission | Embedder | `ViewEvent::PermissionRequested { id, origin, kind }` + `View::answer_permission(id, d)`; dropped = deny | `permissions.rs` stores the CEF callback and answers later |

`NavigationRequest` becomes `#[non_exhaustive]` and gains `initiator`, `redirect_chain`,
`user_gesture` and causes `LinkClick`, `Redirect`. `ResourceRequest { url, destination,
document_url, initiator }` is the `(url, source_url, request_type)` triple of Ferrite's
`Blocker::should_block` (`core/src/blocker.rs`). Blocks emit `ResourceBlocked { nav, url,
destination }`. Documents never go through `ResourcePolicy` (Ferrite never blocks top-level loads
either).

Why two traits: `EmbedderDelegate` is `!Send` UI state, and subresource checks must not round-trip
to the UI thread per request. Deferred answers for navigations were rejected: CEF's own hook is
synchronous, deferral complicates ordering against `stop()`, and nothing needs it yet. Permissions
wait on a human, so they are deferred; no permission-gated API exists before phase 7.

Re-entrancy: decision methods run while the view is borrowed and must not call into it. In Ferrite a
delegate invoked from inside `with_state` must not call `with_state` again ("browser state
re-entered"), so its inputs must come from data the delegate owns.

## 3. Navigation, history, origins

- **Schemes.** `http`, `https`, `about:blank`, `file:` (config + delegate, unchanged), and `data:`
  only for cause `Embedder`. Everything else, including `javascript:`, is `UnsupportedScheme`.
- **Responses.** `text/html` renders; `text/plain` renders as a synthesized `<pre>` document; other
  types fail with `NotRenderable { mime }` (the embedder may download). Without `Content-Type`,
  sniff per WHATWG MIME Sniffing (subset: HTML signatures, else text if no binary bytes);
  `nosniff` disables it. Stylesheets require `text/css`; images are sniffed by signature. Encoding
  stays UTF-8 (`encoding_rs` later).
- **Redirects.** Max 20, else `TooManyRedirects`. History stores the final URL.
- **Errors.** The current document stays on `LoadFailed`. The embedder may call
  `View::load_error_page(html, failed_url)`: it commits an entry showing `failed_url` with an opaque
  origin; reload retries the real URL. The engine ships no error page.
- **History.** `HistoryEntry { url, source, document: DocumentSeq, scroll }`. Back/forward restore
  scroll (today `go_back` resets it). Traversal within one document only scrolls. No bfcache or
  HTTP cache: traversal refetches.
- **Fragments.** A URL differing only in fragment: new entry, no fetch, scroll to `id` (else
  `a[name]`), `UrlChanged` with a new `nav`, no `LoadFinished`.
- **Origins.** URL Standard tuple for http(s). Opaque for `data:`, each `file:` document, and
  embedder `about:blank` (a link to `about:blank` inherits the initiator's origin).
- **`load_html(html, base_url)`** (closes the known risk in ENGINE_ARCHITECTURE.md): `base_url`
  serves URL resolution and display; the origin is **opaque**. Internal pages that need privileges
  use `load_html_with(LoadHtml { origin: DocumentOrigin::FromBaseUrl, .. })`.
  `file:` subresources need `allow_file_urls` and a `ResourcePolicy` allow, and are never loaded by a
  non-`file:` document, whatever the policy says.

## 4. Subresources

- **Stylesheets.** Replace `lode_css::author_stylesheets` with `author_stylesheet_sources(doc) ->
  Vec<SheetSource>` (`Inline(String)` / `External(Url)`, tree order, `<base href>` honoured). One
  slot per source keeps cascade order independent of arrival order. Sheets known at parse time block
  rendering for up to 2 s. Arrival triggers a full restyle and relayout, coalesced per `pump()`.
  No `@import`.
- **Images.** `image` with features `png`, `jpeg` (zune-jpeg), `gif` (first frame). `jpeg-decoder`
  alone was rejected (maintenance mode; `image` gives one `Limits` API). Decoded on the decode thread
  to premultiplied RGBA in `Arc<DecodedImage>`.
- **Web fonts (`@font-face`, done in part).** `lodestone::fonts` is the third subresource kind next to images
  and sheets, with destination `Font`: `lode_css::Stylesheet::font_faces(viewport)` gives the rules (their `url()`s are
  resolved against the sheet URL by the sheet parser), a face is only requested when a computed `font-family` names its
  family, `data:` / `file:` load during the style pass (so the first layout already has them), `http(s)` on the worker
  pool through the same `Fetcher`, `ResourcePolicy` and `lode_net::policy` as images (mixed content blocks instead of
  upgrading). Workers read the body under `MAX_FONT_BYTES` and validate it with `lode_text::WebFont::parse` (TrueType,
  OpenType, WOFF 1.0), so the embedder thread only registers a validated face. `font-display` behaves as `swap`: the
  fallback is drawn until the face arrives, then `pump()` drops the shaped-text cache, marks a relayout and invalidates
  a frame, and `LoadFinished` waits for pending fonts like for images. Each page has its own `FontContext` fork. Not in
  part 1: WOFF2, `local()`, font collections, variable axes, `font-stretch` matching, metric overrides.
- **Layout.** `box_gen` emits `InlineItem::Replaced { node, style }` for `<img>`; `layout` gains an
  input `&dyn ReplacedSizes`. Used size: CSS `width`/`height`, else attributes, else intrinsic, else
  0×0 (no alt text in phase 6). One unbreakable piece on the baseline. Block images: M3.7b.
- **Paint.** `DisplayItem::Image { rect, image: ImageKey }`; rasterize takes `&dyn ImageStore` and
  uses tiny-skia `draw_pixmap`, bilinear.

| Limit (per document unless noted) | Value |
|---|---|
| Document / stylesheet / encoded image bytes | 16 MiB (existing) / 4 MiB / 16 MiB each |
| Subresource bytes total; requests | 128 MiB; 1024 |
| Web font body; web fonts per page | 16 MiB; 64 MiB (256 declared rules, 256 faces) |
| Concurrent fetches | 6 per view; `network_threads` per engine |
| Decoded image | ≤ 16384 px per side and ≤ 2^25 px, checked from the header before allocating |
| Decoded images total | 512 MiB; then new images fail (no eviction yet) |
| Redirects; time | 20; connect 30 s, read 30 s, total 120 s |

## 5. Input and hit testing

**Contract change.** Inline elements are flattened today (`Builder::collect` in
`crates/lode-layout/src/box_gen.rs`). `TextFragment.node` alone would let a link be found by walking
DOM ancestors of a hit text node, but misses inline geometry (padding, `<img>` in `<a>`), focus rings
and inline backgrounds. Proposal:

```rust
pub struct InlineFragment { pub node: NodeId, pub rect: Rect } // per inline element per line
pub struct LineBox   { /* existing */ pub inline_boxes: Vec<InlineFragment> }
pub struct LayoutBox { /* existing */ pub overflow: Rect }      // border box ∪ descendants
```

`box_gen` records per inline formatting context a table of inline elements (parent link, style);
each `InlineItem` stores its nearest inline ancestor's index. `finish_line` (`inline.rs`) unions the
x-ranges of each element's descendant fragments on the line; height is the element's content area
(ascent + descent around the baseline). Empty inline elements get no fragment. `overflow` is needed
because children overflow parents (negative margins, long lines), so border boxes cannot prune.

**Hit test.** `lode_layout::hit_test(&LayoutTree, Point) -> Option<Hit { node, inline_ancestor }>`:
iterative, reverse painting order, pruned by `overflow`; inside a box, the line containing y, then the
innermost inline or text fragment containing x, else the box's node. Hit testing on the display list
was rejected for now (items carry no node ids; without clipping the layout tree is exact). With
overflow clipping it moves to a hit-test list built beside the display list.

```rust
InputEvent::PointerMove { x, y }                        // viewport CSS px
InputEvent::PointerDown { x, y, button, modifiers } / PointerUp { .. }
InputEvent::Key { key: Key, modifiers, pressed }        // Tab, Enter, arrows, PageUp/Down, Home, End, Space, Char
```

- **Move**: hit test at `(x, y + scroll_y)`, nearest `a[href]` ancestor; emit
  `CursorChanged { Default | Pointer | Text }` and `HoveredLinkChanged { url }` on change only.
- **Activation**: primary down and up on the same link; `href` resolved against the base URL.
  Ctrl/Meta, middle button or `target=_blank` emit `OpenInNewViewRequested { url, disposition }`
  (cf. Ferrite's `on_open_urlfrom_tab`); otherwise navigate with `LinkClick`, initiator = document
  origin, through `navigation_request` (where Ferrite's `scheme::navigation_allowed` applies).
- **Focus**: `focused: Option<NodeId>`; Tab/Shift-Tab cycle `a[href]` in tree order and scroll into
  view; Enter activates; the ring is an engine overlay over the `InlineFragment`s (`:focus` is not in
  the selector subset).
- **Scroll keys**: arrows 40 px, PageUp/PageDown/Space a viewport minus 10%, Home/End.
- **Scroll containers** (done, `crates/lodestone/src/scroll.rs`, `lode_layout::scroll`): boxes with
  `overflow-x/y` of `auto | scroll | hidden` keep an offset per element (page-side map keyed by
  `NodeId`, clamped to the scrollable overflow area minus the padding box, re-clamped after every
  layout, kept across restyle and relayout, dropped with the page). The display list and hit map
  are built from `lode_layout::apply_scroll` (a copy of the layout tree whose scrolled content is
  translated inside the unmoved clip, like `apply_sticky`), so painting and hits agree.
  `InputEvent::WheelAt { x, y, delta_x, delta_y }` scrolls, per axis, the innermost
  `auto | scroll` box under the pointer that can still move in that direction, then its ancestors,
  then the page (vertical only); `hidden` is scrollable by `View::set_scroll_offset_of` only
  (`View::scroll_offset_of` reads). `InputEvent::Wheel { delta_y }` stays page-only. Scroll keys
  act on the innermost container around the focused element (chaining for arrows, Page and Space;
  Home/End without chaining), else the page. Tab focus scrolls the element into view through all
  its container ancestors and the page (nearest edge); fragment targets are aligned to the top of
  each. No scrollbars are drawn and no gutter is reserved. Not done: scrollbar painting and
  dragging, `scroll-behavior`, `overscroll-behavior`, scroll snap, `scrollIntoView` options,
  `overflow-anchor`, containers inside transforms keep working only through the untransformed
  extent, the DOM ancestor chain is used instead of the containing-block chain for chaining.
- **Deferred**: selection, drag, touch, IME, context menus (the embedder can call
  `View::hit_test_link(x, y)`).

## 6. Display list

- **Culling index**: items bucketed in 512 px vertical bins (sorted index lists); rasterization
  visits bins overlapping the viewport and merges indices to keep painting order. Cost follows
  visible items instead of document size (today linear, `rasterize_viewport` in
  `crates/lode-paint/src/lib.rs`). An R-tree was rejected: pages are tall and narrow.
- **Clip/scroll nodes**, built together with `overflow`: tables `clips`, `scrolls`; each item gets
  `clip: u16, scroll: u16`. Scrolling a container then updates a table instead of rebuilding.
- **CPU raster stays** (D4, reftest determinism). Every scroll re-rasterizes the viewport; M3.11
  measures this at 1920×1080 and decides on a tall backing buffer or wgpu from that number.

## 7. Milestones

| Task | Content | Tests |
|---|---|---|
| M3.0 (**done**) | `pump()`, waker, `NavigationId`; loads still synchronous inside `pump()` | Event order with ids; stale results dropped. Done: `View::pump(now) -> PumpStatus { next_wakeup, wants_frame }` (`#[non_exhaustive]`; `next_wakeup` is always `None` until timers exist), `View::set_waker(Arc<dyn Fn() + Send + Sync>)` (stored on the view, coalesced until the next pump; it is per view, not `Engine::set_waker` as sketched in section 2, because nothing is shared between views yet). `NavigationId` is returned by `load_url`, `load_html` and (as `Option`) `reload`, `go_back`, `go_forward`, and carried by `NavigationStarted`, `UrlChanged`, `LoadFinished` and `LoadFailed`. A request queues the navigation and `pump()` performs only the newest; older ones end with `LoadFailed { error: Aborted }` and nothing else of them happens (no delegate call, no history entry). `LoadMode::Immediate` (the default) runs the queued navigation before the request call returns, so existing callers and the reftests are unchanged; `LoadMode::Deferred` (used by `lode-shell`) leaves it to `pump()`. `stop()` is still a no-op: there is nothing in flight yet. |
| M3.1 | **Done.** `lode-net`: policy, origins, `data:`, `file:` moved, `Fetcher`, `MockFetcher` | Policy tables (schemes, ports, mixed content, `file:`); `data:` cases |
| M3.2 | **Done** (with deviations below). Pool, async navigation, cancellation, `stop()`, limits | Barrier mock: stop → `Aborted`; new nav cancels old; view dropped mid-load; size limit. Done: `Engine::create_view_with(config, ViewServices { delegate, fetcher: Option<Arc<dyn Fetcher>>, policy: Option<Arc<dyn ResourcePolicy>> })` (`create_view` unchanged); `ResourcePolicy` (`Send + Sync`, `resource_request(&ResourceRequest) -> ResourceDecision`) is defined but nothing consults it until M3.6. The `Engine` owns a fixed pool of 4 threads (`lode-net-N`, started on the first network load, bounded queue of 16, no join); a full queue fails the load with `LoadError::Network("network busy ...")`. In `Deferred` mode an `http(s)` navigation: delegate, URL policy, `NavigationStarted`, then the fetch and the body read (`max_document_bytes`, 120 s deadline, cancel token) run on a worker; the next `pump()` that finds the result decodes, parses, builds the page, records history and queues `UrlChanged`/`TitleChanged`/`FrameInvalidated`/`LoadFinished` with the id; the view's waker is called from the worker once the result is queued. In `Immediate` mode the same fetch runs inline and the request call blocks. A new request, `stop()` or dropping the view sets the cancel token; the old navigation gets one `LoadFailed { Aborted }` at that moment (not at the next pump) and its late result is dropped; `stop()` also aborts queued navigations and leaves page, history and scroll alone. Without a fetcher `http(s)` fails with `UnsupportedScheme`. New `LoadError` variants (the enum is now `#[non_exhaustive]`): `Blocked(String)`, `Network(String)`, `TimedOut`, `NotRenderable { mime }`, `RedirectNotSupported { status }`. **Deviations:** (1) no redirects at the time (a 3xx failed with `RedirectNotSupported`, since removed: M3.3 wired the driver into `fetch_document` in `crates/lodestone/src/net.rs`). (2) URL policy for the document runs on the embedder thread before the delegate (pure and instant), not on the worker. (3) Only `text/html` and `application/xhtml+xml` (or no `Content-Type`) render, anything else is `NotRenderable`; `text/plain` and sniffing came with M3.3 (below); the header's charset is ignored (the bytes are sniffed). (4) `file:`, `about:blank` and `load_html` stay synchronous inside `pump()`; top-level `data:` is still `UnsupportedScheme`. (5) The waker is per view (as in M3.0), the pool per engine; `network_threads` is a constant (4), not configuration. (6) No `User-Agent` yet (no config for it); `Accept` is set. |
| M3.3 | **Done**, wired into `View` navigation (see "M3.3 as wired" below). Redirect driver, per-hop decisions, sniffing | Redirect to `file:` denied; loop; `nosniff`; text/plain |
| M3.4 | **Done**: the fetcher (`HttpFetcher`, feature `http-client`) and the shell `--allow-network` flag (see "M3.4 as wired") | Local `TcpListener` (no internet in CI); self-signed cert fails; no verification switch in API |

**M3.3 as built** (`lode_net::redirect`, `lode_net::sniff`; wired into `View` navigation, see below):
`fetch_with_redirects(fetcher, request, PolicyContext, hook, FetchLimits) -> FinalResponse`.
Deviations and details:
- The hook is a closure `FnMut(&RedirectHop) -> HopDecision` (the stand-in for `ResourcePolicy` and
  `navigation_request`); it runs for redirect hops only, after URL policy and after a mixed-content
  upgrade, so it sees the URL that would be requested. A veto is `Blocked(BlockReason::Embedder)`.
- URL policy also runs on the first URL (an `http:` image on an `https:` page is upgraded there).
- Redirect targets must be `http(s)` (Fetch Standard), so a redirect to `file:` is
  `Blocked(FileAccess)` even when the embedder started the request, and `data:`, `javascript:`
  and others are `Blocked(UnsupportedScheme)`.
- A 3xx without a usable `Location` is `FetchError::BadRedirect` (the Fetch Standard returns the
  3xx as is). New `FetchError::TooManyRedirects` after 20 followed hops (the loop detector).
- The fragment is inherited when `Location` has none. `Referer` is recomputed per hop from
  `PolicyContext::referrer_source`. `GET` is the only method, so 303 changes nothing.
- `FinalResponse` has `url`, `chain` (URLs requested before it) and `read_body()` under the
  fetch's size limit, deadline and cancel token.
- Sniffing subset: `nosniff`; documents (declared `text/html` and `text/plain` as declared, a
  missing or unknown type sniffed: HTML signatures, image signatures, text-or-binary); images
  (PNG, JPEG, GIF, WebP, BMP signatures; under `nosniff` the declared type must match); stylesheets
  (`text/css`, or no type without `nosniff`). Not done: audio/video/font/archive/PDF/XML
  signatures, quirks-mode stylesheet leniency.

**M3.4 as built** (`lode_net::HttpFetcher`, cargo feature `http-client`, off by default):
ureq 3 with `rustls-no-provider`, rustls 0.23 with `ring` and `rustls-platform-verifier`; no
`webpki-roots`, no `aws-lc-rs`. Redirects, proxies and cookies are off in ureq. gzip, deflate (zlib
or raw) and br are decoded here with `flate2` (`miniz_oxide`) and `brotli-decompressor` instead of
ureq's own features (ureq has no deflate); decoding is streaming, so the caller's body limit counts
decoded bytes. Tests use local `TcpListener` servers, including a TLS server with a self-signed
certificate that must fail with `UnknownIssuer`. CI needs `--features http-client` to run them.
| M3.5 | **Done**: History scroll restore, fragments, error pages, `load_html` origin (as wired: below) | Fragment nav does not fetch; back restores scroll; error-page reload retries |
| M3.6 | **Done** (with deviations below); **asynchronous loading done** (part 2). Stylesheets, `ResourcePolicy`, `ResourceBlocked`, blocking timeout | Cascade order under reversed arrival; blocked sheet; timeout (`tests/async_stylesheets.rs`) |

**M3.6 as built** (`crates/lodestone/src/stylesheets.rs`; `lode_css::author_stylesheets_with`, `parse_stylesheet_gated`,
`Stylesheet::imports`). `<link rel=stylesheet href>` and `@import` load from `data:`, `file:` and the view's `Fetcher`
(through `fetch_with_redirects`, destination `Style`, `Accept: text/css,*/*;q=0.1`); the URL policy, then `ResourcePolicy`
(also per redirect hop) decide; a policy block queues `ViewEvent::ResourceBlocked { nav, url, destination }` (once per URL
and page, after `TitleChanged` and before `Diagnostics`). **Asynchronous loading (part 2).** In `LoadMode::Deferred` an
`http(s)` sheet is fetched on the worker pool (cancel token and generation as for images, at most 6 fetches in flight per
view, `ResourcePolicy` asked on the worker, per hop) and applied by `View::pump`: the author sheets are collected again
from the document in tree order (the "`SheetSource` slot" is the document position itself), so a late sheet sits at its
place and a late sheet's `@import`s are discovered on arrival, load asynchronously and keep their position in the import
tree. Arrival marks the sheets dirty (the restyle/relayout path of the mutation log), queues `FrameInvalidated`, and
`LoadFinished` is queued after the rendering update of the last arrival (`View::pending_subresources()` counts pending
sheets as well as images). **Render block:** the first paint of a page waits for the sheets pending at the build, up to
`BLOCKING_TIMEOUT` (2 s from the start of the build, compared with the `now` that `pump` receives): until then
`View::render` returns a blank frame, no `FrameInvalidated` is queued and `PumpStatus::next_wakeup` is the deadline; after
it (or when all arrived) the page paints with what has arrived and later sheets restyle it. `stop()` gives pending sheets
up (counted failed, the blocked page is released); a new navigation cancels them when the new page replaces the old one.
`LoadMode::Immediate` (the default, used by tests and `load_html`) stays deterministic: `http(s)` sheets are fetched
inline on the calling thread inside the build (also for `<link>` mutations), one after the other, with the 2 s budget
shared by all of them; a sheet not yet started when the budget is gone is handed to the pool and restyles the page on
arrival (it was dropped before), one that times out mid-fetch fails. `data:` and `file:` sheets are always read inline.
Each arrival collects (and parses) all sheets again, bounded by the 256-sheet and 4 MiB caps and coalesced per pump.
**Deviations:** (1) not done: no `<link>` `load`/`error` events (no scripting), no `rel=preload`, an `alternate`
sheet is not loaded. (2) The render block applies to the first paint of a page only; a `<link>` inserted later never blocks. (3) the blocked first frame is a white page, not the previous page. (4) `@import` is supported
(the design said no): at the top, `@charset` allowed first, optional media list; `layer()` and `supports()` drop the
import; 8 levels, 256 sheets per page (every use counts), cycles skipped. (5) `media` on a link or import does not
skip loading: the sheet is parsed and gated like an `@media` block, so it follows the viewport (resize) without a
reload. (6) `<link>` changes by DOM mutation re-resolve the sheets; URLs seen before are not fetched again (a per-page
cache). (7) `<base href>` is honoured (first `<base href>` in tree order; a `data:` / `javascript:` or unparsable value falls back to the document URL); `url()` in a sheet resolves against the sheet's own URL, in `<style>` against the base; `@import` in `<style>` elements is loaded too. (8) Network sheets need a 2xx status and a `text/css` type if one is named (a missing
type is accepted); `data:` and `file:` sheets are not type-checked. (9) UTF-8 only, BOM removed; `@charset` and the
HTTP charset are ignored. (10) Stylesheet bytes count toward the 128 MiB total and the request count toward 256 sheets
separately from images.

| M3.7 | **Part 1 done (no network):** `lode-image` decoder with limits, `<img>` from `data:` and `file:`, replaced inline and block layout, `Image` item, resource map by URL, `image_decode` fuzz target. **Part 2 done:** `http(s)` images and `background-image` fetched on the worker pool through the view's `Fetcher` and decoded on the worker, relayout on arrival (`pump`), at most 6 fetches in flight per view, cancelled by a new navigation or `stop()`, `ResourcePolicy` asked per hop, `LoadFinished` waits for pending images, `View::pending_subresources()`; tests in `crates/lodestone/tests/http_images.rs`. Background images from `data:`/`file:` came earlier. WebP is decoded too, as D10 lists it. | PNG reftest; header claiming 100k×100k rejected before allocation; corrupt files |
| M3.8 | **Done**: inline hit testing and `pointer-events`. Built on the paint-order `HitMap` (per-line text and inline-box fragments between the display list's clips) instead of a layout-tree `hit_test` with `InlineFragment` / `LayoutBox.overflow`: clips, transforms, rounded corners and z-order were already exact there. `TextFragment` and `InlineBoxFragment` gain `hittable`. `HitTestResult` gains `text` and `link`. | Links, nested spans, multi-line links, overflowing children, `pointer-events`, scroll |
| M3.9 | **Done** (`crates/lodestone/src/pointer.rs`): `InputEvent::Pointer*`, `CursorChanged`, `HoveredLinkChanged`, `OpenInNewViewRequested`, `NavigationCause::LinkClick`, `:hover` / `:active` / `:link` in the selector engine (state held in `lode_dom::Document`, logged as `Mutation::State`), `cursor` and `pointer-events` properties. Followed links: `http`, `https`, `file` only; `data:` stays embedder-only per D10. Shell window mode wired. | Click → `LinkClick`; down/up on different links; Ctrl-click |
| M3.10 | **Done** (`crates/lodestone/src/keyboard.rs`): `InputEvent::Key`, `View::focused_id`, focus held in `lode_dom::Document` (`:focus`, `:focus-visible`, `:focus-within` in the selector engine), Tab order with `tabindex`, Enter activation, scroll keys, UA ring `:focus-visible { outline: 2px solid #1A73E8 }` instead of an overlay; no `FocusChanged` event. Shell keys wired. | Tab order and wraparound; ring pixels (`tests/keyboard.rs`) |
| M3.11 | Bin index, raster timing | Identical pixels with/without index (random lists); timing recorded |
| M3.12 | Security review; fuzz `data:`, sniffer, image decode, redirects; docs | Fuzz runs recorded; SECURITY_MODEL updated |

**M3.3 as wired** (`crates/lodestone/src/net.rs`, `lib.rs`; tests in `crates/lodestone/tests/redirects.rs`):
- `fetch_document` calls `fetch_with_redirects` with `Initiator::Embedder`, destination `Document`
  and the 20-hop limit, on the worker (Deferred) or inline (Immediate). The final URL becomes the
  page URL, the `UrlChanged`/`LoadFinished` URL and the history entry (back, forward and reload
  then request the final URL directly). `RedirectNotSupported` was removed; `TooManyRedirects` is
  new. A redirect to `file:`, `data:`, `javascript:` or a bad port is `LoadError::Blocked`; a
  3xx without a usable `Location` is `LoadError::Network("bad redirect: ...")`.
- **Delegate:** `navigation_request` is `!Send`, so it cannot run per hop on a worker. It runs on
  the embedder thread for the first URL before the fetch and, if redirects changed the URL, for
  the final URL after the fetch (same `cause`; a deny is `LoadError::Denied`). Intermediate hops
  and the final request are therefore already made when the delegate vetoes the final URL; only
  URL policy runs per hop. There is no `Redirected` event and no `NavigationCause::Redirect` yet.
- **Sniffing:** `sniff_document` on the final response (declared type, `nosniff`, the first
  1445 bytes). `text/html` and `application/xhtml+xml` render as HTML; `text/plain` renders as an
  HTML string `<pre>` document built by escaping the text (`&`, `<`, `>`, `"`, `'`) and parsed
  normally, with `pre-wrap` so long lines wrap and a doubled leading line feed so none is lost to
  the parser; a missing type is sniffed (HTML signature, else text, else binary); everything else,
  including images as documents (not implemented), is `NotRenderable { mime }`. The header's
  charset is still ignored (BOM and `<meta>` prescan decide the encoding).
- **Error page (M3.5, partly):** `EngineConfig::error_pages` (default off, so an embedder that
  renders its own page or keeps the old page is unchanged). When on, a failed top-level
  navigation other than `Aborted`, `Denied` or an invalid URL commits a built-in page (title
  "Page failed to load", the failed URL and the error text, escaped; no subresources, no script)
  after `LoadFailed`, with the failed URL as page URL and no `LoadFinished`. The history entry
  keeps the real URL as a normal URL entry, so reload retries it and back/forward work.

**M3.5 as wired** (`crates/lodestone/src/fragment.rs`; tests in `crates/lodestone/tests/fragments.rs`):
- `HistoryEntry` gains `doc` (entries that differ only in the fragment share a document number;
  a re-fetch gives all entries of the old number the new one) and `scroll` (saved when the entry
  is left, in `commit_page` and on same-document navigation).
- **Fragments:** `run_pending_navigations` first tries `try_same_document`: a `Push` (cause
  `Embedder` or `LinkClick`, source URL, URL has a fragment, equal to the page URL except the
  fragment) or a `BackForward` traverse to an entry with the same `doc`. The delegate is asked
  (deny: `LoadFailed { Denied }`); then the entry is pushed (an identical URL replaces the
  current entry instead), `Page.url` changes, the view scrolls and `UrlChanged { nav }` is the
  only navigation event (plus `FrameInvalidated` if the scroll moved). Nothing is rebuilt
  (`debug_counters` unchanged). The new entry keeps the source of the current one, so a
  `load_html` document stays a string document. Target: `id` as written, then percent-decoded,
  then the first `a[name]`; empty, `top` and missing scroll to the top (the spec does nothing for
  a missing target; here loading and clicking agree). Position: top of the border box, or of the
  next box or text in tree order for an element without one.
- **Scroll restore:** `record_history` sets the scroll after every commit: back/forward restore
  `entry.scroll` (clamped), other navigations and reload use the fragment target or 0. Reload does
  not keep its old position (the design is silent; it matches the earlier behaviour).
- **`load_html` origin:** `View::document_origin()` is opaque for `load_html` documents and error
  pages, else `Origin::of(url)`. Reported only: stylesheets and images still use the document URL
  as initiator, so no policy outcome changed; `file:` access is still `allow_file_urls` plus the
  delegate. No `load_html_with` / `DocumentOrigin::FromBaseUrl` yet.
- **`View::load_error_page(html, failed_url)`:** commits at once (any `LoadMode`; no delegate
  call, in-flight loads are cancelled), pushes an entry for `failed_url` with source URL (reload
  and back/forward fetch the real URL), opaque origin, `UrlChanged` without `LoadFinished`.

**M3.4 as wired:** `lode-shell --allow-network` (off by default) builds a
`lode_net::HttpFetcher` and passes it as `ViewServices::fetcher`. The shell depends on `lode-net`
with `features = ["http-client"]` unconditionally (the code is in the binary, but it is only
reachable with the flag, and the library crate `lodestone` has no networking feature or default),
so a workspace build also compiles and tests the `http-client` code of `lode-net`. Without the
flag an `http(s)` URL is refused before any connection, with a message that names the flag. A
headless render (`--png`) loads with `LoadMode::Immediate`; a window uses `Deferred` and the view
waker posts a winit user event so the event loop pumps when a worker's result is ready. Tests
(`shell/tests/cli.rs`) run the binary against a local `TcpListener` server (redirect, `text/plain`,
refused connection).

**Images over `http(s)`:** done in M3.7 part 2, see the M3.7 row and `crates/lodestone/src/images.rs`.

## 8. Ferrite integration needs (phase 8, only with approval)

A `Fetcher` per request context on Ferrite's own HTTP stack (it relies on CEF for cookies today,
so it needs its own cookie store: the largest piece); a `ResourcePolicy` wrapping
`Blocker::should_block`, `is_excepted` and `count_blocked`; a delegate mapping to
`scheme::navigation_allowed` and `mcp::navigation_ok`; a waker posting to the CEF UI thread and
pumping from a `later` closure; and presenting `Frame`s inside CEF Views (already an open problem).

## Answered questions (2026-12-06)

The owner approved networking and left the dependency choice and the process model to the lead
(D10 and D12 in [../DECISIONS.md](../DECISIONS.md)). The former open questions are settled as
follows. A policy answer can still be changed by the owner.

1. `http-client` is **not** a default feature. The shell enables it, and an embedder such as
   Ferrite either enables it or supplies its own `Fetcher`. A library build without it has no
   network code.
2. HTTP/1.1 only is accepted for phase 6 (D10). HTTP/2 comes later as a second `Fetcher`.
3. The engine defines an embedder `CookieStore` trait. A built-in implementation on
   `cookie_store` and `psl` lands behind a feature when phase 7 needs `document.cookie` (D10).
4. Mixed-content images on an HTTPS page are **upgraded** to HTTPS, as Mixed Content Level 2
   does for upgradeable content. If the upgraded load fails, the image is not shown. Stylesheets
   and other blockable content over HTTP are blocked.
5. The engine ships a minimal built-in error page (no subresources, no script, the failing URL
   escaped as text). The delegate can replace it.
6. The limits are accepted as starting values. Decoded images that the current document no
   longer references are dropped on navigation. Eviction within one page waits for a measured
   need.
7. Embedder-initiated top-level `data:` navigations stay allowed. Navigations to `data:` started
   by page content (links, forms, later script) are blocked, as in current browsers.
8. Process isolation is out of scope for phase 6. The boundaries are kept message-shaped so the
   sandboxed renderer of phase F can be added (D12).
