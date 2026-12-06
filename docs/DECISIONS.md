# Decisions

## Status

Last updated: 2026-12-06

Decisions are recorded with context, the decision, and its consequences. A decision is only
revised by adding a new entry that supersedes it; old entries are kept.

| ID | Decision | Status |
|---|---|---|
| D1 | Separate repository, no Ferrite dependency | Accepted |
| D2 | Own HTML and CSS parsers | Accepted |
| D3 | Arena DOM with `NodeId` | Accepted |
| D4 | CPU rasterization with tiny-skia first, wgpu later | Accepted |
| D5 | Text stack: skrifa, harfrust, unicode-linebreak, bundled DejaVu | Accepted |
| D6 | Small workspace; net, platform and js crates deferred | Accepted |
| D7 | Licence MIT OR Apache-2.0 | Accepted |
| D8 | cargo-deny bans on browser engine and WebView crates | Accepted |
| D9 | Dependency policy | Accepted |
| D10 | Networking in `lode-net`: ureq 3, rustls with ring, platform verifier | Accepted (supersedes the net part of D6) |
| D11 | JavaScript engine: Boa, behind engine-neutral bindings | Accepted (supersedes the js part of D6) |
| D12 | Process model: single process first, built for a sandboxed renderer | Accepted |
| D13 | GPU rendering with wgpu, tiny-skia kept as reference | Accepted (extends D4) |
| D14 | Ferrite integration as an opt-in engine, timed by the lead | Accepted |
| D15 | `unicode-bidi` for UAX #9 | Accepted |

## D1: Separate repository, no Ferrite dependency

Date: 2026-12-05

**Context.** Ferrite is a browser on CEF/Chromium. Lodestone is meant to become an
independent engine that can be evaluated on its own.

**Decision.** Lodestone lives in its own repository. No crate in it depends on a Ferrite
crate. Integration into Ferrite is phase 8 and needs explicit approval.

**Consequences.** The engine can be built, tested and used without Ferrite. Integration work will
need an explicit interface, and it cannot be done by sharing internal types.

## D2: Own HTML and CSS parsers

Date: 2026-12-05

**Context.** Existing Rust crates (html5ever, cssparser) are mature. Using them would be faster to
start.

**Decision.** Write the HTML tokenizer, tree builder and CSS parser in this repository. Test the
HTML tree builder against html5lib-format cases.

**Consequences.** Full control over behaviour and bounds, and the project learns how the parsers
work. Cost: time, and the risk of differences from the reference behaviour, which is reduced by
the html5lib-format tests. The parsers are not claimed to be conformant.

## D3: Arena DOM with `NodeId`

Date: 2026-12-05

**Context.** A DOM in Rust usually uses `Rc<RefCell<_>>` or raw pointers, which are awkward to
reason about and to traverse without recursion.

**Decision.** `lode-dom` stores all nodes in one arena. Nodes refer to each other by `NodeId`
indices. There is no `Rc` or `RefCell`. Detached nodes stay in the arena.

**Consequences.** Ownership is simple, side tables (style, layout) are cheap to key by `NodeId`,
and iterative traversal is straightforward. Detached nodes are not freed until the document is
dropped. Slots are never reused, so `NodeId` has no generation counter. A future garbage collector
that reuses slots would invalidate side tables, which is a known risk (phase 7).

## D4: CPU rasterization first, wgpu later

Date: 2026-12-05

**Context.** Reftests need output that is the same from run to run.

**Decision.** Rasterize on the CPU with tiny-skia. Evaluate wgpu in phase 5 and add it later if
it is needed.

**Consequences.** Deterministic output for reference images and no GPU dependency in tests.
Rendering is slower than a GPU path, and the GPU path is not available yet.

## D5: Text stack

Date: 2026-12-05

**Context.** Text output must be deterministic, and the system font setup differs between
machines.

**Decision.** Use skrifa (fontations) for font data, metrics and outlines, harfrust for shaping, and
unicode-linebreak for UAX #14 line breaks. Bundle DejaVu faces (Sans, Sans Bold, Serif, Sans
Mono). Do not discover system fonts yet.
ttf-parser and rustybuzz were replaced (RUSTSEC-2026-0192, RUSTSEC-2026-0206: unmaintained);
skrifa and harfrust share one read-fonts. winit uses `wayland-csd-adwaita-notitle` so that
ab_glyph/ttf-parser stay out of the tree.

**Consequences.** Tests produce the same glyphs on every machine. Pages that name other fonts fall
back to the bundled faces. There is no italic face (`font-style` is a synthetic oblique of the upright faces, no synthesized bold). Characters a face lacks
fall back to the other bundled faces (see ENGINE_ROADMAP, Text). System font discovery is needed later for real use.

## D6: Small workspace

Date: 2026-12-05

**Context.** Every crate adds boundaries and maintenance.

**Decision.** Seven engine crates plus the shell. `lode-net`, `lode-platform` and `lode-js` are
created only when phases 6 and 7 need them.

**Consequences.** Fewer crates to maintain now. Some code may need to move later when those
crates are added. The window code currently lives in the shell, so `lode-platform` may take it over
later.

## D7: Licence MIT OR Apache-2.0

Date: 2026-12-05

**Context.** The licence must be stated for the repository.

**Decision.** Dual-licence under MIT OR Apache-2.0, following the usual Rust convention.

**Rationale.** Dual MIT OR Apache-2.0 is the Rust ecosystem convention. It keeps the engine
embeddable by permissive and Apache-licensed projects. Ferrite itself is MIT, which is compatible.

**Consequences.** `LICENSE-MIT` and `LICENSE-APACHE` are in the repository. The bundled DejaVu
fonts keep their own licence (Bitstream Vera), in `crates/lode-text/fonts/LICENSE-DejaVu.txt`.

## D8: cargo-deny bans on other engines

Date: 2026-12-05

**Context.** The project must show that no browser engine or WebView is used, not just claim it.

**Decision.** `cargo deny` bans crates named cef, wry, webkit2gtk, webview2, tauri, servo,
html5ever, cssparser, selectors and markup5ever. CI runs a `cargo tree` check that fails if a
Chromium, CEF or WebView crate is listed.

**Consequences.** The independence claim can be checked automatically. The ban on html5ever and
cssparser follows from D2. The list may need updating when dependencies change.

## D9: Dependency policy

Date: 2026-12-05

**Context.** Each dependency adds code that must be trusted and maintained.

**Decision.** A new dependency needs: a stated reason, a check of its maintenance status, a
licence from the allowlist, and no framework that takes over core browser behaviour.

**Consequences.** Fewer dependencies and a clearer record of why each one exists. Adding a
dependency takes more review time.

## D10: Networking in `lode-net`

Date: 2026-12-06

**Context.** Phase 6 needs real network loads. The owner approved networking and asked for the
dependencies that fit the project best. `docs/design/PHASE6_NETWORK_INPUT.md` already fixes the
architecture: a `lode-net` crate with the URL policy, origins and limits, and an embedder-supplied
`Fetcher` trait, with no async runtime.

**Decision.** Versions and licences checked on crates.io on 2026-12-06; all are on the allowlist.
- Transport: `ureq` 3 (MIT OR Apache-2.0, maintained, blocking, no async runtime). It is the
  built-in `Fetcher` behind the `http-client` feature. HTTP/1.1 only for now.
- TLS: `rustls` 0.23 (Apache-2.0 OR ISC OR MIT) with the `ring` provider (Apache-2.0 AND ISC).
  `aws-lc-rs` is rejected because it needs CMake and a C build and brings no benefit here.
- Certificates: `rustls-platform-verifier` (MIT OR Apache-2.0), so the OS trust store and its
  revocation data apply. There is no API to turn verification off.
  Note (M3.4): `cargo deny check licenses` reports `webpki-root-certs` (CDLA-Permissive-2.0), a
  dependency of `rustls-platform-verifier` that is compiled only for `wasm32`; it is not in any
  desktop build. `deny.toml` therefore checks only the desktop targets (`[graph] targets`),
  which keeps the licence allowlist unchanged; a wasm32 build would need this revisited.
- URLs: the `url` crate (WHATWG URL Standard, MIT OR Apache-2.0). URL parsing is security
  critical and well covered by that crate. D2 (own HTML and CSS parsers) is about the rendering
  pipeline, not this.
- Content encodings: gzip and deflate through `flate2` with the pure-Rust `miniz_oxide` backend,
  and brotli through `brotli-decompressor`. Decoded sizes count against the same limits.
- Images: `image` with no default features and only the `png`, `jpeg` (zune-jpeg), `gif` and
  `webp` decoders (all MIT OR Apache-2.0). Header dimensions are checked before allocation.
- Cookies, when phase 7 needs them: `cookie_store` with `psl` for the public suffix list,
  behind an embedder `CookieStore` trait so a browser can keep its own jar.
- System fonts and web fonts: `fontique` (same Linebender stack as skrifa and harfrust) for
  discovery; WOFF2 decoding is chosen when `@font-face` is built.
  Added (system fonts, opt-in): `fontique` 0.14 (Apache-2.0 OR MIT) with `default-features = false`
  and `std`, `system`, `fontconfig-dlopen`. On Linux the `system` backend uses `yeslogic-fontconfig-sys`
  (MIT); with `dlopen` it needs no pkg-config or fontconfig headers at build time and loads
  `libfontconfig` at run time (without it, only the bundled fonts and named paths work). New crates:
  fontique, parlance, linebender_resource_handle, hashbrown 0.17, memmap2, dlib, libloading and
  yeslogic-fontconfig-sys; `cargo deny check` passes. `fontique` memory-maps font files (its own
  `unsafe`; `lode-text` still forbids it).
- HTTP/2 needs `hyper`/`h2` and an async runtime. It is deferred. The `Fetcher` trait lets a
  second transport be added without changing the engine.

**Consequences.** Phase 6 can start, following the milestones of the phase 6 design. Each crate
lands with the change that needs it, with a check that its licence and maintenance still hold.
HTTP/2-only sites still work over HTTP/1.1, only more slowly.

## D11: JavaScript engine

Date: 2026-12-06

**Context.** The owner asked for the engine that would work best. D8 rules out V8,
SpiderMonkey and JavaScriptCore, the engines of Chromium, Gecko and WebKit. The candidates are
compared in `docs/design/INVALIDATION_AND_NODE_IDS.md` (I4).

**Decision.** Boa (`boa_engine` 0.22, MIT OR Unlicense, pure Rust, active).
- It keeps the memory-safety story of the rest of the workspace, which matters most for a
  component that runs hostile code.
- Its tracing GC fits the planned pins and weak wrapper map.
- QuickJS (through `rquickjs`, MIT) is faster at startup but is C with a history of CVEs, and
  would need an `unsafe` FFI crate. It stays the fallback.
- Nova is MPL-2.0, which is not on the allowlist, and is immature.

An evaluation gate opens phase 7. It covers startup time, a DOM micro-benchmark, memory per
wrapper, and an interrupt or fuel mechanism for runaway scripts. If Boa fails the gate, the
decision is revisited. The DOM side (checked ids, pins, the wrapper map, event listeners) is
engine-neutral, so a switch rewrites only `lode-js`.

**Consequences.** Script execution is slower than in mainstream browsers. Bindings are
generated from Web IDL rather than written by hand. Performance work in Boa can be contributed
upstream.

## D12: Process model

Date: 2026-12-06

**Context.** The owner left the process model to the lead. Real web content is hostile, and
process isolation is the main defence once JavaScript runs.

**Decision.** Build in one process first, but design every boundary for a sandboxed renderer:
- The renderer never opens sockets or files itself. All loads go through the embedder's
  `Fetcher` and `ResourcePolicy` (D10), so the network can live in another process.
- The public API stays message-shaped: commands in, events out, and no borrowed DOM handles
  across it. A `View` can then move into a child process behind a small IPC layer without
  changing embedders.
- Phase F adds a renderer process per site with OS sandboxing (seccomp and Landlock on Linux,
  AppContainer on Windows, Seatbelt on macOS) and a network process.
- JavaScript is not enabled for untrusted sites in a shipped browser (Ferrite, D14) until the
  sandboxed renderer exists.

**Consequences.** There is no IPC cost while the engine matures, and the security boundary is
designed in rather than retrofitted.

## D13: GPU rendering with wgpu

Date: 2026-12-06

**Context.** D4 deferred GPU work. The owner approved wgpu.

**Decision.** Add a wgpu backend (`wgpu` 31, MIT OR Apache-2.0) in phase E. It covers
compositing, layers, tiling, scrolling and animation without repainting, and replays the same
display list. tiny-skia stays as the CPU fallback and as the reference for reftests.

**Consequences.** A large dependency and GPU-specific bugs. Reftests compare both backends
within a tolerance.

## D14: Ferrite integration

Date: 2026-12-06

**Context.** The owner allowed Ferrite integration when the lead judges the engine ready.

**Decision.** The integration starts once these hold:
- milestone M3 is reached: static pages load over the network, images and stylesheets work,
  and links, forms, focus and scrolling are interactive;
- the security review of phase 6 is done.

Lodestone then enters Ferrite as an opt-in, experimental engine behind a setting. CEF stays the
default and is never removed. JavaScript in Ferrite waits for the sandboxed renderer (D12).

**Consequences.** Ferrite users can try Lodestone early on static sites without risk to the
default browser.

## D15: unicode-bidi for UAX #9

Date: 2026-12-06

**Context.** Right-to-left text needs the Unicode Bidirectional Algorithm (UAX #9): explicit
embeddings and isolates, weak and neutral type resolution, bracket pairing and the Unicode class
tables.

**Decision.** Use the `unicode-bidi` crate (0.3, `MIT OR Apache-2.0`, no required dependencies, with only
its `std` and `hardcoded-data` features). Lodestone builds the
crate's input (CSS `unicode-bidi` / `direction` become explicit formatting characters, CSS Writing
Modes 3 §2.4) and does the visual reordering of runs (L2) itself. Reimplementing the class tables
and the W, N and I rules was not worth the risk of subtle errors.

**Consequences.** One small, widely used dependency (also in `lode-css` for the first strong
character of `dir=auto`). The algorithm's embedding depth cap (125) comes with it.
