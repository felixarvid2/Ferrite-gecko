# Engine testing

## Status

Last updated: 2026-12-06

- Test results (2026-12-06, Linux x86_64, Rust 1.97, `cargo test --workspace`): 3292 passed,
  0 failed, 0 ignored.
  - lode-css 742 (144 unit, 17 in `tests/background_layers.rs`, 8 in `tests/bidi.rs`, 17 in
    `tests/border_image.rs`, 29 in `tests/calc.rs`, 4 in `tests/clear.rs`, 17 in
    `tests/container.rs`, 13 in `tests/container_units.rs`, 18 in `tests/counter_style.rs`, 12
    in `tests/counters.rs`, 222 in `tests/css.rs`, 40 in `tests/custom_properties.rs`, 10 in
    `tests/emphasis.rs`, 10 in `tests/first_line.rs`, 6 in `tests/float.rs`, 4 in
    `tests/font_family_names.rs`, 12 in `tests/font_features.rs`, 8 in `tests/form_states.rs`, 7
    in `tests/has.rs`, 3 in `tests/img_hints.rs`, 13 in `tests/layer.rs`, 20 in
    `tests/logical.rs`, 8 in `tests/marker.rs`, 12 in `tests/multicol.rs`, 18 in
    `tests/nesting.rs`, 5 in `tests/overflow_clip_margin.rs`, 5 in `tests/pointer.rs`, 14 in
    `tests/property_rule.rs`, 10 in `tests/pseudo.rs`, 24 in `tests/scope.rs`, 2 in
    `tests/sheet_base_url.rs`, 10 in `tests/text_wrap.rs`), lode-dom 32, lode-fuzz 22 (3 unit,
    19 in `tests/regressions.rs`), lode-html 95 (55 unit, 39 robustness, 1 html5lib conformance
    harness), lode-layout 860, lode-net 98 (0 unit, 8 in `tests/body.rs`, 9 in
    `tests/data_url.rs`, 6 in `tests/fetch.rs`, 19 in `tests/http.rs`, 5 in `tests/origin.rs`, 9
    in `tests/policy.rs`, 24 in `tests/redirect.rs`, 5 in `tests/referrer.rs`, 13 in
    `tests/sniff.rs`), lode-image 11, lode-paint 375, lode-text 49, lode-shell 22 (11 unit, 11
    CLI), lodestone 986 (66 API tests, 6 in `tests/absolute_position.rs`, 5 in
    `tests/aspect_ratio.rs`, 12 in `tests/async_stylesheets.rs`, 19 in
    `tests/background_images.rs`, 13 in `tests/background_layers.rs`, 13 in `tests/base_url.rs`,
    13 in `tests/bidi.rs`, 10 in `tests/blend_modes.rs`, 22 in `tests/border_image.rs`, 12 in
    `tests/borders.rs`, 8 in `tests/box_shadow.rs`, 9 in `tests/clip_path.rs`, 3 in
    `tests/color_functions.rs`, 3 in `tests/complex_selectors.rs`, 16 in
    `tests/container_queries.rs`, 20 in `tests/container_units.rs`, 5 in
    `tests/counter_style.rs`, 16 in `tests/counters.rs`, 5 in `tests/encoding.rs`, 16 in
    `tests/filters.rs`, 17 in `tests/first_letter.rs`, 41 in `tests/first_line.rs`, 5 in
    `tests/float_lines.rs`, 2 in `tests/font_fallback.rs`, 6 in `tests/font_features.rs`, 7 in
    `tests/font_synthesis.rs`, 3 in `tests/font_units.rs`, 13 in `tests/form_controls.rs`, 14 in
    `tests/fragments.rs`, 7 in `tests/generated_content.rs`, 21 in `tests/gradients.rs`, 9 in
    `tests/grid.rs`, 4 in `tests/grid_baseline.rs`, 6 in `tests/grid_part2.rs`, 2 in
    `tests/has_selector.rs`, 16 in `tests/hit_test.rs`, 13 in `tests/http_images.rs`, 36 in
    `tests/images.rs`, 8 in `tests/justify.rs`, 17 in `tests/keyboard.rs`, 3 in
    `tests/layout_cache.rs`, 16 in `tests/line_clamp.rs`, 5 in `tests/list_inside.rs`, 6 in
    `tests/logical_properties.rs`, 11 in `tests/marker.rs`, 17 in `tests/mask.rs`, 3 in
    `tests/math_round.rs`, 3 in `tests/media_features.rs`, 12 in `tests/multicol.rs`, 3 in
    `tests/nesting.rs`, 11 in `tests/network_nav.rs`, 6 in `tests/oblique.rs`, 7 in
    `tests/outline_radius.rs`, 7 in `tests/overflow.rs`, 4 in `tests/overflow_clip_margin.rs`,
    25 in `tests/pointer.rs`, 4 in `tests/property_rule.rs`, 19 in `tests/pump_mutation.rs`, 19
    in `tests/redirects.rs`, 11 in `tests/rounded_borders_clip.rs`, 8 in `tests/rtl_layout.rs`,
    3 in `tests/scope.rs`, 13 in `tests/scroll_containers.rs`, 6 in `tests/size_keywords.rs`, 5
    in `tests/small_caps.rs`, 5 in `tests/soft_hyphens.rs`, 7 in `tests/sticky.rs`, 19 in
    `tests/stylesheets.rs`, 4 in `tests/system_fonts.rs`, 5 in `tests/tab_size.rs`, 19 in
    `tests/tables.rs`, 12 in `tests/tables_collapse.rs`, 4 in `tests/tables_minmax.rs`, 15 in
    `tests/tables_part3.rs`, 7 in `tests/text_decoration_style.rs`, 8 in
    `tests/text_emphasis.rs`, 3 in `tests/text_overflow.rs`, 8 in `tests/text_shadow.rs`, 5 in
    `tests/text_underline_offset.rs`, 13 in `tests/text_wrap.rs`, 18 in `tests/transforms.rs`, 7
    in `tests/vertical_align.rs`, 11 in `tests/visibility_canvas.rs`, 16 in
    `tests/web_fonts.rs`, 15 in `tests/z_index.rs`, and 1 reftest harness over 5 pages).
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and
  `cargo deny check bans licenses sources` pass on the same date.
- html5lib-tests (tree construction): **Implemented**. Upstream files vendored from
  web-platform-tests, plus 48 hand-written cases. Result: 1877 passed, 0 failed, 0 skipped.
- Reftests (rendered PNG vs committed reference): **Implemented** (5 pages)
- Robustness tests (random and malformed input, deep nesting): **Implemented** (39 tests in
  `lode-html`, including fragment parsing and foreign content; see Robustness below)
- Fuzzing: **Implemented**. cargo-fuzz targets in `fuzz/`; `lode-fuzz` grammar-aware fuzzer
  (1M+ iterations, 0 failures). CI jobs `fuzz-smoke` and `fuzz-libfuzzer`.
- Focused WPT subset: **Planned**, only for supported areas
- CI workflow (`.github/workflows/ci.yml`: fmt, clippy, test, deny, independence check):
  **Implemented**
- Last recorded run: 2026-12-06, command above. Results are recorded here only after the command
  has actually run.

## Test types

### Unit tests

Each crate has unit tests for its own behaviour. Run with `cargo test --workspace`.

### html5lib-tests (tree construction)

The harness in `crates/lode-html/tests/conformance.rs` runs every `.dat` file in
`tests/conformance/` and `tests/html5lib/`. The upstream tree-construction files (55 `.dat` files from web-platform-tests
`html/syntax/parsing/resources/`) are vendored in `crates/lode-html/tests/html5lib/` (see its
README), with 48 hand-written cases in `crates/lode-html/tests/conformance/`.

Result: 1877 passed, 0 failed, 0 skipped. Cases whose expected tree contains SVG or MathML
elements run, and so do `#document-fragment` cases whose context element is an SVG or MathML
element (an optional `svg`/`math` prefix, section 13.2.6.5, with optional attributes such as
`encoding="text/html"`). `#document-fragment` cases run through
`parse_fragment_with_options`, serialized with `serialize_html5lib_fragment`. `#script-on` cases are
parsed with `ParserOptions { scripting: true }`. The processing-instruction cases that used to fail
now pass; see `crates/lode-html/tests/html5lib/FAILURES.md`.

The tree builder is checked with a pass-count floor (`BASELINE = 1877`): the number of passing cases
must not drop below the recorded value. The floor is raised when the count rises. History: 951, then
1017, then 1319, then 1325, then 1337, then 1457 (the `template.dat` cases and one `tests18.dat`
template case now run), then 1577 (the 120 `#document-fragment` cases with an HTML context element
run), then 1875 (the 298 SVG/MathML foreign-content cases, including the foreign fragment
contexts, now run), then 1877 (two hand-written `annotation-xml` context cases with and without
an `encoding` attribute). This is a non-regression check, not a claim of conformance. No other WPT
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
- Foreign content is bounded: breakout tags pop until an HTML element or an integration point,
  the foreign end-tag walk visits each open element at most once per token (the stack is capped at
  512), and CDATA sections and NULL characters cannot recurse. `foreign_content_is_bounded` covers
  2 048 nested SVG elements, 10 000 breakout tags, unterminated CDATA and huge foreign attribute
  sets under a 20 s budget.
- Measured in release builds (2026-12-05, architecture review). HTML and CSS parsing stays linear:
  1M unclosed `(` in 0.23 s, 1M stray end tags in 0.14 s, 200k nested divs in 0.44 s.
- Regressions found and fixed in the review, each with a measured before and after:
  - Inline layout was quadratic: 2.4 MB of spans took 90 s; 100 000 spans now render in 0.92 s.
  - Duplicate classes made selector matching quadratic: 80 KB took 2.9 s; now 0.02 s.
  - Selector matching cost rules times depth per element: 241 KB took 47 s; now 0.51 s, using an
    ancestor counting Bloom filter and budgets (see [SECURITY_MODEL.md](SECURITY_MODEL.md)).
  - Each frame cost as much as the whole document. Rendering now translates and culls; it is still
    linear in the number of display items per frame.
  - Intrinsic sizing re-measured every subtree once per nesting level: 150 nested wrapping flex
    containers with 600 nested flex spans (750 boxes) took 3.6 s, above the fuzz check's 2 s
    threshold. Each `BoxNode` now memoizes its content measure, so the same input takes about
    410 ms in a release fuzz run; `nested_wrapping_flex_measures_each_box_once` is the regression
    test.
- Adversarial pages can hit the matching budget. Selectors that still need an ancestor walk then
  stop matching. This is a deliberate deviation that affects only such pages.
- The `~` combinator scans at most 512 sibling steps per match. `a ~ b` does not match when the
  nearest `a` is more than 512 siblings back. This is a documented deviation; see
  [SECURITY_MODEL.md](SECURITY_MODEL.md).

### Fuzzing

Two layers, both calling the same entry points in `crates/lode-fuzz` (`fuzz_html`, `fuzz_css`,
`fuzz_style_attr`, `fuzz_pipeline`, `fuzz_decode`, `fuzz_data_url`). None may panic on any input. The pipeline target loads the
bytes at 64x64, applies a byte-chosen resize and scroll, renders, and asserts: frame size equals
viewport, fully opaque, `document_height()` finite and >= 0, `scroll_y()` within bounds.

- Stable driver (grammar-aware generators plus byte mutation of `tests/fixtures` and
  `tests/reftests`; catches panics; flags inputs slower than 2 s):
  `cargo run --release -p lode-fuzz -- <html|css|style_attr|pipeline|decode|data_url|image_decode|all> --iterations 20000 --seed 1`
  (also `--max-len`, `--slow-ms`, `--artifacts`). A failing input is written to
  `fuzz/artifacts/<target>/` and the exit code is non-zero. `--replay FILE` (repeatable) runs saved
  inputs once each and prints the time per input, which separates a real slow input from a
  machine that was busy when it was flagged. CI runs this as `fuzz-smoke`.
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

Image decoding has the `image_decode` target (`lode_fuzz::fuzz_image_decode`: PNG, JPEG, GIF and WebP
under small limits, checking that a success matches the probed size and is premultiplied), seeded
with 1x1 images and signature-prefixed noise. CI's libFuzzer list needs `image_decode` added.

### WPT (later)

Selected web-platform-tests will be run only for areas the engine claims to support. No WPT tests
are run yet. Passing rates are not reported for unsupported areas.

### Performance

`lode-shell --bench [N] [--bench-iterations n]` generates a deterministic page of exactly N elements
(default 10 000, at most 1 000 000; a mix of nested `div`s, paragraphs with text, lists, inline
`span`/`b`, and a `<style>` block with class, descendant and child selectors) and times each stage
of `Engine::time_pipeline` with `std::time::Instant`. It runs the stages `n` times (default 5, at
most 1000) and prints min and median per stage. `paint` is display-list construction plus the
culling index; `raster` is one viewport (800x600 by default, `--width`/`--height`) at scroll 0.
Run it with a release build: `cargo build --release -p lode-shell && target/release/lode-shell --bench`.
No test asserts on timings; the CLI tests only check the shape of the table.

Measured 2026-12-05 on a 4-core (`nproc` 4) `x86_64` Intel Xeon @ 2.10GHz container, release build,
default options (10 000 elements, 5 iterations). The numbers are indicative only: a shared
container, a single run of the command, no warm-up control, and they vary by several percent to
tens of percent between runs (second run of the same command included below).

```
elements:      10000
html bytes:    254790
dom nodes:     19166
display items: 15827
viewport:      800x600
iterations:    5

stage        min (ms)  median (ms)
parse            5.30         8.79
style           15.68        20.01
layout         110.01       127.69
paint            5.66         6.09
raster           3.63         4.16
total          147.99       168.06
```

Second run: total min 152.05 ms, median 167.16 ms (layout 114.98 / 122.77, style 19.53 / 21.30).
Layout dominates (about three quarters of the total); raster is cheap because only the viewport
is drawn.

### Resize timings

`lode-shell --timings [BYTES] [--resize-width px] [--timings-iterations n] [--width px]` (or
`--timings FILE.html`) times a full style + layout + display list pass and then a resize to
another width, by stage, as `View::load_html` and `View::resize` run them (a resize recomputes
styles, lays out again and rebuilds the display list). Without a file it generates a deterministic
text-heavy page of about BYTES (default 540 000): headings, paragraphs with `em`, `strong`, `a` and
`code`, lists, quotes and a table every 40 blocks, from a 69-word vocabulary (the generator is in
`shell/src/timings.rs`; the original 540 KB and 5.4 MB pages are not in the repository). The
stages are leaf timers inside layout (`lode_layout::LayoutTimings`): box generation, white-space
processing, shaping, line break opportunities; "block/inline/flex/grid" is the rest of layout
(line filling, boxes, tables, intrinsic sizing). The minimum over the runs is printed per stage.

Command: `cargo build --release -p lode-shell && target/release/lode-shell --timings 540000` and
`--timings 5400000`. Measured 2026-12-06, 4-core Intel Xeon @ 2.30GHz container (shared, so
variation of 10 to 30 percent between runs; before and after were run back to back), release
build, 800 px to 640 px, 3 iterations, minimum per stage, ms:

| Stage | 540 KB full | 540 KB resize, before | 540 KB resize, after | 5.4 MB full | 5.4 MB resize, before | 5.4 MB resize, after |
|---|---|---|---|---|---|---|
| cascade | 44 | 36 | 34 | 393 | 337 | 348 |
| box generation | 15 | 11 | 12 | 138 | 122 | 122 |
| white-space | 8 | 8 | 7 | 75 | 72 | 77 |
| shaping | 367 | 380 | 8 | 3670 | 3590 | 2150 |
| line break opportunities | 7 | 6 | 6 | 69 | 65 | 67 |
| block/inline/flex/grid | 62 | 60 | 98 | 649 | 601 | 1199 |
| layout total | 461 | 466 | 131 | 4601 | 4489 | 3615 |
| display list + index | 11 | 13 | 10 | 122 | 134 | 132 |
| style + layout + display list | 516 | 514 | 175 | 5115 | 4959 | 4095 |

"Full" is the first pass of the binary before the layout cache (the first pass with the cache is
slower by the cost of filling it: 540 KB layout 461 to 520 ms). Findings: shaping is 80 percent of
a resize (366 of 466 ms, 3590 of 4489 ms); the cascade is 7 to 8 percent, everything else small.
The 6.9 s and 0.5 s figures of the design review are reproduced (5.0 s and 0.51 s on this
machine for pages of about these sizes, so the generated pages are a fair stand-in, though not the
same). With the `LayoutCache` (design step 3) the 540 KB resize drops from 514 to 175 ms (2.9
times) and shaping from 380 to 8 ms. The 5.4 MB page is only partly helped: its shaped text needs
about 160 MiB and the cache is capped at 64 MiB (`lode_layout::MAX_CACHE_BYTES`), so about 40
percent of the document is cached (the start), shaping falls from 3590 to 2150 ms and the resize
from 4959 to 4095 ms. A hit costs about 0.2 microseconds (hash, text compare, glyph copy), which
is the rise of "block/inline/flex/grid". What remains on a resize of the 540 KB page: cascade 34,
layout 98 (line filling, boxes), display list 10 ms.

## Commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check bans licenses sources
cargo run -p lode-shell -- <file.html> --png out.png
cargo run --release -p lode-shell -- --bench
cargo run --release -p lode-shell -- --timings 540000
```

Independence check (CI job, M1.11): `cargo tree` must not contain any browser engine or WebView
crate. The CI step fails if one is listed. `cargo-deny` bans enforce the same list (see
[DECISIONS.md](DECISIONS.md), D8).

## Reporting rules

- A test counts as passing only if it was run in the current state of the code.
- Record the command, date and result in the Status section of the relevant document.
- Failing or skipped tests are reported as such. Planned tests are not described as passing.
