# Long-term plan

Last updated: 2026-12-06

This plan runs from where Lodestone is today (milestone M1, a static rendering pipeline with a
large CSS feature set) to a working web engine that can serve as an engine in Ferrite. The
decisions it relies on are D10 to D14 in [DECISIONS.md](DECISIONS.md). Per-feature status stays in
[ENGINE_ROADMAP.md](ENGINE_ROADMAP.md) and [features.toml](features.toml); the agent queue is
[agent/BACKLOG.md](agent/BACKLOG.md).

Durations are estimates for the current pace of work (Claude sessions plus the scheduled
DeepSeek agent). They are not commitments.

## Where we are

- Parsing: HTML tokenizer and tree builder (html5lib baseline), CSS syntax, selectors level 4
  including `:has()`, nesting and `@scope`, legacy and multi-byte encodings.
- Style: cascade with layers, custom properties, `@property`, media and container queries,
  colour level 4/5 functions.
- Layout: block, inline, floats (partial), flex, grid, tables, multi-column, positioning.
- Paint: tiny-skia with borders, radii, shadows, gradients, filters, masks, border-image.
- Text: shaping with harfrust, bundled fonts with per-cluster fallback, basic bidi.
- Missing: dirty tracking (every change restyles and relays out everything), networking,
  images, input and interaction, JavaScript, GPU rendering, process isolation.

## Phases

### A. Engine core (about 6 weeks)

- Invalidation and dirty tracking, stable node ids and a mutation API, as designed in
  [design/INVALIDATION_AND_NODE_IDS.md](design/INVALIDATION_AND_NODE_IDS.md). Needed before
  input, animations and scripts are practical.
- Text: complete bidi (reordering across inline boxes), synthesized bold and oblique, system
  fonts through fontique, `@font-face` with WOFF2.
- Finish the open layout items in the backlog: floats parts 1b and 2, logical properties,
  `place-*`, `line-clamp`, `text-wrap`.

### B. Networking and resources (about 6 weeks, phase 6)

Following [design/PHASE6_NETWORK_INPUT.md](design/PHASE6_NETWORK_INPUT.md) and D10:

- `lode-net`: URL policy, origins, limits, the `Fetcher` trait and the built-in ureq + rustls
  transport behind `http-client`.
- Navigation and the load lifecycle: redirects, content type sniffing, encodings from headers,
  history.
- Subresources: external stylesheets, `@import`, images (PNG, JPEG, GIF, WebP), fonts.
- Security review of phase 6 before it is enabled by default.

Milestone **M2, static web**: real static pages load over HTTPS with their stylesheets, images and
fonts.

### C. Interaction (about 3 weeks)

- Input events, hit testing, focus, keyboard navigation.
- `:hover`, `:active`, `:focus-visible` driven by real state.
- Scroll containers, `position: sticky`, text selection and copy.
- Form controls: text inputs, buttons, checkboxes, selects, form submission (GET and POST).

Milestone **M3, interactive static web**: links, forms, focus and scrolling work. This opens the
Ferrite integration (D14).

### D. JavaScript (about 2 to 3 months, phase 7)

- The Boa evaluation gate (D11): startup, DOM micro-benchmark, memory per wrapper, interrupts.
- `lode-js`: Web IDL code generation, the event loop (tasks, microtasks, timers), script loading
  (`async`, `defer`, modules).
- DOM APIs: Node, Element, Document, events, `classList`, `querySelector`, CSSOM basics,
  `fetch` and `XMLHttpRequest` through the `Fetcher`, `localStorage`.
- Cookies through the embedder `CookieStore`.

Milestone **M4, scripted basics**: TodoMVC-style applications work.

### E. GPU rendering and animation (about 6 weeks)

- wgpu backend (D13): layers, compositing, tiling, scrolling without repaint.
- CSS transitions and animations, transforms on the compositor, `requestAnimationFrame`.
- Reftests compare the wgpu and tiny-skia backends.

### F. Security and isolation (about 6 weeks)

- Renderer process per site with OS sandboxing and a network process (D12).
- Site isolation rules, CSP, `Referrer-Policy`, mixed content blocking, CORS.
- Fuzzing extended to the network parsers and the IPC layer.

Milestone **M5, modern sites**: common news, documentation and shop sites render and work with
scripts, in a sandboxed renderer. Estimated 7 to 9 months from today.

### G. Conformance (continuous)

- Run the relevant web-platform-tests directories (CSS, DOM, HTML parsing, fetch) in CI and
  track pass rates per area.
- Performance budgets: page load, restyle and relayout timings on a fixed page corpus.

### H. Ferrite integration (from M3)

- An opt-in experimental engine in Ferrite behind a setting, for static sites first (D14).
- CEF stays the default and is never removed.
- JavaScript in Ferrite after phase F.

Milestone **M6, Ferrite beta**: Lodestone is usable as an everyday opt-in engine in Ferrite.
Estimated 9 to 12 months from today.

## Order and dependencies

A comes first because input, animations and scripts all need incremental updates. B and C can
overlap once the network boundary exists. D needs A (mutation API) and B (fetch). E can start in
parallel with D. F must be done before JavaScript runs for untrusted sites in a shipped browser.
G runs throughout.
