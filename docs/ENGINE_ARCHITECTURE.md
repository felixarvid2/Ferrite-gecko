# Engine architecture

## Status

Last updated: 2026-12-05

- Crate layout and data flow: **In progress** (crates are being written)
- Embedding API (`gecko` crate): **Planned**
- Resource loading, navigation, input: **Planned** (phase 6)
- JavaScript: **Planned** (phase 7)
- Ferrite integration: **Planned** (phase 8, requires explicit approval)

## Goals and non-goals

Goal: a small, understandable engine written in this repository, with each stage testable on its
own and output that is deterministic enough for reference-image tests.

Non-goals for now: web compatibility, JavaScript, networking, a sandbox, GPU rendering.

## Crates

| Crate | Role | Status |
|---|---|---|
| `gecko-dom` | Arena DOM. `Document` owns nodes; `NodeId` is an index. No `Rc`/`RefCell`. Detached nodes stay in the arena. | **Implemented** |
| `gecko-html` | WHATWG-style tokenizer state machine and a simplified tree builder that writes into `gecko-dom`. | **In progress** |
| `gecko-css` | CSS Syntax 3 tokenizer and parser, selector subset, cascade, inheritance, computed values. Includes the UA stylesheet. | **In progress** |
| `gecko-text` | Bundled DejaVu faces, font selection, shaping (rustybuzz), metrics and glyph outlines (ttf-parser), UAX #14 line-break opportunities (unicode-linebreak). | **In progress** |
| `gecko-layout` | Box generation (anonymous blocks), CSS 2.1 block layout with margin collapsing, inline text with greedy line breaking, whitespace processing, `text-align`. | **In progress** |
| `gecko-paint` | Display list (solid rectangles, borders, text runs), CPU rasterization with tiny-skia to RGBA, PNG encode/decode, image diff for reftests. | **In progress** |
| `gecko` | Public embedding API: `Engine`, `View`, `load_html` / `load_file`, `resize`, `render` returning a `Frame`, event queue, `EmbedderDelegate`. | **Planned** |
| `gecko-shell` (in `shell/`) | Test host: render an HTML file to PNG, optionally to a window. | **Planned** |

Crates intentionally not created yet: `gecko-net` (networking), `gecko-platform` (windowing and
platform glue), `gecko-js` (JavaScript). They are added when phases 6 and 7 need them.

## Pipeline

```
HTML text
  -> gecko-html        tokenizer + tree builder
  -> Document          gecko-dom arena
  -> gecko-css         UA sheet + <style> sheets -> cascade -> StyledDocument
  -> gecko-layout      box tree, block and inline layout (uses gecko-text for shaping and metrics)
  -> LayoutTree
  -> gecko-paint       display list -> CPU rasterization
  -> DisplayList -> Image (RGBA, optionally PNG)
```

## Dependency graph

- `gecko-dom` <- `gecko-html`
- `gecko-dom` <- `gecko-css`
- `gecko-text` (standalone)
- `gecko-dom`, `gecko-css`, `gecko-text` <- `gecko-layout`
- `gecko-layout`, `gecko-css`, `gecko-text` <- `gecko-paint`
- all engine crates <- `gecko`
- `gecko` <- `gecko-shell`

Internal types (DOM, style and layout structures) are not part of the public API.

## Embedding API (planned)

Principles, taken from the engine plan:

- `Engine` and `View` are `!Send`. They are used on the embedder's thread.
- Internal I/O will run on internal threads once networking exists (phase 6).
- Events are queued. The embedder drains them with `view.drain_events()`.
- No re-entrant callbacks into the embedder while a view is borrowed.
- The exception is the decision methods of `EmbedderDelegate` (`navigation_request`,
  `resource_request`, `permission_request`). These must not call back into the view.

This matches how Ferrite handles CEF callbacks: thread-local state on the UI thread and deferred
closures.

## Future integration with Ferrite

Notes for phase 8. These are open questions, not decisions.

- Ferrite's own UI (tab strip, toolbar) is HTML/CSS/JS rendered by CEF. Ferrite Gecko would serve
  content tabs only at first.
- Ferrite's ad blocking needs a resource-request hook. The planned `EmbedderDelegate::resource_request`
  is intended to provide it.
- Ferrite's AI control uses the Chrome DevTools protocol. Ferrite Gecko does not implement it. It
  would need a dedicated automation interface.
- Ferrite windows are CEF Views. Presenting a non-CEF surface inside them is an open integration
  problem.
- CEF stays in Ferrite as the fallback engine.
