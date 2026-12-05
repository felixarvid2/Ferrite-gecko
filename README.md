# Ferrite Gecko

Ferrite Gecko is a new browser engine written in Rust. HTML and CSS parsing, the DOM, style
computation, layout and painting are implemented in this repository. It does not use Chromium,
Blink, CEF, WebKit or a system WebView. It does not reuse Mozilla's Gecko code or copy its
architecture; "Gecko" is only the name of the project.

The engine is at an early stage. It is not a general-purpose browser engine and must not be used
for general web browsing.

## Status

Last updated: 2026-12-05

- Current milestone: **M1 (minimal pipeline)**: **In progress**
- Crates are being written; no test results are recorded in this file yet.
- Detailed status and verified results: [docs/ENGINE_ROADMAP.md](docs/ENGINE_ROADMAP.md)

| Crate | Purpose | Status |
|---|---|---|
| `gecko-dom` | Arena DOM (`Document`, `NodeId`) | **Implemented** (6 unit tests) |
| `gecko-html` | HTML tokenizer and simplified tree builder | **In progress** |
| `gecko-css` | CSS tokenizer, parser, cascade, computed values | **In progress** |
| `gecko-text` | Bundled fonts, shaping, metrics, line breaking | **In progress** |
| `gecko-layout` | Box generation and CSS 2.1 block layout | **In progress** |
| `gecko-paint` | Display list and CPU rasterization (tiny-skia), PNG | **In progress** |
| `gecko` | Public embedding API | **Planned** |
| `gecko-shell` | Test host (render HTML to PNG) | **Planned** |

## Pipeline

```
HTML text -> gecko-html -> Document -> gecko-css (UA + <style> sheets) -> StyledDocument
          -> gecko-layout (+ gecko-text) -> LayoutTree -> gecko-paint -> DisplayList -> Image (RGBA / PNG)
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

Independence check (planned, M1.11): `cargo tree` must not list any browser engine or WebView
crate. See [docs/ENGINE_TESTING.md](docs/ENGINE_TESTING.md).

## Shell usage (**Planned**)

The shell is not implemented yet. The intended usage is:

```sh
cargo run -p gecko-shell -- <file.html> --png out.png
```

This renders a local HTML file with the engine and writes a PNG. An optional window mode is
also planned.

## Limitations

- No networking. Only local files and strings passed in by the embedder are loaded.
- No JavaScript. There is no scripting engine.
- No sandbox. The engine runs in a single process.
- HTML: no adoption agency algorithm, no foster parenting, no templates, SVG or MathML.
- CSS: limited selector set and a small property set (see the roadmap).
- Layout: no floats, positioning, inline-block, tables or replaced elements yet.
- Fonts: only the bundled DejaVu faces; no system font discovery.
- Rendering: CPU only. GPU rendering (wgpu) is **Planned**.
- No standards compliance is claimed. Parser behaviour is checked against a subset of
  html5lib-tests only (see the testing document).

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
CEF/Chromium. Ferrite Gecko is a separate project in a separate repository. It does not depend on
any Ferrite crate and is usable on its own.

Integration of Ferrite Gecko into Ferrite is phase 8 of the roadmap. It requires explicit
approval. CEF remains in Ferrite as the fallback engine. See
[docs/ENGINE_ARCHITECTURE.md](docs/ENGINE_ARCHITECTURE.md) for the integration notes.

## Licence

Dual-licensed under MIT OR Apache-2.0. See `LICENSE-MIT` and `LICENSE-APACHE`.
Bundled fonts (DejaVu) are under the Bitstream Vera licence; see
`crates/gecko-text/fonts/LICENSE-DejaVu.txt`.

TODO: `LICENSE-MIT` and `LICENSE-APACHE` are not in the repository yet.
