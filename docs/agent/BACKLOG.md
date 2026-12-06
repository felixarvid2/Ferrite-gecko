# Agent backlog

Tasks for the DeepSeek agent (see `docs/agent/README.md`). It takes the first unchecked task in each
run, implements it with tests, ticks it off and adds one line on what was done. Each task must leave
the engine better and fully working. Unfinished features are documented as not supported, never
stubbed.

Tasks marked `(claimed: claude)` are being worked on by a Claude session; agents skip them.

Order: parser conformance first, then CSS, layout and paint features that need no owner decision.
Networking, JavaScript, Ferrite integration and public API breaks are out of scope (see
`.github/deepseek/PROMPT.md`).

## HTML

- [x] Processing instructions: tokenize `<?target data?>` as the current WHATWG spec does. Add a
  DOM node kind and support in `serialize_html5lib`, so the 4 cases in
  `crates/lode-html/tests/html5lib/FAILURES.md` pass. Then raise `BASELINE` and update
  FAILURES.md. Done: new `PiOpen`/`PiTarget`/`AfterPiTarget`/`PiData`/`PiQuestionable` tokenizer
  states, `Token::ProcessingInstruction`, `NodeData::ProcessingInstruction` and dump support;
  `BASELINE` is now 1325 (the 4 cases plus 2 new hand-written ones), 0 failures.
- [x] Scripting flag: add a parser option for the scripting flag (`noscript` parsed as raw text
  when on). Run the `#script-on` html5lib cases with it on instead of skipping them, and raise
  `BASELINE`. Done: `ParserOptions { scripting }`, `parse_document_with_options` and
  `parse_with_options`; `noscript` is raw text in head and in body when set, "in head noscript"
  only when not set; the 8 `#script-on` cases and 4 new hand-written cases pass, `BASELINE` is
  1337, plus 2 robustness tests for the new path.
- [x] `template`: template contents as a separate document fragment, the "in template" insertion
  mode and the template stack. Run the html5lib cases with `<template>` and raise `BASELINE`.
  Done: `NodeData::TemplateContents` (the template's only child, printed as `content` by the
  html5lib dump), the stack of template insertion modes, the "in template" mode, foster parenting
  and node insertion into the contents, and `</template>` closing the innermost template; style
  sheets and the document title ignore template contents. `template.dat` (121) and tests18 #15 pass:
  `BASELINE` is 1457, 0 failed, 418 skipped.
- [x] Fragment parsing algorithm (`parse_fragment(context, html)`): run the
  `#document-fragment` html5lib cases and raise `BASELINE`.
  Done: `parse_fragment` / `parse_fragment_with_options` and `serialize_html5lib_fragment`; the
  context element sets the tokenizer state and the insertion mode, a template context pushes
  "in template" and counts as template contents for form start tags, and a `select` context ignores
  `input` and `select` start tags ("fragment case"). The 120 `#document-fragment` cases with an HTML
  context element run; the 49 foreign-context cases stay skipped (no foreign content). `BASELINE` is
  1577, 0 failed, 298 skipped, plus 9 robustness tests for fragment parsing.
- [x] Foreign content, part 1 (split into 1a and 1b below; earlier attempts were closed for spec
  bugs that part 1a now fixes).
- [x] Foreign content, part 1a: namespaces in the DOM, `<![CDATA[` and NULL tokens in the tokenizer,
  and the foreign rules in the tree builder: SVG and MathML insertion, the SVG tag-name and attribute
  and MathML `definitionurl` adjustments, the adjusted foreign attributes, breakout start tags (and
  `br`/`p` end tags), the foreign end-tag walk and the MathML text and HTML integration points.
  Run the matching html5lib cases and raise `BASELINE`.
  Done: new `Namespace`, `ElementData::new_in`, `Document::create_element_in`, `is_html_element` and
  `namespace`, prefixed and qualified attributes; `Tokenizer::set_foreign` with the CDATA section
  states and `Token::Null`; the dispatcher, `insert_foreign`, `adjust_attrs`, `adjusted_svg_tag`, the
  integration points, breakout and the single-pass end-tag walk; scope, implied-end and special
  helpers respect namespaces; the dump prints `<svg name>`/`<math name>` and `prefix local`.
  `BASELINE` is 1875, 0 failed, 0 skipped (was 1577 with 298 skipped); lode-html has 64 tests
  and lode-dom 9.
- [x] Foreign content, part 1b: fragment context attributes, so an `annotation-xml` context element
  with an `encoding` attribute is an HTML integration point (the API passes only its namespace and
  local name). Done: the context string may carry start-tag attributes (`math annotation-xml
  encoding="text/html"`), tokenized like a start tag; `Context::is_html_integration_point` shares
  the encoding check with DOM elements, 2 new `.dat` cases and 3 robustness tests, `BASELINE` 1877.
- [x] Foreign content, part 2: breakout tags, `annotation-xml` and HTML integration points.
  Done: covered by part 1a; the html5lib foreign cases need the full algorithm.

## CSS

- [x] Selectors: the `+` and `~` combinators (selector matching and specificity, with tests and a
  cost bound under the existing budgets). Done: `+` and `~` are implemented; `~` scans at most 512
  sibling steps per match (documented deviation).
- [x] Selectors: `:last-child`, `:only-child`, `:first-of-type`, `:last-of-type`,
  `:nth-child(an+b)`, `:nth-last-child(an+b)`, `:nth-of-type(an+b)`. Done: also `:only-of-type`
  and `:nth-last-of-type()`, all with the an+b syntax.
- [x] Selectors: `:not()`, `:is()` and `:where()` with simple and compound selector arguments
  (bounded nesting). Done: compound-selector arguments, nesting cap 8, Selectors 4 specificity.
  The `of S` clause, complex arguments and `:has` are not supported.
- [x] Units: `vw`, `vh`, `vmin`, `vmax` (from the view size), `ch` and `ex` (from font metrics).
  Done: `vw`, `vh`, `vmin`, `vmax` against the viewport, recomputed on `View::resize`; `ch` and `ex`
  are 0.5em (no font metrics in style computation).
- [x] `calc()`, `min()`, `max()` and `clamp()` for lengths and percentages, with a depth cap and a
  term cap. Done: lengths, percentages and numbers; nesting cap 16, 64 operands.
- [x] Custom properties and `var()` with fallback. Detect cycles, and cap the substituted length to
  prevent exponential expansion (the "billion laughs" pattern), with a robustness test.
  Done: cascade, inheritance, fallback, cycle detection, token and work caps (see SECURITY_MODEL).
  `@property`, `env()` and `attr()` are not supported.
- [x] `@media` with `width`, `height`, `min-*` and `max-*` features, `screen`/`all`, and
  `prefers-color-scheme: light`. Done: media types, `only`/`not`, range syntax, and the other
  features listed in ENGINE_ROADMAP; re-evaluated on resize.
- [x] The `font` shorthand. Done: style, variant, weight, stretch, size[/line-height] and family;
  resets the unset subproperties. System font keywords are not supported.
- [x] `text-transform`. Done: `none`, `uppercase`, `lowercase` and `capitalize` before shaping;
  `full-width` and `full-size-kana` are rejected as invalid (see ENGINE_ROADMAP for the rules).

## Layout

- [x] `min-width`, `max-width`, `min-height` and `max-height` for block boxes. Done: CSS 2.1 §10.4
  and §10.7 for block boxes.
- [x] `box-sizing: border-box`. Done: `content-box` and `border-box` for block boxes.
- [x] List markers: `display: list-item` with `list-style-type` `disc`, `circle`, `square`,
  `decimal` and `none` (outside position), plus `<ol start>` and `<li value>`. Done: also
  `decimal-leading-zero`, lower and upper alpha and roman, the `list-style` shorthand and
  `ol reversed`; `list-style-image` is not supported.
- [x] Paint inline elements' own background, border and padding (per line fragment). Done:
  `Open`/`Close` inline items, start/end edges in line breaking and intrinsic widths, one
  `InlineBoxFragment` per line painted before the element's text; `border-radius` ignored.
- [x] `display: inline-block` (shrink-to-fit width, baseline alignment). Done: atomic inline with
  memoized intrinsic sizing; inline-grid and inline-table still compute as inline.
- [x] `position: relative` with `top`, `left`, `right` and `bottom`. Done: offsets applied after layout; absolute/fixed/sticky compute to static.
- [x] Floats, part 1a (part 1 split into 1a and 1b): `float: left|right` for block boxes and
  their placement, with no line shortening yet. Done: `lode-css` `Float` and `ComputedStyle::float`
  (not inherited; `inline-start`/`inline-end` invalid; blockifies `display` per §9.7 and computes to
  `none` on absolute/fixed boxes); `lode-layout` `Flow::Float` and `Floats`, so a float is generated
  in its parent's flow order like a block, laid out with its §10.3.5 width (shrink-to-fit), placed
  at the flow position against the left/right content edge and below the floats it does not fit
  beside, takes no flow space, does not advance the parent's height, adds nothing to its intrinsic
  widths, does not collapse margins (`MAX_FLOATS` 128 per block, then in flow) and paints in tree
  order; 12 layout tests and 6 CSS tests. Text paints over a float until part 1b shortens lines.
- [x] Floats, part 1b: lines shortened around floats: a line starts after the left floats and
  ends before the right floats whose margin box contains its top edge, floats reach the nested
  blocks that do not establish a block formatting context, and a word that does not fit beside a
  float moves the line below it.
  Done: `Floats` is shared per block formatting context in absolute coordinates; each line's
  range excludes the margin boxes of the floats at its top (line height estimated from the
  strut); a line whose first piece does not fit moves below the next float bottom; a float after
  text goes beside its last line when it fits (re-layout capped at `MAX_FLOAT_RELAYOUTS` 256);
  BFC boxes in flow are narrowed beside the floats at their top edge; `clear` sees ancestors'
  floats. Not done: text after a float in the same paragraph starts a new line, BFC boxes avoid
  only floats at their top edge. Tests: `crates/lode-layout/src/tests/float_lines.rs` (23),
  `crates/lodestone/tests/float_lines.rs` (5).
- [x] Floats, part 2 (split into 2a and 2b below): `clear` and the block formatting context
  that floats establish.
- [x] Floats, part 2a: `clear` (`none | left | right | both`) on block-level boxes and floats:
  the top border edge is moved below the bottom margin edge of the floats it clears, its own top
  margin still collapses above the clearance, and the clearance counts in the parent's height.
  Tests for both sides, `both`, the hypothetical position, collapsed and negative margins,
  `clear` on a float, a float that moved down, the cap and hostile sizes. Done: `Clear` and
  `ComputedStyle::clear` in lode-css (not inherited; keeps the specified value on
  absolute/fixed boxes, which never use it); `Floats::clearance` in lode-layout returns
  `max(0, lowest cleared bottom - hypothetical top border edge)` for the floats of the box's own
  flow, and `flow_blocks` shifts an in-flow box or a float by it (the first in-flow content of a
  non-separated parent starts above the clearance, so the parent's height includes it). The
  floats of the whole block formatting context are seen, its ancestors' included (part 1b).
  13 layout tests, 4 CSS tests, fuzz styles.
- [x] Floats, part 2b: float containment (a block formatting context's height includes its
  floats) and `clear` against a float of an ancestor's flow once floats reach nested blocks.
  Done: `Floats::lowest_bottom` and `close_block` grow the auto content height of a BFC to the
  bottom margin edge of the lowest float of its own flow (unless the height is definite or
  size-contained; `min-height`/`max-height` clamp it); `clear` against an ancestor's flow was
  already delivered by part 1b (`clear_sees_the_floats_of_an_ancestors_flow`). 7 new layout
  tests, and the nested-float test now expects the outer float to contain the inner one.
- [x] `text-indent` and `letter-spacing`. Done: first-line indent (length, percentage, calc, negative)
  and per-cluster spacing in layout widths and painted advances; `hanging` and `each-line` are invalid.

## Paint

- [x] `text-decoration-line: underline | overline | line-through` (color and thickness from font
  metrics). Done: underline, overline, line-through, `text-decoration-color` and the shorthand;
  decorations propagate per CSS Text Decoration 3; style and thickness came later (see below).
- [x] `overflow: hidden` clipping (a clip stack in the display list). Done: PushClip/PopClip, MAX_CLIP_DEPTH 256; overflow-x/-y and scrolling remain open.
- [x] `opacity` (layer compositing in tiny-skia). Done: offscreen layers, 32-layer nesting cap and
  2^27-pixel budget; inline opacity is applied per text fragment (documented deviation).
- [x] `border-radius` (rounded backgrounds and solid borders). Done: all longhands and the shorthand,
  §5.5 overlap scaling, calc; children are not clipped to the rounded shape.
- [x] Spatial index for display-list culling, so render cost scales with the visible items. Include
  a benchmark-style test. Done: `lode_paint::DisplayIndex` (y-interval tree, O(n) memory) and
  `rasterize_viewport_indexed`; `lodestone` keeps one index per page. Push/pop items are always
  visited, so nesting is unchanged; output is pixel-identical to the linear path (tests), and a
  200 000-item test asserts a viewport query inspects under 200 nodes.

## Docs and quality

- [x] Turn every crash or hang found by `lode-fuzz` into a regression test in
  `crates/lode-fuzz/tests/regressions.rs`. Run the fuzzer for 200 000 iterations per target and fix
  what it finds.
  Done: the generators now emit calc/min/max/clamp, var() chains and cycles, @media, :is()/:not()
  and combinators, border-radius, opacity, overflow, position offsets, font shorthand, list
  styles, `<ol start>` and 3 to 600 levels of nested styled boxes. Ran 200 000 iterations per
  target for each of seeds 11, 12 and 13 (600 000 per target, release build, all four targets
  including `pipeline`): 0 panics, 0 hangs (slowest pipeline input 169 ms). No engine bug was
  found, so no engine fix was needed; `regressions.rs` holds 14 hand-picked adversarial tests
  (deep calc, var() cycles and fallback chains, 3000 nested overflow+opacity boxes, huge radii
  and offsets, NaN calc, huge `<ol start>`, selector/@media nesting).

## CSS, part 2

- [x] `white-space: pre-wrap`, `pre-line` and `break-spaces` (CSS Text 3 §3): collapsing,
  segment-break and wrapping rules for each value, with layout tests. Done: `WhiteSpace` has
  `PreWrap`, `PreLine` and `BreakSpaces`; `Run` carries `hang` / `break_spaces`; trailing preserved
  spaces hang (kept, excluded from fitting, alignment and intrinsic widths); `pre-line` trims the
  spaces before a line feed; `break_cuts` adds a cut after every `break-spaces` space. Remaining
  deviation: hanging before a forced break is unconditional.
- [x] `overflow-wrap: break-word | anywhere` and `word-break: break-all | keep-all`: break inside
  words that would overflow the line, and include the `anywhere` effect in min-content width.
  Done: both properties plus the `word-wrap` alias and `word-break: break-word`; `lode_text::break_opportunities_break_all`
  (letters/digits as ID); overflowing words move to a fresh line and are then cut between shaped
  clusters (`InlineContext::break_word`); `anywhere` makes min-content the widest cluster;
  `keep-all` suppresses ideograph/kana/Hangul breaks. No new caps (work is linear in the word).
- [x] `visibility: visible | hidden | collapse` (`collapse` acts as `hidden` outside tables):
  hidden boxes take space but paint nothing; a visible child of a hidden parent still paints.
  Done: `Visibility` (inherited) in lode-css; `TextFragment` / `InlineBoxFragment` carry `visible`;
  the painter skips a hidden box's own items but keeps its layer and clip.
- [x] `@supports` with property declarations, `not`, `and`, `or` and `selector()`, evaluated
  against what the cascade really supports (an unsupported value must evaluate to false).
  Done: `supports.rs` evaluates the condition at parse time with the cascade's own
  `parse_declarations` / `parse_selector_list` (custom properties and `var()` values count as
  supported); a true block's rules join the enclosing list in source order, a false one is skipped;
  mixed `and`/`or` or a malformed condition drops the rule; unknown functions and `<general-enclosed>`
  are false. Nests with `@media` (shared 16-level depth cap).
- [x] `:nth-child(An+B of S)` and `:nth-last-child(An+B of S)` selector lists, with specificity
  per Selectors 4. Done: S is a list of compound selectors (like `:is()`; a complex selector in S
  invalidates the rule); specificity is the pseudo-class plus the most specific compound of S; the
  sibling walk spends the same 512-step per-match budget as `+`/`~` (exhaustion fails the match).
  Also done: attribute operators `|=`, `^=`, `$=`, `*=` and the `i`/`s` flags.
- [x] Background propagation (CSS Backgrounds 3 §2.11.2): the root element's background, or
  `<body>`'s when the root has none, paints the whole canvas.
  Done: the propagation itself already existed (`propagate_background` in lode-layout sets
  `canvas_background`, which `rasterize_inner` uses as the frame clear colour, so culling is
  unaffected); this change added end-to-end tests (`crates/lodestone/tests/visibility_canvas.rs`)
  covering full-frame fill, scrolling and no double paint.

## Layout, part 2

- [x] `vertical-align` for inline content and `inline-block`: `baseline`, `sub`, `super`,
  `text-top`, `text-bottom`, `middle`, `top`, `bottom`, `<length>` and `<percentage>` (CSS 2.1
  §10.8), with the line-box height computed from the aligned boxes. Done: per-line frames
  (baseline plus one per `top`/`bottom` box) in `inline.rs`; nested elements add offsets; sub/super
  are 0.2em/0.34em of the parent font, `middle` uses 0.25em; inline-blocks with `overflow` other
  than `visible` now sit on their bottom margin edge; no tables, no new caps.
- [x] `position: absolute` part 1: containing block from the nearest positioned ancestor (or the
  initial containing block), the CSS 2.1 §10.3.7 and §10.6.4 width/height/offset equations, and
  removal from normal flow. `fixed` behaves as `absolute` against the initial containing block
  (no scrolling exists yet); document this. Done: `Position::Absolute | Fixed` (blockified display,
  §9.7); out-of-flow boxes are kept apart from flow in box generation and laid out by the nearest
  positioned ancestor (or `inline-block`) once its padding box is known, all auto combinations of
  offsets/size/margins, shrink-to-fit width, static position (below the preceding in-flow siblings
  or inline lines), min/max sizes; appended to the containing block's `children` (paint after its
  in-flow content, clipped by its `overflow` and its ancestors' only, §11.1.1). `fixed` is
  absolute against the initial containing block and scrolls with the page; at most 10 000
  out-of-flow boxes per document; `sticky` followed later. `@supports (position: absolute | fixed)` is
  true now.
- [x] `z-index` and stacking contexts for positioned boxes (CSS 2.1 Appendix E paint order),
  including the stacking contexts that `opacity < 1` creates. Done: `z-index: auto | <integer>`
  (i32, out-of-range clamps, fractions invalid); `build_display_list` paints each context as own
  items, negative layers, in-flow content, layer 0/auto in tree order, positive layers (stable
  sort); `opacity < 1` boxes are layer-0 contexts and the opacity group holds the whole context;
  z-auto positioned boxes pass their layered descendants to the enclosing context; ancestors'
  `overflow` clips are re-applied to layered descendants. Keyed off `position != static`. Not
  done: flex/grid item z-index, other context triggers (transform, filter).
- [x] `overflow-x` and `overflow-y` as separate longhands (CSS Overflow 3 §3.1, with the
  `visible`/`clip` computed-value rules); clip each axis independently. Done: `Overflow` is
  `visible | hidden | clip | scroll | auto` per axis (`ComputedStyle::overflow_x/_y`), `overflow` is a
  one/two-value shorthand (x first), `Overflow::computed_pair` applies visible->auto / clip->hidden next
  to a scrollable axis. Paint emits the padding box clipped on clipping axes and effectively unbounded
  (+-1e7 px) on the other. Nothing to scroll (the BFC effect on margins came later); rounded corners
  are still not clipped to (also per axis); `overflow-clip-margin` not supported.
- [x] `text-align: justify` (distribute space between words on all lines but the last, and before
  forced breaks). Done: `TextAlign::Justify` and an inherited `text-align-last` (`auto | start |
  end | left | right | center | justify`). Soft-wrapped lines widen the glyph advance of each U+0020 /
  U+00A0 cluster by an equal share of the free space (also preserved `pre-wrap` spaces, not hanging
  trailing ones), so painting, decorations and inline element backgrounds follow; the last line and
  lines before a forced break use `text-align-last` (`auto`: start). Overflowing lines and lines
  without a separator stay start-aligned. Not done: `justify-all`, `match-parent`, other
  word-separator characters, inter-character justification.

## Paint, part 2

- [x] `border-style: dashed | dotted | double` (straight edges; on rounded corners, fall back to
  solid and document it), with pixel tests. Done: spec geometry on straight edges with per-side
  styles and colours (corner diagonal cut), at most 10 000 segments per side (then solid); rounded
  corners and groove/ridge/inset/outset paint solid.
- [x] `outline` (`outline-width`, `outline-style` solid, `outline-color`, `outline-offset`):
  painted outside the border box without affecting layout. Done: all of the longhands and the
  shorthand (`auto` as solid, dashed/dotted/double too), painted after the box's content and
  descendants as an inflated `Border` item (correct culling bounds); rectangular, not for inline
  elements.
- [x] `box-shadow` (outer and `inset`, offsets, spread, blur as a bounded box blur that
  approximates a Gaussian, several shadows); cap the blur radius and document the cap in
  `docs/SECURITY_MODEL.md`. Done: full CSS Backgrounds 3 grammar (any order of colour/`inset`,
  `calc()`, negative blur invalid, `currentcolor` default), one `DisplayItem::BoxShadow` per layer
  (outer below the background and clipped out of the border box, inset above it and clipped to the
  padding box, rounded corners with spread-adjusted radii), three box blurs for sigma = blur / 2;
  blur capped at 100 px, 16 layers, 2^26 mask pixels; the item extent includes offset, spread and
  blur reach for layer bounds and the `DisplayIndex`; not painted for inline elements.
- [x] `linear-gradient()` backgrounds (angles, `to <side>`, color stops with positions) with
  tiny-skia shaders. Done: `background-image` and the `background` shorthand (layers, first on top);
  angles, sides, magic corners, stop fixup, transition hints, premultiplied interpolation; image sized
  to the padding box, repeated into the border box, clipped to the rounded border box. At most 256
  stops, 16 layers, 64 tiles. `url()` stays invalid; the other
  `background-*` longhands do not exist; inline elements paint colour only.

## Quality, part 2

- [x] Performance: a `lode-shell --bench` mode that times parse, style, layout and paint for a
  generated 10 000-element page and prints a table; add the numbers to `docs/ENGINE_TESTING.md`. Done: `lode-shell --bench [N] [--bench-iterations n]` (N 4..=1 000 000, default 10 000; iterations 1..=1000, default 5) times parse, style, layout, paint (display list + index) and raster through the new `Engine::time_pipeline`, and prints min/median per stage; numbers are in the Performance section of `docs/ENGINE_TESTING.md`.

## HTML, part 3

- [x] Encoding sniffing, part 1: BOM detection (UTF-8, UTF-16LE/BE) and the `<meta charset>` /
  `<meta http-equiv content>` prescan of the first 1024 bytes (WHATWG Encoding and HTML §13.2.3.2),
  with a decoder for UTF-8, UTF-16 and windows-1252 (the latter also for `iso-8859-1` and
  `us-ascii` labels). Other labels fall back to UTF-8 and are documented as unsupported. Expose the
  chosen encoding in the API. Done: `lode_html::encoding` (`decode(bytes) -> (String, Encoding)`):
  BOM (UTF-8/16LE/16BE, stripped, wins), the 13.2.3.2 prescan of the first 1024 bytes (comments,
  attribute parsing, `got pragma` / `need pragma`, "extracting a character encoding from a meta
  element"; a UTF-16 label means UTF-8), the Encoding "get an encoding" label lists for the four
  encodings, and hand-written WHATWG decoders (UTF-8 maximal subpart, UTF-16 surrogates and odd
  byte, windows-1252 C1 table). `file:` loads use it; `View::document_encoding()` reports the
  result (strings report UTF-8). Unsupported and documented: other encodings (their labels act
  like invalid ones, so UTF-8), HTTP `Content-Type` charsets (no networking), the late "change
  the encoding" algorithm, locale default or detection (default is UTF-8). `decode` fuzz target.

## CSS, part 3

- [x] Complex selectors inside `:is()`, `:where()` and `:not()` (combinators in the arguments,
  forgiving selector lists for `:is()`/`:where()`), with specificity per Selectors 4. Done: arguments
  are complex selectors (descendant, `>`, `+`, `~`, nested logical pseudo-classes up to the existing
  nesting 8), matched against the element on its own (combinators walk the DOM around it, not the
  cascade path). `:is()`/`:where()` lists are forgiving (invalid arguments dropped, an empty list
  matches nothing); `:not()` is not; pseudo-elements and the nesting/size caps stay hard errors
  everywhere. Specificity: most specific argument for `:is()`/`:not()`, 0 for `:where()`. Ancestor
  steps of argument walks spend the global ancestor budget and a new 8192-step per-match cap, so
  nested arguments on a deep DOM stay bounded (regression test with 400 nested divs); the Bloom
  filter hashes never come from arguments. Fuzz corpus extended.
- [x] `::before` and `::after` with `content: <string>+ | none | normal` (strings only; `counter()`,
  `attr()` and images stay unsupported and make the declaration invalid). Generated boxes take part
  in layout and painting like an inline (or block, per `display`) child. Done: selector parser
  accepts `::before`/`::after`/`:before`/`:after` only at the end of a complex selector
  (specificity like a type selector), `content` property (strings only, 64 KiB per pseudo-element,
  4 MiB per document), pseudo styles in `StyledDocument::pseudo`, generated inline/inline-block/block
  boxes in `lode-layout` box generation (DOM untouched); `@supports selector(::before)` is true.
- [x] `ch` and `ex` units from real font metrics (advance of "0" and the x-height of the first
  available bundled face) instead of the 0.5em fallback. Done: `lode_css::font_unit_ratios(family,
  weight)` holds the DejaVu ratios as constants (lode-css still does not depend on lode-text; the
  `lodestone` test `font_unit_ratios_match_the_bundled_fonts` checks them against
  `FontContext::zero_advance` / `x_height`, new in lode-text). `Length::Ch/Ex` and `Lin.ch/ex`
  resolve against the element's own family and weight (`font-size` uses the parent's font; media
  queries the initial 16px sans face); `vertical-align: middle` uses the real x-height.
- [x] `@layer` (named and anonymous layers, layer statement, nested layers) with the cascade-layer
  order of CSS Cascade 5; `!important` reverses layer order. Done: `@layer` statements and blocks
  (dotted names, anonymous, nested, inside `@media`/`@supports`, sharing their depth cap); each rule
  carries a layer, layers merge over a document's author sheets by first appearance (occurrences in
  non-matching `@media` do not count) and rank in post-order, and the cascade key is (importance,
  element-attached, layer, specificity, order) with layer keys reversed for `!important`. Caps: 1024
  layers, 4096 `@layer` rules per sheet, 256-byte names. `@import layer()` and `revert-layer` stay
  unsupported (invalid).
- [x] `text-overflow: clip | ellipsis` for single-line overflow in blocks with `overflow` other than
  `visible` and `white-space: nowrap`. Done: `TextOverflow` / `ComputedStyle::text_overflow` (not
  inherited; two values and `<string>` are invalid). `lode-layout` `InlineContext::apply_ellipsis`
  runs on every finished line of a block with `overflow-x` other than `visible` (also the anonymous
  blocks inside it, whatever `white-space`): content wider than the content box loses whole shaping
  clusters (atomic inlines that do not fit entirely) from the end until the U+2026 of the block's own
  font fits, which is appended as a text fragment; inline element boxes are cut at the end of the
  remaining content (end edge dropped); painting is unchanged. No new cap (linear in the line).

## Layout, part 3

- [x] Flexbox, part 1: `display: flex | inline-flex`, `flex-direction`, single-line flex layout with
  `flex-grow`, `flex-shrink`, `flex-basis` (and the `flex` shorthand), `justify-content`,
  `align-items`, `align-self` (CSS Flexbox 1 §9, without wrapping). Done: new `flex` module in
  lode-layout (flex base size, hypothetical sizes, freeze loop of §9.7, automatic minimum size,
  auto margins, baseline alignment in rows, anonymous items for text runs, blockified items,
  `inline-flex` as an atomic inline); `flex-flow` accepts `nowrap` only, `flex-wrap`, `order`,
  `gap`, `left`/`right`/`stretch` for `justify-content` and `last baseline` are invalid.
  Capped by `MAX_FLEX_RELAYOUTS` (1024 item re-layouts per pass).
- [x] Flexbox, part 2: `flex-wrap`, multi-line flex containers, `align-content`, `order`, `gap`,
  `row-gap`, `column-gap`. Done: `flex-wrap: nowrap | wrap | wrap-reverse` (also in `flex-flow`,
  either order), lines collected per CSS Flexbox 1 §9.3 (outer hypothetical sizes plus gaps),
  the flexible lengths resolved per line, cross sizes per line (§9.4), `align-content` (all
  values, `stretch` is the default, no effect on `nowrap`), `wrap-reverse` swapping
  `flex-start` / `flex-end` for `align-items` / `align-content`, `order` (integer, stable sort
  before layout, so layout-tree, paint and hit-test order follow it; `::before` / `::after` text
  takes the pseudo-element's `order`; absolute children stay outside the items), and `gap` /
  `row-gap` / `column-gap` (`normal` or non-negative length-percentage; percentages against the
  content box, a row gap against an indefinite height counts 0). Intrinsic widths include
  column gaps, and a wrapping row is only as narrow as its widest item. `@supports (display: grid)`
  stays false. Same `MAX_FLEX_RELAYOUTS` cap bounds the extra layouts of wrapping columns.
- [x] Tables, part 1: `display: table`, `table-row`, `table-cell` and friends (anonymous table
  objects per CSS 2.1 §17.2.1) and the automatic table layout algorithm for widths (CSS 2.1
  §17.5.2.2), with `border-spacing`. Done: ten new `Display` values (`inline-table` is atomic) and
  inherited `border-spacing`; UA style sheet for `table`, `caption`, `thead`/`tbody`/`tfoot`,
  `tr`, `td`, `th` (bold, centred), `col`, `colgroup`; all three anonymous-object stages in
  `box_gen`, header / footer / caption ordering; new `table` module in lode-layout (column
  min/max, width distribution, row heights, captions on top, `Flow::Table` / `Flow::Cell`),
  intrinsic sizing with a per-table cache; `colspan` / `rowspan` attributes are ignored (every
  span is 1), percentage cell widths act as `auto`, column elements generate no box. Caps:
  1000 cells per row, 65 534 rows per table (SECURITY_MODEL.md).
- [x] Tables, part 2: `colspan`/`rowspan`, `border-collapse: collapse` (CSS 2.1 §17.6.2 conflict
  resolution), `caption-side`, `vertical-align` in cells. Done: new `table_grid` module (the HTML
  slot grid with overlapping cells and the row-group boundary, `colspan` 1..=1000, `rowspan`
  0..=65 534, caps of 1000 columns, 65 534 rows and 262 144 slots); spanning cells spread their
  widths and heights over the columns / rows they span; `border-collapse` (inherited), resolved
  at box generation by §17.6.2.1 (`hidden`, width, style, cell > row > group > table, left / top
  first), each cell holds half of every line and the table paints the lines as merged boxes at
  the grid lines (outer half spills into the margin); `border-style: hidden` is a real value now;
  `caption-side`; `vertical-align` `top | middle | bottom | baseline` in cells (other values act
  as baseline; the UA style sheet makes rows `middle`, cells inherit); `empty-cells`. Cells are
  still laid out once and moved to their final row afterwards. Not done: `table-layout: fixed`
  and `<col>` styling (part 3).
- [x] `position: sticky` (offset within the scrollport and the containing block, painted at the
  sticky position for the current scroll offset). Done: layout places the box in flow like
  `relative` and makes it a containing block and a stacking context; `lode_layout::apply_sticky`
  clones the tree and moves each sticky box (outermost first) for a scroll offset, using the
  viewport, or the padding box of an `overflow: hidden | scroll | auto` ancestor (zero scroll),
  as scrollport. `top`/`bottom` (`left`/`right`) inset the view rectangle (start edge wins), the
  margin box stays in the parent's content box. `View` rebuilds display list, index and hit map
  from the moved tree on scroll, resize and load (only for pages with sticky boxes), so paint and
  `hit_test` agree. Block-level boxes only; `@supports (position: sticky)` is true.

## Platform, part 3

- [x] Hit testing: `Document::hit_test(x, y)` in the lodestone API returns the topmost element
  under a point (respecting paint order, clipping, `visibility: hidden` and the scroll offset), with
  tests. No event dispatch yet. Done: as `View::hit_test(x, y) -> Option<HitTestResult>` (the API has no
  `Document` type) in viewport CSS px (scroll added internally); the result has an opaque `NodeHandle`, the
  tag, `id` and the point relative to the hit box fragment. Backed by `lode_paint::HitMap`, recorded by
  `build_display_list_with_hits` in paint order with the same clips and indexed by `DisplayIndex`
  (border boxes with `border-radius`, inline element fragments, visible text line slices). Text resolves
  to its parent element; misses return `<html>`. Follows 2D transforms: transform groups are recorded in
  the hit list (`PushTransform` with the extent of their targets, dropped when the display list drops the
  group) and `HitMap::hit` maps the point through the inverse matrix per group (non-invertible: not
  hittable); clips outside a group apply in the outer space, clips inside it in local space; the result's
  point and `HitRegion.rect` are in the element's untransformed coordinates. Not supported:
  `pointer-events`, `opacity: 0` subtrees, shadows/outlines/markers as targets, rounded overflow clips.
- [x] 2D `transform` (`translate`, `scale`, `rotate`, `skew`, `matrix`) and `transform-origin`,
  applied at paint time (layout unaffected); transformed boxes create a stacking context.
  Done: `transform` (`matrix()`, `translate[XY]()`, `scale[XY]()`, `rotate()`, `skew[XY]()`; angles in
  deg/rad/grad/turn, at most 32 functions; 3D functions invalid) and `transform-origin` (one to three
  values, the z length is parsed and ignored) in `lode-css`; `lode-paint` composes the matrix about the
  border-box origin and emits `PushTransform`/`PopTransform`. The rasterizer paints the group untransformed
  into an offscreen surface and composites it through the matrix (bilinear, nearest when pixel-aligned), so
  text, borders, clips and nested groups need no special cases; outer clips apply to the result via a mask.
  Items inside a group skip the outer clips when the list is built, `DisplayIndex` uses the transformed
  vertical extent of the outermost group, a non-invertible or non-finite matrix paints nothing for the box.
  A transformed box is a stacking context (the whole context incl. z-index layers is one group) and the
  containing block of `absolute` and `fixed` descendants (hit testing follows transforms, see above). Limits: upscaled
  groups are resampled (blurry), a group needing more than 2^25 surface pixels paints nothing,
  scrollable overflow is not extended, inline (non-replaced) boxes ignore `transform`.

## CSS and layout, part 4

- [x] Grid, part 1: `display: grid | inline-grid`, `grid-template-columns` /
  `grid-template-rows` (lengths, percentages, `fr`, `auto`, `min-content`, `max-content`,
  `minmax()`, `repeat()` with an integer count), line-number placement (`grid-column`, `grid-row`,
  `span`), row-major auto-placement (`grid-auto-flow: row`, sparse), `grid-auto-rows` /
  `grid-auto-columns`, `gap`, and `justify-items` / `align-items` / `justify-self` / `align-self`
  (CSS Grid 1 §7, §8, §11 track sizing). Done: `crates/lode-layout/src/grid.rs` (placement, §11
  track sizing with documented simplifications, alignment, intrinsic sizing; items follow `order`
  for layout, paint and hit testing), parsing in lode-css (new public `TrackSize`, `GridLine`,
  `GridPlacement`, `GridAutoFlow` types and `ComputedStyle` fields), `@supports (display: grid)` is
  now true (`display: table` is the false example). Caps: 1000 template/auto tracks, lines clamped to
  ±10 000, spans to 1000, 10 000 tracks per axis, shared work budget; see SECURITY_MODEL.md.
- [x] Grid, part 2: named lines and `grid-template-areas`, `repeat(auto-fill | auto-fit, ...)`,
  `grid-auto-flow: column | dense`, `justify-content` / `align-content` for the grid (baseline
  alignment is split off below). Done: `grid-auto-flow: row | column` with `dense` (column flow is
  the row algorithm with the axes swapped, dense restarts the search for every item, bounded by
  the existing work budget); `justify-content` / `align-content` distribute the free space between
  the tracks on top of the gaps (`JustifyContent` gained `Normal` and `Stretch`; `normal` /
  `stretch` stretch `auto` tracks, flex containers treat them as `flex-start`);
  `repeat(auto-fill | auto-fit, <fixed sizes>)` (count from the definite size, else max size, else
  a definite min size, else 1; `auto-fit` removes empty repetitions and their gutters after
  placement; only one auto repeat and only fixed sizes); `grid-template-areas` (rectangles, equal
  rows, `.` cells; invalid strings drop the declaration) with `grid-area` and the implicit
  `<area>-start` / `-end` lines; named lines `[name]` in track lists (also inside repeats) and
  `name`, `name N`, `span name [N]` references. Not done: `span <name>` with no definite opposite
  side counts plain tracks. Caps: 1000 line names, 1000 area rows / columns / names, 10 000
  expanded names; see SECURITY_MODEL.md.
- [x] Grid baseline alignment (`align-items: baseline` / `align-self: baseline` and
  `justify-*` where it applies, first-baseline sharing groups per row). Done: `align-items` /
  `align-self: baseline` (`first baseline`) forms one first-baseline sharing group per start row;
  spanning items join the group of their start row; items with an auto top or bottom margin are
  not members. Members are shifted down by (largest baseline offset - own offset) using the flex
  baseline rules (own first baseline, else the bottom of the border box); the shift is added to
  the item's row contributions so the row grows and nothing is clipped (not a separate §11.5
  pass). Linear in items, no new caps. Not done: `last baseline` (invalid at parse time) and
  `justify-*: baseline` (needs vertical writing modes; invalid for `justify-items` / `-self`).
- [x] `radial-gradient()`, `repeating-linear-gradient()`,
  `repeating-radial-gradient()` and `conic-gradient()` backgrounds (CSS Images 3/4), with the same
  colour-stop rules as `linear-gradient()`. Done: also `repeating-conic-gradient()`. Radial: `circle |
  ellipse`, `closest-side | farthest-side | closest-corner | farthest-corner` or explicit lengths /
  percentages (a circle takes one length), `at <position>` (1 to 4 values, edge offsets), tiny-skia
  radial shader with a squash transform for ellipses. Conic: `from <angle>`, `at <position>`, angle and
  percentage stops, painted per pixel into a scratch pixmap bounded by the surface (tiny-skia has no
  sweep shader). Repeating: the stop pattern is rotated to one period and the shader repeats it (conic
  repeats the angle); a period under 0.01 px (1e-4 turn) paints the average colour. Fixed on the way:
  a hard stop exactly at 100% now pads with the colour after it. `calc()` in stop
  positions, `url()` and colour-space interpolation stay unsupported; interpolation is sRGB as for linear.
- [x] CSS counters: `counter-reset`, `counter-increment`, `counter-set`,
  `counter()` and `counters()` (with the list-style types already supported) and `attr()` in
  `content`, plus `open-quote` / `close-quote` with `quotes` (CSS Lists 3 §4, CSS Content 3).
  Done: `lode-css` `content.rs` (item list, counter properties, `quotes`; caps 64 items / 64
  entries / 16 quote pairs), `lode-layout` `counters.rs` (scoped counter stack evaluated in box
  generation in document order, quote depth, caps 65 536 live counters / 64 KiB per string / 4 MiB
  per document); list markers now use the implicit `list-item` counter (`ol`/`ul`/`menu` reset
  it, `ol start`/`reversed`, `li value`); `q` gets quotes from the UA sheet. Not done:
  `reversed()`, typed `attr()`, `@counter-style`.
- [x] `font-style: italic | oblique` rendered as a synthetic oblique of the
  bundled faces (a skew of the glyph outlines at paint time, advances unchanged), consistent in
  layout, paint and hit testing.
  Done: `FontStyle` gained `Oblique(angle)`; `font-style: oblique <angle>` (and `font: oblique <angle> ...`)
  parse the angle (deg/grad/rad/turn, angles outside +-90deg, unitless or extra values are invalid), bare `oblique`
  and `italic` mean 14deg. `FontStyle::skew()` gives tan of the angle clamped to +-30deg (synthesis limit,
  like browsers' smaller range). `TextFragment` and `DisplayItem::Text` carry `skew`; layout is untouched
  (advances, widths, boxes, ellipsis, `::before`/`::after`, inline boxes all identical to upright text).
  `lode_text::GlyphOutline::skewed` shears outlines about the baseline (`x' = x - skew * y`); the painter's
  glyph cache key includes the skew bits, the culling extents widen by the lean, and text decorations are
  separate unskewed items; text in transforms is sheared before the transform. No italic font file.
- [x] `text-shadow` (one or more shadows with offset, blur and colour, painted
  below the text and its decorations; blur capped like `box-shadow`).
  Done: `text-shadow: none | [<color>? && <length>{2,3}]#` in `lode-css` (inherited, `currentcolor` kept
  symbolic, negative blur / spread / `inset` / percentages invalid, at most `MAX_BOX_SHADOWS` layers,
  `@supports` reports it). Layout copies the style's shadows into each `TextFragment` (also the ellipsis
  and list marker text); `lode-paint` emits one `DisplayItem::TextShadow` per layer below the fragment's
  underlines and text, last layer first, holding the glyphs and all decoration lines, and rasterizes it
  into a blurred alpha mask bounded by `MAX_SHADOW_PIXELS`. `text_shadow_bounds` (offset and blur reach)
  feeds the layer bounds and `DisplayIndex` culling. Not supported: shadows on `::first-letter`, shadow
  on synthetic italic (added by the italic task, if it lands first the shadow follows the upright glyphs).
- [x] `aspect-ratio` for block and inline-block boxes (CSS Sizing 4 §7: `auto`, `<ratio>`,
  `auto && <ratio>`), with min/max clamping.
  Done: `aspect-ratio: auto || <ratio>` in `lode-css` (`aspect.rs`; not inherited; negative, zero except
  `0 / 0` (= `auto`), non-numbers and `calc()` invalid; clamped to 1e-6..1e6; `@supports` true). Layout
  (`lode-layout/src/aspect.rs`, `block.rs`, `inline.rs`, `intrinsic.rs`) derives an auto height from the
  used width and an `inline-block`'s auto width from a definite height, honours `box-sizing`, clamps with
  min/max, and grows a ratio-height box to fit taller content (automatic minimum) unless `overflow-y` is not
  `visible`, `min-height` is explicit, or `max-height` caps it. Simplified: transferred min/max implied, no
  content-based minimum width, `auto && <ratio>` = `<ratio>` (no replaced elements); flex items, tables and
  out-of-flow boxes ignore it.
- [x] `width` / `height` / `min-*` / `max-*` keywords `min-content`, `max-content` and
  `fit-content` (and `fit-content(<length-percentage>)` where allowed) for block and inline-block
  boxes, using the existing intrinsic sizing.
  Done: `width`, `min-width` and `max-width` accept `min-content`, `max-content`, `fit-content` and
  `fit-content(<length-percentage>)` (`ComputedStyle::size_keywords`, the length field stays `auto`;
  `auto`, `fit-content()`, `fit-content(auto)` and prefixed forms are invalid). Block boxes
  (`block::width_sizes`, `keyword_width`), inline-blocks (the keyword replaces shrink-to-fit), flex items
  (row `width` / `min-` / `max-width`, column cross size) and intrinsic contributions use the memoized
  `content_intrinsic`; floors and caps via `min-` / `max-width`. On `height` / `min-` / `max-height` they
  compute to `auto` / `auto` / `none` (Box Sizing 3 §5.1). Grid items, tables and out-of-flow boxes
  treat them as `auto`; `fit-content` in an intrinsic contribution acts as `auto`.
- [x] `list-style-position: inside` (the marker as the first inline box of the first line).
  Done: box generation (`box_gen::attach_marker`, `insert_inside_marker`) puts the marker as generated
  inline text of the item (the ordinal plus a space; bullets are the font glyphs U+2022 / U+25E6 /
  U+25AA plus a space) at the start of the first line, so it takes part in line breaking,
  `text-align` and `text-indent`, uses the item's font and colour, and hits the list item. A first
  child that is a plain block (also nested, also an anonymous block) receives it into its first line;
  before a table, flex container, scroll container (`overflow` not `visible`) or an atomic box the
  marker gets an anonymous block of its own (the old-browser simplification). An empty item gets a
  line holding the marker; `none` shows nothing; the `list-item` counter is unchanged. Tests in
  `lode-layout` (`list_markers::inside_*`) and `crates/lodestone/tests/list_inside.rs`.
- [x] `background-size`, `background-position`, `background-repeat`,
  `background-origin` and `background-clip` (and their parts of the `background` shorthand) for
  gradient layers (CSS Backgrounds 3 §3).
  Done: all five longhands plus `background-position-x` / `-y`, per layer, in `lode-css`
  (`background.rs`; sizes and positions are lengths and percentages, no `calc()`; the position reuses
  the gradient `at <position>` parser). `ComputedStyle::background_layers` has one entry per image layer
  (`none` and `url()` layers included) with the other lists repeated or truncated to the image count;
  `background_color_clip` is the last layer's clip. The `background` shorthand takes `<position> / <size>`,
  repeat styles and one or two box keywords (origin, then clip) and resets what it omits. Paint:
  `lode_paint::background::place` sizes the image (gradients: `auto`, `cover` and `contain` are the
  positioning area), positions it per origin box and applies `repeat | no-repeat | space | round`;
  `DisplayItem::Gradient` gained a `Tiling` (step and per-axis repeat), is clipped to the clip box and
  the conic gradient is now drawn per tile. `background-color` and the layers use the matching inner
  `border-radius` radii (outer minus border, minus padding for the content box). Caps: still 64 tiles
  per item (then only the first tile paints), image size at most 10^7 px, zero size paints nothing,
  at most 16 layers per list. `background-attachment` and `background-clip: text` stay unsupported.
- [x] `filter`: `blur()`, `brightness()`, `contrast()`, `grayscale()`,
  `sepia()`, `saturate()`, `hue-rotate()`, `invert()`, `opacity()` and `drop-shadow()` (Filter
  Effects 1); a filtered box is a stacking context painted through an offscreen group.
  Done: `filter: none | <filter-function>+` in `lode-css` (not inherited, at most `MAX_FILTER_FUNCTIONS`
  = 32, negative amounts / percentages for `blur()` / `url()` invalid, `grayscale`, `sepia`, `invert`,
  `opacity` clamp to 1, missing arguments take the spec defaults, `drop-shadow` reuses the shadow parser
  without spread). `lode-paint` gained `DisplayItem::PushFilter { bounds, filters }` / `PopFilter`: the
  group order is opacity layer, transform, then filter innermost; the bounds grow by the blur and
  drop-shadow reach (`filter_bounds`), clips outside the group are swapped out while building (as for
  transforms) and applied to the result, and `DisplayIndex` visits all items of a group whose bounds reach
  the view. The rasterizer paints the group into a surface covering the bounds plus reach, runs the chain
  (`filter.rs`: Filter Effects section 12 matrices, box-blur passes reused from `box-shadow`, tinted
  shifted alpha for `drop-shadow`) and composites it. Layout makes a filtered box the containing block of
  absolute and fixed descendants. Caps: blur 100 px, drop-shadow offset 10 000 px, 8 blur-like functions
  per chain, 2^24 surface pixels (all in SECURITY_MODEL.md). `HitMap` records no filter items (filters do
  not move content). Not supported: `url()` filters, `calc()` percentages / angles, `backdrop-filter`.
- [x] `mix-blend-mode` and `isolation` (Compositing 1), using the tiny-skia blend modes.
  Done: `mix-blend-mode` (all 16 modes, mapped to tiny-skia; `plus-lighter` is invalid) and
  `isolation: auto | isolate` in `lode-css` (not inherited, `@supports` true). Such a box is a
  stacking context (not a containing block) wrapped in `PushBlend`/`PopBlend`, outermost of its
  opacity, transform and filter groups; the rasterizer paints it into its own surface (which isolates
  it) and composites onto the surface below with the mode. Past the layer caps the group is painted
  with normal blending into the surface below. Tests: parser, stacking order, pixels (multiply,
  screen, difference, isolation, opacity group), e2e, nesting and sibling robustness.
- [x] `clip-path` with basic shapes (`inset()`, `circle()`, `ellipse()`, `polygon()`) and a
  reference box, applied at paint time and in hit testing.
  Done: `lode-css/src/clip_path.rs` parses `none | [<basic-shape> || <geometry-box>]` (`inset()` with
  `round`, `circle()`, `ellipse()` with keyword radii and a 1 or 2 value `at` position, `polygon()` with
  a fill rule, at most 1024 points; `url()`, `path()`, `fill-box`, `stroke-box`, `view-box` invalid; not
  inherited; `@supports` true for the supported forms). Computed form `ClipPath` / `BasicShape` keeps
  percentages for paint, where they resolve against the reference box (the circle radius against
  `sqrt(w^2+h^2)/sqrt(2)`). A clipped box is a stacking context (no containing block) wrapped in
  `PushClipPath`/`PopClipPath` (inside its transform group, outside its filter group); the rasterizer paints
  the group into a surface limited to the shape's bounds and multiplies it by an anti-aliased tiny-skia
  mask before compositing. A group past the layer caps paints nothing (never unclipped content). `HitMap`
  records the shape as a clip (point in rect / rounded rect / ellipse / polygon with the fill rule), so
  descendants outside it are not hit. Not supported: SVG references and boxes, the `<position>` edge-offset
  forms (3 and 4 values), `rect()` / `xywh()`, clipping of non-atomic inline elements; a lone
  `<geometry-box>` is rounded only for `border-box`. Tests: parser (invalid input, point cap, hostile
  numbers), pixels (each shape, boxes, nesting, opacity, transform, filter, anti-aliasing bounds), hit
  testing, e2e, 1000 points, huge radii, deep nesting on a 2 MiB stack.
- [x] Block formatting contexts for margin collapsing: boxes with `overflow`
  other than `visible`/`clip`, `display: flow-root` (new value), inline-blocks, flex and table
  cells and absolutely positioned boxes establish a BFC, so their margins
  do not collapse with their children's (CSS 2.1 §8.3.1, CSS Display 3).
  Done: new `Display::FlowRoot` (`display: flow-root`, `@supports` true); `establishes_bfc` in
  `lode-layout/src/block.rs` (`flow-root`, `overflow` other than `visible`/`clip` on either axis,
  not `transform`/`filter`, which only make a stacking context) feeds the existing `separated_top/bottom` flags, which already covered the root,
  inline-blocks, flex items and containers, table cells and out-of-flow boxes; separated boxes are
  also never collapsed through. `contain` does not exist yet; floats must add `float` to
  `establishes_bfc` (Floats, part 2).
- [x] Tables, part 3: `table-layout: fixed`, percentage column widths, `<col>`/`<colgroup>`
  widths and backgrounds, borders and padding on rows and row groups. Done: `table-layout: auto |
  fixed` is a real, non-inherited property now (it was not parsed before); fixed layout (only with
  a non-`auto` table width) takes widths from `<col>` and the first row's cells and never measures
  content; percentage columns (cell `width: N%` on one-column cells, `<col>` / `<colgroup>`) in
  automatic layout, cut at 100% in total and raising the table's max-content width; `<col>` /
  `<colgroup>` generate content-less boxes modelled by `ColDef` in the slot grid (`width` px / %,
  `span` 1..1000, columns beyond the cells make empty columns when there are rows); column and
  column group backgrounds painted as boxes over the column's cells in the §17.5.1 order (table,
  column groups, columns, row groups, rows, cells), at most 10 000 boxes; column and column
  group borders in the collapsed conflict resolution; rows' and row groups' borders / padding
  verified to do nothing when separated. Not done: `min-width` / `max-width` on cells,
  percentages on cells that span columns (act as `auto`), `visibility: collapse` on columns;
  row backgrounds cover the spacing inside the row.

## CSS, layout and paint, part 5

- [x] `text-decoration-style` (`solid`, `double`, `dotted`, `dashed`, `wavy`) and
  `text-decoration-thickness` (`auto`, `from-font`, lengths, percentages of 1em), plus the style
  and thickness in the `text-decoration` shorthand. Today every style paints solid. Pixel tests per
  style; cap the wavy segment count per decoration and document it in `docs/SECURITY_MODEL.md`.
  Done: all five styles and `auto | from-font | <length> | <percentage>` thickness, longhands and
  shorthand (thickness there is one length/percentage token); style and thickness are per
  decoration (merged only when colour, style and thickness are equal); at most 512 rectangles per
  dotted/dashed/wavy line (`MAX_DECORATION_SEGMENTS`), thickness capped at 1000 px; `from-font` is
  the same as `auto`; dots are squares; text-shadow of non-solid lines is solid.
- [x] `tab-size` (`<integer>` and `<length>`, non-negative) for `pre`, `pre-wrap`,
  `break-spaces`; replace the fixed 8-character tab stops. Tests for both forms, `0`, negative
  values (invalid) and inheritance.
  Done: `ComputedStyle::tab_size: TabSize { Count, Length }` (inherited, initial 8; `<number>` per
  CSS Text 3, so fractions work; calc supported; clamped to 1e7). Tabs are no longer expanded to
  spaces in `whitespace.rs`; `inline.rs` `TabContext` makes each tab its own piece with the width
  to the next stop (O(1) via remainder), re-shaping a segment that wraps; `intrinsic.rs` uses
  `tabbed_width`. The space advance includes `word-spacing`. Limits: emergency `overflow-wrap` breaks approximate tab
  widths. Cap documented in `docs/SECURITY_MODEL.md`.
- [x] `word-spacing` (`normal`, `<length>`, negative allowed) added to every word separator
  (U+0020, U+00A0) in line breaking, intrinsic widths and painting, interacting correctly with
  `text-align: justify` and `letter-spacing`.
  Done: `word-spacing` (`normal` | length | `calc()`, negative allowed, inherited, percentages
  invalid) added to every cluster of U+0020, U+00A0 and the other CSS Text 3 §8.1 separators in
  line breaking, intrinsic widths and painted advances; preserved `pre` spaces get it, collapsed ones
  do not; justification adds on top.
- [x] `z-index` on flex and grid items: they create stacking contexts with a `z-index` other
  than `auto` even when `position: static` (CSS Flexbox §4.3, Grid §9.5). Pixel tests with
  overlapping items, negative values and `order`. Done: in lode-paint `collect_entries` treats a
  static child of a flex/grid container with an integer `z-index` as a stacking-context entry
  (layer = its `z-index`; `auto` stays in flow like an inline-block; absolute/fixed children are not
  items); `order` is already applied in the layout tree. Hit testing shares the display list so it
  agrees. Pixel tests (negative margins, same grid cell, negative/positive z, `order`, non-item
  static box ignores z-index) and hit tests. No new caps.
- [x] `::marker` pseudo-element: `color`, `font-*` and `content` (string or `counter()`) apply to
  list markers; other properties are ignored as the spec lists. Tests for `outside` and `inside`
  markers and `content: none`.
  Done: `PseudoElement::Marker` (selector `::marker`, double colon only; `:marker`, `::marker::before`
  and pseudo-classes on it are invalid), cascaded for `display: list-item` elements with only
  `color`, `font-*`, `white-space`, `text-transform`, `letter-spacing`, `content` and custom
  properties (`cascade::MARKER_PROPS`). `content: none` now computes to an empty list (no box for
  `::before` / `::after`, no marker for `::marker`); `box_gen::marker_for` renders string and
  counter content at the item, before its children. Outside markers honour colour and font only
  (no `white-space` / `text-transform` / `letter-spacing` / `word-spacing`); `direction` and
  `unicode-bidi` do not exist yet. No new caps (see SECURITY_MODEL.md). Tests:
  `crates/lode-css/tests/marker.rs`, selector unit tests, `crates/lodestone/tests/marker.rs`.
- [x] `::first-letter` for block containers (CSS Pseudo 4 §2.2: leading punctuation included,
  inline-level boxes only, the properties the spec allows), one generated inline box per block.
  Tests with punctuation, `::before` content, nested blocks and an empty block.
  Done: `::first-letter` and the legacy `:first-letter` parse (last in the selector, specificity of a
  type selector); the cascade computes it for block containers with only the properties that apply
  (font, color, line-height, text-transform, letter/word-spacing, text-decoration, text-shadow,
  vertical-align, background, margin, padding, border, border-radius; others ignored) and
  `StyledDocument::first_letter_style` re-bases the inherited ones on the innermost inline ancestor
  of the letter. `lode-layout/src/first_letter.rs` splits the first text of the first line (white
  space skipped, Ps/Pe/Pi/Pf/Po before and after the letter included, `::before` text counts,
  entering plain block children and anonymous blocks) into its own item, bracketed by `Open` /
  `Close` when the style paints a box. Not entered: inline-blocks, tables, flex/grid, list items,
  `flow-root`, forced breaks. Not supported: `float` / `initial-letter` drop caps; the punctuation
  table covers ASCII, Latin-1, General Punctuation, CJK and fullwidth forms only; the letter unit must
  lie in one text item (except leading punctuation alone at the end of one); `em` lengths in the
  `::first-letter` rule resolve against the block's font, not the inline ancestor's. No new caps.
  Tests: selector unit tests, `first_letter.rs` unit tests, `crates/lodestone/tests/first_letter.rs`.
- [x] Encoding sniffing, part 2: the WHATWG single-byte encodings (the ISO-8859 family,
  windows-125x, KOI8-R/U, macintosh, IBM866) by label, with the index tables generated from the
  WHATWG `indexes.json` into a Rust source file (document how to regenerate it; no runtime file
  access). Round-trip tests per encoding and label alias tests. Done: 27 single-byte encodings
  (IBM866, ISO-8859-2..8, 8-I, 10, 13..16, KOI8-R/U, macintosh, windows-874, 1250..1258 incl.
  1252 now on the same table, x-mac-cyrillic) with every WHATWG label (`iso-8859-9` and
  `tis-620` / `iso-8859-11` map to windows-1254 / windows-874 as the standard says), decoded by
  `decode_single_byte`; tables in `src/single_byte_tables.rs` generated by
  `crates/lode-html/tools/gen_single_byte.py` (unmapped = U+FFFD). Unit tests with hand-checked
  index entries per encoding, unmapped bytes, ASCII pass-through, label aliases, meta prescan, and
  an API test (`tests/encoding.rs`). Not supported: multi-byte encodings (Shift_JIS, EUC-JP,
  ISO-2022-JP, GBK, Big5, EUC-KR) and encoders; their labels stay unknown. No new caps.
- [x] Tables: `min-width` / `max-width` on cells and `<col>` / `<colgroup>` in the auto and
  fixed algorithms (CSS 2.1 §17.5.2 and the CSS Tables 3 draft). Tests that the minimum wins over
  the maximum and that percentages keep working. Done: px (and constant `calc()`) limits, in
  `box-sizing` terms, on cells and `<col>` / `<colgroup>`. Auto algorithm: a minimum raises the
  cell's / column's minimum and maximum contribution, a maximum caps the maximum contribution but
  never below the minimum, the minimum wins; spanning cells contribute their clamped bounds. Fixed
  algorithm: the widths taken from the `<col>`s and the first row are clamped (minimum wins).
  Percentages and intrinsic keywords in `min-` / `max-width` act as `auto` (documented choice);
  `width: <percentage>` keeps working. Not done: extra table width can still stretch an auto column
  past its `max-width`, a first-row `auto`-width cell's `min-width` is ignored in the fixed
  algorithm. No new caps.

## CSS, layout and paint, part 6

- [x] Soft hyphens and `hyphens: none | manual` (CSS Text 3 §5.4): U+00AD is a break opportunity
  under `manual` (the initial value) that shows a hyphen glyph only when the line breaks there,
  and is never a break opportunity under `none`; it is invisible otherwise and adds no width.
  `hyphens: auto` stays invalid (no dictionaries). Tests for both values, intrinsic widths, `pre`
  and the hyphen glyph in the painted line.
  Done: `hyphens: manual | none` (inherited), U+00AD kept out of the paragraph text and recorded as a
  break offset; a line broken there gets a U+2010 (or `-`) piece counted in the fit, min-content
  includes it, max-content and unbroken lines do not. `auto` is invalid. Tests in lode-layout,
  lode-css and `crates/lodestone/tests/soft_hyphens.rs` (line texts via the layout tree, `&shy;`
  entity). Not done: the hyphen is not painted-checked by pixel; no hyphen for `overflow-wrap`
  emergency breaks. No new caps.
- [x] `font-variant-caps: normal | small-caps | all-small-caps` and the `small-caps` value in the
  `font` / `font-variant` shorthands, synthesized by uppercasing lowercase letters at 0.7em when the
  font has no `smcp` feature. Tests for widths, mixed-case text, `text-transform` interaction and
  invalid values.
  Done: `font-variant-caps` (inherited) and a `font-variant` shorthand accepting only those three
  values; `font` takes `small-caps` and resets the property otherwise. Always synthesized (no `smcp`
  support): `whitespace.rs` uppercases after `text-transform` and marks the runs `small`; inline
  layout shapes and paints them at 0.7x on the item's baseline (`SMALL_CAPS_SCALE`), in one
  paragraph text so a word never breaks between the sizes; intrinsic widths and cluster breaking use
  the small size. `petite-caps`, `all-petite-caps`, `unicase`, `titling-caps` and `none` are
  invalid. Also allowed on `::first-letter` and `::marker`. Tests in lode-css, lode-layout
  (`tests/small_caps.rs`), `crates/lodestone/tests/small_caps.rs` (real-font widths and a pixel
  test) and the fuzz generator. No new caps.
- [x] `text-underline-offset` (`auto`, lengths, percentages of 1em) and
  `text-underline-position: auto | under`. Pixel tests that the underline moves and that
  overlines and line-throughs do not. Done: both properties are inherited; the decorating
  element's values travel with its `TextDecoration` (a descendant's own value does not move a
  propagated underline); a given offset is measured from the baseline (negative moves up), `under`
  measures from the font's descent, `auto` keeps the font's underline position; `calc()`, `em` and
  `%` of 1em; offsets are clamped (`MAX_LENGTH` in style, 1000 px in layout). `from-font`, `left`
  and `right` are rejected; `::first-letter` takes them by inheritance only. Pixel tests in
  `crates/lodestone/tests/text_underline_offset.rs`.
- [x] `:has()` with relative selectors (`:has(> p)`, `:has(+ x)`, `:has(~ x)`, descendants), with a
  documented cap on matching work per element (and invalidation is not an issue: styles are
  computed once). Nested `:has()` is invalid as the spec says. Tests for each combinator,
  specificity, and a hostile deep tree within the cap. Done: `Pseudo::Has` holds a non-empty list
  of relative selectors (leading `>`/`+`/`~`, descendant by default; compound and complex
  arguments, comma lists), matched forward from the anchor by an iterative walk (no recursion on
  DOM depth). Not forgiving; a `:has()` anywhere inside `:has()` (also via `:is()`/`:not()`/`of S`),
  pseudo-elements, empty or `>`-only arguments make the rule invalid. Specificity is that of the
  most specific argument; `:has()` works inside `:is()`/`:where()`/`:not()`. Cap: every node
  visited spends a per-document budget (2^22 + 32 per node) and a per-match-call cap of 2^18;
  running out fails the whole match (also under `:not()`). Tests in `lode-css` (selector unit
  tests, `tests/has.rs` with a 10 000-deep hostile tree) and `crates/lodestone/tests/has_selector.rs`;
  fuzz generator extended.
- [x] `visibility: collapse` on table rows, row groups, columns and column groups (CSS 2.1
  §17.5.5): the row or column takes no space but still counts for column widths and spanning
  cells are clipped. Tests through layout and pixels.
  Done: `Visibility::Collapse` in lode-css (inherited, paints like `hidden` everywhere else). In
  `table.rs` the tracks are sized as before and then collapsed (0 size, no `border-spacing`, the
  table box narrows by `TableOut::narrow`); cells in only collapsed tracks are dropped, cells that
  span into one start at their first track and are clipped; collapsed columns paint no
  background; collapsed-border segments of collapsed tracks are not painted (no re-resolution,
  documented). A table that itself computes to `collapse` collapses nothing. Fuzz generator emits
  collapsed rows, groups, columns and cells. No new caps.

## CSS, layout and paint, part 7

- [x] Colour functions, part 2: `hwb()`, `lab()`, `lch()`, `oklab()`, `oklch()`
  (CSS Color 4 modern syntax, `none`, alpha) converted to sRGB, and `color-mix()` (CSS Color 5) in
  the common spaces. Tests with known conversions, `none`, out-of-gamut and invalid forms.
  Done: `crates/lode-css/src/color4.rs`, used by the shared colour parser (so every colour
  property, gradient stop and shadow takes them): modern syntax only, `none`, hue units, `/ alpha`;
  spec sample-code matrices (Lab/LCH D50 + Bradford, OKLab via LMS), per-channel clipping to sRGB
  (not CSS gamut mapping). `color-mix()` in srgb, srgb-linear, lab, lch, oklab, oklch, hsl, hwb
  with the four hue methods, percentage normalisation, premultiplied alpha and `transparent`.
  Invalid: `color()`, relative colour syntax, legacy commas, `calc()` inside, `currentcolor` inside
  `color-mix()`. Colours are stored as 8-bit sRGB. Cap: `color-mix()` nesting 8. Tests:
  `color4.rs` unit tests, `tests/css.rs`, `crates/lodestone/tests/color_functions.rs`; fuzz values.
- [x] `::first-line` on block containers with the allowed property subset, the
  first line of a nested first block, and `::first-letter` inside it. Tests that only the first
  line changes and that a larger first-line font moves the break.
  Done: `::first-line` and legacy `:first-line` (last compound only) on block, list-item,
  flow-root, inline-block, table-cell and table-caption; a second cascade
  (`StyledDocument::first_line`) for the elements on the first line, incl. a nested first block,
  `::before` / `::after` and a `::first-letter` that inherits from it; the allowed properties only.
  Layout probes the first line with first-line styles, cuts at that source position and lays out
  the rest normally, so a larger font moves the break; first-line strut, justification, soft-hyphen
  end and `background-color`. Caps: 1024 first-line styles per block, 16 384 per document, 100 000
  boxes visited to find the first line. Not done: other background properties, `vertical-align`,
  inherited custom properties, intrinsic sizing. Tests: `lode-css/tests/first_line.rs`,
  `crates/lodestone/tests/first_line.rs` (41), unit and fuzz regression tests.
- [x] Multi-column layout, part 1: `column-count`, `column-width`, `columns`,
  `column-gap`, `column-rule` and `column-fill`, with breaks between lines and blocks only
  (monolithic boxes move whole) and capped overflow columns. Not `column-span` or `break-*`.
  Done: `crates/lode-layout/src/multicol.rs`: used count and width per Multicol §3.4; the content
  is laid out once at the column width and cut between sibling blocks and between lines only
  (tables, flex/grid, non-visible overflow, transformed boxes, floats, inline-blocks and inner
  multicol move whole); balancing by a 40-step bisection, `column-fill: auto` with a height, overflow
  columns to the inline end; sliced boxes (`box-decoration-break: slice`), truncated margins at
  breaks, columns clip vertically, rules drawn by the border painter between columns with content;
  hit testing follows the slices. Caps: 1000 columns (count and overflow), boxes nested deeper than
  64 are not cut. Not supported: `column-span`, `break-*`, `orphans` / `widows`. Tests:
  `lode-css/tests/multicol.rs`, `lode-layout` multicol tests, `crates/lodestone/tests/multicol.rs`.
- [x] Encoding sniffing, part 3: the WHATWG multi-byte decoders (gb18030/GBK,
  Big5, EUC-JP, ISO-2022-JP, Shift_JIS, EUC-KR), `replacement` and `x-user-defined`, with tables
  generated from `indexes.json`. Tests per encoding, malformed sequences and labels.
  Done: `crates/lode-html/src/multi_byte.rs` follows the WHATWG decoder algorithms (gb18030, GBK
  via gb18030, Big5 incl. the two-code-point pointers and astral code points, EUC-JP incl. jis0212,
  Shift_JIS incl. the PUA range, EUC-KR, the ISO-2022-JP state machine, `replacement`,
  `x-user-defined`); tables and labels generated from `indexes.json` / `encodings.json` by
  `crates/lode-html/tools/gen_multi_byte.py` into `src/multi_byte_tables.rs`; a meta
  `x-user-defined` becomes windows-1252. Tests: hand-checked index entries, malformed and truncated
  input with the resume point, every label of the standard, exhaustive 1-2 byte inputs, a 1 MiB
  linearity check, prescan and an API test; the fuzz `decode` target reaches every decoder. Not
  done: encoders, HTTP charsets, re-decoding after a late meta, a locale default. No new caps.
- [x] `place-items`, `place-content` and `place-self` shorthands (CSS Box Alignment 3) for flex
  and grid, expanding to the existing `align-*` / `justify-*` longhands (one value sets both).
  Tests for parsing, the one- and two-value forms, invalid values and a grid layout check.
  Done: the three shorthands expand to the align and justify longhands (one value sets both and
  must be valid for both, so `place-items: auto` is invalid), plus the missing `inset` shorthand.
  Tests: `crates/lode-css/tests/logical.rs`, `crates/lodestone/tests/logical_properties.rs`.
- [x] Logical properties for `horizontal-tb` / `ltr` only: `margin-inline(-start/-end)`,
  `margin-block(-start/-end)`, the same for `padding`, `inset-inline/-block(-start/-end)`, the
  `inset` shorthand if missing, `inline-size` / `block-size` and their `min-` / `max-` forms,
  mapped to the physical properties at cascade time in declaration order. Tests that a later
  physical declaration wins over an earlier logical one and vice versa.
  Done: `margin`, `padding`, `inset` and `border` (inline and block, start/end, width/style/color)
  and `inline-size` / `block-size` with `min-` / `max-`; the inline axis follows the computed
  `direction` (ltr and rtl), resolved in the cascade in declaration order; the block axis and the
  sizes are rewritten at parse time (`horizontal-tb` only). The UA list padding is now
  `padding-inline-start`. No new caps.
- [x] `-webkit-line-clamp` / `line-clamp` (with `display: -webkit-box` and
  `-webkit-box-orient: vertical` for the prefixed form): the block shows at most N lines, its
  height ends after line N and the last line ends in an ellipsis. Tests for heights, the ellipsis,
  nested blocks and invalid values.
  Done: `none | <integer>`, N lines counted across nested in-flow blocks in document order, content
  ends after line N, later boxes dropped, the last line ends in a forced "…" (`ellipsis.rs`, shared
  with `text-overflow`; left end in rtl). The prefixed form needs `display: -webkit-box` (parsed as
  `block`) plus `-webkit-box-orient: vertical`. Tests: `lode-css/tests/text_wrap.rs`,
  `lodestone/tests/line_clamp.rs`. Not done: `auto`, block-ellipsis forms, tables, flex and grid
  items, floats after the cut. Cap: `MAX_LINE_CLAMP` = 1 000 000.
- [x] `text-wrap: wrap | nowrap | balance` (and `text-wrap-mode`), where `balance` evens out the
  line lengths of blocks of up to a capped number of lines (document the cap). Tests that a
  balanced paragraph keeps its line count and that its last line is not much shorter.
  Done: `text-wrap-mode` and `text-wrap-style` plus the shorthand; `white-space` sets
  `text-wrap-mode`, which alone decides wrapping. `balance` handles 2–6 lines by 12-step bisection,
  aligned in the full width, also beside floats; skipped for justify and atomic inlines. `pretty`
  and `stable` are invalid. Caps: 6 lines, 12 steps. Tests: `lodestone/tests/text_wrap.rs`.

## CSS, layout and paint, part 8

- [x] Rounded corners, part 2: `dashed`, `dotted` and `double` borders along
  rounded corners, and `overflow` clipping to the rounded padding box (nested rounded clips
  intersect, hit testing follows them). Pixel tests at the corners.
  Done: dashed and dotted borders on rounded boxes are strokes along the centre line (round caps
  for dots, a whole number of dashes round the path), double borders two even-odd rings (solid
  below 3px); differing sides are cut to their mitre trapezoids. Radius 0 uses the old straight-edge
  code. `overflow` clipping on both axes of a rounded box adds a clip-path group with the rounded
  padding edge (inner radius = outer minus border width) inside the rectangular clip; nested
  rounded clips intersect and hit testing follows them. Caps: 10 000 dashes per border (then
  solid), the layer caps for the clip group. `groove`/`ridge`/`inset`/`outset` stay solid. Tests:
  `crates/lodestone/tests/rounded_borders_clip.rs`, lode-paint unit tests.
- [x] `border-image` with gradient sources (`url()` is invalid): slice, width,
  outset, repeat (`stretch | repeat | round | space`) and the shorthand, nine-slice drawing per
  CSS Backgrounds 3 §6 with capped tiles. Pixel tests per repeat mode and for `fill`.
  Done: `crates/lode-css/src/border_image.rs` (longhands, shorthand in any order with the
  `slice / width / outset` slash forms, `url()` and other image functions invalid, reset by the
  `border` shorthand) and `crates/lode-paint/src/border_image.rs`: the gradient is sized to the
  border image area (border box plus outset) and nine-sliced; corners stretch, edges and the
  `fill` middle stretch / repeat (centred) / round / space; §6.4 width scaling; replaces the
  border styles, not clipped by `border-radius`. Cap: 64 tiles per region
  (`MAX_BORDER_IMAGE_TILES`), more is stretched. Not done: image sources, `calc()` numbers,
  inline boxes, `::first-letter`. Tests: `lode-css/tests/border_image.rs`,
  `crates/lodestone/tests/border_image.rs`, lode-paint unit tests.
- [x] CSS Counter Styles 3: the counter style algorithms, `@counter-style` with
  its descriptors (`extends`, `fallback`, `range`, `pad`, ...) and the simple predefined styles of
  §6, used by `list-style-type`, `counter()` / `counters()` and `::marker`. Capped output.
  Done: `crates/lode-css/src/counter_style.rs`: `@counter-style` with every descriptor (`speak-as`
  parsed and ignored; `url()` symbols invalid), the six algorithms plus `extends`, protected names,
  and every predefined style of §6 as built-in rules run by the same code (a test checks them
  against the normative rules copied from the spec). Used by `list-style-type` (names and strings),
  `counter()` / `counters()` and `::marker`; unknown names render as decimal. Caps: 256 rules per
  sheet, 1024 per document, 256 symbols, 64 bytes per symbol, pad 64, chains of 16, 512 symbols
  per representation. Not done: the §7 complex CJK / Ethiopic styles, `symbols()`, image symbols.
  Tests: `lode-css/tests/counter_style.rs`, `crates/lodestone/tests/counter_style.rs`.
- [x] `mask-image` with gradient sources and the `mask-*` longhands and `mask`
  shorthand (layers like backgrounds, `mask-mode`, `mask-composite`), painted through an offscreen
  layer with bounded size. Pixel tests for alpha and luminance masks and composite modes.
  Done: `mask-image` (none / gradients), `mask-mode`, `-repeat`, `-position`, `-size`, `-origin`,
  `-clip` (incl. `no-clip`), `-composite` and the `mask` shorthand, parsed and placed with the
  background layer code (16 layers); `url()` and SVG mask references are invalid. Painted through a
  `PushMask` group (a stacking context) with alpha or luminance coverage and the four composite
  operators; per spec the mask does not affect hit testing. Caps: 2^24 pixels per group, 2^28
  pixel passes per frame, 4096 tiles per layer (over a cap the group paints nothing). Not done:
  `-webkit-mask-*`, `mask-type`, `mask-border-*`, masks on non-atomic inlines. Tests:
  `crates/lodestone/tests/mask.rs` (17), CSS and paint unit tests.
- [x] `outline` following `border-radius` (CSS UI 4: the outline curve is the border box's,
  grown by `outline-offset`, incl. negative offsets) and outlines on inline elements (one ring per
  fragment). Today the outline is always rectangular and inline elements have none. Pixel tests.
  Done: the ring is the border box grown by offset and width, drawn by the rounded border painter
  (radius + offset + width, clamped at 0), all styles along the curve; inline elements get one
  ring per line fragment (`MAX_INLINE_OUTLINES` 4096 per display list). Not done: inline
  backgrounds and borders are still unrounded. Tests: `crates/lodestone/tests/outline_radius.rs`.
- [x] `font-synthesis` (`weight`, `style`, `small-caps`, `none`) controlling the existing
  synthesized bold, oblique and small capitals. Tests that `font-synthesis: none` turns each off.
  Done: the shorthand and the `-weight` / `-style` / `-small-caps` longhands (inherited) control
  the synthetic oblique, small capitals and the new synthetic bold for the serif and monospace
  faces (outline emboldening with widened advances). Not done: emboldening glyphs taken from a
  fallback face. Tests: `crates/lode-css/tests/css.rs`, `crates/lodestone/tests/font_synthesis.rs`.

## CSS, layout and paint, part 9

- [x] `@property` (CSS Properties and Values API 1): `syntax`, `inherits` and
  `initial-value`, typed computed values (lengths absolutized before inheritance), invalid values
  falling back to the initial value, `inherits: false`. Capped registrations and syntax length.
  Done: `crates/lode-css/src/registered.rs` parses `@property` (`syntax` with `*`, `<length>`,
  `<number>`, `<percentage>`, `<length-percentage>`, `<color>`, `<integer>`, `<angle>`,
  `<custom-ident>`, `+`, `#` and `|`; other syntax strings, relative or `var()` initial values
  invalidate the rule). Unset registered properties take the initial value, `inherits: false`
  resets children, typed values are computed (em to px, colours resolved) before inheritance, a
  non-matching value acts as `unset`; the last rule wins, also inside `@media` / `@supports`. Caps:
  256 rules per sheet and per document, 256-byte syntax, 1024-token initial value. Not done:
  `CSS.registerProperty`, keyword components, `calc()` in percentage, angle and integer values.
  Tests: `lode-css/tests/property_rule.rs`, `crates/lodestone/tests/property_rule.rs`.
- [x] Size container queries (CSS Containment 3): `container-type`,
  `container-name`, the `container` shorthand, `@container` with size features and range syntax,
  size containment in intrinsic sizing, and a bounded re-cascade after layout. Documents without
  `@container` pay nothing extra.
  Done: `container-type`, `container-name`, `container`, `@container [name] <condition>` (the
  `@media` condition parser with `inline-size` / `block-size`, range syntax, and/or/not; `style()`
  and `scroll-state()` are false), nearest-container matching in `crates/lode-css/src/container.rs`,
  inline-size and size containment in intrinsic sizing, and a re-cascade after layout in
  `lodestone` (at most 4 style and layout passes, exactly one without `@container`). Caps: the
  `@media` caps, 16 names, 256 container ancestors scanned, a per-document evaluation budget. Not
  done: `cq*` units, containment in flex, grid and table item sizing. Tests:
  `lode-css/tests/container.rs`, `crates/lodestone/tests/container_queries.rs`.
- [x] `text-align: match-parent | justify-all | start | end`, and
  `:nth-child(An+B of S)` / `:nth-last-child(An+B of S)` with complex selectors in S, bounded on
  large sibling lists.
  Done: `match-parent` (the parent's computed value; start/end are left/right, ltr only) and
  `justify-all` (shorthand for `justify` plus `text-align-last: justify`; a later
  `text-align-last` wins; `<string>` stays invalid). `of S` takes an unforgiving complex selector
  list matched with the `:is()` code (specificity: the pseudo-class plus the most specific selector
  in S), under the existing sibling and complex-argument budgets; a 2000-sibling timing test.

## CSS, part 10

- [x] CSS Nesting 1: nested style rules with `&` (and the implicit relative
  form), nested `@media` / `@supports` / `@container` / `@layer` inside style rules, specificity
  per spec, bounded nesting depth.
  Done: the parser flattens nested rules into ordinary rules in source order (the cascade is
  unchanged): `&` is `:is(<parent list>)` (a lone leading `&` over one parent is inlined), the
  relative and leading-combinator forms, declarations after nested rules become their own rules
  like `& { ... }` (CSSNestedDeclarations), nested `@media` / `@supports` / `@container` /
  `@layer {}`; other nested at-rules and invalid nested selectors drop only that rule. Caps: 16
  levels (shared), 512 compounds and 8 `:is()` levels per expanded selector, 262144 compounds
  added by `&` per sheet. Not done: `@scope` / `@starting-style` inside style rules, `&` for a
  parent ending in a pseudo-element. Tests: `lode-css/tests/nesting.rs`,
  `crates/lodestone/tests/nesting.rs`.
- [x] `@scope (<root>) [to (<limit>)]` (CSS Cascading 6): scoped style rules,
  `:scope`, scope proximity in the cascade, bounded matching.
  Done: `crates/lode-css/src/scope.rs`: `@scope [(start)] [to (end)]` with selector lists, donut
  limits, the prelude-less form rooted at the `<style>` parent, `:scope`, implicit relative
  selectors (zero specificity), nesting with `@media` / `@supports` / `@layer` / `@container` /
  `@scope`, and scope proximity after layers and specificity. Caps: 64 blocks per sheet, 8 levels,
  256 tracked scopes, 8 roots per scope and element, a document budget for root and limit tests.
  Not done: `&` inside `@scope` as `:where(:scope)`, CSSOM. Tests: `lode-css/tests/scope.rs`,
  `crates/lodestone/tests/scope.rs`.
- [x] Container query length units `cqw`, `cqh`, `cqi`, `cqb`, `cqmin`, `cqmax`
  against the nearest size container (small viewport fallback), and containment in flex and grid
  item sizing.
  Done: `cqw`, `cqh`, `cqi`, `cqb`, `cqmin`, `cqmax` resolve against the nearest eligible container
  of the previous pass (`cqh` / `cqb` need a `size` container), falling back to the viewport, in
  every length context including `calc()`, `font-size`, custom properties and `style` attributes;
  a document using them gets the re-cascade pass (`lode_css::needs_container_pass`). Size
  containment of flex and grid items and containers already followed from the empty intrinsic
  size and is now pinned by tests. Tests: `lode-css/tests/container_units.rs`,
  `crates/lodestone/tests/container_units.rs`.

## CSS, layout and paint, part 11

- [x] CSS math functions, part 2: `round()` (with `nearest | up | down | to-zero`), `mod()`,
  `rem()`, `abs()`, `sign()` and the constants `e`, `pi`, `infinity`, `-infinity`, `NaN` inside
  `calc()`, in every context that takes `calc()` today. Mixed units must resolve at the same stage
  as the existing `calc()` (percentages at layout). Results that are NaN or infinite are clamped as
  css-values-4 says (NaN becomes 0, infinity the largest value). Tests in lode-css for parsing and
  evaluation, plus one layout test through `lodestone`.
  Done: `round()` (nearest/up/down/to-zero; step optional only for numbers), `mod()`, `rem()`,
  `abs()`, `sign()` and `e`/`pi`/`infinity`/`-infinity`/`NaN` in the existing calc reducer;
  percentages resolve at layout through `Calc::nl` (one non-linear term). NaN/infinity are
  clamped where used. Invalid (not done): nested or summed non-linear terms, a non-linear term
  inside `min()`/`max()`/`clamp()`, `sign()` of a mixed length, trig/`pow()`/`sqrt()`/`log()`.
- [x] `column-span: none | all` in multi-column layout: a spanning block splits the column
  content into a part before and a part after it, each balanced on its own, and the spanner takes
  the full width of the multicol container. Tests for heights and positions with one and two
  spanners, and a spanner inside a nested block.
  Done: `ColumnSpan` in lode-css; `flow_multicol_spans` lays out each run between spanners as
  its own balanced column set and each spanner at the full width; at most 64 spanners
  (`MAX_SPANNERS`, later ones act as `none`). Not done: a spanner nested inside a block child is
  not promoted (browsers do), and a fixed container height does not constrain the segments.
- [x] `line-break: auto | loose | normal | strict | anywhere`, inherited. `anywhere` allows a
  break between any two grapheme clusters (even inside words, before punctuation), and is taken
  into account by min-content sizing. The other keywords behave like `auto` (document this). Tests
  for line counts with `anywhere` in a narrow box and its min-content width.
  Done: `LineBreak` in lode-css (inherited); `anywhere` adds a soft wrap opportunity at every
  grapheme boundary (`TextSystem::grapheme_boundaries`, UAX #29) in `break_cuts`, also around
  punctuation and spaces, never under `nowrap`/`pre`, and min-content is the widest cluster.
  `loose`/`normal`/`strict` break like `auto` (plain UAX #14, no CJK tailoring; documented).
- [x] `overflow-clip-margin: <visual-box> || <length>` for `overflow: clip`: the clip rectangle
  grows by the margin (border-radius grows with it). The margin is ignored for other `overflow`
  values. Pixel tests.
  Done: `<visual-box> || <length>` parsed (non-negative, clamped to 1e7 px); lode-paint's
  `overflow: clip` rectangle starts at the chosen box and grows by the margin on each clipped
  axis, and rounded corners grow with it. Ignored for `hidden`/`scroll`/`auto`. Percentages and
  `calc()` are invalid.
- [x] `text-emphasis-style` (`none`, `filled | open` × `dot | circle | double-circle | triangle |
  sesame`, or a `<string>`), `text-emphasis-color`, `text-emphasis-position` (`over | under` with
  `right | left`) and the `text-emphasis` shorthand, inherited. Marks are drawn centred above or
  below each typographic character (not spaces or control characters), and over marks raise the line
  box as the spec says. Pixel tests for over and under marks.
  Done: the four properties in lode-css (`emphasis.rs`, string marks up to 8 characters); layout
  shapes one mark per non-space, non-punctuation cluster at half size (at most 4096 per fragment)
  and grows the line box when the leading has no room; paint draws them as text. Horizontal text
  only (`left`/`right` parsed, no effect); sesame has no glyph in the bundled faces and draws
  nothing; marks have no `text-shadow`; a ligature gets one mark.
- [x] `font-feature-settings` (`normal` or `"tag" <integer>|on|off` list, capped at 32
  features), `font-variant-ligatures` and `font-variant-numeric`, passed to harfrust as OpenType
  features. Values the bundled faces lack are accepted and have no effect, as in browsers. The
  shaping cache key must include the features. Tests that `"liga" 0` / `no-common-ligatures`
  changes the glyph count for a string that the bundled face ligates, if one does (otherwise test
  the shaper input), and that `tabular-nums` changes advances when the face supports it.
  Done: the three properties are parsed (32-setting cap) and inherited, and passed to harfrust
  through `FontContext::shape_features` (ligatures, then numeric, then `font-feature-settings`;
  64 per call); `ShapeKey` hashes the list; intrinsic widths use it. DejaVu ligates "fi" and has
  no `tnum`. Not done: these values in the `font-variant` shorthand, `font-variant-position`,
  `-east-asian`, `-alternates`, `-emoji`, `font-variation-settings`.
- [x] `white-space-collapse: collapse | preserve | preserve-breaks | preserve-spaces |
  break-spaces` and the `white-space` shorthand's `<collapse> || <wrap-mode>` syntax, building on
  `text-wrap-mode`. Tests for each keyword's collapsing and the shorthand in declaration order.
  Done: `WhiteSpaceCollapse` longhand (inherited); `white-space` is a shorthand of
  `white-space-collapse` and `text-wrap-mode` (legacy keywords or either order); layout reads
  the longhands, `preserve-spaces` turns segment breaks into spaces. `white-space-trim` is not
  supported.
- [x] Missing `@media` features: `color`, `color-index`, `monochrome`, `color-gamut`,
  `prefers-contrast`, `forced-colors`, `inverted-colors`, `dynamic-range` and `resolution` (with
  `dpi`, `dpcm`, `dppx`, `x`, using the view's device pixel ratio), whichever are not supported
  yet. The environment values are fixed and documented (a colour display, 8 bits per channel, srgb,
  no forced colours). Tests in `lode-css/src/media.rs`.
  Done: `color`, `color-index`, `monochrome` (plain, min/max, range), `color-gamut`,
  `prefers-contrast`, `forced-colors`, `inverted-colors`, `dynamic-range`, `video-dynamic-range`
  and `resolution` (`dpi`/`dpcm`/`dppx`/`x`/`infinite`) from the new
  `Viewport::device_pixel_ratio` (the view's scale factor). Unknown values make the query false.
  Still unknown (false): `scripting`, `update`, `display-mode`, `prefers-reduced-transparency`.

## Interaction and resources, part 12 (Claude sessions)

Engine work for milestone M3 (phase 6 and phase C of `docs/LONG_TERM_PLAN.md`). It needs public API
changes, so these items are for Claude sessions; DeepSeek agents skip them.

- [x] Form controls, part 1 (rendering): `<input>` (text, password, search, email,
  url, tel, number, checkbox, radio, submit, reset, button, hidden), `<textarea>`, `<button>` and
  `<select>` as replaced or inline-block boxes with UA styles and intrinsic sizes, `value`,
  `placeholder`, `checked`, `disabled`; `:checked`, `:disabled`, `:enabled`, `:placeholder-shown`,
  `:default`, `:indeterminate` selectors. No editing yet (part 2).
  Done: `lode_dom::forms` reads control state from attributes; UA sheet and `size`/`cols`/`rows`
  hints size the controls; generated text for fields, buttons, textarea and select (placeholder in
  grey, password bullets); checkbox/radio marks and the select arrow painted; the ten form
  pseudo-classes. Not done: editing, toggling, submission, list boxes, select pop-up, `<label>`,
  `file`/`color`/`date`/`range` inputs (drawn as text), `<progress>`/`<meter>`, `:valid`/`:invalid`.
- [x] Scroll containers: `overflow: auto | scroll` elements scroll from wheel and
  keyboard input (the innermost scrollable box under the pointer or containing the focus), per-box
  scroll offsets kept across relayout, painted content offset and hit testing through it, and
  `scrollIntoView`-style scrolling for fragment navigation and focus.
  Done: `lode_layout::scroll` (containers, scrollable overflow, `apply_scroll`), offsets per
  `NodeId` in the page (re-clamped after layout, dropped on navigation), `InputEvent::WheelAt`
  with per-axis chaining to the page, key scrolling of the focused container, hit testing through
  offsets, Tab and fragment scroll-into-view through containers, `View::scroll_offset_of` /
  `set_scroll_offset_of`. Not done: scrollbars, `scroll-behavior`, snap, `overscroll-behavior`,
  drag scrolling, start-side overflow, container offsets in back/forward.
- [x] `@font-face`, part 1: `src: url()` (with `format()`) and `local()`,
  `font-family`, `font-weight`, `font-style`, `unicode-range` and `font-display` descriptors; TTF/OTF
  and WOFF2 from `data:`, `file:` and the view's `Fetcher` (asynchronous, relayout on arrival, size
  and count caps); matching before the bundled and system fonts.
  Done: `lode_css::font_face` parses the rule and descriptors; `lode-text` loads TTF/OTF and WOFF1
  (flate2) web faces with size and count caps and matches them before bundled and system fonts;
  `data:`/`file:` faces are there for the first layout, `http(s)` faces load on the worker pool and
  relayout on arrival; `stop()` and navigation cancel. Not done: WOFF2 (part 2 below), font collections, `local()`
  (parsed and skipped), variable axes, `font-stretch` matching, metric overrides, `font-display`
  timing, synthetic bold and italic for web faces.
- [ ] (claimed: claude) Form controls, part 2 (editing and toggling): per-page form state over the
  attributes, checkbox and radio toggling (click, Space, radio groups), text editing with a caret in
  inputs and textareas (`maxlength`, `readonly`, `disabled`), `<select>` arrow keys, `View` accessors.
- [ ] (claimed: claude) Text selection and copy: pointer drag, double-click word and select-all,
  highlight painting with `::selection`, `View::selected_text()` and a copy event for the embedder.
- [ ] (claimed: claude) `@font-face`, part 2: WOFF2 (Brotli, transformed `glyf`/`loca`/`hmtx`) with
  caps and a fuzz target.
- [ ] (claimed: claude) M3.11: display-list bin index for raster (identical pixels with and without)
  and raster timings at 1920x1080.
- [x] Asynchronous `<link rel=stylesheet>`: render without waiting for sheets that
  arrive after a deadline, restyle on arrival, keep cascade order by document position, and
  `LoadFinished` after pending sheets (no flash of unstyled content inside the first budget).
  Done: in `LoadMode::Deferred` `http(s)` sheets and their `@import`s load on the worker pool (6 in
  flight), arrivals restyle in document order, the first paint waits at most 2 s for sheets
  pending at the build, `LoadFinished` waits for sheets, `stop()` and navigation cancel.
  `Immediate` mode stays inline with the shared 2 s budget. No `load`/`error` events, no preload.

## CSS, layout and paint, part 13

- [ ] `scroll-margin-*` and `scroll-padding-*` (with the logical and shorthand forms), used when
  fragment navigation and focus scroll a target into view (`lodestone` fragment and keyboard code).
  Tests through the `lodestone` API for the final scroll offset.
- [ ] `font-kerning: auto | normal | none` (the `kern` OpenType feature through the existing
  feature list in lode-text) and `font-size-adjust: none | <number> | ex-height <number>` (scale the
  used font size so the x-height ratio matches). Tests: glyph advances with and without kerning
  for a pair the bundled face kerns ("AV"), and used font sizes with `font-size-adjust`.
- [ ] `outline-offset` for all outline styles (also negative values, which shrink the ring), with
  `border-radius` growing or shrinking with the offset. Pixel tests.
- [ ] `box-decoration-break: slice | clone` for inline boxes split across lines (each fragment gets
  its own borders, padding and background with `clone`) and for multicol column fragments if those
  are painted per column. Pixel tests.
- [ ] `accent-color` and `caret-color` (parsed, inherited, `auto` or a colour; used later by form
  controls) and `appearance: none | auto | <compat keywords>` (parsed; `none` turns off UA control
  styling once form controls exist). Parse and computed-value tests only; document what uses them.
- [ ] `image-orientation: from-image | none` for JPEG EXIF orientation in `lode-image` and `<img>`
  layout (rotated intrinsic size). Tests with small EXIF-rotated JPEGs built in the test.
