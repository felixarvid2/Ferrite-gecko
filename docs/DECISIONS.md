# Decisions

## Status

Last updated: 2026-12-05

Decisions are recorded with context, the decision, and its consequences. A decision is only
revised by adding a new entry that supersedes it; old entries are kept.

| ID | Decision | Status |
|---|---|---|
| D1 | Separate repository, no Ferrite dependency | Accepted |
| D2 | Own HTML and CSS parsers | Accepted |
| D3 | Arena DOM with `NodeId` | Accepted |
| D4 | CPU rasterization with tiny-skia first, wgpu later | Accepted |
| D5 | Text stack: ttf-parser, rustybuzz, unicode-linebreak, bundled DejaVu | Accepted |
| D6 | Small workspace; net, platform and js crates deferred | Accepted |
| D7 | Licence MIT OR Apache-2.0 | Accepted |
| D8 | cargo-deny bans on browser engine and WebView crates | Accepted |
| D9 | Dependency policy | Accepted |

## D1: Separate repository, no Ferrite dependency

Date: 2026-12-05

**Context.** Ferrite is a browser on CEF/Chromium. Ferrite Gecko is meant to become an
independent engine that can be evaluated on its own.

**Decision.** Ferrite Gecko lives in its own repository. No crate in it depends on a Ferrite
crate. Integration into Ferrite is phase 8 and needs explicit approval.

**Consequences.** The engine can be built, tested and used without Ferrite. Integration work will
need an explicit interface, and it cannot be done by sharing internal types.

## D2: Own HTML and CSS parsers

Date: 2026-12-05

**Context.** Existing Rust crates (html5ever, cssparser) are mature. Using them would be faster to
start.

**Decision.** Write the HTML tokenizer, tree builder and CSS parser in this repository. Test the
HTML tree builder against html5lib-tests.

**Consequences.** Full control over behaviour and bounds, and the project learns how the parsers
work. Cost: time, and the risk of differences from the reference behaviour, which is reduced by
the html5lib-tests subset. The parsers are not claimed to be conformant.

## D3: Arena DOM with `NodeId`

Date: 2026-12-05

**Context.** A DOM in Rust usually uses `Rc<RefCell<_>>` or raw pointers, which are awkward to
reason about and to traverse without recursion.

**Decision.** `gecko-dom` stores all nodes in one arena. Nodes refer to each other by `NodeId`
indices. There is no `Rc` or `RefCell`. Detached nodes stay in the arena.

**Consequences.** Ownership is simple, side tables (style, layout) are cheap to key by `NodeId`,
and iterative traversal is straightforward. Detached nodes are not freed until the document is
dropped. The same layout is a good base for a future JavaScript garbage collector, but linking
the two is a known risk (phase 7).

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

**Decision.** Use ttf-parser for font data and metrics, rustybuzz for shaping, and
unicode-linebreak for UAX #14 line breaks. Bundle DejaVu faces. Do not discover system fonts yet.

**Consequences.** Tests produce the same glyphs on every machine. Pages that name other fonts fall
back to the bundled faces. System font discovery is needed later for real use.

## D6: Small workspace

Date: 2026-12-05

**Context.** Every crate adds boundaries and maintenance.

**Decision.** Seven engine crates plus the shell. `gecko-net`, `gecko-platform` and `gecko-js` are
created only when phases 6 and 7 need them.

**Consequences.** Fewer crates to maintain now. Some code may need to move later when those
crates are added.

## D7: Licence MIT OR Apache-2.0

Date: 2026-12-05

**Context.** The licence must be stated for the repository. (Rationale beyond this is TODO: the
planning notes do not record the reasons for choosing this pair.)

**Decision.** Dual-licence under MIT OR Apache-2.0, following the usual Rust convention.

**Consequences.** Licence files `LICENSE-MIT` and `LICENSE-APACHE` must be present (TODO: not in
the repository yet). The bundled DejaVu fonts keep their own licence (Bitstream Vera).

## D8: cargo-deny bans on other engines

Date: 2026-12-05

**Context.** The project must show that no browser engine or WebView is used, not just claim it.

**Decision.** `cargo deny` bans crates named cef, wry, webkit, webview, tauri, servo, html5ever
and cssparser. CI runs a `cargo tree` independence check.

**Consequences.** The independence claim can be checked automatically. The ban on html5ever and
cssparser follows from D2. The list may need updating when dependencies change.

## D9: Dependency policy

Date: 2026-12-05

**Context.** Each dependency adds code that must be trusted and maintained.

**Decision.** A new dependency needs: a stated reason, a check of its maintenance status, a
licence from the allowlist, and no framework that takes over core browser behaviour.

**Consequences.** Fewer dependencies and a clearer record of why each one exists. Adding a
dependency takes more review time.
