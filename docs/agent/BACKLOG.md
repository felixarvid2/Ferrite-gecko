# Agent backlog

Tasks for the DeepSeek agent (see `docs/agent/README.md`). It takes the first unchecked task in each
run, implements it with tests, ticks it off and adds one line on what was done. Each task must leave
the engine better and fully working. Unfinished features are documented as not supported, never
stubbed.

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
- [ ] Fragment parsing algorithm (`parse_fragment(context, html)`): run the
  `#document-fragment` html5lib cases and raise `BASELINE`.
- [ ] Foreign content, part 1: SVG and MathML insertion in the tree builder, namespaces in the DOM,
  attribute and tag-name adjustments, and `<![CDATA[` in foreign content. Run the matching
  html5lib cases and raise `BASELINE`.
- [ ] Foreign content, part 2: breakout tags, `annotation-xml` and HTML integration points.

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
  memoized intrinsic sizing; inline-flex, inline-grid and inline-table still compute as inline.
- [x] `position: relative` with `top`, `left`, `right` and `bottom`. Done: offsets applied after layout; absolute/fixed/sticky compute to static.
- [ ] Floats, part 1: `float: left|right` for block boxes, with lines shortened around floats.
- [ ] Floats, part 2: `clear` and the block formatting context that floats establish.
- [x] `text-indent` and `letter-spacing`. Done: first-line indent (length, percentage, calc, negative)
  and per-cluster spacing in layout widths and painted advances; `hanging` and `each-line` are invalid.

## Paint

- [x] `text-decoration-line: underline | overline | line-through` (color and thickness from font
  metrics). Done: underline, overline, line-through, `text-decoration-color` and the shorthand;
  decorations propagate per CSS Text Decoration 3; other styles are painted solid.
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
- [ ] `overflow-wrap: break-word | anywhere` and `word-break: break-all | keep-all`: break inside
  words that would overflow the line, and include the `anywhere` effect in min-content width.
- [x] `visibility: visible | hidden | collapse` (`collapse` acts as `hidden` outside tables):
  hidden boxes take space but paint nothing; a visible child of a hidden parent still paints.
  Done: `Visibility` (inherited) in lode-css; `TextFragment` / `InlineBoxFragment` carry `visible`;
  the painter skips a hidden box's own items but keeps its layer and clip.
- [ ] `@supports` with property declarations, `not`, `and`, `or` and `selector()`, evaluated
  against what the cascade really supports (an unsupported value must evaluate to false).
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

- [ ] `vertical-align` for inline content and `inline-block`: `baseline`, `sub`, `super`,
  `text-top`, `text-bottom`, `middle`, `top`, `bottom`, `<length>` and `<percentage>` (CSS 2.1
  §10.8), with the line-box height computed from the aligned boxes.
- [ ] `position: absolute` part 1: containing block from the nearest positioned ancestor (or the
  initial containing block), the CSS 2.1 §10.3.7 and §10.6.4 width/height/offset equations, and
  removal from normal flow. `fixed` behaves as `absolute` against the initial containing block
  (no scrolling exists yet); document this.
- [ ] `z-index` and stacking contexts for positioned boxes (CSS 2.1 Appendix E paint order),
  including the stacking contexts that `opacity < 1` creates.
- [ ] `overflow-x` and `overflow-y` as separate longhands (CSS Overflow 3 §3.1, with the
  `visible`/`clip` computed-value rules); clip each axis independently.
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
- [ ] `box-shadow` (outer and `inset`, offsets, spread, blur as a bounded box blur that
  approximates a Gaussian, several shadows); cap the blur radius and document the cap in
  `docs/SECURITY_MODEL.md`.
- [ ] `linear-gradient()` backgrounds (angles, `to <side>`, color stops with positions) with
  tiny-skia shaders.

## Quality, part 2

- [ ] Performance: a `lode-shell --bench` mode that times parse, style, layout and paint for a
  generated 10 000-element page and prints a table; add the numbers to `docs/ENGINE_TESTING.md`.
