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

- [ ] Selectors: the `+` and `~` combinators (selector matching and specificity, with tests and a
  cost bound under the existing budgets).
- [ ] Selectors: `:last-child`, `:only-child`, `:first-of-type`, `:last-of-type`,
  `:nth-child(an+b)`, `:nth-last-child(an+b)`, `:nth-of-type(an+b)`.
- [ ] Selectors: `:not()`, `:is()` and `:where()` with simple and compound selector arguments
  (bounded nesting).
- [ ] Units: `vw`, `vh`, `vmin`, `vmax` (from the view size), `ch` and `ex` (from font metrics).
- [ ] `calc()`, `min()`, `max()` and `clamp()` for lengths and percentages, with a depth cap and a
  term cap.
- [ ] Custom properties and `var()` with fallback. Detect cycles, and cap the substituted length to
  prevent exponential expansion (the "billion laughs" pattern), with a robustness test.
- [ ] `@media` with `width`, `height`, `min-*` and `max-*` features, `screen`/`all`, and
  `prefers-color-scheme: light`.
- [ ] The `font` shorthand and `text-transform`.

## Layout

- [ ] `min-width`, `max-width`, `min-height` and `max-height` for block boxes.
- [ ] `box-sizing: border-box`.
- [ ] List markers: `display: list-item` with `list-style-type` `disc`, `circle`, `square`,
  `decimal` and `none` (outside position), plus `<ol start>` and `<li value>`.
- [ ] Paint inline elements' own background, border and padding (per line fragment).
- [ ] `display: inline-block` (shrink-to-fit width, baseline alignment).
- [ ] `position: relative` with `top`, `left`, `right` and `bottom`.
- [ ] Floats, part 1: `float: left|right` for block boxes, with lines shortened around floats.
- [ ] Floats, part 2: `clear` and the block formatting context that floats establish.
- [ ] `text-indent` and `letter-spacing`.

## Paint

- [ ] `text-decoration-line: underline | overline | line-through` (color and thickness from font
  metrics).
- [ ] `overflow: hidden` clipping (a clip stack in the display list).
- [ ] `opacity` (layer compositing in tiny-skia).
- [ ] `border-radius` (rounded backgrounds and solid borders).
- [ ] Spatial index for display-list culling, so render cost scales with the visible items. Include
  a benchmark-style test.

## Docs and quality

- [ ] Turn every crash or hang found by `lode-fuzz` into a regression test in
  `crates/lode-fuzz/tests/regressions.rs`. Run the fuzzer for 200 000 iterations per target and fix
  what it finds.
