# Engine roadmap

## Status

Last updated: 2026-12-05

- Current milestone: **M1 (minimal pipeline)**: **Functionally complete** (minimal scope)
- Test results (2026-12-05, Linux x86_64, Rust 1.97, `cargo test --workspace`): 235 passed,
  0 failed, 0 ignored. Per crate: lode-css 55, lode-dom 8, lode-fuzz 3, lode-html 50, lode-layout 50,
  lode-paint 15, lode-text 8, lodestone 38, lode-shell 8.
- A status is changed to **Implemented** only after the relevant tests have actually run and
  passed. Update this section with the date and the command used.

| Phase | Content | Status |
|---|---|---|
| 0 | Assessment | **Implemented** |
| 1 | Foundation: workspace, CI, smoke test | **Implemented** (minimal scope; CI runs fmt, clippy, tests, deny and the independence check) |
| 2 | HTML and DOM | **Implemented** (minimal scope) |
| 3 | CSS and style | **Implemented** (minimal scope) |
| 4 | Layout | **Implemented** (minimal scope; block and inline layout) |
| 5 | Paint and render (tiny-skia; wgpu evaluation later) | **Implemented** (minimal scope; CPU only) |
| 6 | Resource loading, navigation, input, security boundaries | **Planned** |
| 7 | JavaScript (evaluate Boa; DOM bindings) | **Planned** |
| 8 | Ferrite integration (explicit approval only) | **Planned** |

## Milestone 1: minimal pipeline

Goal: load a local HTML file, parse it to a DOM, parse a CSS subset, compute styles, run block
layout, and render one frame with Lodestone's own pipeline. Show that no Chromium, CEF or WebView
code is involved.

Milestone 1 covers phases 1 to 5 in minimal form.

| Task | Content | Status |
|---|---|---|
| M1.1 | Skeleton, CI, docs | **Implemented** (`.github/workflows/ci.yml`: fmt, clippy, test, deny, independence check) |
| M1.2 | DOM (`lode-dom`) | **Implemented** (7 unit tests) |
| M1.3 | Tokenizer (`lode-html`) | **Implemented** (`lode-html`, minimal scope) |
| M1.4 | Tree builder (`lode-html`) | **Implemented** (`lode-html`; html5lib tree-construction harness: 1457 passed, 0 failed, 418 skipped; see ENGINE_TESTING) |
| M1.5 | CSS parser (`lode-css`) | **Implemented** (`lode-css`) |
| M1.6 | Cascade and computed style (`lode-css`) | **Implemented** (`lode-css`) |
| M1.7 | Text (`lode-text`) | **Implemented** (`lode-text`, bundled fonts only) |
| M1.8 | Layout (`lode-layout`) | **Implemented** (`lode-layout`, block and inline) |
| M1.9 | Paint and reftests (`lode-paint`) | **Implemented** (`lode-paint`; 5 reftest pages) |
| M1.10 | Engine API (`lodestone`) and shell (`lode-shell`) | **Implemented** (`lodestone`, `lode-shell`) |
| M1.11 | Independence proof (cargo-deny bans, `cargo tree` check in CI) | **Implemented** (`lodestone` and CI; see ENGINE_TESTING) |

## Feature status by area

### HTML

- Tokenizer: WHATWG state machine. **Implemented**, including the script-data escape states and
  processing instructions (`<?target data?>`, with the `xml`/`xml-stylesheet` targets turned into
  bogus comments). `<![CDATA[` is always a bogus comment (no foreign content).
- Tree builder: WHATWG tree construction. **Implemented** (no foreign content or fragment
  parsing). A template contents fragment is an arena node, and the stack of template insertion
  modes is bounded by the open elements cap. Caps: 512 open elements (deeper elements are appended but not pushed), 512 attributes per tag, 1000 recorded errors,
  64 entries in the active formatting list.
- Quirks and limited-quirks mode: **Implemented** from the spec's doctype name, public and
  system identifier lists.
- Adoption agency algorithm (misnested formatting elements): **Implemented** (bounded)
- Tables and foster parenting: **Implemented**
- Select (current spec, `selectedcontent`), frameset, in-head-noscript and ruby: **Implemented**
- Scripting flag (`ParserOptions::scripting`, off by default): **Implemented** (it switches
  `noscript` to raw text; `#script-on` html5lib cases run)
- Fragment parsing: **Planned**, not in M1
- Scripting, SVG, MathML: not planned for M1
- Encoding sniffing: not implemented (input is UTF-8; invalid bytes become U+FFFD)
- Named character references: about 190 of the 2231 defined by the standard
- html5lib-tests with a pass-count floor: the upstream tree-construction files (55 `.dat` files from
  web-platform-tests) are vendored in `crates/lode-html/tests/html5lib/`, alongside 46 hand-written
  cases in `crates/lode-html/tests/conformance/`. Result: 1457 passed, 0 failed, 418 skipped. **Done**.
- Not done: fragment parsing, foreign content (SVG, MathML).

### CSS

- CSS Syntax 3 tokenizer and parser: **Implemented** (minimal scope)
- Selectors: type, universal, id, class, `[attr]`, `[attr=v]`, `[attr~=v]`, `:root`, `:first-child`,
  with descendant and child combinators. **Implemented** (minimal scope). Other pseudo-classes,
  pseudo-elements, `+` and `~` are not supported.
- Cascade: origins, `!important`, specificity, source order, `style` attribute. **Implemented**.
  Budgets: 65 536 selectors per stylesheet (extra rules are dropped with a diagnostic) and 131 072
  in total.
- Inheritance and computed values for: display, color, background-color, margin, padding,
  border, width, height, font-size, font-weight, font-style, font-family, line-height,
  text-align, white-space. **Implemented** (minimal scope).
  - Lengths are clamped to ±1e7 px; font-size is limited to 0..=10 000 px.
  - `display: flex`, `grid` and `table` compute as `block`; `inline-block` and `inline-flex` as
    `inline`.
  - `pre-wrap` computes as `pre`; `pre-line` as `normal`. `justify` computes as `left`.
  - Border styles other than `none` and `hidden` are drawn solid.
  - Font families map to three generics: serif, sans-serif, monospace.
- UA stylesheet from the HTML Rendering section. **Implemented** (minimal scope)
- Not supported: `calc()` and math functions, `vw`, `vh`, `ch`, `ex`, custom properties, `revert`,
  the `font` shorthand, background images, `@media`, `@import`, `@font-face`, and
  `<link rel=stylesheet>`.
- Further selectors and properties: **Planned**

### Text

- Bundled DejaVu faces (Sans, Sans Bold, Serif, Sans Mono): **Implemented**. Font selection uses
  these faces only.
- Shaping (harfrust), metrics and outlines (skrifa): **Implemented** (minimal scope)
- Line-break opportunities (UAX #14, unicode-linebreak): **Implemented** (minimal scope). Kerning
  is lost across break points.
- No italics, no synthesized bold or italic for the serif and mono families, no bidi (LTR only),
  and no fallback across faces for missing glyphs.
- System font discovery: **Planned** (not in M1)

### Layout

- Box generation with anonymous blocks: **Implemented** (minimal scope). Block-in-inline hoists
  the block. Boxes deeper than 256 levels are dropped.
- CSS 2.1 block layout with margin collapsing: **Implemented** (minimal scope)
- Inline text, greedy line breaking, whitespace processing, `text-align`: **Implemented**
  (minimal scope). Inline elements' own background, border, padding and margin are not painted.
  Tabs in `pre` advance to multiples of 8 characters.
- Not supported: floats, positioning, `min-width`/`max-width`/`min-height`/`max-height`,
  `box-sizing` other than `content-box`, `vertical-align` other than `baseline`, overflow
  clipping, list markers.
- Floats: **Planned**
- Positioning: **Planned**
- inline-block: **Planned**
- Tables: **Planned**
- Replaced elements (images): **Planned**

### Paint

- Display list: solid rectangles, borders, text runs. **Implemented** (minimal scope). Solid
  borders only; no rounded corners, gradients, images, opacity, clipping, z-index or text
  decoration. Text is rendered without hinting and with grayscale anti-aliasing.
- Render culls and translates the display list per frame. The cost is still linear in the number
  of display items; a spatial index is a follow-up.
- CPU rasterization with tiny-skia to RGBA. **Implemented**. Frame size is clamped to 1..=16384 px
  per side.
- PNG encode and decode, image diff for reftests. **Implemented**
- GPU rendering with wgpu: **Planned** (evaluation in phase 5)

### Embedding and shell

- `Engine`, `View`, `load_url`, `load_html`, `resize`, `render`, `drain_events`: **Implemented**
  (minimal scope; see [ENGINE_ARCHITECTURE.md](ENGINE_ARCHITECTURE.md))
- Session history (back, forward, reload): **Implemented**. Back, forward and reload reset the
  scroll position to the top.
- `EmbedderDelegate`: only `navigation_request` exists. **Implemented**. Resource and permission
  decisions are **Planned** with phase 6.
- `lode-shell` PNG output: **Implemented**
- Window mode in the shell (winit and softbuffer): **Implemented**; keyboard and wheel handling
  not exercised.
- Pointer and keyboard input, hit testing: **Planned** (phase 6)

### Later phases

- Resource loading and networking (`lode-net`): **Planned** (phase 6)
- URL validation, origin model, TLS verification, limits: **Planned** (phase 6, see
  [SECURITY_MODEL.md](SECURITY_MODEL.md)). The `file:` gate and size limit are **Implemented**.
- JavaScript (`lode-js`, Boa evaluation, DOM bindings): **Planned** (phase 7)
- Ferrite integration: **Planned** (phase 8, explicit approval required)

## Next steps

Suggested milestone 2: conformance and robustness.

- **Done**: vendor the web-platform-tests html5lib-derived parsing tests and record the pass rate.
- **Done**: cargo-fuzz targets (`fuzz/`) and a stable grammar-aware fuzzer (`lode-fuzz`, 1M+
  iterations, 0 failures).
- Write a dirty-tracking design (currently every change means full restyle and relayout; a resize
  of a 5.4 MB page took 6.9 s).

Then phase 6: networking and input. Phase 6 design items are listed in
[ENGINE_ARCHITECTURE.md](ENGINE_ARCHITECTURE.md) under "Known design risks".
