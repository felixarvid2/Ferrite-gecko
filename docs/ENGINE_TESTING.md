# Engine testing

## Status

Last updated: 2026-12-05

- Test results (2026-12-05, Linux x86_64, Rust 1.97, `cargo test --workspace`): 645 passed,
  0 failed, 0 ignored.
  - lode-css 217 (67 unit, 90 in `tests/css.rs`, 20 in `tests/calc.rs`, 40 in
    `tests/custom_properties.rs`), lode-dom 8,
    lode-fuzz 17 (3 unit, 14 in `tests/regressions.rs`), lode-html 59 (24 unit, 34 robustness,
    1 html5lib conformance harness), lode-layout 165, lode-paint 96, lode-text
    10, lode-shell 8 (3 unit, 5 CLI), lodestone 74
    (50 API tests, 12 border and outline tests in `tests/borders.rs`, 11 in
    `tests/visibility_canvas.rs`, and 1 reftest harness over 5 pages).
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo deny check bans licenses sources` pass on the same date.
- html5lib-tests (tree construction): **Implemented**. Upstream files vendored from
  web-platform-tests, plus 46 hand-written cases. Result: 1577 passed, 0 failed, 298 skipped.
- Reftests (rendered PNG vs committed reference): **Implemented** (5 pages)
- Robustness tests (random and malformed input, deep nesting): **Implemented** (34 tests in
  `lode-html`, including fragment parsing; see Robustness below)
- Fuzzing: **Implemented**. cargo-fuzz targets in `fuzz/`; `lode-fuzz` grammar-aware fuzzer
  (1M+ iterations, 0 failures). CI jobs `fuzz-smoke` and `fuzz-libfuzzer`.
- Focused WPT subset: **Planned**, only for supported areas
- CI workflow (`.github/workflows/ci.yml`: fmt, clippy, test, deny, independence check):
  **Implemented**
- Last recorded run: 2026-12-05, command above. Results are recorded here only after the command
  has actually run.

## Test types

### Unit tests

Each crate has unit tests for its own behaviour. Run with `cargo test --workspace`.

### html5lib-tests (tree construction)

The harness in `crates/lode-html/tests/conformance.rs` runs every `.dat` file in
`tests/conformance/` and `tests/html5lib/`. The upstream tree-construction files (55 `.dat` files from web-platform-tests
`html/syntax/parsing/resources/`) are vendored in `crates/lode-html/tests/html5lib/` (see its
README), with 46 hand-written cases in `crates/lode-html/tests/conformance/`.

Result: 1577 passed, 0 failed, 298 skipped. Skipped cases are those whose expected tree contains
an SVG or MathML element, or fragment cases whose context element is an SVG or MathML element
(foreign content is not implemented). `#document-fragment` cases with an HTML context element run
through `parse_fragment_with_options`, serialized with `serialize_html5lib_fragment`. `#script-on`
cases are parsed with `ParserOptions { scripting: true }` instead of being skipped. The four
processing-instruction cases that used to fail now pass; see
`crates/lode-html/tests/html5lib/FAILURES.md`.

The tree builder is checked with a pass-count floor (`BASELINE = 1577`): the number of passing cases
must not drop below the recorded value. The floor is raised when the count rises. History: 951, then
1017, then 1319, then 1325, then 1337, then 1457 (the `template.dat` cases and one `tests18.dat`
template case now run), then 1577 (the 120 `#document-fragment` cases with an HTML context element
now run). This is a non-regression check, not a claim of conformance. No other WPT
tests are run yet.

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
- The `~` combinator scans at most 512 sibling steps per match. `a ~ b` does not match when the
  nearest `a` is more than 512 siblings back. This is a documented deviation; see
  [SECURITY_MODEL.md](SECURITY_MODEL.md).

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
- The generators cover the newer features too: `calc()`/`min()`/`max()`/`clamp()` (including
  division by zero and overflow), `var()` chains and cycles, `@media` queries and nesting,
  `:is()`/`:not()`/`+`/`~` selectors, `border-radius`, `opacity`, `overflow`, `position` offsets,
  `font` shorthand, list-style types, `<ol start>`/`type`/`reversed`, and 3 to 600 levels of
  nested boxes with those styles.
- Confirmed bugs found this way get a test in `crates/lode-fuzz/tests/regressions.rs` (use
  `#[ignore = "BUG: ..."]` until fixed). The file also holds hand-picked adversarial inputs for
  the features above (deep calc, var() cycles and fallback chains, 3000 nested
  overflow/opacity boxes, huge radii and offsets, huge `<ol start>`).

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
