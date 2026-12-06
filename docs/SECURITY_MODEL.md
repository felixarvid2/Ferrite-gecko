# Security model

## Status

Last updated: 2026-12-06

- Current state: **not safe for general web browsing**.
- Single process, no sandbox: **Implemented** (by design today)
- No network access, no JavaScript: **Implemented** (by design today)
- `file:` access gating (off by default, delegate consulted before any read, regular files only,
  size limit): **Implemented**
- Controls listed under "Controls" below: status per item, see that section
- Security review checklist: **Planned**
- Fuzzing: **Implemented** (stable driver and cargo-fuzz targets; see ENGINE_TESTING)

## Scope today

The engine currently loads only local files and strings that the embedder passes in. It does not
fetch resources, run scripts, or load plugins. Its inputs are HTML and CSS (from strings or from
`file:` URLs when enabled), and font files bundled with the repository.

Because the content is trusted in the current scope, the main risks are crashes, unbounded
resource use and memory-safety bugs in parsers.

## Threat model (current)

| Asset / risk | Source | Status of mitigation |
|---|---|---|
| Crash or hang on malformed HTML or CSS | Input from the embedder | Parsers are bounded for HTML and CSS parsing (see Controls); fuzzing **Implemented** |
| Memory corruption | Parser or renderer code | No `unsafe` code: **Implemented** (`unsafe_code = "forbid"`) |
| Stack overflow on deep nesting | Deep HTML or CSS | Depth caps and iterative traversal: **Implemented** |
| Unbounded layout or style cost | Adversarial HTML or CSS | Budgets and fixes (see Controls): **Implemented** |
| Reading unexpected files | `file:` URLs | Gated: **Implemented** (see Controls) |
| Dependency supply chain | Crates | cargo-deny bans, licences and sources: **Implemented** (CI) |

## Out of scope today

Not handled, because the features do not exist yet:

- Hostile web content, untrusted origins, cross-site attacks
- Network protocols and TLS
- Cookies, storage, private browsing
- Script execution and its isolation
- Filesystem access beyond `file:` URLs that the configuration and the delegate allow
- Process isolation and sandboxing

## Controls

In place or being built:

- No `unsafe` code in the workspace (`unsafe_code = "forbid"`). **Implemented**
- Parsers do not panic on malformed input (random and malformed input tests). **Implemented** for
  the tested inputs. Fuzzing (`lode-fuzz` and cargo-fuzz targets) **Implemented**.
- Encoding sniffing (`lode_html::encoding`): the `<meta>` prescan reads at most 1024 bytes in one
  forward pass (no backtracking beyond the bounded `charset` search in one attribute value), the
  decoders (single-byte and multi-byte, whose "prepend" steps re-read at most two bytes per error) are linear and the output is at most 3 bytes per input byte (no new caps); a file is still capped by
  `max_document_bytes` before decoding.
- Keyboard focus (`keyboard.rs`): one Tab press considers at most 10 000 focusable elements
  (`MAX_FOCUSABLE`, later ones are ignored) and walks the layout tree once; ancestor walks are bounded by
  the 512 open-element depth.
- Bounded parsing: open-element stack cap (512), attribute cap (512 per tag), recorded-error cap
  (1000), a stack of template insertion modes bounded by the open-element stack, foreign end tags
  that walk the stack once per token (so at most 512 steps), non-recursive CSS block parsing, and
  iterative DOM traversal. **Implemented**
- Bounded style and layout:
  - Floats: at most 128 floats laid out per block formatting context (`lode_layout::block::MAX_FLOATS`); further
    ones are laid out in flow like a block. Each float is placed by scanning the floats laid out
    before it in that block, so one block spends at most 128 x 128 placement steps; a move down
    skips at least one of them, which bounds the retries. Float widths, heights and margins are
    clamped finite like all layout coordinates.
  - Lines beside floats: the range of a line is a scan of the context's floats (at most 128),
    so inline layout costs at most 128 steps per line; a line that does not fit beside the
    floats moves to the next float bottom, which passes at least one float, so at most 128
    moves per line start. A block that establishes a formatting context beside floats does the
    same bounded scan once per float bottom. Emergency word breaking sizes the following lines
    with one scan each. The work is therefore bounded by 128 x lines (plus 128 x 128 per
    placed block). A float after text is laid out ahead and the text laid out a second time to
    put the float beside its last line, at most `MAX_FLOAT_RELAYOUTS` (256) times per layout
    pass; further floats go below the text. Heights, widths and negative margins of floats are
    finite and non-negative in the rectangles used, so a huge float only moves lines to a huge
    but finite y. Pathological tests: 128 floats with 10 000 lines, huge heights, negative margins.
  - `clear`: a cleared box scans the floats of its block formatting context once (at most 128) for the lowest
    bottom it must clear, so one box spends at most 128 steps; a cleared float is still placed by
    the bounded float scan. Clearances are clamped finite like all layout coordinates.
  - Float containment: when a block formatting context closes, its lowest float bottom is one scan of
    its floats (at most 128); the grown auto height is clamped finite and by `min-height` /
    `max-height`. Pathological test: 128 floats with huge heights and negative margins.
  - Flexbox: at most 1024 flex item re-layouts per layout pass (`lode_layout::flex`,
    `MAX_FLEX_RELAYOUTS`); further items keep their first layout with the final size set, so
    nested flex containers cannot make layout exponential. The freeze loop runs at most once per
    item, and `flex-grow` / `flex-shrink` are clamped to 1e9. Wrapping adds no cap of its own:
    lines are bounded by the item count, a wrapping column's stretch re-layouts count against the
    same 1024, and `gap` values are clamped like every length (1e9 px). The re-layouts of one pass
    may also spend at most 200 000 units of layout work together (`MAX_FLEX_RELAYOUT_WORK`: one per
    box laid out plus about one per four glyphs), because each re-layout costs the item's whole
    subtree. Content intrinsic widths are memoized per box for the layout pass, so nested
    `inline-flex` boxes and inline-blocks measure each subtree once.
  - Grid (`lode_css`, `lode_layout::grid`): at most 1000 tracks in `grid-template-columns/rows`
    (`MAX_GRID_TEMPLATE_TRACKS`, also after `repeat()` expansion) and in `grid-auto-*`
    (`MAX_GRID_AUTO_TRACKS`); line numbers clamp to ±10 000 (`MAX_GRID_LINE`) and spans to 1000
    (`MAX_GRID_SPAN`); the implicit grid is at most 10 000 tracks per axis (`MAX_GRID_TRACKS`) with
    at most 1000 leading implicit tracks (`MAX_LEAD_TRACKS`); items placed past the last track are
    put into it and overlap. Occupancy checks and spanning-item distribution share a work budget of
    4 000 000 steps per container and layout (`MAX_GRID_WORK`); what is left over is ignored
    (overlap checks pass, further spanning items add nothing). Per layout pass, all grids together
    may create 2 000 000 tracks (`MAX_GRID_TRACK_BUDGET`; afterwards grids have at most 32 tracks
    per axis, `FALLBACK_TRACKS`) and the re-layouts of stretched items may spend 20 000 units of
    layout work, a box counting 1 and text 1 per fragment plus 1 per 4 glyphs
    (`MAX_GRID_RELAYOUT_WORK`; afterwards only the item's height is set). Stretched-item
    re-layouts also count against the flex budget (1024 per pass). Content intrinsic widths are
    memoized per box, so nested grids are measured once. Lengths, `fr` factors and gaps are clamped and
    NaN-guarded like other lengths. Part 2: `repeat(auto-fill | auto-fit)` repeats at most as often as
    the 1000-track cap allows (at least once; an indefinite size or a zero-size repetition counts as
    described in the module doc), `grid-template-columns/rows` keep at most 1000 line names
    (`MAX_GRID_LINE_NAMES`, also per auto repeat) and the expansion of an auto repeat's names is
    capped at 10 000 (`MAX_EXPANDED_LINE_NAMES`), `grid-template-areas` is invalid with more than
    1000 rows, columns or named areas (`MAX_GRID_AREAS`), a named line is looked up in a hash map
    and `span <name>` counts are clamped to `MAX_GRID_SPAN`. Dense placement restarts its search for
    every item, but every occupancy check is charged to the same 4 000 000 step work budget
    (`MAX_GRID_WORK`), after which items are put at the cursor and overlap; `auto-fit` collapsing
    is linear in the items and tracks.
  - Multi-column layout (`lode_css`, `lode_layout::multicol`): `column-count` (also in `columns`)
    is clamped to 1000 (`MAX_COLUMN_COUNT`), and so is the used count from a tiny `column-width`;
    a container lays out at most 1000 columns in all (`MAX_COLUMNS`), overflow columns of a fixed
    height included (`column-fill: auto`, or a `balance` that does not fit): content past the
    last column stays in it and is clipped by its column box. The balancing search is 40
    bisection steps over the break opportunities (each step linear in the columns it tries, at
    most `column-count + 1`); the single-column layout, the break collection and the cutting are
    each linear in the boxes and lines of the container. Boxes nested more than 64 deep inside a
    container are not cut (they move whole), so a deep chain cannot make a cut cost more than
    64 fragments per column per chain. A multicol container is laid out once (not per column). `column-span: all` children split a
    container into segments, each cut and balanced on its own: at most 64 spanners per container
    (`lode_layout::multicol::MAX_SPANNERS`), further ones act as `column-span: none`, so the extra
    work is linear in the boxes plus at most 65 segment passes.
  - Tables: at most 1000 columns (`lode_layout::table_grid::MAX_TABLE_COLUMNS`: also the most
    cells taken from one row, the cap of `colspan` and of a `<col>` / `<colgroup>` `span`, and
    the total of the columns that `<col>` elements make; a `<colgroup>` keeps at most that many
    `<col>` children) and 65 534 rows per table
    (`MAX_TABLE_ROWS`, also the cap of `rowspan`); further cells and rows generate no layout box.
    The grid is at most 262 144 slots (`MAX_TABLE_SLOTS`, columns x rows): rows beyond
    `MAX_TABLE_SLOTS / columns` generate no box, and a cell whose `colspan` x `rowspan` would take
    the summed area of the table's cells over that total generates no box, so spanning and
    overlapping cells cost at most 262 144 slot visits (width and height distribution, the
    collapsed border resolution and its line segments are all bounded by it). `rowspan` never
    leaves its row group. Column and column group backgrounds add one box per run of cells in a column, at most
    10 000 per table (`MAX_COLUMN_BACKGROUND_BOXES`); further runs are not painted. A fixed-layout
    table measures no cell content. Collapsed borders add one line box per run of equal border segments
    along a grid line (at most two per slot). A table's
    column metrics are measured once (cached by box address), so nested tables cannot make
    intrinsic sizing exponential; each cell is laid out once (cells are stretched to the rows they span and moved
    afterwards, never laid out again). Table, row group, row and cell elements count
    towards `MAX_DEPTH` like any element, and anonymous wrappers add no depth. Spacing, widths
    and heights are clamped finite like all layout coordinates.
  - Selectors: 65 536 per stylesheet (extra rules dropped with a diagnostic) and 131 072 in total.
    Nesting 8 (`:not()`, `:is()`, `:where()`), 512 compounds per selector, 512 sibling steps per match.
    `:nth-child(An+B of S)` with a complex S: no new cap; the sibling walk and S's combinators spend
    the 512 sibling steps and the 8192 complex-argument steps of the match call and the global budget.
    Complex arguments of `:not()`/`:is()`/`:where()`: 8192 ancestor steps per match call (on top of
    the global ancestor budget below; exhaustion fails the match, also under `:not()`).
  - `:has()`: every node visited while matching a relative selector (descendants, children,
    following siblings) spends one unit of a per-document budget of 2^22 + 32 × node-count visits
    and one of 2^18 per match call. Running out fails the whole match, also under `:not()`, so
    on a hostile tree (say 10 000 nested divs with `div:has(span)`) `:has()` stops matching after
    the budget instead of going quadratic. Nested `:has()` is invalid at parse time and the walk
    is iterative. Styles are computed once per load, so there is no invalidation to bound. This
    is a deliberate deviation that affects only adversarial or very large pages.
  - Ancestor tests: 2^25 + 256 × node-count per document. After this budget, selectors that still
    need an ancestor walk stop matching. This is a deliberate deviation that affects only
    adversarial pages.
  - Math functions: nesting 16 and 64 operands per `calc()`, `min()`, `max()`, `clamp()`, `round()`,
    `mod()`, `rem()`, `abs()` or `sign()`; the extra `round()`/`mod()`/`rem()`/`abs()` term of a
    length is one boxed node (no recursion), NaN and infinite results are clamped where used.
    Division by zero is invalid.
  - Custom properties and `var()`:
    - 65 536 tokens per substituted value;
    - `var()` nested in fallbacks: 32;
    - reference chain: 64;
    - work budget: 2^20 per element and 2^22 + 64 per node per document;
    - cycles are detected (Tarjan); every property in a cycle is guaranteed-invalid;
    - inherited maps are shared via a persistent hash trie with a random per-computation hash key.
  - Clip stack (`overflow: hidden`): at most 256 nested clip entries (`MAX_CLIP_DEPTH`); deeper clips
    are intersected into the innermost entry, so the stack stays bounded. A rounded `overflow` clip
    (`border-radius` with `overflow` clipping on both axes) additionally opens a clip-path group,
    an offscreen surface limited to the padding box and the visible region, so it is subject to
    the layer caps (`MAX_LAYER_DEPTH` 32 nested groups, `MAX_LAYER_PIXELS`): a group beyond them
    paints nothing (content is lost, never shown outside the clip).
  - `@media`: 64 queries per list, 4096 prelude tokens, 32 parenthesis levels, 16 nested `@media`
    levels, 4096 `@media` blocks per sheet.
  - `@container`: shares the `@media` caps (4096 prelude tokens, 32 parenthesis levels, the
    16-level nesting cap and the 4096 blocks per sheet); `container-name` takes at most 16 names of
    at most 256 bytes. Evaluation: a block is evaluated once per element, only the nearest 256
    container ancestors are searched for a name (a farther match is not found, the query is
    false), and a document-wide budget of 4096 + 16 per node block evaluations turns later
    ones false. The container query length units (`cqw` ...) search the same nearest 256 container
    ancestors (no container found: the viewport) and add no budget of their own. Style + layout
    runs at most `MAX_STYLE_LAYOUT_PASSES` = 4 times (once for a document without `@container`
    rules or `cq` units), so the work is at most four times that of one pass.
  - `@scope`: nesting shares the 16-level cap and is also capped at 8 `@scope` levels; 64 blocks
    per stylesheet (later ones dropped with a diagnostic) and 256 tracked per style computation
    (rules of the others never match). Per element and scope at most 8 scoping roots are
    remembered (the farthest are forgotten), every scope-start / scope-end / rule selector test
    spends from the `MatchBudget`, and root and limit tests also spend from a document-wide
    budget of 65536 + 64 per node, after which no element becomes a root or limit. Work per
    element is therefore at most (tracked scopes x 8 roots) selector tests, all budgeted.
    ones false. Style + layout runs at most `MAX_STYLE_LAYOUT_PASSES` = 4 times (once for a
    document without `@container` rules), so the work is at most four times that of one pass.
  - CSS Nesting: style rules nest at most 16 levels (the `@media` / `@supports` / `@layer`
    counter is shared). Expanding `&` (it becomes `:is(<parent list>)`, a copy of the parent
    selectors) is bounded per selector (512 compounds, counting copies, and 8 levels of `:is()`,
    checked before copying; a longer or deeper selector invalidates its nested rule) and per
    sheet (262144 compounds added by `&`; later nested rules are dropped with one diagnostic),
    and nested selectors count against the 65536 selectors per sheet, so `.a, .b { & &, & & { ...`
    cannot grow exponentially. Parsing is iterative per block (recursion only per nesting
    level, at most 16 deep).
  - `@supports`: 4096 prelude tokens (longer drops the rule), 32 parenthesis levels (deeper blocks
    evaluate to false); nested `@supports` / `@media` share the 16-level nesting cap.
  - `@layer`: nesting shares the 16-level cap; 1024 layers per stylesheet and, merged over the
    sheets of one origin, per document (rules of layers past the cap are dropped with a
    diagnostic); 4096 `@layer` rules (statements and blocks) per sheet; layer names up to 256 bytes
    per component. Layer ranking is linear in the number of layers (iterative post-order walk).
  - Paint: stacking contexts are collected iteratively, once per box (no recursion, so nesting is
    bounded only by the layout depth cap); a layered box records the `overflow` clips between it
    and its context root (at most `MAX_DEPTH` = 256 per box). `z-index` is an `i32` (out-of-range
    integers clamp). Flex and grid items with a `z-index` add no new caps: they are entries in the
    same single pass and count against the same context and layer limits.
  - Hit testing: the hit map holds one target per box, inline fragment and text fragment (bounded by
    the layout tree) plus the clip pairs of the display list; a query is `O(log n + k + c)`.
  - Paint: opacity layers nest at most 32 deep (deeper layers are flattened by multiplying alpha),
    with a 2^27-pixel layer budget.
  - `transform`: at most 32 functions per value (more makes the declaration invalid); a transform
    group's offscreen surface is limited to 2^25 pixels (larger groups paint nothing) and counts
    against the layer depth and pixel budget; matrices that are not finite, not invertible or have
    entries beyond 1e7 (translation 1e9) paint nothing for the box.
  - `overflow-clip-margin`: the computed length is clamped to 1e7 px (non-negative, NaN is 0), so the
    grown clip rectangle and corner radii stay finite; no loops or allocation.
  - `word-spacing` (like `letter-spacing`): the computed length is clamped to +-1e9 px
    (`MAX_LENGTH`), and every shaped advance and run width is clamped to the layout coordinate
    limit afterwards, so hostile values keep geometry finite. It adds one per-cluster check, no
    loops beyond shaping and no allocation.
  - `aspect-ratio`: the computed ratio is clamped to 1e-6..1e6 (`lode_css::MIN_ASPECT_RATIO` /
    `MAX_ASPECT_RATIO`), so `1e30 / 1e-30` cannot overflow; layout does the arithmetic in f64 and
    clamps every derived size to the coordinate limit; it adds no loops or recursion.
  - `filter`: at most 32 functions per value (more makes the declaration invalid); amounts are
    clamped finite (at most 1e6, and at most 1 for `grayscale`, `sepia`, `invert`, `opacity`);
    blur and drop-shadow deviations are capped at 100 px and drop-shadow offsets at 10 000 px; only
    the first 8 `blur()` / `drop-shadow()` functions of a chain run; a filter group's offscreen surface
    is limited to 2^24 pixels (larger groups paint nothing), covers only the part that can reach the
    visible region, and counts against the layer depth and pixel budget. All filter groups of one
    frame together may make at most 2^27 pixel passes (`lode_paint::MAX_FILTER_WORK`: a group costs
    its surface's pixels times six per blur or drop-shadow plus one per other function and one for
    compositing); groups past it paint nothing, so many nested or sibling filtered boxes stay
    bounded.
  - Colour functions: `color-mix()` nests at most 8 levels (`MAX_MIX_DEPTH`; deeper is invalid) and
    takes exactly two operands, so parsing stays linear per level; all components are checked finite
    or clamped before conversion, which is a fixed number of matrix products with no loops.
  - `clip-path`: a `polygon()` with more than 1024 points (`lode_css::MAX_CLIP_PATH_POINTS`) makes
    the declaration invalid; `url()`, `path()` and the SVG boxes are invalid. Resolved coordinates
    and radii are clamped to ±1e7 px and non-finite values to 0. A clip-path group is one offscreen
    surface of at most the visible region, counted against the 32-deep layer stack and the 2^27
    live-pixel budget (shared with the other groups) plus a coverage mask of one byte per surface
    pixel while it closes; a group that does not fit paints nothing (never unclipped content), so
    hostile nesting or sibling counts stay bounded. Painting and hit testing are iterative.
  - `mask-image` and the other mask properties: `none` or gradients only (`url()`, including a
    reference to an SVG `<mask>`, and other image functions invalidate the declaration), at most 16
    layers (`MAX_BACKGROUND_LAYERS`, more is invalid). A mask group is one offscreen surface of at
    most the visible region, counted against the 32-deep layer stack and the 2^27 live-pixel budget,
    and additionally limited to 2^24 pixels (`lode_paint::MAX_MASK_PIXELS`) because it needs a
    scratch surface and a 4-byte coverage value per pixel and per accumulated layer while it
    closes. Each frame may spend 2^28 pixel passes (`MAX_MASK_WORK`: group pixels times one plus the
    layers with an image) on masks. A group over either cap paints nothing, never unmasked content.
    A layer paints at most 4096 tiles of its image (`MAX_MASK_TILES`; beyond that only the first
    tile paints), so a huge element with a 1px repeating mask costs a bounded amount of work.
    Painting is iterative.
  - `mix-blend-mode` / `isolation`: keyword values only (anything else, including `plus-lighter`,
    invalidates the declaration). A blend or isolate group is one offscreen surface of at most the
    visible region, counted against the 32-deep layer stack and the 2^27 live-pixel budget (shared
    with opacity, transform and filter groups). A group that does not fit is painted with normal
    blending straight into the surface below, so hostile nesting or sibling counts stay bounded and
    never drop content. `isolate` on a box that already has a group adds no surface.
  - Numeric clamps: computed lengths to ±1e7 px, font-size to 0..=10 000 px, layout coordinates to
    ±1e9.
  - `tab-size`: the computed value (a number of spaces or a length) is clamped to 0..=1e7 and a
    non-finite value is 0; a tab stop distance in px (count times the advance of a space, or the
    length) is clamped to 0..=1e7 again at layout. Placing a tab is one division and remainder
    (O(1) per tab, the tab count is bounded by the text), so a huge value only makes a wide line,
    never loops. A segment holding tabs is shaped again at most once when it moves to a new line.
  - Boxes deeper than 256 levels are dropped.
  - `::first-line`: the cascade makes at most 1024 first-line styles for the subtree of a block
    with `::first-line` rules (`MAX_FIRST_LINE_PER_ROOT`, the block and its elements in tree order)
    and 16 384 per document (`MAX_FIRST_LINE_TOTAL`, counted over all such blocks: later blocks
    get no first-line style); elements past the cap keep their normal style on the first line, so
    memory stays at most 16 384 computed styles whatever the document. Box generation looks for
    the block that holds the first line among at most 100 000 boxes and items per block with
    rules (`first_line::MAX_WORK`), recursing only through the block children it enters (at most the
    depth cap of 256 deep). Layout of a block with a first-line style processes and breaks its
    inline content twice (the first pass stops after the first line), so text work for such a
    block is at most twice linear in its text; atomic inlines are laid out once and shared by both
    passes, so nested first-line blocks do not multiply the work. A 100 000 character unbreakable
    first line and a first line that is many blocks deep are covered by tests.
  - Frame size clamped to 1..=16384 px per side.
  - `lode-shell --bench`: N limited to 4..=1 000 000 elements and `--bench-iterations` to
    1..=1000; larger values are rejected before any page is generated (local test tool).
  - `lode-shell --timings [BYTES]`: BYTES limited to 1000..=67 108 864, `--timings-iterations` to
    1..=100, `--resize-width` at least 1; larger values are rejected before any page is generated
    (local test tool).
  - `LayoutCache` (shaped text kept by a `View` across resizes): at most
    `lode_layout::MAX_CACHE_BYTES` = 64 MiB per page (estimated: 12 bytes per glyph, the text, 64
    bytes per entry). Past the cap the cache stops storing and lookups go on, so the cost is
    shaping as before, never an error. An entry is used only if its stored text, font, size,
    spacing and direction equal the ones being shaped, so a stale entry cannot change output.
    A slice of more than 65 535 bytes or glyphs, a glyph with an offset or a cluster beyond 65 535
    is not stored. The cache is dropped with the page (a rebuild starts empty).
- `file:` access (**Implemented**):
  - Off by default (`EngineConfig::allow_file_urls`). The shell enables it because it is a local
    test host.
  - Even when enabled, the delegate's `navigation_request` is consulted before any read. It is
    checked again on back, forward and reload.
  - Only regular files are read. Directories, devices and FIFOs fail with `not a regular file`
    without being opened.
  - The size limit (`max_document_bytes`, default 16 MiB) uses saturating arithmetic. An earlier
    version overflowed with `u64::MAX`.
  - Review found no way around this gating.
- Architecture review (2026-12-05) fixes, with measured results in release builds:
  - Root background: the canvas is opaque, and the propagated background is not painted twice.
  - Output frames are never non-opaque because of the root background.
  - Huge lengths no longer produce NaN or infinite geometry.
  - Quadratic style, layout and class-matching cases are fixed (see ENGINE_TESTING).

- Border painting: at most 10 000 dashes or dots per border side
  (`lode_paint::MAX_BORDER_SEGMENTS`); a side that would need more is painted solid, so the path
  built per side stays bounded whatever the box size. A rounded border counts the dashes or dots
  round its whole perimeter against the same cap (solid beyond it). A rounded border allocates at
  most four coverage masks at a time, each the size of the target pixmap (the viewport or the
  clipped scratch region, already bounded by the surface caps). Outlines reuse the border painter and add
  one display item per box with a bounded extent. The outline rings of inline elements (one per
  line fragment) are capped at 4096 per display list (`lode_paint::MAX_INLINE_OUTLINES`); later
  fragments get no outline. The fragments themselves are bounded by the line count.
- `font-feature-settings`: at most 32 settings per value (`lode_css::MAX_FONT_FEATURES`; a longer
  list makes the declaration invalid, so no partial list is kept); the shaper takes at most 64
  features per call (`lode_text::MAX_SHAPE_FEATURES`, the variants add at most 14 to the 32).
  Tags are exactly four printable ASCII characters and values saturate at `u32::MAX`; the feature
  list is cloned per style and per shaped run, so its cost is bounded by those caps.
- `text-emphasis-*`: a `<string>` mark is its first grapheme cluster and at most 8 characters
  (`lode_css::MAX_EMPHASIS_MARK_CHARS`; longer makes the declaration invalid). A text fragment
  carries at most 4096 marks (`lode_layout::MAX_EMPHASIS_MARKS`; later characters get none), one
  glyph run per fragment, so the work and the display list are bounded by the fragment's glyph
  count and that cap. The mark is shaped once per fragment.
- Synthetic bold (`font-synthesis-weight`): the emboldened outline is computed per glyph from its
  outline in one pass over its points (linear, no new allocation beyond one copy of the points) and
  cached like any glyph path; the added advance is a constant fraction of the font size, so no
  size beyond the existing font-size limits is reachable. Non-finite or negative sizes give no
  growth.
- `box-shadow`: at most 16 layers per box (`lode_css::MAX_BOX_SHADOWS`, the first ones are kept,
  the rest dropped at parse time); the blur radius is capped at 100 CSS px
  (`lode_paint::MAX_SHADOW_BLUR`, larger values paint as 100, and the display-list extent uses the
  capped value); each shadow is rasterized only inside the visible surface (frame or layer, and
  the open clip), padded by the blur reach (at most about 150 CSS px times the scale), into
  one-byte masks, and a shadow whose masks would exceed 2^26 pixels (`MAX_SHADOW_PIXELS`) is not
  painted. Blur cost is linear in the mask size (three box passes in each direction, no
  per-radius cost). Non-finite offsets, spreads and blurs are treated as 0.
- `text-shadow`: at most 16 layers per text (the `box-shadow` cap, `lode_css::MAX_BOX_SHADOWS`,
  the first ones are kept) and the blur radius is capped at 100 CSS px like `box-shadow`
  (`lode_paint::MAX_SHADOW_BLUR`; the display-list extent, `lode_paint::text_shadow_bounds`, uses
  the capped value and the offset, so culling and offscreen layer bounds include the shadow). Each
  layer is one display item per text fragment (holding a copy of the fragment's glyphs and decoration
  lines, so memory is bounded by 16 times the fragment). It is rasterized only inside the visible
  surface (frame or layer, and the open clip), padded by the blur reach, into a one-byte mask
  bounded by `MAX_SHADOW_PIXELS` (2^26 pixels; a larger shadow is not painted), so the offscreen
  surface per text run is bounded whatever the text size. Non-finite offsets and blurs are treated
  as 0.
- Text decoration styles: a dotted, dashed or wavy decoration line is drawn as at most 512
  rectangles (`lode_paint::MAX_DECORATION_SEGMENTS`); a longer line gets proportionally longer
  dots, dashes and wave steps, so the display list holds at most 512 items per decoration line
  and fragment whatever the width or thickness. `text-decoration-thickness` is capped at
  1000 px in layout and non-finite or negative values become 0 or 1 px. At most 8 decorations
  (distinct colour, style, thickness, underline offset and position) propagate to a text
  (`MAX_TEXT_DECORATIONS`). `text-underline-offset` is clamped to the style length bound
  (`MAX_LENGTH`) when computed and to +-1000 px in layout (non-finite becomes 0), so underline
  geometry stays finite.
- Generated content: `content` strings are cut at 64 KiB per `::before` / `::after`
  (`lode_css::MAX_CONTENT_BYTES`, at a character boundary), and a document generates at most 4 MiB
  of such text in total (`cascade::MAX_GENERATED_BYTES`, in document order; later pseudo-elements
  generate no box), so text layout stays linear in the input however many elements a page
  styles. Pseudo-element rules are indexed apart from element rules and cost one extra selector
  match per element and pseudo-element, charged to the same match budget. `::marker` adds no new
  cap: its `content` is the same value (64 items, 64 KiB per string, counters and `attr()` as
  above), it is only cascaded for `display: list-item` elements (one more selector match each,
  charged to the match budget), its content is charged to the same 4 MiB `MAX_GENERATED_BYTES`
  budget (past it the marker keeps the default `list-style-type` marker) and only the allowed
  properties are cascaded, so a marker can add no box, size or paint beyond one text run per item.
- Counters, `attr()` and quotes in `content` (`lode-layout` `counters.rs`, evaluated in the single
  tree-order box generation pass): at most 64 `<name> <integer>` entries per `counter-reset` /
  `counter-increment` / `counter-set` and 64 items per `content` (`lode_css::MAX_COUNTER_ENTRIES`,
  `MAX_CONTENT_ITEMS`), at most 16 pairs of at most 256 bytes in `quotes` and 256 bytes per
  `counters()` separator (over a cap the declaration is invalid); at most 65 536 counters in scope
  at once (`MAX_LIVE_COUNTERS`; further instantiations are ignored and read as 0), and one counter
  per name and nesting level, so `counters()` joins at most 256 values (the box generation depth
  limit); a generated string is cut at 64 KiB, and the computed text of a document (counter,
  `counters()`, `attr()` and quote output, `MAX_DYNAMIC_BYTES`) at 4 MiB, after which those items
  generate nothing; the cascade also charges 32 bytes per computed item to the 4 MiB static-text
  budget. Counter values saturate at the `i32` range, the quote depth saturates, counters are
  looked up in a hash map by name (O(1) per operation) and removed in creation order when their
  frame ends, so the work is O(elements x 192 counter operations + output bytes). Elements below
  the depth limit are not visited and generate no counters.
- `@property` (`lode-css` `registered.rs`): at most 256 rules per stylesheet (`MAX_PROPERTY_RULES`,
  more are dropped with one diagnostic) and 256 registered properties in a document
  (`MAX_REGISTRATIONS`, rules for further names are ignored); a `syntax` over 256 bytes
  (`MAX_SYNTAX_BYTES`) or an `initial-value` over 1024 tokens (`MAX_INITIAL_TOKENS`) makes the rule
  invalid. Syntax matching is linear in the value; each typed value is charged one `var()`
  substitution budget unit per token, and resetting non-inheriting properties costs one lookup
  per such registration per element (at most 256).
- Counter styles (`lode-css` `counter_style.rs`): at most 256 `@counter-style` rules per stylesheet
  (`MAX_COUNTER_STYLE_RULES`, more are dropped with one diagnostic) and 1024 author styles in a
  document's registry (`MAX_COUNTER_STYLES_TOTAL`); at most 256 symbols or additive tuples per
  rule (`MAX_COUNTER_SYMBOLS`), 64 bytes per symbol (`MAX_SYMBOL_BYTES`), 16 `range` pairs
  (`MAX_RANGES`) and a `pad` of at most 64 (`MAX_PAD`); a descriptor over a cap is invalid and
  dropped (the rule is dropped when that leaves it without symbols). `extends` chains and
  `fallback` chains are followed at most 16 steps (`MAX_EXTENDS_DEPTH`); cycles are detected by
  rule identity and extend `decimal`, so resolution is O(16) per use. An additive or symbolic
  representation has at most 512 symbols (`MAX_REPRESENTATION_SYMBOLS`; the additive count is
  computed arithmetically, never by looping on the value): a huge value such as 2^31 - 1 is out of
  the style's reach and uses the fallback (ending in decimal). Numeric and alphabetic output is
  at most 32 symbols for an `i32`. `range` limits apply before the algorithm; a value outside
  every range uses the fallback. A representation is at most 512 x 64 bytes plus 64 x 64 bytes of
  padding and counts towards the existing 64 KiB per generated string and 4 MiB computed text
  budgets. `url()` and other non-string, non-identifier symbols are invalid, so no resource is
  ever requested.
- Font fallback: a shaped text is split into at most 64 face runs (`lode_text::MAX_FALLBACK_RUNS`);
  past that the rest is shaped with the requested face, so a string that alternates faces every
  character costs at most 64 shaping calls plus one linear grapheme and coverage scan (binary
  search in a per-face range table, built once per face). Pure ASCII skips the scan.
- Gradients: at most 256 colour stops per gradient function, any kind (a two-position stop counts as two;
  `lode_css::MAX_GRADIENT_STOPS`) and 16 background layers per declaration
  (`MAX_BACKGROUND_LAYERS`); a value over either cap is invalid. Resolving a gradient subdivides
  each segment with differing alpha into 16 pieces and each transition hint into 32, so a display
  item holds at most about 8 200 colour stops. A gradient image repeats into the border area at
  most `lode_paint::MAX_GRADIENT_TILES` (64) times per item (then only the first tile, at the
  `background-position`, paints). `background-size`, `-position`, `-repeat`, `-origin` and
  `-clip` take at most 16 comma-separated layers like the image list (more is invalid); a
  computed image size is capped at `lode_paint::MAX_TILE_SIZE` (10^7 px), a zero or non-finite
  size paints no image, and `round` / `space` only compute a tile count with floating-point
  arithmetic (no allocation per tile), so a tiny size under them hits the same 64-tile cap.
  `background-image: url()` layers: a `url()` longer than 8192 bytes is invalid; the images load
  through the `<img>` loader with its policy and page caps (1024 distinct URLs, 128 MiB encoded,
  512 MiB decoded, one decode per URL, the `url()`s collected from the layout tree after each
  restyle); a layer that is not loaded paints nothing. `repeat` and `round` are one repeating
  shader (no tile loop, so the tile count does not cost anything); `space` paints at most
  `lode_paint::MAX_BACKGROUND_IMAGE_TILES` (10 000) tiles per layer, then only the first tile;
  the tile size is capped at `MAX_TILE_SIZE` like gradients, and non-finite geometry is skipped. Non-finite geometry is skipped and stop positions are clamped to 10^6 line lengths.
  Radial radii and centres are clamped to 10^7 px (a zero radius is 0.001 px). A repeating
  gradient with a period under 0.01 px (conic: 10^-4 turn) paints its average colour instead of
  a pattern. A conic gradient is rendered per pixel into a scratch pixmap no larger than the
  target surface (clipped to it), so its work and memory are bounded by the surface size per
  layer (at most 16 layers); the other kinds are shader-based.
- `border-image` (gradient sources only): a region of a border image (one of the four edges or
  the `fill` middle) in the `repeat`, `round` or `space` modes paints at most
  `lode_paint::MAX_BORDER_IMAGE_TILES` (64) tiles (the middle: 64 in total over both axes); a
  region that would need more is stretched instead, so tiny slices on a huge box cost at most
  8 x 64 + 4 fills per item. Nothing is rasterised at the image's size: linear and radial
  sources are shaders mapped onto each piece, a conic source is evaluated per pixel into a
  scratch pixmap no larger than the target surface per piece (the pieces do not overlap, so the
  total stays about the surface size). Slice offsets are clamped to the image, widths that
  overflow the area are scaled down together (§6.4), outsets and widths are clamped to 10^7 px
  like every computed length, a non-finite or empty area paints nothing, `url()` and other
  image functions are invalid at parse time and `calc()` takes the usual `calc()` limits.

- Out-of-flow boxes: at most `MAX_ABS_BOXES` (10 000) `position: absolute | fixed` boxes are laid
  out per document (later ones generate no box); each is laid out once, so the work stays linear
  in the box tree (plus one subtree shift for a `bottom`-anchored box with an auto height).
  Recursion depth is bounded by the box tree depth (`MAX_DEPTH`). Non-finite offsets are `auto`
  and results are clamped finite.

- Layout stack use: block layout recurses once per nesting level, so the frames of the recursive
  path (`layout_block`, `flow_content`, `layout_inline`, `layout_atomic`, `layout_flex`) are kept
  small by moving the large parts into `#[inline(never)]` helpers and plain loops. Measured in a
  debug build at `MAX_DEPTH` nesting (minimum thread stack): nested inline-blocks about 1.0 MiB
  (was 1.9), nested flex containers about 1.1 MiB (was 1.8), nested blocks about 0.7 MiB (was
  1.2). `maximum_nesting_fits_in_a_two_mib_stack` and the other deep-nesting tests lay out on a
  2 MiB thread; do not grow these frames without re-measuring.

- Bidirectional text (`crates/lode-layout/src/bidi.rs`, UAX #9 through the `unicode-bidi` crate):
  the embedding depth is 125 (UAX #9 `max_depth`, so levels never exceed 126); at most 4096
  explicit formatting characters (`MAX_BIDI_CONTROLS`) are inserted per paragraph for
  `unicode-bidi` elements, and elements past that behave like `unicode-bidi: normal`; a line of
  more than 4096 runs (`MAX_BIDI_RUNS_PER_LINE`) is not reordered and stays in logical order; the
  reordering (L2) is at most 126 linear passes over a line's runs; a paragraph of plain
  left-to-right text skips the algorithm (every level 0). `dir=auto` / `<bdi>` resolution
  (`crates/lode-css/src/bidi.rs`) spends at most 1 000 000 node visits per document
  (`MAX_AUTO_DIR_VISITS`); after that such elements are `ltr`. Hostile tests: 20 000 nested embeds
  and a 200 000 character mixed paragraph (`bidi.rs`), 5000 nested `<bdo>` / `<span dir>` and a
  20 000 word mixed line (`crates/lodestone/tests/bidi.rs`).

Known limits of these controls:

- The display-list spatial index (`lode_paint::DisplayIndex`) takes O(items) memory: four 4-byte
  values per item with a bounded vertical extent and one `u32` per push/pop or NaN-extent item, so
  at most about 20 bytes per item. It has no per-pixel structure and no bucket count that depends
  on coordinates, so huge or non-finite coordinates cannot grow it, and queries with NaN or
  infinite bounds are well-defined. Per frame the cost is `O(log n + k)` plus the number of
  layer and clip push/pop items, which are always visited.
- System fonts (opt-in, `EngineConfig::system_fonts`, `lode-shell --system-fonts`; off by default):
  the font files come from the local machine (the OS font database, found through `fontique`),
  never from the page, which can only name a family in `font-family`. They are still bounded and
  parsed defensively: at most 64 system faces are loaded per `FontContext`
  (`lode_text::MAX_SYSTEM_FACES`, named matches and script fallbacks together), a file over
  32 MiB (`lode_text::MAX_FONT_FILE_BYTES`) is skipped by its size before it is read, and a font
  skrifa cannot parse is skipped (the lookup then ends on the bundled faces). A `font-family` list
  keeps at most 16 names of at most 128 bytes each; the name and fallback lookup caches hold at most
  1024 entries. A page can only choose among fonts the user already has installed, but which of them
  exist is observable through layout (a fingerprinting surface), which is why the default is off.
  Font files are memory mapped by `fontique`; a file truncated by another process while mapped
  could fault the process, as with any mapped system font. With system fonts off, `fontique` is
  never called and output depends only on the bundled fonts.
- An adversarial page can exhaust its own ancestor budget and lose matching on some selectors.
- A page can exhaust its `:has()` visit budget (2^22 + 32 per node; 2^18 per match call): `:has()`
  then stops matching for the rest of the document. A legitimate `:has()` on a huge flat page
  (more than about 260 000 nodes below the anchor) may be cut off too. This is a deliberate
  deviation.
- The sibling budget (512 steps per `~` match) makes `a ~ b` fail when the nearest `a` is more than
  512 siblings back. This is a deliberate deviation.
- `text-wrap: balance` (CSS Text 4) re-runs line breaking of a block that already broke into 2 to 6
  lines (`lode_css::MAX_BALANCE_LINES`; longer blocks, justified text, blocks with atomic inlines
  and `nowrap` blocks are left alone) by bisection on the line width: `BALANCE_STEPS` = 12
  trials, each abandoned as soon as it has more lines than the unbalanced layout. The work is
  therefore at most 13 layouts of a block of at most 6 lines (about 13 x the text of those lines)
  plus one line more per trial, independent of the page's values; `line-clamp` (CSS Overflow 4)
  adds one pass over the lines and boxes of the clamped block (linear, and it only removes
  content). `line-clamp` counts are clamped to `lode_css::MAX_LINE_CLAMP` (1 000 000).
- Memory use is not bounded per document beyond the input size and the caps above. The tokenizer
  uses about 12 bytes of memory per input byte.

### Mutation log and rendering updates (`lode-dom`, `lodestone`)

- The mutation log holds at most `max(1024, nodes / 8)` records
  (`Document::mutation_log_cap`). The next record frees them all and sets `overflowed`, which
  `lodestone` treats as "everything dirty", so a script that edits the tree in a loop cannot grow
  the log, and the cost of a flush after any number of edits is at most one full restyle and
  relayout. The log is off while the parser builds the tree, so a document costs nothing until it
  is edited. A record is two ids and, for an attribute, a name; a `Children` record holds the ids
  of the nodes inserted or removed by that one call.
- Dirty bits are one byte per node, allocated when the first mutation of a flush is absorbed;
  marking a node walks its ancestors and stops at the first one already marked, so a flush costs
  at most the cap times the tree depth.
- The mutation methods and the embedder's `DomEditor` never panic on an id outside the arena (the
  call fails); ids are not generation-checked yet (step 4), so a stale id that is in range acts
  on whatever node has that index. Nodes created through the editor are never freed before the
  document is (no collection yet), so an embedder that creates nodes in a loop grows the arena.
- Entries of `LayoutCache` are verified by text equality, so keeping the cache across mutation
  flushes cannot show stale text; it stays bounded by the same 64 MiB cap.
- `View::pump` and `View::render` do the rendering update on the caller's thread; the waker is
  called from the thread that queued the work and must only schedule a pump.

### URL policy and limits (`lode-net`, phase 6 M3.1, M3.3, M3.4)

Applied by the engine to document navigation (M3.2, M3.3: URL policy and the redirect driver per
hop, sniffing of the final response) and to `<img>` requests (M3.7 part 1, below). Networking is
reachable from `View` only when the embedder passes a `Fetcher` in `ViewServices`; without one
`http(s)` fails with `UnsupportedScheme` and no socket is opened. The library has no HTTP client,
TLS or socket code unless the cargo feature `http-client` of `lode-net` is on (not a default
feature; `lodestone` does not enable it). `lode-shell` compiles it in but builds an `HttpFetcher`
only with `--allow-network` (off by default; the shell then refuses `http(s)` URLs before any
connection). Document redirects: the delegate (`!Send`) is asked about the first URL and, when
redirects led elsewhere, about the final URL after the fetch, so a vetoed redirect target has
already been requested by the fetcher; per hop only URL policy runs (a `ResourcePolicy` for
documents is not consulted, by design).

- Schemes: `Document` allows `http`, `https`, `file`, `data` and `about:blank`; `Style` and
  `Image` allow `http`, `https`, `file` and `data`. Everything else (`javascript:`, `ftp:`,
  `blob:`, other `about:`) is blocked.
- Bad ports: `http(s)` URLs to the Fetch Standard "bad ports" list are blocked (default ports
  count, so `http://host:25/` is blocked).
- Mixed content (answered question 4): on an `https` document an `http` image is upgraded to
  `https` (no fallback to `http` if the upgrade fails), an `http` stylesheet is blocked, a
  top-level navigation is not subresource content. Loopback (`localhost`, `*.localhost`,
  `127.0.0.0/8`, `::1`) is potentially trustworthy and never mixed content.
- `file:`: only the embedder or a `file:` document may request `file:` URLs, whatever the
  delegate says later. `data:` top-level navigation only when the embedder starts it (question 7);
  `data:` subresources are allowed from any document.
- Origins: tuple for `http(s)`, opaque for `data:`, `file:` and `about:blank`. Sites are scheme
  plus full host because there is no public suffix list: stricter than browsers, never looser.
- Referrer: `strict-origin-when-cross-origin`; none for downgrades and for non-`http(s)` sources;
  credentials and fragments removed; values over 4096 bytes reduced to the origin.
- `data:` decoding follows the Fetch "data: URL processor" (forgiving base64, percent-decoding,
  MIME type parser) and rejects bodies over `MAX_DATA_URL_BYTES` while decoding (no intermediate
  buffer beyond the input size). Fuzz target `data_url` in `lode-fuzz`.
- Bodies are read through `take(limit + 1)` in 16 KiB chunks; cancel token and deadline are
  checked before each read. A blocking `read` cannot be interrupted, so transports must apply
  their own read timeout. A `Content-Length` over the limit fails without reading.

- Redirects (`redirect::fetch_with_redirects`): the fetcher never follows them. Per hop the driver
  resolves `Location`, inherits the fragment, accepts only `http(s)` targets (a redirect to `file:`
  is denied for every initiator), re-runs the full URL policy (bad ports, mixed content upgrade or
  block), asks the embedder hook (which can veto), and recomputes `Referer`. At most 20 hops
  (`TooManyRedirects`, which also ends loops). A missing, empty or unparsable `Location` is an error.
- MIME sniffing (`sniff`, WHATWG subset): `X-Content-Type-Options: nosniff` disables sniffing and
  requires `text/css` for stylesheets and a matching `image/*` type for images; `text/plain` is
  never sniffed as HTML; only the first 1445 bytes are examined; only a missing or unknown type
  is sniffed for documents. Images are decided by signature (PNG, JPEG, GIF, WebP, BMP).
- TLS (`HttpFetcher`, feature `http-client`): rustls with the ring provider and the platform
  verifier (OS trust store). There is no API to disable verification, add roots or accept
  certificates; the test suite includes a self-signed server that must fail. HTTP/1.1 only, no
  cookies, no cache, no proxy, no client certificates, URL credentials and `Cookie` and
  `Authorization` request headers are never sent. Timeouts: connect 30 s, read 30 s, total 120 s.
- Decompression (`HttpFetcher`): `gzip`, `deflate` and `br`, streaming, at most 4 stacked layers,
  unknown codings are an error. The decoded size counts against the body limit, so a compression
  bomb stops at the limit (read in 16 KiB chunks, never fully expanded). The brotli window is
  bounded by the decoder (at most 16 MiB).

Limits (constants in `lode_net::limits`; starting values accepted by the owner, answered question 6):

| Limit | Value |
|---|---|
| Document body | 16 MiB (`MAX_DOCUMENT_BYTES`) |
| Stylesheet body | 4 MiB (`MAX_STYLESHEET_BYTES`) |
| Encoded image body | 16 MiB each (`MAX_IMAGE_BYTES`) |
| Encoded web font body / all web fonts of a page | 16 MiB (`MAX_FONT_BYTES`) / 64 MiB (`MAX_FONTS_TOTAL_BYTES`) |
| Subresource bytes per document / requests per document | 128 MiB / 1024 |
| Concurrent fetches | 6 per view |
| Decoded image | at most 16384 px per side and 2^25 px, checked from the header |
| Decoded images per document | 512 MiB |
| Redirects | 20 |
| Time | connect 30 s, read 30 s, total 120 s |
| Decoded `data:` body | 16 MiB (`MAX_DATA_URL_BYTES`) |
| `Referer` length | 4096 bytes |
| Body read chunk | 16 KiB (`BODY_CHUNK_BYTES`) |

Web fonts (`@font-face`, `lodestone::fonts`, `lode_css::font_face`, `lode_text::web`) add these caps: at most 256
`@font-face` rules per stylesheet (`MAX_FONT_FACE_RULES`) and 256 declared per page (`MAX_DECLARED_FACES`; later ones are
ignored), 16 `src` entries per rule and 256 `unicode-range` ranges (a longer list makes that descriptor invalid), family
and `local()` names up to 256 bytes, at most 1024 source attempts per page (`MAX_SUBRESOURCE_REQUESTS`), 6 font
fetches in flight, 16 MiB per font body and 64 MiB of font data per page, at most 256 registered faces per page
(`MAX_WEB_FACES`), and for WOFF 1.0 at most 64 tables and 64 MiB decoded (`MAX_WEB_FONT_BYTES`, `MAX_WOFF_TABLES`; each
table is inflated under its declared size plus one byte, so a compression bomb stops at the declared limits and a
mismatch is an error). A face is fetched only when a computed style names its family, so declaring many faces costs
nothing until they are used. Fonts are parsed lazily by skrifa; one it rejects, or without a usable character map or
metrics, fails the load and the next `src` entry is tried. The parse of a fetched font runs on a worker thread. Fonts
follow the image policy except mixed content: an `http:` font on an `https:` page is blocked (not upgraded); `file:`
fonts need a `file:` document and `EngineConfig::allow_file_urls`; the resource policy sees destination `Font`. A page's
faces live in its own `FontContext` fork and never reach another page or view. WOFF2 is not decoded (no Brotli
transform code runs on page data).

External stylesheets (`lodestone::stylesheets`, M3.6) add these caps per page: at most 256 external sheets (links and
imports, every use counted; `MAX_SHEETS_PER_PAGE`), `@import` nesting of at most 8 levels below the `<link>` sheet
(`MAX_IMPORT_DEPTH`), at most 256 `@import` rules kept per sheet (`lode_css::MAX_IMPORTS_PER_SHEET`), 4 MiB per sheet and
128 MiB of sheet text per page, and 2 s (`BLOCKING_TIMEOUT`) both as the total budget of the inline network fetches of
one build in `LoadMode::Immediate` (a sheet past it loads asynchronously) and as the longest the first paint waits for
pending sheets in `Deferred` mode. Asynchronous sheet fetches share the 6-fetch per-view concurrency limit, wait in a
queue bounded by the 256-sheet cap, run on the fixed worker pool and are cancelled by `stop()`, a new navigation or
dropping the view; each arrival collects the sheets again, so the work per arrival is bounded by the 256-sheet and
4 MiB caps and arrivals of one pump are coalesced. An import that repeats a URL of its own import chain is skipped, so cycles end. `file:` sheets load
only from a `file:` document with file access enabled, an `http:` sheet on an `https:` page is blocked before any
request, and the embedder's `ResourcePolicy` sees every sheet and every redirect hop of one before it is requested.
Media lists are bound by the `@media` caps (64 queries, 4096 tokens), over which the gate never matches.

The redirect limit (M3.3) and the time limits (M3.4, in `HttpFetcher` and the driver) are
enforced in `lode-net`. The image limits are enforced since M3.7 part 1 (next section), and the
subresource totals (1024 URLs, 128 MiB) apply to images and, separately, to stylesheets (256 sheets, 128 MiB). The concurrency limits wait
for M3.2.

### Images (`lode-image`, phase 6 M3.7 part 1)

- Format sniffing is by content (magic bytes); a MIME type or file name is never trusted. Only
  PNG, JPEG, GIF and WebP decode (`image` 0.25 with no default features, D10: `png`, `jpeg`
  (zune-jpeg), `gif`, `webp`); anything else, SVG included, is a broken image.
- Per image (`lode_image::ImageLimits`, defaults from `lode_net::limits`): at most 16 MiB of encoded
  bytes (checked before a decoder exists), 16384 px per side and 2^25 px (checked from the
  **header** before any pixel buffer is allocated: a PNG claiming 100000 x 100000 fails without
  allocating) and 768 MiB of decoder allocation (`max_alloc`, passed to the decoder as well). A
  decoder error, truncated or corrupt data is an `ImageError`, never a panic; the `image_decode`
  fuzz target and tests with truncated files cover it. An animated GIF decodes its first frame
  only, so an animation cannot multiply the memory.
- Per page (`lodestone::images`): `<img>` URLs are looked up once each (a resource map keyed by URL
  without fragment; a failure is remembered). At most 1024 distinct URLs, 128 MiB of encoded
  bytes and 512 MiB of decoded pixels per page: the pixels left in that budget become the
  `max_pixels` of the next decode, so a later image that does not fit is a broken image (no
  eviction). Decoding is synchronous during the page build, so a hostile page can make the load
  take as long as decoding 512 MiB of pixels; moving it off-thread is part of the async work.
- Mutations: an `<img>` inserted or given a new `src` by `View::mutate` loads at the next
  rendering update through the same path and counts against the same per-page totals; the
  resource map is never emptied, so inserting and removing images cannot be used to get past the
  caps or to decode the same URL twice. The sync is a linear walk of the document, once per
  update that has child-list or `src` mutations. No new cap was added.
- Smoothing: an image shown at under half size is reduced by a 2x2 box filter per level (at most
  12 levels) at each draw; the temporary is smaller than the image and the work is linear in its
  pixels (already capped by the decoder limits). There is no cache.
- Policy: every image request goes through `lode_net::policy::check_request` with destination
  `Image` and the document as initiator. `file:` images load only from a `file:` document **and**
  when `EngineConfig::allow_file_urls` is on (a web page, or `load_html` with a `file:` base URL
  while file access is off, cannot read local files through an image). `data:` images are decoded
  with the 16 MiB body limit. `http(s)` images are fetched asynchronously (below).
- `http(s)` images (M3.7 part 2): the fetch and the decode run on the engine's worker pool, never on
  the embedder thread. The first URL goes through `check_request` (an `http:` image on an `https:`
  page is upgraded to `https:` before any request; if the upgraded load fails the image stays
  broken), then the embedder's `ResourcePolicy` (on the worker; every redirect hop is asked
  again, and a block is reported as `ResourceBlocked` with destination `Image`), then
  `fetch_with_redirects` (20 hops, per-hop URL policy, 120 s total, cancel token). `data:` and
  `file:` images are asked of the `ResourcePolicy` too, on the embedder thread. The body is read
  under 16 MiB and decoded under the image limits above; the type is sniffed from the bytes, the
  `Content-Type` is not trusted, a non-2xx status is a broken image. Caps added: **at most 6 image
  fetches in flight per view** (`MAX_CONCURRENT_FETCHES_PER_VIEW`; the pool runs 4 at a time and
  holds 16 queued jobs, a refused submit leaves the image broken); further URLs wait in a queue of
  at most 1024 (the per-page URL cap counts pending URLs). The per-page encoded (128 MiB) and
  decoded (512 MiB) budgets are checked when a result arrives (parallel fetches may each read up
  to 16 MiB before the check, so at most 6 x 16 MiB of transient encoded data and what the decoders
  allocate (<= 768 MiB each at the extreme, bounded by the pixel limit) exist at once); an image
  that does not fit is broken. A new document cancels the old page's fetches (cancel token, queue
  dropped, results of an old page ignored by generation), so a page cannot use up the next page's
  budget. A hostile server can keep an image pending for 120 s, which delays `LoadFinished`
  (it waits for images) but never `pump()`.
- Paint: an image is a pattern over the content box, so its work is bounded by the box area,
  clipped to the surface. A replaced element's size comes from its image and the style, clamped
  to the layout coordinate bound like every other length.

Planned, for the phases that need them:

- Subresource `file:` access gated by configuration and the delegate, not by the document's scheme
  (phase 6). Any `load_html` base URL, including `file:`, becomes the document origin.
- Permission decisions delegated to the embedder through `EmbedderDelegate` (phase 6)
- Cookie and storage isolation per origin and per embedder-chosen context, including private
  browsing (phase 6)
- Script isolation (phase 7)
- Process isolation, evaluated in phases 6 to 8

### Network workers and cancellation (`lodestone`, phase 6 M3.2)

- A fixed pool of 4 threads per `Engine` (`lode-net-0` to `lode-net-3`), started on the first
  `http(s)` load of a deferred view, never grown. Jobs wait in a bounded queue (16); when it is
  full the load fails at once with `LoadError::Network("network busy ...")` instead of spawning
  or queueing more. At most one navigation per view is in flight, and starting another cancels
  the first, so one view cannot hold more than one worker (a cancelled fetch that ignores its
  token still occupies a worker until it returns; `Fetcher`s must honour the token and apply
  their read timeouts, `limits::READ_TIMEOUT`).
- Workers never see the view, the delegate or the DOM: they hold `Arc`s to the fetcher, the cancel
  token, the result channel and the waker. A panicking fetcher is caught and becomes
  `LoadError::Network`; the worker survives. Results of cancelled navigations are dropped by id.
- Dropping a view sets the cancel token; workers are not joined (a transport read cannot be
  interrupted), so the embedder never blocks on a hung server. Pool threads exit when the engine
  and its views are dropped.
- The body is read under `max_document_bytes` (`LoadError::TooLarge`), the 120 s total deadline
  and the cancel token (checked per 16 KiB chunk). Document URL policy (scheme, bad ports) runs
  before the delegate and the fetcher.
- Redirects are followed by `lode_net::redirect::fetch_with_redirects` on the worker (20 hops,
  `LoadError::TooManyRedirects`), with URL policy per hop: a redirect to `file:`, `data:`,
  `javascript:` or a bad port fails with `LoadError::Blocked` before the target is requested. The
  fragment is inherited when `Location` has none.
- The response type is sniffed from the first 1445 bytes (`nosniff` honoured). `text/plain` is
  rendered by escaping the text into a `<pre>` document (`&`, `<`, `>`, `"`, `'`), so its markup
  never reaches the parser as markup. Other types, including images, fail with `NotRenderable`.
- The built-in error page (`EngineConfig::error_pages`) escapes the failed URL and the error text;
  it has no subresources and no script, and uses only the document's own inline style.

### Form controls (`lode-dom::forms`, `lode-css`, `lode-layout`, part 1: rendering)

- Controls are rendered from attributes only; no value, selection or checked state is stored, and
  nothing is submitted or sent anywhere. A password's characters are never painted (U+2022 per
  character); the value stays in the DOM attribute as for any other attribute.
- Text a control paints is capped at `MAX_CONTROL_CHARS` (2000 characters) per value, placeholder,
  label or textarea content, taken lazily from the attribute or text nodes (a 300 KB value costs 2000
  characters of shaping).
- Every scan of the DOM that a form pseudo-class or a control needs is bounded: at most
  `MAX_SCAN_NODES` (512) nodes per query (the options of a select, the members of a radio group, the
  buttons of a form, the text of an option) and `MAX_ANCESTOR_STEPS` (512) ancestors (form owner,
  disabled fieldset, `contenteditable`). Options or radios beyond the cap are not seen by the query.
  The worst case is still linear in the number of controls times the cap (for example 100000 radio
  buttons cost about 5 x 10^7 node visits for `:indeterminate`), measured in the tests with 5000 options
  and 3000 radios.
- `size` and `cols` are clamped to 1000 and `rows` to 1000 (`MAX_CONTROL_COLS`, `MAX_CONTROL_ROWS` in
  `lode-css`); zero, negative and non-numeric values use the defaults. A control is one box with one line
  or a wrapped text: no new layout recursion.

## Review checklist (planned)

Before a change is merged, a reviewer checks:

1. Does the change add `unsafe` code, or a dependency that brings it in?
2. Can any input from the embedder cause a panic, an unbounded loop, or unbounded recursion?
3. Are sizes and counts that come from input capped?
4. Does the change add network, file or process access? If so, is it covered by the model above?
5. Are new dependencies allowed by the policy in [DECISIONS.md](DECISIONS.md) (D9) and by
   `cargo deny`?

## Reporting vulnerabilities

Report security issues privately to the repository owner via GitHub (private vulnerability
reporting / security advisories). There is no bug bounty.
