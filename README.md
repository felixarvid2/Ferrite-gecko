# Lodestone

Lodestone is a new browser engine written in Rust. HTML and CSS parsing, the DOM, style
computation, layout and painting are implemented in this repository. It does not use Chromium,
Blink, CEF, WebKit or a system WebView. Lodestone is an independent engine; it does not reuse code
from or copy the architecture of other browser engines.

The engine is at an early stage. It is not a general-purpose browser engine and must not be used
for general web browsing.

Progress page: <https://felixarvid2.github.io/Lodestone/> (backlog, tests, agent activity; updated automatically).

## Status

Last updated: 2026-12-06

- Current milestone: **M1 (minimal pipeline)**: **Functionally complete** (minimal scope; see the
  roadmap for what is not included)
- A standalone program loads a local HTML file, parses it, computes styles, lays it out and renders
  a frame with Lodestone's own pipeline (CPU rasterization with tiny-skia).
- Test results (2026-12-06, Linux x86_64, Rust 1.97, `cargo test --workspace`): 3292 passed,
  0 failed, 0 ignored. `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`
  and `cargo deny check bans licenses sources` pass.
- Detailed status and verified results: [docs/ENGINE_ROADMAP.md](docs/ENGINE_ROADMAP.md)

| Crate | Purpose | Status |
|---|---|---|
| `lode-dom` | Arena DOM (`Document`, `NodeId`) | **Implemented** (9 unit tests) |
| `lode-html` | HTML tokenizer and tree builder | **Implemented** (79 tests: 39 unit, 39 robustness, 1 html5lib conformance harness) |
| `lode-css` | CSS tokenizer, parser, cascade, computed values | **Implemented** (minimal scope; 412 tests) |
| `lode-text` | Bundled fonts, shaping, metrics, line breaking | **Implemented** (minimal scope; 13 tests) |
| `lode-layout` | Box generation, CSS 2.1 block and inline layout, inline-block, list markers, inline element boxes, `position: relative | absolute | fixed | sticky`, flexbox, grid, tables | **Implemented** (minimal scope; 662 tests) |
| `lode-image` | Bounded image decoding (PNG, JPEG, GIF, WebP) to premultiplied RGBA8 | **Implemented** |
| `lode-paint` | Display list and CPU rasterization (tiny-skia), PNG | **Implemented** (minimal scope; 329 tests) |
| `lodestone` | Public embedding API | **Implemented** (minimal scope; 418 tests) |
| `lode-shell` | Test host (render a file to PNG, or show it in a window) | **Implemented** (minimal scope; 13 tests) |

## Pipeline

```
HTML text -> lode-html -> Document -> lode-css (UA + <style> sheets) -> StyledDocument
          -> lode-layout (+ lode-text) -> LayoutTree -> lode-paint -> DisplayList -> Frame (RGBA / PNG)
```

See [docs/ENGINE_ARCHITECTURE.md](docs/ENGINE_ARCHITECTURE.md) for crate boundaries.

## Build and test

Toolchain: Rust 1.97 (pinned in `rust-toolchain.toml`), edition 2024.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check bans licenses sources
```

Independence: `cargo-deny` bans browser engine and WebView crates, and CI fails if `cargo tree`
lists a Chromium, CEF or WebView crate. See [docs/ENGINE_TESTING.md](docs/ENGINE_TESTING.md).

## Shell usage

`lode-shell` is a local test host. It enables `file:` URLs because it only loads local files.

```sh
cargo run -p lode-shell -- [--png OUT] [--width N] [--height N] [--scale F] [--full-page] [--window] [--events] <FILE|URL>
```

For example, this renders the fixture to a PNG:

```sh
cargo run -p lode-shell -- tests/fixtures/hello.html --png out.png
```

`--window` shows the page in a window (winit and softbuffer). It was checked to start under Xvfb
with a screenshot of the rendered page. Wheel handling in the window has not been
exercised. On Linux, window mode needs `libxkbcommon-x11` at runtime.

## Limitations

- Networking is opt-in. By default only `about:blank`, `file:` URLs (off by default in the engine,
  enabled by the shell) and HTML strings passed in by the embedder are loaded. `http(s)` documents
  load when the embedder supplies a `Fetcher` (`ViewServices`; `lode-shell --allow-network` supplies
  the built-in `HttpFetcher`): redirects are followed (20 hops, URL policy per hop), the type is
  sniffed, `text/html` renders and `text/plain` renders as preformatted text. No cookies, cache or
  proxy; HTTP/1.1 only. Without a fetcher `http(s)` fails with `UnsupportedScheme`; `data` and
  other schemes fail the same way.
- No JavaScript. There is no scripting engine. The HTML parser's scripting flag is an option
  (`ParserOptions::scripting`), off by default; when set, `noscript` contents are raw text.
- No sandbox. The engine runs in a single process.
- Loads are synchronous. Input: wheel scrolling and pointer events (hover, `:hover` / `:active`,
  cursor, link clicks, new-view requests); keyboard scrolling, Tab / Shift+Tab focus over links and `tabindex` elements with
  `:focus` / `:focus-visible` / `:focus-within` and a focus ring, and Enter on a focused link; there is no text input
  and no event dispatch to scripts. `View::hit_test` finds the topmost element under a point, including inline
  elements and links, and honours `pointer-events` (no `opacity: 0` targets).
- Form controls only render: `<input>` (text-like types, checkbox, radio, buttons, hidden), `<textarea>`,
  `<button>` and `<select>` (closed state) are drawn from their attributes, and `:checked`, `:disabled`,
  `:required` and the other form pseudo-classes match. Not supported: typing, a caret, toggling,
  focusing controls, form submission, validation (`:valid` / `:invalid`), list boxes (`multiple`,
  `size` above 1), the select pop-up, `file` / `color` / `date` / `range` inputs (drawn as text),
  `<progress>`, `<meter>`, `<datalist>`.
- Subresources: `<img>` images (PNG, JPEG, GIF first frame, WebP) load from `data:` URLs and, next to a
  `file:` document, from `file:` URLs, and are decoded under size limits; `http(s)` images load
  asynchronously through the embedder `Fetcher` on the worker pool (broken until they arrive), `<link rel=stylesheet>` and `@import` load from `data:`, `file:` and an embedder
  `Fetcher` (on the worker pool in deferred mode: the first paint waits at most 2 s for the sheets pending at the build, later arrivals restyle the page; inline with a 2 s budget in the default immediate mode), and a broken image shows nothing (no alt
  text). `<base href>` is honoured for links, images and sheets, and `url()` in a sheet is relative to the sheet. Not supported: `srcset` / `<picture>`, animated GIFs
  (first frame only), `list-style-image`, `border-image` and `mask`
  image sources, SVG images. `background-image: url()` works (not on inline elements' fragments).
- HTML: SVG and MathML foreign content is parsed (namespaces, name adjustments, breakout tags,
  integration points, `<![CDATA[`), but not rendered: the elements are laid out and painted as
  ordinary boxes. Encoding sniffing is partial (BOM and `<meta>` prescan for UTF-8, UTF-16, the WHATWG single-byte encodings and the multi-byte decoders (Shift_JIS, EUC-JP, ISO-2022-JP, GBK, gb18030, Big5, EUC-KR, replacement, x-user-defined; no encoders); HTTP charsets are not supported, the default is UTF-8). Fragment
  parsing (section 13.4) is implemented for HTML and foreign context elements, including their
  attributes (an `annotation-xml` context with an `encoding` attribute is an HTML integration
  point). A `template` element's contents are an arena node in the document tree, not a fragment
  with its own owner document.
- CSS: selectors include `+`, `~`, the structural and `:nth-*` pseudo-classes, and `:not()`,
  `:is()`, `:where()` with complex arguments (combinators, forgiving lists for `:is()`/`:where()`).
  `:has()` with relative selector lists (descendant, `>`, `+`, `~`; budgeted).
  `:nth-child(An+B of S)` takes a complex selector list. `:hover`, `:active`, `:focus`, `:focus-visible`, `:focus-within`, `:link` and `:any-link` are supported. Not supported: other pseudo-classes and pseudo-elements (only `::before` and
  `::after` with `content` made of strings, counters, `attr()` and quotes, no images, `::marker`,
  `::first-letter` and `::first-line` are supported).
  `@import layer()`,
  `url()` border images and `url()` in `mask-image` and `list-style-image` (only gradient `border-image` and `mask-image` sources exist; `background-image: url()` is supported),
  `env()` and `attr()` outside `content` are not supported. `@media`
  has no `scripting`, `update` or `display-mode` features. See the roadmap for the full list.
- Layout: floats are placed (`float: left | right` for block boxes, at most 128 per block formatting
  context), lines are shortened around them (also in nested blocks), boxes that establish a block
  formatting context are narrowed to fit beside them and are as tall as the floats they contain
  (unless the height is definite or size-contained), and `clear` moves a box below the floats it
  clears.
  (`relative`, `sticky`, `absolute` and
  `fixed` are implemented, `fixed` scrolls with the page), no
  replaced elements other than `<img>`. Multi-column layout (`column-count`, `column-width`, `columns`, `column-gap`, `column-rule*`,
  `column-fill`) cuts between blocks and lines only: `column-span: all` only on direct block children of the container (not promoted from nested blocks), no `break-*`, `orphans` / `widows`, and tables, flex
  and grid containers and inner multicol containers are not cut. Grid supports explicit tracks, `repeat(auto-fill | auto-fit)`, named lines and areas, line, name and `span` placement,
  row / column and `dense` auto-placement and `justify-content` / `align-content` (`align-items: baseline` supported; no `last baseline`, subgrid or `grid` shorthands). Tables support `table-layout: fixed`, percentage column
  widths and `<col>` / `<colgroup>` (`width`, `span`, backgrounds, collapsed borders), `colspan` /
  `rowspan`, `border-collapse`, `caption-side`, `vertical-align` in cells, `empty-cells`
  and `min-width` / `max-width` on cells and columns (no table wrapper box).
  Flexbox supports `flex-wrap`, `order` and `gap` (baseline alignment in rows only).
  `list-style-image` is not supported. `text-wrap: pretty | stable`, `line-clamp: auto` and the block-ellipsis forms of `line-clamp` are not supported (`text-wrap: balance` handles blocks of up to 6 lines).
- Fonts: the bundled DejaVu faces (Sans, Sans Bold, Serif, Sans Mono), plus opt-in system fonts
  (`EngineConfig::system_fonts`, `lode-shell --system-fonts`; named `font-family` entries only, no
  `font-stretch`); `@font-face` loads TrueType, OpenType and WOFF 1.0 faces (no WOFF2, no `local()`); italics are a synthetic oblique of the upright faces and bold serif and monospace are synthesized (`font-synthesis` controls both). Bidirectional text (`direction`, `unicode-bidi`, `dir`, `<bdo>`, `<bdi>`, UAX #9 reordering) works in block, inline, flex, grid and table layout (`text-overflow: ellipsis` included); not supported: vertical writing modes.
- Rendering: CPU only. GPU rendering (wgpu) is **Planned**. `dashed`, `dotted` and `double` borders
  and `outline` are painted (also on rounded corners; `groove`/`ridge`/`inset`/`outset` borders
  are painted solid). Rounded corners, opacity, `filter`, `clip-path` basic shapes, gradient `mask-image` masks, 2D transforms, text decorations (with `text-decoration-style` and `-thickness`) and `overflow: hidden` clipping (to the
  padding box, with rounded corners) and `box-shadow` (outer and inset, blur capped at 100 px) and `text-shadow` are implemented; gradient backgrounds are supported, images are not. `overflow-x`/`-y`
  clip per axis; `scroll`/`auto` boxes scroll from the wheel and keys (no scrollbars are drawn), `hidden` by script only.
- No standards compliance is claimed. Parser behaviour is checked against a small set of
  html5lib tree-construction tests (vendored from web-platform-tests, plus 48 hand-written cases
  in the same format: 1877 passed, 0 failed, 0 skipped; see the testing document). No other
  WPT tests are run yet.

## Security

The threat model and the controls in place or planned are described in
[docs/SECURITY_MODEL.md](docs/SECURITY_MODEL.md). The engine is not safe for untrusted content
in its current state.

## Documentation

- [docs/ENGINE_ARCHITECTURE.md](docs/ENGINE_ARCHITECTURE.md): crates, data flow, embedding API
- [docs/ENGINE_ROADMAP.md](docs/ENGINE_ROADMAP.md): phases, milestone 1 tasks, statuses
- [docs/ENGINE_TESTING.md](docs/ENGINE_TESTING.md): test types and commands
- [docs/SECURITY_MODEL.md](docs/SECURITY_MODEL.md): threat model and controls
- [docs/DECISIONS.md](docs/DECISIONS.md): design decisions and their consequences

## Relationship to Ferrite

Ferrite (https://github.com/felixarvid2/Ferrite) is a desktop browser written in Rust on
CEF/Chromium. Lodestone is a separate project in a separate repository. It does not depend on
any Ferrite crate and is usable on its own.

Integration of Lodestone into Ferrite is phase 8 of the roadmap. It requires explicit
approval. CEF remains in Ferrite as the fallback engine. See
[docs/ENGINE_ARCHITECTURE.md](docs/ENGINE_ARCHITECTURE.md) for the integration notes.

## Licence

Dual-licensed under MIT OR Apache-2.0. See `LICENSE-MIT` and `LICENSE-APACHE`.
Bundled fonts (DejaVu) are under the Bitstream Vera licence; see
`crates/lode-text/fonts/LICENSE-DejaVu.txt`.
