# Engine architecture

## Status

Last updated: 2026-12-05

- Crate layout and data flow: **Implemented** (minimal scope, milestone 1)
- Embedding API (`lodestone` crate): **Implemented** (minimal scope: synchronous loads of local
  files and HTML strings, no networking, no input other than wheel scrolling)
- Resource loading, navigation, input: navigation (history) **Implemented**; networking, subresources
  and pointer or keyboard input **Planned** (phase 6)
- JavaScript: **Planned** (phase 7)
- Ferrite integration: **Planned** (phase 8, requires explicit approval)

## Goals and non-goals

Goal: a small, understandable engine written in this repository, with each stage testable on its
own and output that is deterministic enough for reference-image tests.

Non-goals for now: web compatibility, JavaScript, networking, a sandbox, GPU rendering.

## Crates

| Crate | Role | Status |
|---|---|---|
| `lode-dom` | Arena DOM. `Document` owns nodes; `NodeId` is an index. No `Rc`/`RefCell`. Detached nodes stay in the arena. | **Implemented** |
| `lode-html` | WHATWG-style tokenizer state machine and a simplified tree builder that writes into `lode-dom`. | **Implemented** (minimal scope) |
| `lode-css` | CSS Syntax 3 tokenizer and parser, selector subset, cascade, inheritance, computed values. Includes the UA stylesheet. | **Implemented** (minimal scope) |
| `lode-text` | Bundled DejaVu faces, font selection, shaping (harfrust), metrics and glyph outlines (skrifa), UAX #14 line-break opportunities (unicode-linebreak), right-to-left shaping. | **Implemented** (minimal scope) |
| `lode-layout` | Box generation (anonymous blocks), CSS 2.1 block layout with margin collapsing, inline text with greedy line breaking, whitespace processing, `text-align`. | **Implemented** (minimal scope) |
| `lode-image` | Bounded image decoding (PNG, JPEG, GIF first frame, WebP) to premultiplied RGBA8 with `image` 0.25 (no default features, D10); size limits checked from the header before allocating. | **Implemented** (phase 6 M3.7 part 1) |
| `lode-paint` | Display list (solid rectangles, borders, text runs), CPU rasterization with tiny-skia to RGBA, PNG encode/decode, image diff for reftests. | **Implemented** (minimal scope) |
| `lode-net` | Network policy without transport (phase 6, M3.1): `Origin`/`Site`, URL policy (schemes per destination, bad ports, mixed content, `file:` and `data:` gating), `FetchRequest`/`FetchResponse`/`Fetcher`, `CancelToken`, `MockFetcher`, bounded body reading, `data:` decoding, the `file:` loader, referrer policy, limits. Plus the redirect driver, MIME sniffing and `HttpFetcher` (feature `http-client`, ureq + rustls). `lodestone` uses its `Fetcher` for async navigation (M3.2); the redirect driver and `HttpFetcher` are not wired in yet. | **Implemented** (M3.1–M3.4) |
| `lodestone` | Public embedding API: `Engine`, `EngineConfig`, `View`, `ViewConfig`, `EmbedderDelegate`, `ViewEvent`, `Frame`. Re-exports `Url`. | **Implemented** (minimal scope) |
| `lode-shell` (in `shell/`) | Test host: render a file to PNG, or show it in a window (winit and softbuffer). | **Implemented** (minimal scope) |

Crates intentionally not created yet: `lode-platform` (windowing and
platform glue; the shell currently holds the window code), `lode-js` (JavaScript). They are added
when phases 6 and 7 need them.

## Pipeline

```
HTML text
  -> lode-html        tokenizer + tree builder
  -> Document          lode-dom arena
  -> lode-css         UA sheet + <style> sheets -> cascade -> StyledDocument
  -> lode-layout      box tree, block and inline layout (uses lode-text for shaping and metrics)
  -> LayoutTree
  -> lode-paint       display list -> CPU rasterization
  -> DisplayList -> Frame (RGBA, optionally PNG)
```

## Dependency graph

- `lode-dom` <- `lode-html`
- `lode-dom` <- `lode-css`
- `lode-text` (standalone)
- `image` <- `lode-image`
- `lode-dom`, `lode-css`, `lode-text`, `lode-image` <- `lode-layout`
- `lode-layout`, `lode-css`, `lode-text`, `lode-image` <- `lode-paint`
- `lode-net` (depends on `url` only; standalone)
- all engine crates <- `lodestone` (`lode-net` supplies the `file:` loader, the `data:` decoder and the URL policy for images; `lode-image` the decoder)
- `lodestone` <- `lode-shell`

Internal types (DOM, style and layout structures) are not part of the public API. The public
API is in `crates/lodestone/src/lib.rs`.

## Embedding API

Principles:

- `Engine` and `View` are `!Send`. They are used on the embedder's thread. `FontContext` is shared
  between views through an `Arc` and is itself thread-safe.
- Threads (M3.2): the embedder thread owns `Engine`, `View`, the delegate, history and the page.
  An `http(s)` document is fetched on a worker of the engine's fixed pool: 4 threads named
  `lode-net-0` to `lode-net-3`, started on the first network load, fed by a bounded queue (16
  jobs), plain `std::thread` and `mpsc`, no async runtime. A worker runs only the `Fetcher` and the
  limited body read, holds clones of `Arc`s (fetcher, cancel token, result sender, waker hub) and
  never the view. Results come back on the view's channel and are committed by `View::pump`, which
  drops results of cancelled navigations. At most one navigation per view is in flight. Pool
  threads exit when the engine and all its views are gone; they are never joined. `file:`,
  `about:blank` and `load_html` stay synchronous inside `pump()`; in `LoadMode::Immediate` an
  `http(s)` load runs inline on the calling thread and blocks until done. The worker's fetch goes
  through the redirect driver of `lode-net` (policy per hop) and sniffs the response; the page is
  committed under the final URL. The delegate is asked on the embedder thread, before the fetch
  (first URL) and after it (final URL, only if redirects changed it).
- Events are queued. The embedder drains them with `view.drain_events()`.
- No re-entrant callbacks into the embedder while a view is borrowed.
- The exception is the decision method of `EmbedderDelegate`. It must not call back into the view.

Usage surface (as implemented):

```
Engine::new(EngineConfig { allow_file_urls, max_document_bytes })
  .create_view(ViewConfig { width, height, scale_factor }, Box<dyn EmbedderDelegate>) -> View

View::load_url(&str), View::load_html(html, base_url: Url)
View::go_back(), go_forward(), can_go_back(), can_go_forward(), reload()
View::stop()            // no-op: loads are synchronous
View::resize(ViewConfig)
View::send_input(InputEvent::Wheel { delta_y })
View::render() -> Frame // straight-alpha RGBA8; Frame::to_png()
View::drain_events() -> Vec<ViewEvent>
View::title(), url(), scroll_y(), document_height(), html_source()
```

Defaults: `allow_file_urls` is `false`; `max_document_bytes` is 16 MiB. `AllowAll` is a delegate
that allows every navigation the configuration permits.

Supported URLs: `about:blank`, and `file:` when enabled in the configuration and allowed by the
delegate. The delegate is consulted again on back, forward and reload. Other schemes (`http`,
`https`, `data`, ...) fail with `LoadError::UnsupportedScheme`.

Events for a successful load, in order: `NavigationStarted`, `UrlChanged`, `TitleChanged` (only if
the title changed), `Diagnostics` (only if there were HTML or CSS errors), `FrameInvalidated`,
`LoadFinished`. A failed load emits `LoadFailed { nav, url, error }`. The navigation events carry
the `NavigationId` that `load_url`, `load_html`, `reload`, `go_back` and `go_forward` return.

View lifecycle: a load request queues a navigation. `View::pump(now)` performs the newest queued
navigation (older ones are dropped with `LoadFailed { error: Aborted }`) and then runs one coalesced
rendering update for all document changes made since the last pump (`View::mutate`, the
embedder and test interface for what scripts will do): at most one restyle, relayout and display
list build, and no work at all when nothing changed. `View::render(&mut self)` runs the same
rendering update before it rasterizes, so a frame is never stale. `LoadMode::Immediate` (default)
runs a queued navigation before the request call returns; `LoadMode::Deferred` leaves it to
`pump()`, which is how an embedder with an event loop uses it (with `View::set_waker` to learn
when to pump, and `PumpStatus::wants_frame` to learn when to render). Accessors such as `title()`
and `hit_test()` show the state of the last navigation or update. `View::debug_counters()` counts
restyles, relayouts and display-list builds for tests.

Errors (`LoadError`): `InvalidUrl`, `UnsupportedScheme`, `FileAccessDisabled`, `Denied` (the
delegate refused), `TooLarge`, `Io` (includes `not a regular file` for directories, devices and
FIFOs).

Back and forward restore the scroll position each history entry had when it was left (a
re-fetched page after layout; fragment entries without a rebuild). Reload and new navigations
start at the top or at the URL's fragment target. A navigation that only changes the fragment
is same-document: no fetch, no rebuild, `UrlChanged` only (no `NavigationStarted` or
`LoadFinished`). `View::load_error_page` and `View::document_origin` are described in
`crates/lodestone/src/fragment.rs`.

Only one decision method exists so far: `EmbedderDelegate::navigation_request`. Resource and
permission decisions come with subresource loading and permission-gated APIs (phase 6).

This matches how Ferrite handles CEF callbacks: thread-local state on the UI thread and deferred
closures.

## Known design risks

These are open problems. They are not decisions.

- `navigation_request` is synchronous.
- Inline element boxes are flattened. Hit testing finds inline elements through the paint-order hit map (per-line text and background fragments); focus rings (M3.10) would need `InlineFragment`s.
- The display list uses absolute document coordinates with no scroll or clip nodes.
- `load_html` documents report an opaque `View::document_origin()` (M3.5), but nothing consults
  it yet: subresource requests still use the base URL as initiator. Subresource `file:`
  access is therefore still gated by configuration and the delegate, not by the document's origin.
- The tokenizer uses about 12 bytes of memory per input byte.
- `NodeId` has no generation counter, and arena slots are never reused. A garbage collector that
  reuses slots would invalidate side tables indexed by `NodeId::index()` (phase 7).
- No dirty tracking: every change means a full restyle and relayout. A resize of a 5.4 MB page
  measured 6.9 s.
- Node data is no longer publicly mutable: `Node.data` is private and all mutation goes through
  `Document` methods (`set_attribute`, `remove_attribute`, `set_text`, ...), which append to a
  bounded mutation log (on after the parse); `lodestone` turns it into dirty bits and runs one
  coalesced rendering update (step 2 of `design/INVALIDATION_AND_NODE_IDS.md`). The update is
  still a full restyle and relayout (steps 6 and 7), and `NodeId`s are not generation-checked
  (step 4).

## Future integration with Ferrite

Notes for phase 8. These are open questions, not decisions.

- Ferrite's own UI (tab strip, toolbar) is HTML/CSS/JS rendered by CEF. Lodestone would serve
  content tabs only at first.
- Ferrite's ad blocking needs a resource-request hook. The planned resource decision in
  `EmbedderDelegate` (phase 6) is intended to provide it. It does not exist yet.
- Ferrite's AI control uses the Chrome DevTools protocol. Lodestone does not implement it. It
  would need a dedicated automation interface.
- Ferrite windows are CEF Views. Presenting a non-CEF surface inside them is an open integration
  problem.
- CEF stays in Ferrite as the fallback engine.
