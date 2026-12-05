# Engine testing

## Status

Last updated: 2026-12-05

- Unit tests: `gecko-dom` **Implemented** (6 tests). Other crates **In progress**.
- html5lib-tests subset (tree construction): **Planned** (M1.4)
- Reftests (rendered PNG vs committed reference): **Planned** (M1.9)
- Robustness tests (random input, 100 000-deep nesting): **Planned**
- Fuzzing (cargo-fuzz) of parsers: **Planned**
- Focused WPT subset: **Planned**, only for supported areas
- CI workflow (`.github/workflows/ci.yml`: fmt, clippy, test, deny, independence): **Planned**
- Last recorded run: none. A result is recorded here only after the command has actually run.

## Test types

### Unit tests

Each crate has unit tests for its own behaviour. Run with `cargo test --workspace`.

### html5lib-tests (tree construction)

A subset of html5lib-tests is vendored in `gecko-html`. The tree builder is checked against it
with a pass-count floor: the number of passing cases must not drop below the recorded value.
The floor is raised when the count rises. This is a non-regression check, not a claim of
conformance.

### Reftests

The engine renders a test page to RGBA and compares it with a committed PNG reference. The
comparison uses a small per-pixel tolerance. Rendering is CPU-only (tiny-skia), so output is
deterministic on the same platform and the bundled DejaVu fonts are used. Image diff tools live in
`gecko-paint`.

TODO: record the tolerance value once the reftest harness exists.

### Robustness

- Random and malformed input must not panic. Parsers are fed random bytes and strings.
- Deep nesting (100 000 levels) must not overflow the stack. The DOM iterators are iterative, and
  CSS block parsing is non-recursive.

### WPT (later)

Selected web-platform-tests will be run only for areas the engine claims to support. Passing
rates are not reported for unsupported areas.

### Fuzzing (planned)

`cargo-fuzz` targets for the HTML tokenizer and tree builder, the CSS parser, and the image
decoder path.

## Commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check bans licenses sources
cargo run -p gecko-shell -- <file.html> --png out.png   # Planned: gecko-shell is not implemented yet
```

Independence check (planned, M1.11): `cargo tree` must not contain any browser engine or WebView
crate. `cargo-deny` bans enforce the same list (see [DECISIONS.md](DECISIONS.md), D8).

## Reporting rules

- A test counts as passing only if it was run in the current state of the code.
- Record the command, date and result in the Status section of the relevant document.
- Failing or skipped tests are reported as such. Planned tests are not described as passing.
