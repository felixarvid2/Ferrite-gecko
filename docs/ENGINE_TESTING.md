# Engine testing

## Status

Last updated: 2026-12-05

- Test results (2026-12-05, Linux x86_64, Rust 1.97, `cargo test --workspace`): 207 passed,
  0 failed, 0 ignored.
  - lode-dom 6, lode-html 28 (15 unit, 12 robustness, 1 conformance harness with 40 cases),
    lode-css 54, lode-text 8, lode-layout 50, lode-paint 15, lodestone 38 (37 API tests and 1
    reftest harness over 5 pages), lode-shell 8.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo deny check bans licenses sources` pass on the same date.
- html5lib-tests (tree construction): **Implemented** as a harness over 40 hand-written cases in
  html5lib format. Upstream files are not vendored. Vendoring WPT's html5lib-derived tests and
  recording a pass rate is **Planned**.
- Reftests (rendered PNG vs committed reference): **Implemented** (5 pages)
- Robustness tests (random and malformed input, deep nesting): **Implemented** (12 tests in
  `lode-html`; see Robustness below)
- Fuzzing (cargo-fuzz) of parsers: **Planned**
- Focused WPT subset: **Planned**, only for supported areas
- CI workflow (`.github/workflows/ci.yml`: fmt, clippy, test, deny, independence check):
  **Implemented**
- Last recorded run: 2026-12-05, command above. Results are recorded here only after the command
  has actually run.

## Test types

### Unit tests

Each crate has unit tests for its own behaviour. Run with `cargo test --workspace`.

### html5lib-tests (tree construction)

The harness in `crates/lode-html/tests/conformance.rs` runs any `.dat` file placed in
`tests/html5lib/`. It currently runs 40 hand-written cases in html5lib format, all passing. The
upstream html5lib-tests tree-construction files have moved to web-platform-tests and are not
vendored here. The tree builder is checked with a pass-count floor: the number of passing cases
must not drop below the recorded value. The floor is raised when the count rises. This is a
non-regression check, not a claim of conformance.

### Reftests

The engine renders a test page to RGBA and compares it with a committed PNG reference. Reference
images and pages are in `tests/reftests/` (`blocks`, `margin-collapse`, `text-wrap`, `pre`,
`cascade`). They are rendered at 400x300. The comparison uses a per-channel tolerance of 2, and at
most 0.1% of pixels may differ. Rendering is CPU-only (tiny-skia), so output is deterministic on the
same platform and the bundled DejaVu fonts are used. `LODE_UPDATE_REFTESTS=1` regenerates the
references. The references are Lodestone's own reviewed output, so these tests are regression
tests. They are not browser-verified. Image diff tools live in `lode-paint`.

### Robustness

- Random and malformed input must not panic. Parsers are fed random bytes and strings.
- Deep nesting must not overflow the stack. The DOM iterators are iterative, and CSS block
  parsing is non-recursive.
- Measured in release builds (2026-12-05, architecture review). HTML and CSS parsing stays linear:
  1M unclosed `(` in 0.23 s, 1M stray end tags in 0.14 s, 200k nested divs in 0.44 s.
- Regressions found and fixed in the review, each with a measured before and after:
  - Inline layout was quadratic: 2.4 MB of spans took 90 s; 100 000 spans now render in 0.92 s.
  - Duplicate classes made selector matching quadratic: 80 KB took 2.9 s; now 0.02 s.
  - Selector matching cost rules times depth per element: 241 KB took 47 s; now 0.51 s, using an
    ancestor counting Bloom filter and budgets (see [SECURITY_MODEL.md](SECURITY_MODEL.md)).
  - Each frame cost as much as the whole document. Rendering now translates and culls; it is still
    linear in the number of display items per frame.
- Adversarial pages can hit the matching budget. Selectors that still need an ancestor walk then
  stop matching. This is a deliberate deviation that affects only such pages.

### Fuzzing

Two layers, both calling the same entry points in `crates/lode-fuzz` (`fuzz_html`, `fuzz_css`,
`fuzz_style_attr`, `fuzz_pipeline`). None may panic on any input. The pipeline target loads the
bytes at 64x64, applies a byte-chosen resize and scroll, renders, and asserts: frame size equals
viewport, fully opaque, `document_height()` finite and >= 0, `scroll_y()` within bounds.

- Stable driver (grammar-aware generators plus byte mutation of `tests/fixtures` and
  `tests/reftests`; catches panics; flags inputs slower than 2 s):
  `cargo run --release -p lode-fuzz -- <html|css|style_attr|pipeline|all> --iterations 20000 --seed 1`
  (also `--max-len`, `--slow-ms`, `--artifacts`). A failing input is written to
  `fuzz/artifacts/<target>/` and the exit code is non-zero. CI runs this as `fuzz-smoke`.
- libFuzzer (coverage-guided, needs nightly and `cargo install cargo-fuzz --locked`). The root
  `rust-toolchain.toml` pins stable, so name nightly explicitly:
  `cd fuzz && cargo +nightly fuzz run html -- -max_total_time=60` (targets: `html`, `css`,
  `style_attr`, `pipeline`). CI runs this as `fuzz-libfuzzer`.
- Confirmed bugs found this way get an `#[ignore = "BUG: ..."]` test in
  `crates/lode-fuzz/tests/regressions.rs` until fixed.

The image decoder path does not exist yet, because there is no image input.

### WPT (later)

Selected web-platform-tests will be run only for areas the engine claims to support. No WPT tests
are run yet. Passing rates are not reported for unsupported areas.

## Commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check bans licenses sources
cargo run -p lode-shell -- <file.html> --png out.png
```

Independence check (CI job, M1.11): `cargo tree` must not contain any browser engine or WebView
crate. The CI step fails if one is listed. `cargo-deny` bans enforce the same list (see
[DECISIONS.md](DECISIONS.md), D8).

## Reporting rules

- A test counts as passing only if it was run in the current state of the code.
- Record the command, date and result in the Status section of the relevant document.
- Failing or skipped tests are reported as such. Planned tests are not described as passing.
