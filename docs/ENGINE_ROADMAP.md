# Engine roadmap

## Status

Last updated: 2026-12-05

- Current milestone: **M1 (minimal pipeline)**: **In progress**
- Test results: none recorded yet. A status is changed to **Implemented** only after the
  relevant tests have actually run and passed. Update this section with the date and the
  command used.

| Phase | Content | Status |
|---|---|---|
| 0 | Assessment | **Implemented** |
| 1 | Foundation: workspace, CI, smoke test | **In progress** |
| 2 | HTML and DOM | **In progress** |
| 3 | CSS and style | **In progress** |
| 4 | Layout | **In progress** |
| 5 | Paint and render (tiny-skia; wgpu evaluation later) | **In progress** |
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
| M1.1 | Skeleton, CI, docs | **In progress** |
| M1.2 | DOM (`lode-dom`) | **Implemented** (6 unit tests) |
| M1.3 | Tokenizer (`lode-html`) | **In progress** |
| M1.4 | Tree builder (`lode-html`) | **In progress** |
| M1.5 | CSS parser (`lode-css`) | **In progress** |
| M1.6 | Cascade and computed style (`lode-css`) | **In progress** |
| M1.7 | Text (`lode-text`) | **In progress** |
| M1.8 | Layout (`lode-layout`) | **In progress** |
| M1.9 | Paint and reftests (`lode-paint`) | **In progress** |
| M1.10 | Engine API (`lodestone`) and shell (`lode-shell`) | **Planned** |
| M1.11 | Independence proof (cargo-deny bans, `cargo tree` check in CI) | **Planned** |

## Feature status by area

### HTML

- Tokenizer: WHATWG-style state machine. **In progress**
- Tree builder: simplified. **In progress**
- Adoption agency algorithm: **Planned**, not in scope for M1
- Foster parenting: **Planned**, not in scope for M1
- Scripting, templates, SVG, MathML: not planned for M1
- html5lib-tests subset with a pass-count floor: **Planned** (M1.4)

### CSS

- CSS Syntax 3 tokenizer and parser: **In progress**
- Selectors: type, class, id, attribute, descendant, child. **In progress**
- Cascade: origins, `!important`, specificity, source order, `style` attribute. **In progress**
- Inheritance and computed values for: display, color, background-color, margin, padding,
  border, width, height, font-size, font-weight, font-style, font-family, line-height,
  text-align, white-space. **In progress**
- UA stylesheet from the HTML Rendering section. **In progress**
- Further selectors and properties: **Planned**

### Text

- Bundled DejaVu faces (Sans, Sans Bold, Serif, Sans Mono): **Implemented** as files; font
  selection and shaping **In progress**
- Shaping (rustybuzz), metrics and outlines (ttf-parser): **In progress**
- Line-break opportunities (UAX #14, unicode-linebreak): **In progress**
- System font discovery: **Planned** (not in M1)

### Layout

- Box generation with anonymous blocks: **In progress**
- CSS 2.1 block layout with margin collapsing: **In progress**
- Inline text, greedy line breaking, whitespace processing, `text-align`: **In progress**
- Floats: **Planned**
- Positioning: **Planned**
- inline-block: **Planned**
- Tables: **Planned**
- Replaced elements (images): **Planned**

### Paint

- Display list: solid rectangles, borders, text runs. **In progress**
- CPU rasterization with tiny-skia to RGBA. **In progress**
- PNG encode and decode, image diff for reftests. **In progress**
- GPU rendering with wgpu: **Planned** (evaluation in phase 5)

### Embedding and shell

- `Engine`, `View`, `load_html`, `load_file`, `resize`, `render`, event queue: **Planned**
- `EmbedderDelegate` decision methods: **Planned**
- `lode-shell` PNG output: **Planned**
- Window mode in the shell: **Planned**

### Later phases

- Resource loading and networking (`lode-net`): **Planned** (phase 6)
- URL validation, origin model, TLS verification, limits, `file:` restrictions: **Planned**
  (phase 6, see [SECURITY_MODEL.md](SECURITY_MODEL.md))
- JavaScript (`lode-js`, Boa evaluation, DOM bindings): **Planned** (phase 7)
- Ferrite integration: **Planned** (phase 8, explicit approval required)
