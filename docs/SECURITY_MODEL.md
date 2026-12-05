# Security model

## Status

Last updated: 2026-12-05

- Current state: **not safe for general web browsing**.
- Single process, no sandbox: **Implemented** (by design today)
- No network access, no JavaScript: **Implemented** (by design today)
- Controls listed under "Controls" below: status per item, see that section
- Security review checklist: **Planned**
- Fuzzing: **Planned**

## Scope today

The engine currently loads only local files and strings that the embedder passes in. It does not
fetch resources, run scripts, or load plugins. Its only inputs are HTML, CSS, font files bundled
with the repository, and image data the embedder supplies.

Because the content is trusted in the current scope, the main risks are crashes, unbounded
resource use and memory-safety bugs in parsers.

## Threat model (current)

| Asset / risk | Source | Status of mitigation |
|---|---|---|
| Crash or hang on malformed HTML or CSS | Input from the embedder | Parsers are bounded (see Controls); fuzzing **Planned** |
| Memory corruption | Parser or renderer code | No `unsafe` code: **Implemented** (`unsafe_code = "forbid"`) |
| Stack overflow on deep nesting | Deep HTML or CSS | Depth caps and iterative traversal: **In progress** |
| Huge image allocation | Image input | Size clamp: **In progress** |
| Dependency supply chain | Crates | cargo-deny bans, licences and sources: **Planned** (CI) |

## Out of scope today

Not handled, because the features do not exist yet:

- Hostile web content, untrusted origins, cross-site attacks
- Network protocols and TLS
- Cookies, storage, private browsing
- Script execution and its isolation
- Filesystem access beyond what the embedder passes in
- Process isolation and sandboxing

## Controls

In place or being built:

- No `unsafe` code in the workspace (`unsafe_code = "forbid"`). **Implemented**
- Parsers do not panic on malformed input. **In progress**
- Bounded parsing: open-element stack cap, depth caps, non-recursive CSS block parsing,
  image size clamp. **In progress**
- DOM iterators are iterative. **Implemented** in `gecko-dom` (verify with tests before relying on it)

Planned, for the phases that need them:

- URL validation and an origin model with same-origin foundations (phase 6)
- TLS verification using rustls with the platform verifier, when networking arrives (phase 6)
- Redirect, size and time limits (phase 6)
- `file:` access only when the embedder allows it (phase 6)
- Permission decisions delegated to the embedder through `EmbedderDelegate` (phase 6)
- Cookie and storage isolation per origin and per embedder-chosen context, including private
  browsing (phase 6)
- Script isolation (phase 7)
- Process isolation, evaluated in phases 6 to 8
- Fuzzing of parsers with cargo-fuzz

## Review checklist (planned)

Before a change is merged, a reviewer checks:

1. Does the change add `unsafe` code, or a dependency that brings it in?
2. Can any input from the embedder cause a panic, an unbounded loop, or unbounded recursion?
3. Are sizes and counts that come from input capped?
4. Does the change add network, file or process access? If so, is it covered by the model above?
5. Are new dependencies allowed by the policy in [DECISIONS.md](DECISIONS.md) (D9) and by
   `cargo deny`?

TODO: add the review process owner and the procedure for reporting vulnerabilities. There is no
contact address in the repository yet.
