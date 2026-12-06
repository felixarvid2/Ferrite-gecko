# Engine roadmap

## Status

Last updated: 2026-12-06

- Current milestone: **M1 (minimal pipeline)**: **Functionally complete** (minimal scope)
- Test results (2026-12-06, Linux x86_64, Rust 1.97, `cargo test --workspace`): 3292 passed, 0
  failed, 0 ignored. Per crate: lode-css 742, lode-dom 32, lode-fuzz 22, lode-html 95,
  lode-layout 860, lode-net 98, lode-image 11, lode-paint 375, lode-text 49, lodestone 986,
  lode-shell 22.
- A status is changed to **Implemented** only after the relevant tests have actually run and
  passed. Update this section with the date and the command used.

| Phase | Content | Status |
|---|---|---|
| 0 | Assessment | **Implemented** |
| 1 | Foundation: workspace, CI, smoke test | **Implemented** (minimal scope; CI runs fmt, clippy, tests, deny and the independence check) |
| 2 | HTML and DOM | **Implemented** (minimal scope) |
| 3 | CSS and style | **Implemented** (minimal scope) |
| 4 | Layout | **Implemented** (minimal scope; block and inline layout) |
| 5 | Paint and render (tiny-skia; wgpu evaluation later) | **Implemented** (minimal scope; CPU only) |
| 6 | Resource loading, navigation, input, security boundaries | **In progress** (M3.0 done: `View::pump`, waker, `NavigationId`; M3.1, M3.3 and M3.4 done in `lode-net`: policy, origins, `data:`, `file:` loader, `Fetcher` trait, redirect driver, MIME sniffing subset, and the ureq `HttpFetcher` behind feature `http-client`; M3.2 done: worker pool and async navigation through an embedder `Fetcher`; M3.3 and M3.4 wired into `View` navigation (redirects, sniffing, `text/plain`, optional built-in error page) and the shell's `--allow-network`; M3.7 part 1 done: `<img>` from `data:` and `file:`; M3.7 part 2 done: asynchronous `http(s)` images, see [design/PHASE6_NETWORK_INPUT.md](design/PHASE6_NETWORK_INPUT.md)) |
| 7 | JavaScript (evaluate Boa; DOM bindings) | **Planned** |
| 8 | Ferrite integration (opt-in engine after M3, see D14) | **Planned** |

## Milestone 1: minimal pipeline

Goal: load a local HTML file, parse it to a DOM, parse a CSS subset, compute styles, run block
layout, and render one frame with Lodestone's own pipeline. Show that no Chromium, CEF or WebView
code is involved.

Milestone 1 covers phases 1 to 5 in minimal form.

| Task | Content | Status |
|---|---|---|
| M1.1 | Skeleton, CI, docs | **Implemented** (`.github/workflows/ci.yml`: fmt, clippy, test, deny, independence check) |
| M1.2 | DOM (`lode-dom`) | **Implemented** (8 unit tests) |
| M1.3 | Tokenizer (`lode-html`) | **Implemented** (`lode-html`, minimal scope) |
| M1.4 | Tree builder (`lode-html`) | **Implemented** (`lode-html`; html5lib tree-construction harness: 1877 passed, 0 failed, 0 skipped; see ENGINE_TESTING) |
| M1.5 | CSS parser (`lode-css`) | **Implemented** (`lode-css`) |
| M1.6 | Cascade and computed style (`lode-css`) | **Implemented** (`lode-css`) |
| M1.7 | Text (`lode-text`) | **Implemented** (`lode-text`, bundled fonts only) |
| M1.8 | Layout (`lode-layout`) | **Implemented** (`lode-layout`, block and inline) |
| M1.9 | Paint and reftests (`lode-paint`) | **Implemented** (`lode-paint`; 5 reftest pages) |
| M1.10 | Engine API (`lodestone`) and shell (`lode-shell`) | **Implemented** (`lodestone`, `lode-shell`) |
| M1.11 | Independence proof (cargo-deny bans, `cargo tree` check in CI) | **Implemented** (`lodestone` and CI; see ENGINE_TESTING) |

## Feature status by area

### HTML

- Tokenizer: WHATWG state machine. **Implemented**, including the script-data escape states and
  processing instructions (`<?target data?>`, with the `xml`/`xml-stylesheet` targets turned into
  bogus comments) and `<![CDATA[` sections when the adjusted current node is not an HTML element
  (a bogus comment otherwise).
- Tree builder: WHATWG tree construction. **Implemented**. Caps: 512 open elements (deeper elements are appended but not pushed), 512 attributes per tag, 1000 recorded errors,
  64 entries in the active formatting list.
- Quirks and limited-quirks mode: **Implemented** from the spec's doctype name, public and
  system identifier lists.
- Adoption agency algorithm (misnested formatting elements): **Implemented** (bounded)
- Tables and foster parenting: **Implemented**
- Select (current spec, `selectedcontent`), frameset, in-head-noscript and ruby: **Implemented**
- Scripting flag (`ParserOptions::scripting`, off by default): **Implemented** (it switches
  `noscript` to raw text; `#script-on` html5lib cases run)
- Fragment parsing (`parse_fragment`, section 13.4): **Implemented** for HTML and foreign context
  elements (an optional `svg`/`math` prefix; the context supplies the tokenizer state and the
  insertion mode; a template context pushes "in template" and counts as template contents for form
  start tags; a `select` context ignores `input` and `select` start tags). The context element's
  attributes are tokenized like a start tag's; an `annotation-xml` context with an `encoding`
  attribute is an HTML integration point.
- Foreign content (SVG and MathML, section 13.2.6.5): **Implemented** for parsing. `svg` and
  `math` create elements in their namespaces; the SVG tag-name and attribute adjustments, the
  MathML `definitionurl` adjustment, the adjusted foreign attributes (`xlink:`, `xml:`), breakout
  start tags (and `br`/`p` end tags), the foreign end-tag walk and the MathML text and HTML
  integration points (an `annotation-xml` with an `encoding` attribute) are implemented.
  `Namespace` in `lode-dom` keeps HTML names lower-cased and foreign names as adjusted; the
  document element, `head`, `body` and `title` only consider HTML elements. The serializer dumps
  foreign elements as `<svg name>` / `<math name>`. **Not implemented:** SVG scripting (the end
  tag just pops), SVG/MathML layout and rendering (they are laid out as ordinary boxes).
- Scripting: not planned for M1
- Encoding sniffing: **partial.** `lode_html::decode` handles a BOM (UTF-8, UTF-16LE/BE), the
  `<meta charset>` / `<meta http-equiv content>` prescan of the first 1024 bytes (WHATWG HTML
  13.2.3.2; a UTF-16 label means UTF-8) and decodes UTF-8, UTF-16 and the WHATWG single-byte encodings
  (IBM866, ISO-8859-2..8/8-I/10/13..16, KOI8-R/U, macintosh, windows-874 and 1250..1258,
  x-mac-cyrillic, with all their Encoding-standard labels; index tables generated into
  `crates/lode-html/src/single_byte_tables.rs` by `crates/lode-html/tools/gen_single_byte.py` from
  `indexes.json`, regeneration command in its header) with the standard decoders; `file:` loads use it and
  `View::document_encoding()` reports the result. The multi-byte decoders follow the Encoding
  standard's algorithms (gb18030 and GBK, Big5 incl. the two-code-point pointers, EUC-JP, ISO-2022-JP
  with its state machine and output flag, Shift_JIS, EUC-KR, `replacement`, `x-user-defined`; a meta
  result of `x-user-defined` becomes windows-1252); their index tables and all labels are generated into
  `src/multi_byte_tables.rs` by `tools/gen_multi_byte.py` from `indexes.json` and `encodings.json`.
  **Not supported:** encoders, HTTP `Content-Type` charsets (no
  networking), the "change the encoding" algorithm for a late `<meta>`, and locale or detected
  defaults (the default is UTF-8)
- Named character references: all 2231 defined by the standard. **Implemented**
- html5lib-tests with a pass-count floor: the upstream tree-construction files (55 `.dat` files from
  web-platform-tests) are vendored in `crates/lode-html/tests/html5lib/`, alongside 48 hand-written
  cases in `crates/lode-html/tests/conformance/`. Result: 1877 passed, 0 failed, 0 skipped. **Done**.
- Foreign-content html5lib cases: **Done** (SVG and MathML insertion, adjustments, breakout,
  integration points, CDATA and fragment contexts all run).

### CSS

- CSS Syntax 3 tokenizer and parser: **Implemented** (minimal scope)
- CSS Logical Properties 1 (`lode-css`, `logical.rs`): **Implemented** for `margin-`, `padding-`,
  `inset-` and `border-` `{inline,block}[-start|-end][-width|-style|-color]`, `{,min-,max-}{inline,
  block}-size` and the `inset` shorthand. Writing mode is always `horizontal-tb`: block-start/-end
  are top/bottom, `inline-size` is `width`, and those names are rewritten when parsing. The inline
  axis depends on `direction` (inline-start is left under `ltr`, right under `rtl`): the parser
  keeps both physical readings (`DeclKind::Logical`) and the cascade picks one per element in
  cascade order, so a later physical declaration beats an earlier logical one and vice versa, with
  origin, layer, specificity and `!important` as for any declaration. `direction` is found first
  in the same declaration set (the winning `direction`, or the parent's computed one if none;
  `initial` is `ltr`; `inherit`/`unset` are the parent's). Limits: on `dir=auto` elements (and
  `<bdi>`) without a declared `direction` the inherited direction is used, because their direction
  is resolved from the text after the cascade; a `direction` set with `var()` counts as inherited;
  a two-value logical shorthand with `var()` is split before substitution, so a `var()` holding
  two values is invalid at computed-value time. Not supported: logical `overflow-*`,
  `border-*-radius`, `scroll-*`, `float`/`clear`/`text-align` values, vertical writing modes.
- CSS Box Alignment 3 `place-items`, `place-content`, `place-self`: **Implemented** as shorthands for
  the `align-*` and `justify-*` longhands (one value sets both and must be valid for both, so
  `place-items: auto` is invalid; `place-self` takes `auto`).
- Selectors: type, universal, id, class, attribute selectors (`[attr]`, `=`, `~=`, `|=`, `^=`, `$=`,
  `*=`, identifier or string values, `i`/`s` flags; empty values never match `^=`, `$=`, `*=`;
  names match ASCII case-insensitively on every element, no namespaces), with descendant, child,
  `+` and `~` combinators. **Implemented**.
  - Pseudo-classes: `:root`, `:scope` (see `@scope`), `:first-child`, `:last-child`, `:only-child`, `:first-of-type`,
    `:last-of-type`, `:only-of-type`, `:nth-child()`, `:nth-last-child()`, `:nth-of-type()` and
    `:nth-last-of-type()` (an+b syntax); `:not()`, `:is()` and `:where()` with complex-selector
    arguments (descendant, `>`, `+`, `~`, nesting up to 8; each argument is matched against the
    element on its own, its combinators reaching outside the pseudo-class). `:is()`/`:where()` lists
    are forgiving (invalid arguments are dropped, an empty list matches nothing), `:not()` is not;
    pseudo-elements and the caps are never forgiven. Specificity per Selectors 4. Ancestor steps in
    arguments spend the ancestor budget and a per-match cap of 8192 (exhaustion fails the match,
    also under `:not()`). **Implemented**.
  - Caps: nesting 8; 512 compounds per selector; 512 sibling steps per match. Consequence: `a ~ b`
    does not match when the nearest `a` is more than 512 siblings back (documented deviation).
  - `:nth-child(An+B of S)` and `:nth-last-child(An+B of S)`: S is a list of complex selectors
    (descendant, `>`, `+`, `~`, nested up to the usual depth 8; matched like the arguments of
    `:not()`); the list is unforgiving (one invalid selector invalidates the rule). Specificity:
    the pseudo-class plus the most specific selector of S. The sibling walk spends the same 512
    sibling steps per match as `+`/`~` (and, for combinators inside S, the 8192 complex-argument
    steps and the global budget); when exhausted the whole match fails, even under `:not()`, so
    a 2000-sibling list with a complex S stays linear (tested). Elements further than 512
    siblings from the counting end do not match `of S` (documented deviation).
    **Implemented** (partial: no `of S` on `*-of-type`).
  - `:has()` (Selectors 4): relative selector lists (`:has(p)`, `:has(> p)`, `:has(+ p)`,
    `:has(~ p)`, compound and complex arguments such as `:has(> ul li.active)`, comma lists),
    matched forward from the anchor. Specificity of the most specific argument; allowed inside
    `:is()`/`:where()`/`:not()`; not forgiving (any invalid argument invalidates the rule);
    nested `:has()` and pseudo-elements inside are invalid. Cap: each node visited spends a
    per-document budget of 2^22 + 32 per node and a per-match cap of 2^18; running out fails the
    match (also under `:not()`), so on hostile or huge pages `:has()` stops matching (documented
    deviation). Styles are computed once, so there is no invalidation. **Implemented**.
  - `:focus`, `:focus-visible` and `:focus-within` read the focused element the document keeps
    (see keyboard input below). `:hover`, `:active` (the element under the pointer or being pressed, and its ancestors; the page
    keeps that state in the document and a change goes through the mutation log like a DOM edit,
    so it restyles through the dirty-tracking path; a document whose author sheets mention neither
    is not restyled when the pointer moves), `:link` and `:any-link` (`a` / `area` with `href`; no
    history, so no `:visited`). Each counts `(0,1,0)`. **Implemented**.
  - Not supported: other
    pseudo-classes (`:visited`, `:target`, `:checked`, ...) and pseudo-elements besides the two below.
  - Pseudo-elements `::before` and `::after` (and the legacy `:before` / `:after`) with
    `content: normal | none | [<string> | counter() | counters() | attr() | open-quote | close-quote |
    no-open-quote | no-close-quote]+` (CSS Pseudo-Elements 4, CSS Generated Content 3).
    **Implemented** (partial). They parse only at the end of a complex selector (not inside
    `:not()`/`:is()`/`:where()`, not followed by a pseudo-class); other pseudo-elements make the
    rule invalid. Specificity: the pseudo-element counts like a type selector. A box is generated
    when `content` is not `normal` / `none` (an empty string counts) and `display` is not `none`; it inherits from
    its originating element and is the first (`::before`) or last (`::after`) child, inline,
    `inline-block` or block by its `display`. The DOM is untouched (box generation reads the
    pseudo styles from `StyledDocument::pseudo`). `url()`, `attr()` with a type or fallback,
    `image-set()` etc. make the declaration invalid; `content` has no effect on elements. Not
    generated for `<br>`. Caps: 64 KiB of text per pseudo-element (`MAX_CONTENT_BYTES`, longer
    strings are cut), 64 items per `content`, and 4 MiB of generated text per document (later
    pseudo-elements generate no box; computed items are charged 32 bytes each there). `::first-letter` (also `:first-letter`) wraps the first letter of a block container's first
    line in an inline box (leading and trailing punctuation included, preceding white space skipped,
    `::before` text counts, plain block children entered; not inline-blocks, tables, flex/grid, list
    items); the allowed properties are font, color, line-height, text-transform, letter/word-spacing,
    text-decoration, text-shadow, vertical-align, background, margin, padding, border and
    border-radius; no `float` drop caps, and punctuation of scripts beyond Latin, General Punctuation, CJK
    and fullwidth forms is not recognised.
    `::first-line` (also `:first-line`; CSS Pseudo 4 §2.1, CSS 2.1 §5.12.1) styles the first
    formatted line of a block container (`block`, `list-item`, `flow-root`, `inline-block`,
    `table-cell`, `table-caption`; not inline) and of its first in-flow plain block child,
    recursively (floats, empty and white-space-only children skipped; tables, flex/grid, list items
    and `flow-root` children end the search); not the text inside inline-blocks, tables, floats
    or out-of-flow boxes. **Partial:** the allowed properties are the font properties, `color`,
    `background-color`, `line-height`, `text-transform`, letter/word-spacing, `text-decoration*`
    and `text-shadow` (other background properties, `vertical-align` and everything else are
    ignored; custom properties are used by the rule's own `var()`s but not inherited by the
    line's elements). Elements on the line inherit from the first-line style, their own
    declarations win (a second cascade for the subtrees of blocks with rules); the nearest
    block with rules is used (it does not combine with the rules of outer blocks). Layout lays
    the first line out with the first-line styles (a bigger font moves the break), finds where it
    ends and lays the rest out with the normal ones; the first line's strut has the first-line
    `font-size` and `line-height`; the line is justified like any wrapped line; its
    `background-color` is one box behind the content of the line (font-ascent to descent of the
    first-line font). Approximations: `min-content` / `max-content` sizing ignores first-line
    styles; when the first line ends inside a word (`overflow-wrap`), `text-transform:
    capitalize` starts a new word at the cut; a marker with `::marker` rules and the text of
    flex/grid items keep their own style on the first line; `::first-letter` on the same block
    inherits from the first-line style (its relative sizes resolve against it).
    Caps: at most 1024 first-line styles per block with rules and 16 384 per document (later
    elements keep their normal style on the line; later blocks with rules get none); the search
    for the block of the first line visits at most 100 000 boxes and items.
    Not supported: `::selection` and `::placeholder`.
- Cascade: origins, `!important`, specificity, source order, `style` attribute. **Implemented**.
  Budgets: 65 536 selectors per stylesheet (extra rules are dropped with a diagnostic) and 131 072
  in total.
- Inheritance and computed values for: display, color, background-color, margin, padding,
  border, width, height, font-size, font-weight, font-style, font-family, line-height,
  text-align, white-space. **Implemented** (minimal scope).
  - Lengths are clamped to ±1e7 px; font-size is limited to 0..=10 000 px.
  - `display: grid | inline-grid` lay out as grid containers (Layout, "Grid"); `display: flow-root` is a block that establishes a block formatting context; `inline-block`, `inline-flex`, `inline-grid` and `inline-table` are atomic
    inlines (see Layout). `table`, `inline-table` and the
    `table-*` values (row groups, header / footer groups, row, column (group), cell, caption) are
    their own computed values (Layout, Tables); `border-spacing` (one or two non-negative lengths,
    inherited), `border-collapse: collapse | separate`, `caption-side: top | bottom` and
    `empty-cells: show | hide` (all inherited) and `table-layout: auto | fixed` (not inherited) are computed. `border-style: hidden` is its own
    value (no border, width 0; it wins conflicts in collapsed tables).
  - `flex-direction`, `flex-flow`, `flex-grow`, `flex-shrink`, `flex-basis`
    (`auto`, `content`, lengths, percentages), `flex`, `justify-content`, `align-items` and
    `align-self` are computed (see Layout, Flexbox), as are `flex-wrap` (also in `flex-flow`),
    `align-content`, `order`, `gap`, `row-gap` and `column-gap`.
  - `white-space` supports `normal`, `nowrap`, `pre`, `pre-wrap`, `pre-line` and `break-spaces`
    (CSS Text 3 §3, §4): `pre-wrap` preserves spaces, tabs (`tab-size`, see below) and line
    feeds but wraps after spaces, and preserved spaces at the end of a line hang (they do not
    cause a wrap, count in neither fitting, alignment nor min-content, and also hang before a
    forced break); `pre-line` collapses spaces and tabs like `normal`, removes the spaces around a
    line feed and breaks lines at line feeds; `break-spaces` is `pre-wrap` without hanging, with a
    wrap opportunity after every preserved space. Deviations: hanging before a forced break is
    unconditional (spec: conditional).
  - `tab-size` (CSS Text 3 §4.2; `<number>` or `<length>`, non-negative, inherited, initial 8)
    applies to every mode that preserves tabs (`pre`, `pre-wrap`, `break-spaces`). A tab stays a
    tab character in the text and is laid out as a piece of its own: a number is that many
    advances of U+0020 including `letter-spacing` and `word-spacing` (fractions allowed), a length is used as is, and
    `0` gives tabs no width; stops are measured from the content edge, the first line's
    `text-indent` counting, and a segment that wraps to a new line is shaped again from the new
    origin. Also used for inline-block intrinsic widths. Negative values, percentages and `auto`
    are invalid; computed values are clamped to 1e7. Limits: `overflow-wrap` emergency breaks measure a tab as the
    font's tab glyph, not its stop; with `text-align: center/right/justify` stops are still
    measured from the unaligned line start; a tab at the end of a `pre-wrap` line hangs.
  - `line-break` (`auto`, `loose`, `normal`, `strict`, `anywhere`), inherited (CSS Text 3 §5.3);
    other values are invalid. Partial: `anywhere` adds a soft wrap opportunity between every two
    grapheme clusters (UAX #29), also around punctuation and spaces, unlike `break-all`, and
    counts in min-content (the widest cluster, not the widest word); never under `nowrap`/`pre`.
    `auto`, `loose`, `normal` and `strict` are parsed and inherited but all break like `auto`
    (plain UAX #14, no per-strictness tailoring of small kana, iteration marks or punctuation).
  - `word-break` (`normal`, `break-all`, `keep-all`, `break-word`) and `overflow-wrap` /
    `word-wrap` (`normal`, `break-word`, `anywhere`), both inherited (CSS Text 3 §5.2, §5.5).
    `break-word` and `anywhere` break a word that does not fit a line of its own between shaped
    clusters (the word first moves to a fresh line); `anywhere` also makes the widest cluster, not
    the widest word, the min-content width of its text (`break-word` does not), so inline-blocks
    shrink-to-fit accordingly. `word-break: break-word` is `overflow-wrap: anywhere`. `break-all`
    treats letters and digits as ideographs in UAX #14 (so no break before closing punctuation or
    inside combining sequences, and Thai/other letters break between every letter); `keep-all`
    removes the breaks between two letters/digits, which this line breaker only has between
    ideographs, kana and Hangul. Deviations: chunks of a broken word are chosen from single-cluster
    widths (kerning ignored when deciding), edge widths of inline boxes inside the word are not
    counted when choosing breaks, and nothing breaks when `white-space`
    is `nowrap` or `pre`.
  - `hyphens: manual | none` (inherited; initial `manual`; `auto` is invalid, there are no
    hyphenation dictionaries) and soft hyphens (CSS Text 3 §5.4). U+00AD never stays in the
    text. Under `manual` it is a soft wrap opportunity (not for `nowrap`/`pre`, not next to white
    space or a hyphen character, not at the start or end of a paragraph): a line broken there ends
    in U+2010 (U+002D when the font has no glyph for it), shaped in the font of the preceding text
    and counted in the fit (so a word part only fits if its hyphen does); otherwise it is
    invisible and zero-width, also in max-content. Min-content includes the hyphen of a part that
    ends at a soft hyphen. Under `none` it is dropped. Deviations: no hyphen is added by
    `overflow-wrap` emergency breaks.
  - `text-align: justify` stretches U+0020 / U+00A0 separators of soft-wrapped lines (hanging spaces
    excluded); the last line and lines before a forced break use `text-align-last`. `start`/`end`
    resolve to left/right (ltr only). `match-parent` computes to the parent's computed value.
    `justify-all` is `justify` plus `text-align-last: justify` (the two longhands are set together,
    so a later `text-align-last` declaration wins). Not supported: `<string>` alignment (invalid),
    other word-separator characters, inter-character justification.
  - Border styles: see "Border styles" below (`groove`, `ridge`, `inset`, `outset` are drawn solid).
  - Font families map to three generics: serif, sans-serif, monospace. The named families before the
    first generic keyword are also kept (`ComputedStyle::font_family_names`, at most 16 of at most 128
    bytes) for system fonts, see Text.
- UA stylesheet from the HTML Rendering section. **Implemented** (minimal scope)
- Units: `vw`, `vh`, `vmin`, `vmax` against the viewport; styles are recomputed on `View::resize`.
  `ch` is the advance of "0" and `ex` the x-height of the bundled
  face that `font-family` and `font-weight` select (constants in `lode_css::font_unit_ratios`, checked against
  the real fonts by a test; the metrics of a synthesized bold serif or monospace are the regular face's); in `font-size`
  they use the parent's font, in media queries the initial font (16px sans-serif).
  **Implemented**.
- `calc()`, `min()`, `max()` and `clamp()` for lengths, percentages and numbers, in width, height,
  min/max sizes, margin, padding, border widths, font-size, line-height and border-radius.
  **Implemented**. Caps: nesting 16, 64 operands; division by zero is invalid. Not supported: adding
  two min/max results, nested bounded functions as arguments, and calc in non-length properties.
- Math functions part 2 (CSS Values 4 §10): `round()` (`nearest` default, `up`, `down`, `to-zero`; the
  step is optional only for numbers), `mod()`, `rem()`, `abs()`, `sign()` and the constants `e`, `pi`,
  `infinity`, `-infinity`, `NaN`, in every context that takes `calc()`. **Implemented** with limits:
  arguments must have the same type (number or length-percentage), otherwise the declaration is
  invalid. Number arguments and all-px arguments fold at parse time; with em/vw/... units they fold at
  computed-value time, and with a percentage the operation is evaluated at layout (`Calc::nl`).
  Arguments of a length `round()`/`mod()`/`rem()`/`abs()` must be plain sums (no nested
  `min()`/`round()`/...), only one such term fits in a sum, and it cannot be an argument of
  `min()`/`max()`/`clamp()` (all invalid). `sign()` of a length is accepted only for a single unit
  (e.g. `sign(-3em)`; `sign(10% - 3px)` is invalid). NaN becomes 0 and infinity the largest length where a
  value is used; `calc(1 / 0)` stays invalid. Not supported: trig, `pow()`, `sqrt()`, `hypot()`, `log()`,
  `exp()`.
- Custom properties and `var()`: **Implemented**. Cascade and inheritance, fallback, cycle detection
  (Tarjan; every property in a cycle is guaranteed-invalid), invalid at computed-value time,
  `initial`, `inherit`, `unset`, and `var()` inside calc and shorthands. `revert` and `revert-layer`
  act as `unset`. The security caps are listed in [SECURITY_MODEL.md](SECURITY_MODEL.md).
- `@property`: **Implemented** (Properties and Values API 1 §2 and §3, no script). `syntax` is `*` or
  `|`-separated `<length>`, `<number>`, `<percentage>`, `<length-percentage>`, `<color>`, `<integer>`,
  `<angle>` and `<custom-ident>` with `+` and `#`; any other syntax string, a missing `syntax` or
  `inherits`, a missing `initial-value` (unless `*`) and a non-absolute or `var()` initial value make
  the rule invalid. Unset properties take the initial value (found by `var()`), `inherits: false`
  resets children to it, declared values are computed (lengths in px, colours resolved) before they
  are inherited, and a value that does not match is invalid at computed-value time (`unset`). The
  last rule wins, also inside `@media` and `@supports`. Not supported: `CSS.registerProperty`,
  keyword and other syntax components, `calc()` in percentage, angle and integer values, and a
  `font-size` set with `var()` for the `em` of registered values on the same element. Caps: 256
  rules per stylesheet and per document, 256-byte syntax, 1024-token initial value
  ([SECURITY_MODEL.md](SECURITY_MODEL.md)).- `@media`: **Implemented**. Media types `all`, `screen` and `print`, with `only` and `not`.
  Features: width, height and aspect-ratio (plain, `min-`, `max-`), orientation,
  `prefers-color-scheme` (light), `prefers-reduced-motion` (no-preference), `hover`, `any-hover`,
  `pointer` and `any-pointer`; `color` (8), `color-index` (0) and `monochrome` (0) with `<integer>`
  values; `color-gamut` (srgb), `prefers-contrast` (no-preference), `forced-colors` (none),
  `inverted-colors` (none), `dynamic-range` and `video-dynamic-range` (standard); `resolution`
  (the view's scale factor; `dpi`, `dpcm`, `dppx`, `x` and `infinite`). These display features are
  false in `@container` conditions. Range syntax; `and`, `or` and `not` with three-valued evaluation;
  unknown features evaluate false. Nested `@media` is supported, and queries are re-evaluated on
  resize. `<link media>` and `@import` media lists gate the whole sheet the same way. Not
  supported: `scripting`, `update`, `display-mode`, `prefers-reduced-transparency` and other
  newer features (false), and `@media` inside style rules.
- `@supports`: **Implemented**. Declarations (`(prop: value)`, true only when the cascade's own
  parser accepts the property and value; custom properties and `var()` values count), `not`, `and`,
  `or`, parentheses and `selector()` (one complex selector accepted by the selector parser).
  Values the parser accepts but the engine does not implement are false (none at the moment; table in `properties.rs`, remove an entry when implementing it); `overflow: auto | scroll` stay true. Unknown functions and other `<general-enclosed>` blocks are false; mixing `and` and `or` without
  parentheses drops the rule. Evaluated once at parse time; nests with `@media`. Not supported:
  `font-tech()`, `font-format()` (false), `@import supports()`.
- `@layer`: **Implemented**. Named, anonymous (unique each time) and nested layers, dotted names,
  layer statements, in `@media` / `@supports` / other layers. Order per Cascade 5: unlayered beats
  layers, later layers beat earlier ones, a layer's own rules beat its sublayers, `!important`
  reverses it (earlier layers win, layered important beats unlayered important), `style`
  attributes beat layers. Order is by first appearance over all author `<style>` sheets; layer
  statements in a non-matching `@media` establish nothing. Not supported: `@import ... layer()` (the import is dropped),
  `revert-layer` (the declaration is invalid; for custom properties it acts as `unset`). Capped
  at 1024 layers (see `SECURITY_MODEL.md`).
- `@scope` (CSS Cascade 6 §2.5): **Implemented** (partial: no `&`). `@scope [(<scope-start>)] [to
  (<scope-end>)] { rules }` with selector lists in both preludes (no pseudo-elements), the
  prelude-less form (scoping root = parent element of the `<style>` element, or the document
  element for a sheet without an owner node), `:scope` (a pseudo-class `(0,1,0)`; outside
  `@scope` it matches the document element). Style rules inside match the root and its
  descendants minus the limit elements (and their subtrees; a root inside a limit starts a new
  scope); selectors without `:scope` get an implicit `:scope ` descendant combinator (specificity
  zero, so the root itself only matches through `:scope`), and a leading `>`, `+` or `~` is
  relative to the root. The scope-start selector adds nothing to the specificity. Scope
  proximity (generations to the nearest root the selector matches through) sorts after layers
  and specificity and before order of appearance; unscoped rules have infinite proximity. Nests
  in `@media`, `@supports`, `@layer`, `@container` and itself (an inner `@scope` is rooted at
  elements in the outer scope and its start is relative to the outer root). Not supported: `&`
  (the engine has no CSS Nesting at this point), sibling hops in proximity, CSSOM
  (`CSSScopeRule`). Caps: 64 `@scope` blocks per sheet (256 tracked per document), 8 nested
  levels, 8 roots remembered per scope and element, and a match/evaluation budget (see
  `SECURITY_MODEL.md`).
- CSS Nesting Module 1: **Implemented** (lode-css parser, no cascade changes: nested rules are
  flattened into ordinary rules in source order). Style rules nest inside style rules
  (`.a { & .b {} }`, the relative forms `.a { .b {} }` and `> .b`, `+ .b`, `~ .b`, `&` in any
  position and any number of times: `.b &`, `&.c`, `& + &`), with selector lists on both levels.
  `&` is `:is(<parent list>)` (specificity of the most specific parent selector; a single parent
  selector is inlined, which has the same meaning); a top-level `&` is `:root`. Parent selectors
  that end in a pseudo-element are not represented by `&` (it matches nothing for them);
  `&::before` itself works. Declarations after nested rules (CSSNestedDeclarations) form their
  own rule that applies like `& { ... }`, so they keep their place in the cascade relative to
  the nested rules (`p { &.b { width: 2px } width: 3px }` gives 2px, as in the spec). `@media`,
  `@supports`, `@container` and `@layer { }` blocks nest inside style rules (their declarations
  apply to the parent selector, and they nest further); other at-rules (`@font-face`,
  `@keyframes`, `@counter-style`, `@property`, `@layer` statements, unknown ones) are invalid
  there and dropped with a diagnostic. An invalid nested selector drops only that nested rule.
  Caps: 16 levels (shared with `@media`), `&` expansion limited to 512 compounds and 8 levels
  of `:is()` per selector and 262144 added compounds per sheet (see `SECURITY_MODEL.md`).
  Not supported: `@scope` and `@starting-style` inside style rules, the CSSOM
  (`CSSNestedDeclarations` objects).
- `@container` size queries and `container-type`, `container-name`, `container`: **Partial**
  (CSS Containment 3 §2, §3, §5). `container-type: normal | inline-size | size`,
  `container-name: none | <custom-ident>+` (at most 16 names) and the `container` shorthand
  (`<name>+ [/ <type>]`). `@container [<name>] <condition> { rules }` with the `@media` condition
  grammar: `width`, `height`, `inline-size`, `block-size`, `aspect-ratio` and `orientation`
  (plain, `min-` / `max-` and range syntax), `and`, `or`, `not`, nesting; `em` resolves against the
  container's font. A rule applies when its condition holds for the nearest ancestor container
  (the originating element for a pseudo-element; with a name, the nearest one with that name)
  against its content-box size; without such a container the rule does not match, even under
  `not`. An `inline-size` container answers only the inline axis (width = inline-size, the engine
  has only horizontal writing mode): block-axis, `aspect-ratio` and `orientation` features on it
  are unknown (false, also under `not`). `style()`, `scroll-state()`, viewport features and
  unknown features are unknown (false). Containment: `inline-size` and `size` make the box's
  intrinsic inline size (shrink-to-fit, `fit-content`, flex basis) that of an empty box; `size`
  also gives an `auto` height of 0 for block boxes (the contents overflow). Style and layout are
  separate passes, so `lodestone` lays out with all `@container` rules false, records the container
  sizes (`lode_layout::container_sizes`), re-runs the cascade with them
  (`compute_styles_with_containers`) and lays out again, until the sizes stop changing or
  `MAX_STYLE_LAYOUT_PASSES` (4) passes have run; the last pass wins as it is. A document without
  `@container` rules takes one pass. **Deviations:** layer order declared inside `@container`
  counts whether or not the query holds; `@counter-style` inside `@container` is dropped; size
  containment is not applied to table cells' own sizing algorithms or to margin
  collapsing through the container; `container-type: scroll-state` is not supported (invalid).
  **Container query length units** (CSS Containment 3 §6): `cqw`, `cqh`, `cqi`, `cqb`, `cqmin`
  and `cqmax` are valid wherever lengths are (also in `calc()`, `min()`, `max()`, `clamp()`,
  `font-size`, custom properties and `style` attributes). 1cqw / 1cqi is 1% of the content-box
  width of the nearest ancestor container with `container-type: inline-size | size`; 1cqh / 1cqb
  needs the nearest `size` container; `cqmin` / `cqmax` take the smaller / larger of the two.
  Each axis falls back to the viewport (`svw` / `svh`, which the engine does not distinguish from
  `vw` / `vh`) when no container is eligible for it or its size is not recorded (the first pass).
  An element never resolves the units against itself, a pseudo-element's nearest container may be
  its originating element. The container sizes are those of the previous pass, as for
  `@container`; a document that uses the units but has no `@container` rule is restyled when its
  first pass shows containers (`lode_css::needs_container_pass`: the sheets' source or a `style`
  attribute mentions `cq`; a false positive costs nothing without containers). Horizontal writing
  mode only, so `cqi` is `cqw` and `cqb` is `cqh`. Units in an `@container` condition resolve
  against the viewport, not the parent container. **Size containment in flex and grid:** flex
  items' flex basis and content-based minimum size, grid items' track contributions and the
  intrinsic inline size of a contained flex or grid container all come from the empty-box
  intrinsic size, and a `size` container's `auto` height is 0 for flex and grid boxes too (tests
  in `crates/lodestone/tests/container_units.rs`).
- `font` shorthand: **Implemented**. Style, variant (`normal` and `small-caps`; `small-caps` sets
  `font-variant-caps`), weight, stretch (ignored), size with optional `/line-height`, and family.
  It resets the unset subproperties (including `font-variant-caps`, `font-variant-ligatures`,
  `font-variant-numeric` and `font-feature-settings`). System font keywords are not supported.
- `font-feature-settings`, `font-variant-ligatures`, `font-variant-numeric`: **Implemented**
  (partial; inherited). `font-feature-settings: normal | <string> [<integer >= 0> | on | off]?`
  (comma list; the string is exactly 4 printable ASCII characters; more than 32 entries makes the
  declaration invalid), `font-variant-ligatures: normal | none | [common-ligatures |
  no-common-ligatures] || [discretionary-ligatures | no-discretionary-ligatures] ||
  [historical-ligatures | no-historical-ligatures] || [contextual | no-contextual]` and
  `font-variant-numeric: normal | [lining-nums | oldstyle-nums] || [proportional-nums |
  tabular-nums] || [diagonal-fractions | stacked-fractions] || ordinal || slashed-zero`. They
  become OpenType features of the whole run (`liga`+`clig`, `dlig`, `hlig`, `calt`, `lnum` /
  `onum`, `pnum` / `tnum`, `frac` / `afrc`, `ordn`, `zero`; `none` turns the first four groups
  off) passed to harfrust in that order with `font-feature-settings` last, so it wins for a tag;
  `ComputedStyle::font_features` builds the list. The features are part of the shaping cache key
  and are used for line shaping, intrinsic widths, tabs, hyphens and emergency breaks alike. A
  feature a face lacks is accepted and has no effect, as in browsers: of the bundled DejaVu
  faces, `liga`/`clig` (e.g. "fi", "fl", "ffi") and `dlig` ("st") change the glyphs, but they have
  no `tnum`, `onum`, `lnum`, `pnum`, `frac`, `afrc`, `ordn` or `zero` (their numerals are tabular
  already), so the numeric keywords only change text in a system or other face that has them.
  Not supported: `font-variant-position`, `-east-asian`, `-alternates`, `-emoji`, the
  `font-variant` shorthand's ligature and numeric values (it only sets `font-variant-caps`),
  `font-feature-settings` ranges, `font-variation-settings` and `@font-face` feature descriptors.
  Ligatures are not disabled for non-zero `letter-spacing` (see below).
- `font-variant-caps` and `font-variant`: **Partial** (inherited). `font-variant-caps: normal |
  small-caps | all-small-caps`, and the `font-variant` shorthand with exactly those values (it
  resets `font-variant-caps`; `none`, ligature, numeric and other sub-properties are invalid; use the
  longhands below for ligatures and numerals).
  Lodestone's text system has no OpenType `smcp` / `c2sc` support, so small capitals are always
  synthesized: after `text-transform` (so `lowercase` + `small-caps` makes everything small
  capitals), lowercase letters are uppercased and drawn at 0.7x the font size on the same
  baseline; `all-small-caps` also shrinks uppercase letters. Digits, punctuation, spaces and
  caseless letters keep the full size. The small and full size parts of a word are one text, so
  there is no break opportunity between them; widths (also min/max-content) use the small size.
  Not supported: `petite-caps`, `all-petite-caps`, `unicase`, `titling-caps` (invalid), real
  small-cap glyphs, and an outside `::marker` (inside markers
  and `::first-letter` take it).
- `text-transform`: **Implemented** (inherited). `none`, `uppercase`, `lowercase` and `capitalize`,
  applied after white-space processing and before shaping with Rust's full Unicode case mappings
  (the text may change length: `ß` becomes `SS`). `capitalize` uppercases the first letter or digit
  of each word (a word starts at the paragraph start, after white space or after an atomic inline,
  also across inline element boundaries; leading punctuation is skipped). Deviations: no titlecase
  mapping (`ǆ` becomes `Ǆ`), no final-sigma rule, no language-specific rules. `full-width` and
  `full-size-kana` are invalid.
- `letter-spacing`: **Implemented** (inherited). `normal` (0) or a length, also in `calc()`
  without percentages; computed as an absolute px length; negative values are allowed. The spacing
  is added after every cluster (including the last one of a run) in layout widths, intrinsic
  widths and the painted glyph advances. Deviation: ligatures are not disabled for non-zero spacing.
- `word-spacing`: **Implemented** (inherited). `normal` (0) or a length, also in `calc()` without
  percentages; computed as an absolute px length; negative values are allowed. Added after every
  word-separator cluster (U+0020, U+00A0, U+1361, U+10100, U+10101, U+1039F, U+1091F) in line
  breaking, intrinsic widths and painted glyph advances, also for preserved spaces in `pre`;
  collapsed-away spaces get none. `text-align: justify` adds on top. Percentages are invalid
  (not implemented).
- `text-indent`: **Implemented** (inherited). A length or percentage (of the block container's
  content width), also in `calc()`; negative values are allowed. It indents the first line of each
  block container's inline formatting context only (not lines after a forced break), and is
  included in the shrink-to-fit width of `inline-block`s (percentages count as 0 there).
  `hanging` and `each-line` are invalid.
- Not supported: `env()`, `attr()`, `url()` in other properties than `background-image` (`list-style-image`, `border-image-source`, `mask-image` and `content` are invalid or ignored), `@import ... layer()` / `supports()`.
- External stylesheets (phase 6 M3.6): **Implemented** (partial, see the deviations). `<link rel=stylesheet href>` (`rel`
  token matching is ASCII case-insensitive; `alternate`, `disabled` and a `type` other than empty or `text/css` are
  ignored) and `@import url(...)` / `@import "..."` (only before other rules, `@charset` allowed first, with a media
  list) load from `data:`, `file:` (when `EngineConfig::allow_file_urls`, only from a `file:` document) and, for
  `http(s)`, the view's `Fetcher` through the redirect driver. `lode_net::policy` (destination `Style`) and the
  embedder's `ResourcePolicy` (also per redirect hop) decide; a policy block queues `ViewEvent::ResourceBlocked`.
  Sheets apply in tree order with `<style>` elements, a sheet's imports in place before its own rules. `media` on a
  link or import gates the sheet like an `@media` block: the sheet is loaded either way and follows the viewport. At
  most 8 import levels and 256 sheets per page, 4 MiB per sheet, cycles skipped; `View::stylesheet_stats`.
  **Asynchronous loading: Implemented** (`LoadMode::Deferred`): `http(s)` sheets (also `@import`s of a late sheet and
  `<link>`s inserted or changed later) are fetched on the worker pool with a cancel token and generation, applied by
  `pump`, which restyles and relays out and queues `FrameInvalidated`; sheets stay in document order whatever the
  arrival order. The first paint of a page waits for the sheets pending at the build for at most 2 s from the start of
  the build (blank frame, no `FrameInvalidated`, `next_wakeup` = deadline), then paints with what arrived;
  `LoadFinished` waits for pending sheets and images; `stop()` and a new navigation cancel them. `LoadMode::Immediate`
  (default) keeps the deterministic inline fetch with the 2 s shared budget (a sheet past the budget then loads
  asynchronously); `ResourcePolicy` runs on a worker in `Deferred` mode and on the embedder thread in `Immediate`
  mode. **Deviations from the design:** the render block covers the first paint only and shows a blank page, not the
  previous page; no `load`/`error` events, no `rel=preload`; the design's "no `@import`" is lifted. Network sheets must be 2xx and, if they
  name a type, `text/css`. UTF-8 only (BOM removed, `@charset` and the HTTP charset ignored); `<base href>` is honoured
  (see the pointer entry: first `<base href>`, `data:` / `javascript:` / unparsable bases fall back to the document
  URL) for `<link href>`, the `@import` of `<style>` elements (now loaded, resolved against the base) and `<img src>`;
  `url()` resolves against the URL of the sheet it is written in (an imported sheet: its own URL; `<style>`: the
  document base) because the sheet parser makes it absolute (`parse_stylesheet_with_base`); a `url()` produced by
  `var()` substitution is not resolved that way; a redirected sheet resolves against its requested URL; no
  `@import layer()` / `supports()`; no `<link>` `integrity` / `crossorigin` / `blocking`; no alternate style sets.
- Further selectors and properties: **Planned**

### Text

- Bundled DejaVu faces (Sans, Sans Bold, Serif, Sans Mono): **Implemented**. Font selection uses
  these faces only, unless the embedder turns system fonts on (below).
- System fonts: **Implemented, opt-in** (`EngineConfig::system_fonts`, default false;
  `lode-shell --system-fonts`; `FontContext::with_system_fonts`). Discovery is `fontique` (fontconfig
  loaded with `dlopen` on Linux, so no build-time library; DirectWrite, Core Text elsewhere). A named
  `font-family` (the entries before the first generic keyword, tried in order) is matched
  case-insensitively against the system collection by weight and style; width is always normal (there is
  no `font-stretch`). Generic families keep their bundled faces, and so does a list with no installed
  name. Faces load lazily and get new `FontId`s from 4 on. Fallback order: requested face, system faces
  matched by name, the bundled faces, system faces loaded earlier as script fallbacks, then a new lookup
  through the platform's fallback list for a rough script of the character (regular weight, upright).
  Caps: 64 system faces, 32 MiB per file, unparsable files skipped (`docs/SECURITY_MODEL.md`). Not done:
  `font-stretch`, variable-font axes, synthetic bold for system faces, `font-family` names
  in `font` for system UI keywords, locale-aware fallback. Output with system fonts on depends on the
  machine; tests, reftests and demos use the bundled fonts only.
- `@font-face` (phase 6 / long-term plan C, part 1): **Implemented** (partial). `lode-css` parses the rule
  (`font_face.rs`; also inside `@media`, `@supports` and `@layer`, dropped in `@container`) with `font-family`,
  `src` (`url()` with `format()` and `tech()`, `local()`), `font-weight` and `font-style` ranges, `font-stretch`
  (parsed, not matched), `unicode-range` (a tokenizer special case inside that declaration) and `font-display`
  (parsed); an invalid descriptor is dropped, an invalid rule dropped, entries that do not parse skipped.
  `lodestone` (`fonts.rs`, next to `images.rs`) loads a face only when some computed `font-family` names its
  family (also after a restyle or a resize that makes a `@media` rule apply): `data:` and `file:` synchronously
  before the first layout, `http(s)` on the worker pool with destination `Font` (mixed content blocked, the
  resource policy asked per hop, `ResourceBlocked` events with destination `Font`); the `src` list is tried in
  order, an entry that is blocked, unreadable, too big or not a font moves on. TrueType, OpenType and WOFF 1.0
  (zlib, rebuilt into an `sfnt` by `lode_text::WebFont`); a font skrifa rejects, without a usable character
  map or metrics, or a bad container is a failed load. `lode-text` keeps the faces per page
  (`FontContext::fork`, `add_web_face`), tries them before system and bundled faces for a `font-family` list
  that names the family, matches style then weight per CSS Fonts 4 §5.2 (later rule wins ties) and picks the
  face per character from the `unicode-range` (sibling faces of the family, then the usual fallback).
  `font-display` is always `swap`: no invisible text; on arrival the page is laid out again, the shaped-text
  cache dropped and a frame invalidated, and `LoadFinished` waits for pending fonts. Not done: WOFF2 (the
  `format(woff2)` entry is skipped so a TrueType fallback in the same `src` is used), font collections,
  `local()` sources, variable axes, `font-stretch` matching, metric overrides (`size-adjust`,
  `ascent-override`), `font-feature-settings` / `font-variation-settings` descriptors, synthetic bold or
  oblique for web families, `@font-face` in `@container`, `FontFace` API, `font-display` timing. Caps: 256
  rules per sheet and per page, 16 `src` entries, 256 `unicode-range` ranges, 256 faces per page, 16 MiB per
  font and 64 MiB of font data per page, 64 MiB decoded WOFF (`docs/SECURITY_MODEL.md`).
- Shaping (harfrust), metrics and outlines (skrifa): **Implemented** (minimal scope)
- Line-break opportunities (UAX #14, unicode-linebreak): **Implemented** (minimal scope). Kerning
  is lost across break points.
- `font-style: italic | oblique [<angle>]`: **Implemented** as a synthetic oblique: the glyph outlines
  are sheared about the baseline at paint time (14deg for `italic` and bare `oblique`, the given angle
  for `oblique <angle>` outside +-90deg is invalid, and clamped to +-30deg for synthesis); advances,
  shaping and layout are those of the upright text, decorations stay unskewed. There is no real italic
  face (no italic glyph shapes).
- Font fallback (CSS Fonts 4 §5, bundled faces; with system fonts on, see the order above): when the requested face has no glyph for a
  character, `FontContext::shape` takes it from the first face with one in a fixed order:
  requested face, then sans, sans bold, serif, monospace. The unit is the grapheme cluster, so a
  base with its combining marks, a variation selector or a ZWJ sequence stays on one face (all of
  its non-invisible characters must be covered, else the first face that has the base character);
  white space, controls and invisible format characters stay on the preceding cluster's face. A
  character no bundled face has stays the `.notdef` tofu of the requested face. Consecutive
  clusters on a face are shaped together as a sub-run (each `ShapedGlyph` carries its `font`, and
  `cluster` stays a byte offset into the whole text), so line breaking, justification and
  letter/word-spacing work across boundaries unchanged. Kerning and ligatures do not cross a face
  boundary (each sub-run is shaped alone). Cost: pure ASCII text and text the requested face
  covers are one shaping call with no splitting (coverage is a per-face range table built on first
  non-ASCII use); at most `MAX_FALLBACK_RUNS` (64) sub-runs per shaped text, the rest of it then
  uses the requested face (tofu for what it lacks). Line height and baseline still follow the
  requested face. DejaVu Sans Mono and Serif lack some of what Sans has (for example Coptic),
  which now appears in Sans instead of tofu. Serif and monospace have no bold face: a bold
  request gets a synthetic bold (see `font-synthesis`); system fonts are opt-in (above).
- Bidirectional text (UAX #9, CSS Writing Modes 3 §2): **Implemented** (partial). `direction: ltr |
  rtl` (inherited) and `unicode-bidi: normal | embed | isolate | bidi-override | isolate-override |
  plaintext` (not inherited) are parsed (other values are invalid). The HTML `dir` attribute maps
  to `direction` and `unicode-bidi: isolate` in the UA sheet (`ltr`, `rtl`, case-insensitive);
  `dir=auto` and `<bdi>` resolve the direction from the first strong character of their text
  (`lode-css` `bidi.rs`; skips `script`, `style`, `textarea`, `bdi` and elements with their own
  `dir`; none: ltr); `<bdo>` is `isolate-override`. Layout runs the algorithm per paragraph (text
  between forced breaks) with the `unicode-bidi` crate: the paragraph level comes from the block's
  `direction` (`unicode-bidi: plaintext` on the block: P2 / P3), inline elements with embed,
  isolate, override and plaintext become LRE/RLE, LRI/RLI, LRO/RLO and FSI with their closers
  (an override on a block wraps its content), atomic inlines are U+FFFC. Lines break in logical
  order; each line's runs are then reordered (L2, with L1 for trailing white space); RTL runs
  are shaped right to left (mirrored brackets, Arabic joining, L4) and cut at level changes. The
  start and end edges of inline boxes (padding, border, margin, background) follow the visual
  sides; an inline box split visually by reordering is painted as one rectangle over its extent.
  `text-align` `start` / `end` / `match-parent` and `text-align-last` resolve against `direction`
  at layout time (initial value `start`; `left` / `right` stay physical); an overflowing RTL line
  is aligned to its right edge; `text-indent` and an outside list marker are on the inline-start
  side (the UA sheet pads `ul` / `ol` with `padding-inline-start`, so every list whose computed
  `direction` is `rtl` gets the padding on the right). `direction: rtl` also applies to
  flex, grid and table layout (horizontal writing mode only): a flex `row` runs right to left
  (`row-reverse` left to right; `justify-content` `flex-start` / `start` pack at the right, auto
  margins and `gap` mirror; a column's cross-start, so `align-items` `flex-start` / `start`, and
  the order of its wrapped lines, is the right side), grid column line 1 is the rightmost (explicit
  placement, areas, `justify-content` / `justify-items` / `justify-self` `start` / `end` and the
  start margin mirror) and the first column of a table is the rightmost (`colspan`, collapsed
  borders, column backgrounds and `visibility: collapse` follow); `text-overflow: ellipsis` on an
  RTL block truncates at the left end. Caps: embedding depth 125, 4096
  inserted formatting characters per paragraph, 4096 runs per reordered line (see
  `SECURITY_MODEL.md`). Not supported: vertical
  writing modes and `text-orientation`, `justify-content: left | right` (invalid), the static
  position of an out-of-flow child of an RTL flex or grid container (still the left start of the
  content box), justification across
  reordered runs is per run as on LTR lines, the
  `::first-line` / `::first-letter` boxes are not bidi-aware beyond what falls out of the text,
  a forced line break inside an element with `unicode-bidi` restarts the embedding after it, a
  list marker's number is shaped left to right, and `match-parent` on a `dir=auto` element sees
  the direction it had before the first-strong resolution.
- Synthesized bold for the serif and mono families: **Implemented**. `FontContext::select_with`
  returns `SYNTHETIC_BOLD_SERIF` / `SYNTHETIC_BOLD_MONO` (face ids 4 and 5 that share the regular
  face's metrics, coverage and fallback) for `font-weight >= 600` when `font-synthesis-weight` is
  `auto`; sans has a real bold face and never synthesizes. The outline grows by half of
  `synthetic_bold_extra(size)` (Skia's fake bold: `size/24` up to 9px text, `size/32` from 36px) on
  every side (FreeType-style bisector offset of every point, limited miter; holes shrink), shifted
  right by that half, and every non-zero advance grows by the full amount, so layout and paint agree.
  Glyphs taken from another face by fallback are not emboldened. `ex` / `ch` and the font metrics
  are those of the regular face. Not done: emboldening glyphs from fallback faces, an optical
  correction for very small sizes.
- `font-synthesis` (CSS Fonts 4 §6.9): **Implemented** (partial; inherited). `none | [ weight || style
  || small-caps ]` and the longhands `font-synthesis-weight`, `-style` and `-small-caps` (`auto |
  none`) switch the synthetic bold, the synthetic oblique (`font-style: italic | oblique` then
  draws upright) and the synthesized small capitals (the text then stays as it is). Invalid values
  (`auto` in the shorthand, repeats, `none` with other keywords) are dropped. Not supported:
  `font-synthesis-position` (invalid).

### Layout

- Box generation with anonymous blocks: **Implemented** (minimal scope). Block-in-inline hoists
  the block. Boxes deeper than 256 levels are dropped.
- CSS 2.1 block layout with margin collapsing: **Implemented** (minimal scope)
- Block formatting contexts (CSS 2.1 §8.3.1, CSS Display 3 §2.7): **Implemented** for margin
  collapsing. `display: flow-root`, `overflow` other than `visible`/`clip` on either axis,
  `inline-block`, flex items and containers, table cells and out-of-flow boxes (and
  the root) do not collapse margins with their in-flow children and are never collapsed
  through. Floats themselves establish one (`float` other than `none` in
  `establishes_bfc` in `lode-layout`'s `block.rs`, and `Flow::Float`). A BFC box in flow
  avoids the floats beside it (see Floats below) and is as tall as the floats it establishes
  (§10.6.7) unless its height is definite or size-contained; `contain` does not exist yet.
  `transform` and `filter` do not establish one (they make a stacking
  context and a containing block), so margins collapse through them as in browsers.
- Inline text, greedy line breaking, whitespace processing, `text-align`: **Implemented**
  (minimal scope).
- Inline element boxes (CSS 2.1 §8, §10.8; `box-decoration-break: slice`): **Implemented**. An
  inline element with a background, border, horizontal padding or horizontal margin is bracketed by
  `Open` / `Close` markers in the inline items. Its start and end edges (padding + border + margin)
  take width in the line, count when fitting and in min-/max-content widths, and never separate
  from their text at a line break; when the element is split over lines the start edge exists on
  the first fragment only and the end edge on the last. Each line gets one fragment per element
  that paints a background or border (`LineBox::inline_boxes`), covering the element's own font
  ascent above to descent below the baseline plus vertical padding and border, painted outer
  first, before the element's text (background, then solid borders with per-side colours; the
  inline's `opacity` fades both like its text). Vertical padding, border and margin never change the
  line height. Deviations: `border-radius` is ignored on inline fragments (rectangular), border
  styles other than `solid` are not drawn, an element's own font and `line-height` do not enlarge
  the line when it has no text, a block inside an inline element ends the element's box (it is not
  re-opened after the block). See
  `vertical-align` below.
  Tabs in `pre` advance to multiples of 8 characters.
- Min and max sizes (`min-width`, `max-width`, `min-height`, `max-height`; CSS 2.1 §10.4, §10.7)
  and `box-sizing: content-box | border-box`, for block boxes: **Implemented**.
- List markers for `display: list-item`: **Implemented**. `list-style-type` none, any counter
  style (see "CSS Counter Styles 3" below: every predefined style of §6 and `@counter-style`
  rules) or a string; the `list-style` shorthand; `ol start`, `li value`, `ol reversed`. `list-style-position: outside` draws
  the marker left of the content box; `inside` makes it the first inline of the first line (in the
  first line of the first plain block descendant; before a table, flex container, scroll container
  or atomic box it gets an anonymous line of its own), with bullets as the glyphs U+2022 / U+25E6 /
  U+25AA instead of shapes. `list-style-image` is not supported. The markers are the value of the
  implicit `list-item` counter (next item), so `counter-reset: list-item`, `counter-increment:
  list-item`, `counter()` / `counters()` on `list-item` and `ol start` / `reversed` / `li value`
  interact as in CSS Lists 3; the one non-unified part is that a `display: list-item` generated
  by `::before` / `::after` increments the counter but has no marker.
  `::marker` (CSS Pseudo 4 §4.4, CSS Lists 3 §3.1): **Implemented** (partial). `li::marker` /
  `::marker` (double colon only, last in the selector) match the marker of a `display: list-item`
  element (any element, not just `li`); only `color`, `font-*` and the `font` shorthand,
  `white-space`, `text-transform`, `letter-spacing`, `word-spacing`, `content` and custom properties apply (all
  others are ignored (`text-shadow` is only inherited from the item; `direction` and
  `unicode-bidi` do not apply to the marker itself), inherited from the list item. `content`: `normal` keeps the
  `list-style-type` marker, `none` removes the marker, strings, `counter()`, `counters()`,
  `attr()` and quotes replace its text as is (no added `". "`), also with `list-style-type: none`;
  evaluated at the item, before its children. Works for `outside` and `inside`. Limits: an outside
  marker is one unwrapped run in the marker's font and colour (`white-space`, `text-transform`
  and `letter-spacing` only take effect for `inside` markers); bullets scale with the marker's
  `font-size`; `::marker` has no pseudo-classes and no box properties.
- CSS counters and quotes (CSS Lists 3 §4, CSS Content 3 §2): **Implemented** (partial).
  `counter-reset`, `counter-increment` and `counter-set` (`none | [<name> <integer>?]+`, at most
  64 entries, integers saturate at the `i32` range, applied in that order), `counter()` /
  `counters()` in `content` with any counter style (see "CSS Counter Styles 3" below; `none`
  gives nothing, an unknown name is decimal), `attr(<name>)` (string form: the
  originating element's attribute, empty when missing), `open-quote`, `close-quote`,
  `no-open-quote`, `no-close-quote` and `quotes: auto | none | [<string> <string>]+` (inherited;
  `auto` is the English “ ” ‘ ’, the language is not consulted; deeper levels reuse the last
  pair; `close-quote` at depth 0 generates nothing). `<q>` generates quotes through the
  user-agent sheet. Counters are computed in box generation, not in the cascade: they depend on
  the tree order of elements that generate boxes (`display: none` subtrees, and the
  pseudo-elements of `display: none` elements, neither reset nor increment), which the cascade
  does not know, and generation is already the single document-order walk. A counter lives in
  its parent's child list (the element, later siblings, their descendants, and the parent's
  `::before` / `::after`); a reset by a sibling replaces it, a reset in a descendant nests. Not
  supported: `reversed()`, `attr()` with a type or fallback, `symbols()` as a counter style, and counters on elements deeper than the 256-level box
  generation limit (they generate nothing). Caps: 64 counter entries per property, 64 `content`
  items, 64 KiB per generated string, 65 536 counters in scope at once, `counters()` joins at
  most 256 nested counters (one per frame), 4 MiB of computed generated text per document
  (later computed items generate nothing).
- CSS Counter Styles 3 (`@counter-style`, predefined styles): **Implemented** (partial).
  `lode-css` `counter_style.rs`. The algorithms of §3.1 (`cyclic`, `fixed [<integer>]`,
  `symbolic`, `alphabetic`, `numeric`, `additive`, `extends <name>`) with `negative`, `prefix`,
  `suffix` (default `". "`), `range` (`auto` per system, lists, `infinite`), `pad`, `fallback`
  (default `decimal`; a value outside the range or one the algorithm cannot represent uses it,
  and fallback loops end in decimal) and `speak-as` (parsed, ignored). Symbols are strings and
  identifiers; a `url()` symbol makes the descriptor invalid, so do invalid rules (a system
  without the symbols it needs, `extends` with `symbols`, additive weights not strictly
  descending). Cascade: later rules with the same name win (UA sheet first, then author sheets in
  order; `@media` is evaluated, `@layer` order is ignored); `decimal`, `disc`, `square`,
  `circle`, `disclosure-open`, `disclosure-closed`, `none` and CSS-wide keywords cannot be
  defined; `extends` cycles, an unknown target and chains deeper than 16 extend `decimal`.
  Predefined styles of §6 are a Rust table of the same rules (`builtin_rules`): decimal,
  decimal-leading-zero, the positional digit sets (arabic-indic, persian, bengali, devanagari,
  gujarati, gurmukhi, kannada, malayalam, oriya, tamil, telugu, thai, lao, tibetan, myanmar,
  khmer / cambodian, mongolian, cjk-decimal), lower- / upper-alpha and -latin, lower-greek,
  lower- / upper-roman, armenian / upper-armenian / lower-armenian, georgian, hebrew, hiragana,
  hiragana-iroha, katakana, katakana-iroha, cjk-earthly-branch, cjk-heavenly-stem, and the
  bullets disc, circle, square, disclosure-open, disclosure-closed. Used by `list-style-type`
  (and the shorthand, with strings), `counter()` / `counters()` and `::marker`; a marker is
  `prefix` + representation + `suffix` of the named style (suffix `" "` for the bullets, `、` for
  the Japanese and CJK branch/stem styles). An unknown name is `decimal`. Not supported: the
  complex styles of §7 (`japanese-informal`, `japanese-formal`, `simp-chinese-*`,
  `trad-chinese-*`, `korean-*`, `ethiopic-numeric`) and additional styles such as
  `lower-hexadecimal` (all unknown names, so decimal), `symbols()`, image symbols, speech.
  Deviations: pad counts `char`s and not the negative sign (`-03`); `lower-latin` /
  `upper-latin` are the same value as `lower-alpha` / `upper-alpha`, so an author rule named
  `lower-latin` is not used. Caps: 256 rules per stylesheet and 1024 per document, 256 symbols
  per rule, 64 bytes per symbol, 16 ranges, pad at most 64, `extends` / `fallback` chains of 16,
  512 symbols in an additive or symbolic representation (a larger value uses the fallback).
- `display: inline-block`: **Implemented**. Atomic inline with shrink-to-fit width from intrinsic
  min-content and max-content sizes (memoized, linear). Aligned with `vertical-align` (below); its baseline is that of its last line box, or its bottom margin edge when it has none or `overflow` is not `visible`. The content
  shares the counters in scope (CSS counters scope like any other box). An `inline-grid` is atomic like it.

- Flexbox (CSS Flexbox 1 §9): **Partial**. `display: flex | inline-flex`;
  `flex-direction` (all four values), `flex-grow`, `flex-shrink`, `flex-basis` and the `flex`
  shorthand; `justify-content` (`flex-start`, `flex-end`, `center`, `space-between`,
  `space-around`, `space-evenly`, `start`, `end`); `align-items` / `align-self` (`stretch`,
  `flex-start`, `flex-end`, `center`, `baseline`, `start`, `end`); auto margins; `min-*` /
  `max-*` clamping with the freeze loop; the automatic minimum size of items (`min-width: auto`);
  anonymous items for text; items are blockified; `flex-wrap` with multi-line containers (lines
  collected per §9.3, cross sizes per line, `align-content` including `stretch`, `wrap-reverse`),
  `order` (stable sort; layout, paint and hit-test order follow it) and `row-gap` / `column-gap`
  / `gap` (percentages against the content box; a row gap against an indefinite height counts 0).
  Limits: an auto-height column wraps only at its `max-height`; a stretched item of a wrapping
  column is measured at its fit-content width first, then laid out again at the line's width (the
  same re-layout cap); `align-content: space-*` with negative free space start-aligns the lines;
  `align-content: baseline | left | right` are invalid; a generated `::before` / `::after` that is
  plain text takes only the pseudo-element's `order` (not its other flex properties); baseline alignment in rows only (a column falls back
  to `flex-start`); an item's min-/max-content contribution ignores flex factors; a stretched or
  grown item is laid out a second time at its final size, at most 1024 such re-layouts per layout
  pass (then only the box's content height is set, so descendants with percentage heights do not
  see it); `space-around` / `space-evenly` act as `center` and `space-between` as `flex-start`
  when the free space is negative (`justify-content: stretch` / `normal` act as `flex-start`); `justify-content: left | right` and
  `align-items: self-start | self-end | last baseline` are invalid.
  `position: absolute | fixed` children of a flex container are not items (§4.1): they use the
  absolute machinery with the start of the container's content box as static position;
  `::before` / `::after` generate items (generated text an anonymous one); `vertical-align` has
  no effect on items. A flex item with a `z-index` other than `auto` creates a stacking context
  even when it is `position: static` (§4.3; see the `z-index` entry below).
- `ComputedStyle` is boxed in the layout tree, so recursion frames stay small. **Implemented**.
- Intrinsic sizing memoizes each box's content measure for the layout pass (`content_intrinsic`,
  by box address), so nested flex containers and inline-blocks are measured once per layout
  instead of once per nesting level; flex re-layouts are also bounded by the work they cost
  (`MAX_FLEX_RELAYOUT_WORK`). **Implemented** (`lode-fuzz all --iterations 20000` stays under
  0.7 s per pipeline input on seeds 2, 4 and 51).
- `vertical-align` (CSS 2.1 §10.8.1): **Implemented** for inline elements and `inline-block`:
  `baseline`, `sub`, `super`, `text-top`, `text-bottom`, `middle`, `top`, `bottom`, `<length>` and
  `<percentage>` (of the element's own `line-height`); not inherited; nested elements are relative
  to their parent inline box. The line box grows to fit the aligned boxes, then to the tallest
  `top` / `bottom` box. Deviations: `sub` / `super` are fixed offsets of 0.2em / 0.34em of the
  parent's font size (no font subscript metrics), `middle` uses the x-height of the parent's font (its `ex`),
  `text-top` / `text-bottom` use the font ascent / descent (the margin box for an inline-block),
  extra height from a `top` / `bottom` box is added below the baseline. In table cells
  `vertical-align` aligns the cell's content (see Tables, part 2).
- Floats (`float: left | right`, CSS 2.1 §9.5) and `clear` (CSS 2.1 §9.5.2): **Supported**.
  `float: left | right | none` (not inherited; `inline-start`/`inline-end` invalid) blockifies
  `display` per §9.7 and computes to `none` on absolute/fixed boxes. A float is generated in its
  parent's flow order like a block, with its §10.3.5 width (shrink-to-fit when `auto`, auto
  margins 0), placed at the flow position (the top of the next line box) against the left or right
  content edge and below the floats laid out before it that it does not fit beside. Its margins do
  not collapse, it takes no flow space, it does not advance the parent's height and it adds nothing
  to the parent's intrinsic widths; at most 128 floats are laid out per block formatting context
  (`MAX_FLOATS`), further ones stay in flow. A float is a block formatting context root, paints
  in tree order with the in-flow content and is not a containing block. `clear: none | left | right |
  both` (not inherited; `inline-start`/`inline-end` invalid) moves a block-level box or a float so
  that its top border edge is below the bottom margin edge of the floats it clears, computed from
  its hypothetical position (where it would be with `clear: none`, after its top margin collapsed
  with the preceding margins); the clearance is above the top margin edge, so the collapsed margins
  stay below it and the top border edge ends at the float's bottom, and the parent's height includes
  the clearance.
  Part 1b: the floats of a block formatting context are shared (absolute coordinates, `BlockLayout::floats`)
  by the in-flow blocks nested in it that do not establish one (a box that does, such as
  `overflow` other than `visible`, `flow-root`, an inline-block, flex item, table cell, absolutely
  positioned box or float, gets an empty set and its floats stay inside it), so a float reaches the
  blocks after it at any depth and `clear` sees an ancestor's floats. A line starts after the
  left floats and ends before the right floats whose margin box intersects its vertical extent
  (its top edge plus the height of its strut, the height it has before its content is known: a
  line that turns out taller keeps that range, so a float that starts below the estimate does not
  shorten it); `text-indent`, `text-align` (also `start`/`end` in `rtl` blocks), justification
  and bidi reordering work within the shortened range. A line whose first unbreakable piece (word
  or atomic inline) does not fit beside the floats moves down to the next float bottom and tries
  again, until it fits or no float is beside it (at most one step per float). A float that follows
  text in the same paragraph is placed beside the last line of that text when it fits next to the
  text on it (the text is laid out again around it, at most 256 times per layout pass), otherwise
  below it at the flow position. An in-flow block that establishes a block formatting context
  (and a flex, grid or table container) is narrowed to the space beside the floats at its top edge
  (its margin box does not overlap them), or moved below them to the next float bottom where
  its definite width (plus margins) fits; an `auto` width fills the space beside the floats and
  does not go beside a float that leaves none. Deviations: only the floats at the top edge
  (not ones starting lower in the box) are avoided by such a box, and percentage margins resolve
  against the narrowed width; text after a float in the same paragraph starts a new line (box
  generation splits the paragraph into anonymous blocks around the float); only
  block-level block boxes float (a floated flex container, grid or table is laid out in flow).
  A box that establishes a block formatting context is as tall as the floats laid out in its own
  flow (CSS 2.1 §10.6.7): an auto content height grows to the bottom margin edge of the lowest
  one, unless it has a definite height or size containment (the floats then overflow it), and
  `min-height` / `max-height` clamp the grown height (§10.7).
- Not supported: `float` drop caps.
- `position: relative` with `top`/`left`/`right`/`bottom` (lengths, percentages, calc; `left` wins over
  `right` and `top` over `bottom`): **Implemented**. The box and its descendants are offset after
  layout without affecting siblings. Deviations: only block-level boxes are offset (a relatively
  positioned inline element or `inline-block` is not offset itself; it moves with a relatively
  positioned block ancestor).
- `position: sticky`: **Implemented**. In flow like `relative` (a containing block and always a
  stacking context); `lode_layout::apply_sticky` moves it for a scroll offset inside the sticky
  view rectangle (viewport, or an `overflow: hidden | scroll | auto` ancestor's padding box (the
  container's content is scrolled first, see "Scroll containers"), inset by `top`/`right`/`bottom`/`left`; `auto` is no constraint, `top`/`left` win
  when over-constrained) without leaving the parent's content box (margin box). Deviations: block-level
  boxes only (an inline element or `inline-block` is not moved); `View` rebuilds the display list
  and hit map from a copy of the layout tree on every scroll change of a page with sticky boxes
  (cost linear in the page); `direction` is always `ltr`.
- `position: absolute` and `fixed`: **Implemented** (part 1). Out-of-flow boxes (display blockified)
  leave normal flow and are laid out against the padding box of the nearest positioned ancestor
  (or the initial containing block, the viewport at the canvas origin) with the CSS 2.1 §10.3.7
  and §10.6.4 equations: every auto combination of `top`/`right`/`bottom`/`left`, size and margins,
  shrink-to-fit width, `min-*`/`max-*`, percentages of the containing block. Deviations: the static
  position is the block position after the preceding in-flow siblings (below the lines for inline
  content), not the inline position; `fixed` is absolute against the initial containing block and
  scrolls with the page (the display list is scroll-independent); an `inline-block` is treated as
  a containing block for its out-of-flow descendants; a positioned inline element is not a
  containing block (only block-level boxes are); the box is appended to its containing block's
  children, so it paints in its containing block's stacking order (z-index applies) and is clipped by that
  box's `overflow` and its ancestors' (§11.1.1); out-of-flow boxes do not extend the scrollable
  document height; at most 10 000 per document.
- `z-index` and stacking contexts: **Implemented** (partial). `z-index: auto | <integer>` (not
  inherited; integers beyond the `i32` range clamp to it; fractions are invalid). Paint order per CSS 2.1
  Appendix E inside each stacking context: own background and border, negative layers (lowest
  first), in-flow content, then positioned boxes and `opacity < 1` boxes at layer 0 / `auto` in
  tree order, then positive layers (ascending); equal layers keep tree order. A positioned box with
  an integer `z-index`, every `position: fixed` or `sticky` box (CSS Positioned Layout 3) and any box
  with `opacity < 1` start a context (an opacity box that is not
  positioned counts as layer 0; its `z-index` is ignored, like on any non-positioned box). A
  relative or absolute box with `z-index: auto` paints in the layer 0 step with its own layered descendants
  joining the enclosing context. Keyed off `position != static`, so out-of-flow positioning slots in.
  Grid (`lode_layout::grid`, parts 1 and 2): `display: grid | inline-grid`, `grid-template-columns/rows`
  (lengths, percentages, `fr`, `auto`, `min-content`, `max-content`, `minmax()`, `repeat(<integer>, ...)`,
  `repeat(auto-fill | auto-fit, <fixed sizes>)` with `auto-fit` collapsing empty repetitions, line names in `[...]`),
  `grid-template-areas`, `grid-column` / `grid-row` / `grid-area` (line numbers, negative lines, `span`, area
  names, `<area>-start` / `-end`, `name`, `name N`, `span name`), auto-placement with `grid-auto-flow: row | column`
  and `dense`, `grid-auto-rows/columns`, `gap`, `justify-content` / `align-content` (`start`, `end`, `center`,
  `space-between | around | evenly`; `normal` / `stretch` stretch `auto` tracks), `justify-items/self` and
  `align-items/self`, `order`. Track sizing
  follows CSS Grid 1 §11 (spanning items by span, flexible tracks, fr expansion, stretch of `auto`
  tracks); percentage tracks of an indefinite size behave as `auto`. Simplifications are listed in the
  module doc (`align-items: baseline` shares first baselines per start row, `last baseline` and `justify-*: baseline` are invalid, overflow alignment is unsafe, no `fit-content()`, no `grid` /
  `grid-template` shorthands, subgrid or masonry; auto repeats need fixed sizes and count once without a definite size;
  `span <name>` without a definite other side counts plain tracks). Caps: 1000 template tracks and line names,
  1000 area rows / columns / names, line numbers clamped to ±10 000, 10 000 tracks per axis, 4 000 000 work units,
  see SECURITY_MODEL.md.
  Multi-column layout, part 1 (`lode_layout::multicol`, CSS Multicol 1): **partial**. `column-count` (integer >= 1, clamped
  to 1000), `column-width` (positive length), `columns`, `column-gap` (shared with flex / grid; `normal` is 1em here),
  `column-rule-width / -style / -color` and `column-rule` (painted by the border painter between two columns that both have
  content, centred in the gap) and `column-fill: balance | auto`. A block container with a `column-count` or `column-width`
  other than `auto` is a multicol container and establishes a block formatting context. The used count and width follow the
  §3.4 pseudo-algorithm. There is no fragmentation engine: the content is laid out once as one column of the used width, then
  cut between sibling blocks and between line boxes (never inside a line; tables, flex / grid containers, boxes with
  `overflow` other than `visible`, transformed / filtered boxes, floats, out-of-flow boxes and inner multicol containers are
  monolithic and move whole, and may overflow and be clipped at the column's bottom) and each slice is translated into its
  column, which clips it vertically. `balance` (and `auto` with an auto height) bisects for the smallest column height that
  fits `column-count` columns; with a `height` (or `max-height`) the columns are at most that tall: `auto` fills
  sequentially, `balance` balances within it, and what does not fit goes into overflow columns to the inline end (1000
  columns in all; the rest stays in the last one and is clipped). A box cut across a break is sliced like
  `box-decoration-break: slice`: the cut edge loses its border, padding, margin and rounded corners; the margin at a break
  and the last margin of the content are truncated; a list marker stays with the first fragment. Hit testing follows the
  painted slices. `column-span: none | all` (not inherited): a block-level in-flow direct child of a multicol container with `all` is a spanner that splits the content: the children before it are laid out in columns and balanced on their own, the spanner takes the full content width, and the children after it form a new, separately balanced column set below it (at most 64 spanners per container, further ones act as `none`; a fixed `height` does not apply to the segments). Limitation: a `column-span: all` element nested inside a block child (or a float, or out of flow) is NOT promoted (browsers do promote it): it stays in its column. Not supported: `break-before / after / inside`, `orphans` / `widows` (unknown properties,
  dropped), fragmentation inside an inner multicol container, a table, a flex or grid container (they are not cut), a
  box-shadow or outline per fragment (they use the fragment's box), and the static position of an absolutely positioned child
  with auto offsets (computed against the single column). Percentage `height`s inside a container with an auto height
  resolve as `auto`; an `inline-block` / float / flex item multicol container with an auto width is sized from the single-column
  content widths times `column-count` (approximate). `min-height` does not widen the columns.
  `overflow` clips of ancestors apply to the layered descendants. A flex or grid item (a child of a `flex`, `inline-flex`, `grid` or
  `inline-grid` container, in order-modified document order) with an integer `z-index` starts a stacking context even with
  `position: static` (Flexbox §4.3, Grid §9.5); `z-index: auto` items paint in flow like inline-blocks, and
  `position: absolute | fixed` children are not items. Hit testing follows the same display list. Not supported: stacking contexts from `will-change` etc. (not implemented; `transform` and `filter` do start one),
  floats' paint step.
- Tables (CSS 2.1 §17): **Partial**. `display: table | inline-table | table-row-group |
  table-header-group | table-footer-group | table-row | table-column-group | table-column |
  table-cell | table-caption`; the UA style sheet styles `table`, `caption`, `thead`, `tbody`,
  `tfoot`, `tr`, `td`, `th` (bold, centred), `col` and `colgroup`, and gives rows and row groups
  `vertical-align: middle` that cells inherit (as in the HTML rendering section). Anonymous table
  objects follow §17.2.1 (all three stages: orphan cells and rows get anonymous rows, row groups
  and tables; table-internal boxes under a non-table get an anonymous table; whitespace between
  table parts generates nothing). Widths use the automatic table layout algorithm of §17.5.2.2:
  column minimum / maximum from the cells, table width from `width` (never below the minimum) or
  shrink-to-fit, extra width shared among the auto columns (the fixed ones when there are none)
  in proportion to their maximum widths, in-between widths in proportion to `max - min`. Cells
  are block formatting context roots, rows are as tall as their tallest cell (a cell, row or
  table `height` is a minimum; extra table height is shared among the rows), `border-spacing`
  separates the cells and surrounds the grid, and the first `thead` / `tfoot` come first / last.
  Integration: stacking and `z-index`, `overflow` clips, `position: relative | absolute` on
  tables, rows and cells, `::before` / `::after` (a generated cell or caption is a table part,
  other generated tables / rows / groups are blocks), hit testing, and intrinsic sizing (tables
  in `inline-block`, `inline-table`, flex items and shrink-to-fit abspos boxes).
  - Part 2 (**Implemented**, with the limits below). `colspan` (1..=1000) and `rowspan`
    (0..=65 534; 0 spans to the end of the row group, a `rowspan` never leaves its group; invalid
    values are 1) on `td` / `th` place the cells in the slot grid of the HTML table processing
    model (cells skip slots held by `rowspan` cells; overlapping cells are all laid out). A
    spanning cell's minimum and maximum width are spread over the columns it spans (after the
    single-column cells, narrow spans first): the missing width goes to the spanned columns in
    proportion to their maximum widths (equally when those are 0), to the auto columns only unless
    all are fixed; the `border-spacing` between spanned columns counts as part of the cell. A
    cell taller than the rows it spans (and the spacing between them) adds the difference to
    those rows in proportion to their heights (equally when 0), fewest rows first. A cell that
    spans rows is a child of the last row it spans, so that it paints over the rows above.
  - `border-collapse: collapse` (inherited; §17.6.2): `border-spacing` is ignored, the table has
    no padding of its own, and every grid line segment gets one border by §17.6.2.1: `hidden`
    removes it, then the widest wins, then style (`double`, `solid`, `dashed`, `dotted`,
    `ridge`, `outset`, `groove`, `inset`), then the origin (cell, row, row group, column, column
    group, table), then
    the cell to the left / above. Borders of rows, row groups, columns, column groups and the table take part (at the
    table's edges / their own edges; a column's or column group's border counts at the grid lines
    along its own edges, once for a `span`, and only where a cell is next to the line). A cell gets the half of each line inside it (the later cell
    `ceil(w / 2)`, the earlier one `floor(w / 2)`, so whole-pixel widths stay whole pixels; at the
    table's outer edges the part outside spills into the margin without taking space) and its own
    border is not painted: the table paints each run of equal segments along a grid line as one
    box (so dashed, dotted and double lines are drawn by the normal border code), horizontal
    lines over vertical ones, line ends reaching over the crossing line's half width. Limits:
    the table's `width` with
    `box-sizing: content-box` does not add the outer halves of the border; corners take the
    horizontal line's colour; the border box of the table is the grid (the half-borders are
    inside the cells), so a table `border` does not add space around it.
  - `caption-side: top | bottom` (inherited): bottom captions are laid out below the grid, inside
    the table box (the table wrapper box is not modelled), after the extra table `height`.
  - `vertical-align` in cells: `top`, `middle`, `bottom` and `baseline`; every other value acts as
    `baseline`. Baseline cells of a row share a baseline (§17.5.3: the row is as tall as the
    largest height above plus the largest below the shared baseline; a cell without a line box
    uses the bottom of its content); a baseline-aligned cell that spans rows is aligned to the
    top, and a cell's content moves within the cell box (which is stretched over its rows).
  - `empty-cells: hide` (inherited): in the separated model an empty cell (no boxes, text,
    atomic inlines or marker; collapsed white space is empty, `&nbsp;` is not) paints no
    background, background image, border or shadow; it has no effect with `border-collapse:
    collapse`.
  - Caps: see SECURITY_MODEL.md (1000 columns, 65 534 rows, 262 144 slots; a table counts
    towards `MAX_DEPTH`).
  - Tables, part 3 (CSS 2.1 §17.5.1, §17.5.2.1): **Implemented**.
    - `table-layout: auto | fixed` (not inherited; other values are invalid). Fixed applies only
      when the table's `width` is not `auto`: the column widths come from the `<col>` widths
      (px or %), then the cells of the first row (`width` + padding + border, shared equally over
      the columns a cell spans; percentages too); later rows and cell contents are never
      measured. The columns without a width share the rest equally; when all have one the extra
      width is spread over them in proportion; the table is at least as wide as the columns'
      sum. Content wider than its column overflows. Intrinsic widths of a fixed table are that
      sum (or its px `width`); captions do not count.
    - Percentage column widths in automatic layout: a `width: N%` on a cell that spans one
      column, or on its `<col>` / `<colgroup>`, makes the column `max(N% of the column space,
      its minimum)` (the column space is the table's width minus the spacing); the other columns
      share the rest. Percentages over 100% in total are cut in column order; with only
      percentage columns they are scaled to fill the table. The table's maximum content width is
      raised so that each percentage column has its percentage of its maximum width (so
      shrink-to-fit tables are wide enough). Simplifications: a percentage on a cell that spans
      columns, and `calc()` mixing px and % in a column or cell `width`, act as `auto`;
      percentages are of the column space, not the table's border box.
    - `<col>` / `<colgroup>` (`display: table-column(-group)`): a `col`'s `width` (px or %) sets
      its column (a px width is the column's maximum, never below its minimum); `span` is 1..1000
      (invalid or 0 is 1); a `colgroup` with `col` children is made of them (its own `span` is
      ignored), one without stands for `span` columns and its `width` applies to them (it does
      not apply to the `col`s of a group). Columns beyond the cells' make empty columns when the
      table has rows. Columns outside a table, and in rows, generate nothing.
    - Backgrounds paint in the CSS 2.1 §17.5.1 order: table, column groups, columns, row groups,
      rows, cells. A column's or column group's background is painted over the cells of its
      column(s) (not over spacing or slots without a cell; a cell that spans rows also covers the
      spacing between its rows); row and row group backgrounds fill their boxes, so unlike column
      backgrounds they also cover the `border-spacing` and empty slots inside the row.
    - Borders and padding of rows and row groups do not apply in the separated model (no space,
      nothing painted: §17.6.1, §17.5); in the collapsing model the borders of rows, row groups,
      columns and column groups take part in the conflict resolution (cell > row > row group >
      column > column group > table).
    - Caps: see SECURITY_MODEL.md (`<col span>` counts towards the 1000 columns; column and
      column group backgrounds are at most 10 000 boxes per table).
    - `min-width` / `max-width` on cells, `<col>` and `<colgroup>` (px lengths): in the automatic
      algorithm a minimum raises the minimum and maximum width of the column, a maximum caps the
      maximum width but never below the minimum (the minimum wins); in `table-layout: fixed` they
      clamp the widths taken from the `<col>`s and the first row. Percentages and intrinsic
      keywords there act as `auto` (`width: <percentage>` works as before). Extra table width can
      still stretch an auto column past its `max-width`; the `min-width` of an `auto`-width
      first-row cell is ignored in the fixed algorithm.
    - Not supported: the percentage-of-table-border-box nuances above, a row group without rows
      generates no box, and the table wrapper box (one box carries the table's border and
      padding and also contains the captions; anonymous tables inherit `border-spacing` and
      `border-collapse` from their parent).
- Replaced elements: `<img>` is **Implemented** (phase 6, M3.7, `http(s)` images asynchronous); other
  replaced elements (`video`, `canvas`, `iframe`, `svg`) are **Planned**.
  - An `<img>` generates one replaced box without children or `::before` / `::after`, whatever its
    `display`: atomic inline by default (baseline on the bottom margin edge, laid out by the
    atomic-inline path of the inline formatting context), a block with `display: block` (auto
    margins centre it), also a float, a flex or grid item or an out-of-flow box.
  - Size: CSS 2.2 §10.3.2 / §10.6.2 with the natural size of the decoded image in CSS px, the
    ratio from `aspect-ratio` or the image, `min-*` / `max-*` (the §10.4 table keeps the
    proportions when `width` and `height` are both `auto`) and `box-sizing`. The `width` and
    `height` attributes are presentational hints (author level, specificity 0, below every author
    rule; numbers and percentages, no `border`, `align`, `hspace` or `vspace`).
  - A broken image (no `src`, blocked, not loadable, undecodable) paints nothing and has no
    natural size: it keeps a specified `width` / `height` and is otherwise 0 x 0. `alt` text is not
    rendered; there is no broken-image icon.
  - `object-fit` (`fill`, `contain`, `cover`, `none`, `scale-down`) and `object-position` (the
    `background-position` syntax: keywords, percentages, lengths, edge offsets) place the image
    in the content box, which clips it (also with `border-radius`). `image-rendering: auto |
    smooth | high-quality | pixelated | crisp-edges` (inherited; `crisp-edges` is drawn like
    `pixelated`, nearest neighbour).
  - Images added or changed by a DOM mutation (`View::mutate`): the rendering update resolves and
    loads a newly inserted or changed `<img src>` with the same policy, the same page-wide caps
    and the per-page URL map (a known URL is reused), drops the entry of a removed node or of an
    `<img>` whose `src` was removed, and relayouts. Removing images frees no budget (no eviction).
    Node ids are not reused inside a document, and the sync compares with the live document, so
    a stale entry cannot reach another node.
  - Every `<img src>` loads, also under `display: none` and with `loading="lazy"` (loading is
    synchronous, there is nothing to defer to).
  - Not supported: `srcset`, `sizes`, `<picture>`, `usemap`, EXIF-independent
    `image-orientation` (the EXIF orientation is always applied), the size keywords (`min-content`
    ...) on an image.

### Paint

- Display list: solid rectangles, borders, text runs, images. **Implemented** (minimal scope). `<img>` content paints as `DisplayItem::Image` (bilinear; shown below half size it is first reduced by a 2x2 box filter per level, once per draw, no cache; `image-rendering: pixelated` is nearest neighbour; placed by `object-fit` / `object-position`; clipped like other content, faded by opacity layers, rounded by `border-radius`); other images are gradients only. Text is rendered without
  hinting and with grayscale anti-aliasing.
- Border styles: `dashed`, `dotted` and `double` are painted on straight edges
  (CSS Backgrounds 3 §4.2 geometry: dots of diameter = width spaced evenly with whole dots at both
  ends; dashes 3x the width with equal gaps, stretched so a side starts and ends with a dash;
  double = two lines of a third of the width, solid below 3px). Sides with different styles or
  colours are cut on the corner diagonal. On rounded corners (`border-radius` > 0) the pattern
  follows the curve: dashed and dotted are strokes along the border's centre line (the border box
  inset by half of each border width, radii reduced likewise; dots are round caps), with the
  count stretched to a whole number round the closed path; double is two nested rings (thirds of
  the width, filled even-odd). When all four sides agree the pattern runs unbroken round the
  corners; when sides differ in colour, style or width each side's pattern is cut to its own
  mitre trapezoid (the diagonal from the outer to the inner corner), so patterns of different
  sides meet on that diagonal and may be out of phase there. **Deviations:** `groove`, `ridge`,
  `inset` and `outset` are parsed but painted solid (no shading), also on rounded corners; at
  most 10 000 dashes or dots per side (per border when rounded), beyond that it is solid; a
  double border under 3px is solid.
- `outline` (`outline-width`, `outline-style` incl. `auto` as solid, `outline-color` defaulting to
  `currentcolor`, `outline-offset` incl. negative, and the shorthand): **Implemented**. The ring is
  painted outside the border box, inflated by the offset, and never affects layout. Paint order:
  after the box's own background, border, content and descendants (and outside its `overflow`
  clip, inside its opacity layer), so it covers them. It follows `border-radius` (CSS UI 4): the
  curve is the border edge grown by the offset, a rounded corner's radii become `radius + offset +
  width` (clamped at 0 for a negative offset, a square corner stays square) and `solid`, `dashed`,
  `dotted` and `double` run along it (the rounded border painter). An inline (non-atomic) element
  gets one ring per line fragment, painted after the content of its line, with the element's
  `border-radius` resolved against the fragment (inline backgrounds and borders stay unrounded);
  at most `MAX_INLINE_OUTLINES` (4096) such rings per display list. **Deviations:** `hidden` and
  `invert` are invalid; it follows the same style painting rules as borders (so `groove` etc.
  are solid) and is not clipped by ancestors beyond their own `overflow` clips; a ring is not
  merged across the fragments of a block inside an inline.
- Colour functions beyond `rgb()`/`hsl()` (CSS Color 4/5): **Implemented** (partial). `hwb()`, `lab()`,
  `lch()`, `oklab()`, `oklch()` in the modern space-separated syntax (`none`, percentages with the
  spec's reference ranges, hue units deg/rad/grad/turn, `/ alpha`) and `color-mix(in <space>, ...)`
  for srgb, srgb-linear, lab, lch, oklab, oklch, hsl and hwb (percentage normalisation, alpha
  premultiplication, `shorter|longer|increasing|decreasing hue`, nesting up to 8 levels). They go
  through the shared colour parser, so they work in every colour property, gradient stops and
  shadows. Lab/LCH use D50 with Bradford adaptation, OKLab goes through LMS (CSS Color 4 sample code).
  **Deviations:** an out-of-gamut colour is simply clipped per channel to [0, 1] (the spec's CSS gamut
  mapping is not implemented); colours are stored as 8-bit sRGB after parsing; in `color-mix()` a
  `none` component carries over only when the operand is already in the mixing space (otherwise it
  reads as 0). **Not supported (invalid):** `currentcolor` inside `color-mix()` (the colour value
  cannot defer it), the `color()` function, relative colour syntax (`from`), the legacy comma syntax
  for the new functions, `color-mix()` in other spaces (xyz, display-p3, ...), `calc()` inside them.
- `box-shadow` (`none | <shadow>#`: offsets, optional blur and spread, `inset`, colour defaulting to
  `currentcolor`, several layers, `calc()` and all supported units): **Implemented**. Outer shadows
  paint below the background (last layer first) and are clipped to outside the border box; inset
  shadows paint above the background and below the border, clipped to the padding box. The shape
  follows `border-radius` (spread grows or shrinks curved corners). Blur is three box blurs per
  axis approximating a Gaussian of standard deviation `blur / 2`. **Limits:** blur radius capped at
  100 px, at most 16 layers (extra ones dropped), a shadow needing more than 2^26 mask pixels is
  not painted; negative blur, percentages and unitless numbers are invalid. **Deviations:** the
  box blur is an approximation (results differ slightly from a true Gaussian); the shadow of an
  inline (non-atomic) element is not painted.
- `text-shadow` (`none | [<color>? && <length>{2,3}]#`, inherited, colour defaulting to
  `currentcolor`, `calc()` and all supported units): **Implemented**. Each layer paints the glyphs
  and the decoration lines (underline, overline, line-through) of the fragment, moved by the offset
  and blurred like `box-shadow` (three box blurs approximating a Gaussian of standard deviation
  `blur / 2`), below the text and its underlines and overlines, the first layer on top; the
  ellipsis of `text-overflow` has its own shadow from the block's `text-shadow`. Culling, layer and
  transform bounds include the offset and the blur reach. **Limits:** blur radius capped at 100 px,
  at most 16 layers (extra ones dropped), a layer needing more than 2^26 mask pixels is not
  painted; negative blur, spread, `inset`, percentages and unitless numbers are invalid.
  **Deviations:** the box blur is an approximation; `text-shadow` is a first-line property too
  (see `::first-line`).
- `text-decoration-line` underline, overline and line-through, `text-decoration-color`, and the
  `text-decoration` shorthand: **Implemented**. Decorations propagate per CSS Text Decoration 3, at
  most 8 decorations; metrics come from the font. `text-decoration-style` (`solid`, `double`,
  `dotted`, `dashed`, `wavy`) and `text-decoration-thickness` (`auto`, `from-font` (the same as
  `auto`), non-negative lengths, percentages of 1em, `calc()`; at most 1000 px) are
  **Implemented**, also in the shorthand (there thickness is a single length or percentage token, no
  `calc()`). Limits: dots are squares, the wave is a stepped triangle wave, a `double` line
  always extends downward (also for `overline`), at most 512 rectangles per dotted, dashed or
  wavy line (longer lines get longer dots and steps), and the `text-shadow` of a decorated text
  shadows non-solid lines as solid bars. Invalid values drop the declaration. The UA sheet underlines `a[href]`, `u` and `ins`, and strikes through `s`, `strike` and
  `del`.
- `text-underline-offset` (`auto`, lengths, percentages of 1em, `calc()`, negative allowed) and
  `text-underline-position` (`auto`, `under`): **Implemented**, both inherited. The decorating
  element's values are used for its underline, also on descendants. A given offset is measured
  from the baseline (from the font's descent with `under`); `auto` is the font's underline
  position. Limits: `from-font`, `left` and `right` are not supported (the declaration is
  invalid); only underlines move; they also apply in `::first-letter` rules.
- `text-emphasis-style`, `text-emphasis-color`, `text-emphasis-position` and the `text-emphasis`
  shorthand: **Implemented (horizontal text)**, all inherited. Styles: `none`, `[filled | open] ||
  [dot | circle | double-circle | triangle | sesame]` (a missing shape is `circle`, a missing fill
  `filled`) and a `<string>` (its first grapheme cluster, at most 8 characters). A mark is the
  style's character (U+2022/25E6 dot, U+25CF/25CB circle, U+25C9/25CE double circle, U+25B2/25B3
  triangle, U+FE45/FE46 sesame) shaped at half the font size with the text's family (font
  fallback applies), centred over (`over`) or under (`under`) each cluster whose first character
  is not a separator (Z*), control (Cc) or punctuation (P*; a table for ASCII, Latin-1, General
  Punctuation, CJK and fullwidth forms). The line box ascent (descent) grows to the text's
  ascent (descent) plus the mark's height unless the leading already has room, so marks do not
  overlap other lines. At most 4096 marks per text fragment. Limits: `left` / `right` are parsed
  but vertical text does not exist, so they change nothing; marks are not covered by
  `text-shadow`; a ligature gets one mark; the sesame marks are not in the bundled faces, so
  nothing is drawn for them (no missing-glyph box) while the line still makes room; the other
  nine shapes and strings render with the bundled faces; not applied in `::first-line` rules.
- `opacity`: **Implemented**. Group compositing with offscreen layers. At most 32 nested layers;
  deeper layers are flattened by multiplying alpha. Layer budget 2^27 pixels. Documented deviation:
  opacity on inline elements is applied per text fragment.
- `transform` and `transform-origin` (2D): **Implemented** (not inherited). `matrix()`, `translate()`,
  `translateX/Y()`, `scale()`, `scaleX/Y()`, `rotate()`, `skew()`, `skewX/Y()`; angles in deg, rad, grad
  and turn; percentages in `translate` are of the border box; at most 32 functions per value. The 3D
  functions, `perspective()` and the individual `translate`/`rotate`/`scale` properties are invalid.
  `transform-origin` takes one to three values (keywords, lengths, percentages; the z length is parsed
  and ignored) relative to the border box. Applies to block-level boxes and `inline-block`; non-replaced
  inline boxes ignore it. Painted by compositing an offscreen surface of the box and its descendants
  through the matrix (bilinear, exact when pixel-aligned), so layout, hit areas and scrollable overflow
  are unaffected. A transformed box is a stacking context (like `opacity < 1`; at layer 0 unless it is
  positioned, then its `z-index`): the whole context, negative and positive z layers included, paints
  inside one transform group. It is also the containing block of `absolute` and `fixed` descendants. A non-invertible, non-finite or absurd matrix (also `skewX(90deg)`) paints nothing for the
  box. **Deviations:** upscaling resamples the 1x surface (blurry rather than re-rasterized); a surface
  over 2^25 pixels paints nothing; groups nest at most 32 deep together with opacity layers.
- `filter` (Filter Effects 1): **Implemented** (not inherited). `none | <filter-function>+` with
  `blur()`, `brightness()`, `contrast()`, `grayscale()`, `hue-rotate()`, `invert()`, `opacity()`,
  `saturate()`, `sepia()` and `drop-shadow()`; at most 32 functions per value (more is invalid). Numbers
  and percentages must not be negative (`grayscale`, `sepia`, `invert`, `opacity` clamp to 1), a missing
  argument takes the spec default, `blur()` takes a non-negative length (the standard deviation),
  `drop-shadow()` is `<color>? <length>{2,3}` (no spread; `currentcolor` by default). The `url()` form
  (SVG filters) is invalid. The colour functions use the Filter Effects §12 matrices in sRGB on
  unpremultiplied colour; blur is three box passes (as for `box-shadow`). A filtered box is a
  stacking context and the containing block of `absolute` and `fixed` descendants, and the whole context
  paints into one offscreen group (opacity outside, then the transform, then the filter innermost, so the
  filter runs in the box's own coordinates). The group's bounds grow by the blur and drop-shadow reach, so
  culling, the display index and clips see the blur; clips outside the group apply to the filtered result
  (content outside a clip can still blur into it). Hit testing is unaffected. **Limits:** blur and
  drop-shadow deviation capped at 100 px, drop-shadow offsets at 10 000 px, only the first 8 `blur()` /
  `drop-shadow()` functions of a chain are applied, a surface over 2^24 pixels paints nothing, groups nest
  at most 32 deep with the other offscreen groups; `calc()` is not accepted for percentages or angles.
- `clip-path` (CSS Masking 1 §5, CSS Shapes 1 §3): **Implemented** for basic shapes (not inherited).
  `none | [<basic-shape> || <geometry-box>]` with `inset(<lp>{1,4} [round <border-radius>]?)`,
  `circle([<radius>]? [at <position>]?)`, `ellipse([<radius>{2}]? [at <position>]?)` and
  `polygon([nonzero|evenodd,]? <lp> <lp>#)`; a radius is a length-percentage, `closest-side` or
  `farthest-side`; the geometry box (`border-box` by default, `padding-box`, `content-box`, `margin-box`)
  may come before or after the shape and alone clips to that box. `url()`, `path()`, `rect()`, `xywh()` and
  the SVG boxes `fill-box`, `stroke-box`, `view-box` make the declaration invalid; so does a polygon with
  more than 1024 points. Percentages resolve against the reference box (the circle radius against
  `sqrt(w^2 + h^2) / sqrt(2)`). A clipped box is a stacking context (not a containing block) and paints
  into one offscreen group, inside its transform group and outside its filter group, cut by an
  anti-aliased mask of the shape; descendants are clipped with it. Hit testing treats the shape as a clip.
  `@supports` is true for the supported forms. **Deviations:** a group that does not fit the layer limits
  (32 nested surfaces, 2^27 live pixels) paints nothing rather than showing unclipped content; `inset()`
  whose opposite offsets exceed the box is the empty shape (hides the box); a lone `<geometry-box>` follows
  `border-radius` only for `border-box`; `<position>` takes 1 or 2 values (no edge offsets);
  non-atomic inline elements ignore `clip-path`; coordinates and radii are capped at 1e7 px.
- Image masks (CSS Masking 1 §6): **Implemented** with gradient sources. `mask-image: none | <gradient>#`,
  `mask-mode: alpha | luminance | match-source` (`match-source` is alpha for gradients; luminance uses the
  `feColorMatrix` luminance-to-alpha coefficients times the alpha, in sRGB), `mask-repeat`, `mask-position`,
  `mask-size`, `mask-origin` (`border-box`, `padding-box`, `content-box`), `mask-clip` (the same boxes and
  `no-clip`), `mask-composite: add | subtract | intersect | exclude` and the `mask` shorthand, with up to 16
  layers parsed and placed like background layers (positions, sizes, `repeat`/`space`/`round`). The layers
  compose bottom-up; the last layer's operator is ignored; a `none` layer is transparent black and an
  all-`none` list is no mask. A masked box is a stacking context (not a containing block) painted into one
  offscreen group inside its transform group and outside its clip-path and filter groups; descendants are
  masked with it. The mask does not affect hit testing (§6.1). Not inherited. **Not supported:** `url()`
  sources (images and SVG `<mask>` references: the declaration is invalid; Lodestone loads no images),
  `fill-box`, `stroke-box`, `view-box` and `margin-box`, `mask-type`, `mask-border-*`, and the
  `-webkit-mask-*` aliases. **Limits:** a group over 2^24 pixels, or past 2^28 mask pixel passes per
  frame, paints nothing; at most 4096 tiles of a layer's image paint (then only the first tile); the
  layer limits of the other groups apply (32 nested surfaces, 2^27 live pixels). Non-atomic inline
  elements ignore masks like `clip-path`.
- `mix-blend-mode` and `isolation` (Compositing and Blending 1): **Implemented** (neither inherited).
  `mix-blend-mode: normal | multiply | screen | overlay | darken | lighten | color-dodge | color-burn |
  hard-light | soft-light | difference | exclusion | hue | saturation | color | luminosity`, each mapped to
  the tiny-skia blend mode of the same name; `plus-lighter` is invalid. `isolation: auto | isolate`. A box
  with a blend mode other than `normal`, or with `isolation: isolate`, is a stacking context (but, unlike
  `filter` and `transform`, not a containing block for `absolute` / `fixed` boxes) and paints into one
  offscreen group, outermost of its opacity layer, transform and filter groups. The group is composited
  onto the surface below (the backdrop: the nearest enclosing group, or the page) with the blend mode, and
  because it has its own surface it isolates its descendants' blending. Opacity < 1, transform and filter
  groups isolate too; `isolate` on a box that already has one adds no extra surface. **Deviations:** a group
  that does not fit the layer limits (32 nested surfaces, 2^27 live pixels) is painted straight into the
  surface below with normal blending, so its content still shows but neither blends nor isolates; blending
  is done on premultiplied colour by tiny-skia; the page background is the backdrop of top-level groups
  (no separate canvas group). Hit testing is unaffected.
- `aspect-ratio` (CSS Box Sizing 4 §7): **Implemented for block and `inline-block` boxes** (not inherited).
  `auto`, `<ratio>` (`16 / 9`, `1.5`) and `auto && <ratio>` in either order; negative, zero (except the
  degenerate `0 / 0`, which is `auto`), non-numeric and `calc()` parts are invalid, and the computed ratio is
  clamped to 1e-6..1e6. `@supports (aspect-ratio: 1)` is true. With `height: auto` the height is
  `width / ratio` (the width being definite, stretched or shrink-to-fit), clamped by `min-` / `max-height`;
  an `inline-block` with `width: auto` and a definite (or definite percentage) height gets
  `height * ratio`, clamped by `min-` / `max-width`, and that width also feeds shrink-to-fit
  contributions; a block-level box keeps its stretched width. `box-sizing` selects the box the ratio applies
  to. When the height came from the ratio, `min-height: auto` is the automatic minimum size: the box grows
  to fit taller content unless `overflow-y` is not `visible`, and never beyond `max-height`.
  **Simplifications:** the transferred min/max constraints of §7.2 are implied (the width is already
  clamped, so the derived height respects `min-` / `max-width`; a clamped height does not re-derive the
  width), there is no content-based minimum width, and `auto && <ratio>` behaves as `<ratio>` because no
  replaced element has a natural ratio yet. Flex and grid items, tables, cells and out-of-flow boxes
  ignore the property.
- `width` / `min-width` / `max-width` keywords `min-content`, `max-content`, `fit-content` and
  `fit-content(<length-percentage>)` (CSS Box Sizing 3 §2.1, Box Sizing 4): **Implemented for block and
  `inline-block` boxes**, and for flex items. `min-content` / `max-content` are the box's content-box
  min- / max-content widths (`crate::intrinsic`, memoized in `content_intrinsic`; padding and border come on
  top whatever `box-sizing` says); `fit-content` is `min(max-content, max(min-content, available))` with the
  space left by margins, padding and border; `fit-content(L)` clamps `L` (a `<length-percentage>`, resolved
  against the containing block and as a border-box length under `box-sizing: border-box`) the same way.
  On `min-width` they are floors, on `max-width` caps. A keyword replaces the shrink-to-fit width of an
  `inline-block`. `auto`, negative lengths, `fit-content(auto)`, `fit-content()` and the prefixed
  `-webkit-` / `-moz-` forms are invalid. On `height` they compute to `auto` (Box Sizing 3 §5.1), on
  `min-height` to `auto` and on `max-height` to `none`: they parse and have no effect. In an intrinsic
  contribution (an ancestor's shrink-to-fit) `fit-content` and `fit-content(%)` act as `auto`, as the
  available space is unknown. **Not supported:** grid items, table boxes and cells, and absolutely
  positioned boxes treat the keywords as `auto` / `0` / `none`; flex items honour them on `width`,
  `min-width` and `max-width` (row main size, column cross size) but not on `flex-basis`.
- `visibility: visible | hidden | collapse`: **Implemented** (flex items: not supported). Inherited;
  `collapse` computes to `collapse`, paints like `hidden` and, on table rows, row groups, columns
  and column groups, removes the track (CSS 2.1 §17.5.5): it is sized like the others, then takes
  no height / width and no `border-spacing`, so the table shrinks; its cells are not shown (even
  `visibility: visible` ones), cells that span into it start at their first track and are clipped
  to the tracks that remain; a collapsed row group / column group collapses all its rows / columns.
  Deviations: a table that itself computes to `collapse` (inherited) collapses nothing; collapsed
  borders are not re-resolved around a collapsed track (its two border lines overlap, its own
  segments are not painted); the table's intrinsic widths still count collapsed columns. A hidden box keeps its layout but paints none of its own
  items: background, border, outline, list marker, text, decorations and inline box fragments. Its
  opacity layer and `overflow` clip stay, so a descendant with `visibility: visible` still paints
  (faded and clipped as usual).
- Canvas background propagation (CSS Backgrounds 3 §2.11.2): **Implemented**. The root element's
  `background-color` (else, for an `<html>` root, `<body>`'s) becomes the display list's canvas
  colour, which clears the whole frame at any scroll position (white when neither has one); the
  element that supplied it does not paint it again. Only the colour propagates: a gradient on the
  root or `<body>` paints inside that element's own box.
- Gradient backgrounds (`background-image` and the `background` shorthand): `linear-gradient()`, `radial-gradient()`,
  `conic-gradient()` and the three `repeating-` forms: **Partial**.
  CSS Images 3 §3.1: `<angle>` (deg, grad, rad, turn, unitless 0) or `to <side-or-corner>` (default
  `to bottom`; "magic corners" for corners; line length `abs(W sin A) + abs(H cos A)`), colour stops
  with one or two `<length-percentage>` positions, the §3.4.3 stop fixup, transition hints (the
  exponential midpoint curve, approximated by 32 linear pieces), stops outside the line, hard stops,
  and premultiplied-sRGB interpolation (segments with differing alpha are split into 16 pieces for
  the shader). Several comma-separated layers stack, the first on top, over `background-color`. The
  image is sized to the padding box and repeats (the initial `background-origin: padding-box`,
  `background-repeat: repeat`) into the border box (initial `background-clip: border-box`), with
  `border-radius` clipping. Caps: 256 stops per gradient, 16 layers, 64 repeated tiles per box (conic: also at most the surface's pixels per layer).
  `radial-gradient()` (CSS Images 3 §3.2): `circle | ellipse` with `closest-side | farthest-side |
  closest-corner | farthest-corner` (the corner ellipses keep the side ellipse's aspect ratio) or
  explicit non-negative sizes (one length for a circle, two lengths or percentages of the box for an
  ellipse), `at <position>` with the one to four value forms; stops are fractions of the horizontal
  radius; a zero radius becomes 0.001 px. `conic-gradient()` (CSS Images 4 §3.3): `from <angle>`,
  `at <position>`, stops as angles or percentages of a turn; tiny-skia has no sweep shader, so each
  pixel's colour is computed from its angle into a scratch pixmap (bounded by the surface) that fills
  the box as a pattern, so conic edges between hard stops are not anti-aliased. `repeating-*`: the
  stop pattern (first to last stop) repeats outward (conic: around); a period shorter than 0.01 px
  (1e-4 turn), such as equal first and last stops, paints the average colour. Colours interpolate in
  sRGB for all kinds. Not supported (invalid): `url()` and `calc()` in stop positions, `in <colorspace>`
  interpolation. `background-size` (`auto | cover | contain |
  <length-percentage>{1,2}`; a gradient has no intrinsic size, so `auto`, `cover` and `contain` are
  the positioning area), `background-position` (the one to four value syntax, plus `-x` / `-y`),
  `background-repeat` (`repeat-x | repeat-y` and the two-value form of `repeat | no-repeat | space |
  round`), `background-origin` and `background-clip` (`border-box | padding-box | content-box`;
  the clip also clips `background-color`, with the matching inner `border-radius` radii) are
  per layer, and the `background` shorthand takes `<position> / <size>` and one or two box keywords
  (CSS Backgrounds 3 §3, lists repeat or truncate to the image count). Sizes and positions take
  lengths and percentages only (no `calc()`). `background-attachment`, `background-blend-mode`
  and `background-clip: text` are not supported (`scroll | fixed | local` parse in the shorthand and are
  ignored); `url()` images are described under Images. A size that would need more
  than 64 tiles paints only the first tile. Painted for block-level boxes and `inline-block`s,
  not for inline elements' own fragments; `currentcolor` in stops is resolved against the element's
  own colour (also through `inherit`, using the parent's resolved colour).
- `border-image` (CSS Backgrounds 3 §6): **Partial**. `border-image-source` (`none | <gradient>`: linear, radial,
  conic and the `repeating-` forms; `url()` and other images are invalid, as Lodestone loads no images),
  `-slice` (1 to 4 numbers or percentages, `fill`), `-width` (lengths, percentages, numbers as multiples of
  the border width, `auto` = the border width because a gradient has no intrinsic size; 1 to 4 values),
  `-outset` (lengths and numbers, 1 to 4), `-repeat` (`stretch | repeat | round | space`, 1 or 2 values) and
  the `border-image` shorthand (any order, `/` forms); not inherited; the `border` shorthand resets it.
  A gradient is sized to the border image area (the border box grown by the outset) and cut into nine slices;
  corners stretch, the edges and the `fill` middle follow the repeat modes (`repeat` centres a tile, `round`
  rescales to a whole number, `space` shares the leftover space around whole tiles), widths that do not fit
  are scaled down together (§6.4). It replaces the border styles' painting (border widths still lay out), is
  not clipped by `border-radius` (box-shadow and background still use it) and follows `opacity`. Limits: at
  most 64 tiles per region (more: stretched), `calc()` not accepted for the plain numbers of the slice, width
  and outset, no `url()`/image sources, not painted on inline (non-atomic) elements or `::first-letter`,
  collapsed table borders ignore it; pieces are snapped to device pixels (no anti-aliasing).
- `border-radius` (all longhands, the shorthand with `/`, §5.5 overlap scaling, calc): **Implemented**.
  Rounded backgrounds and borders (solid, dashed, dotted and double; see "Border styles"). Mixed
  side colours are clipped per side. Descendants of a box with `overflow` other than `visible` on
  both axes are clipped to the rounded padding edge (inner radius = outer radius minus the border
  width, floored at 0; CSS Backgrounds 3 §5.3), also for layered descendants and nested rounded
  clips (they intersect), and hit testing honours it. With `overflow` clipping one axis only the
  clip stays rectangular.
- `overflow` / `overflow-x` / `overflow-y` clipping: **Implemented**. `overflow` is a shorthand for the
  two longhands (`visible | hidden | clip | scroll | auto`, one or two values, x first) with the CSS
  Overflow 3 §3.1 computed rule (`visible` next to `hidden`/`scroll`/`auto` computes to `auto`, `clip` to
  `hidden`). Descendants are clipped to the padding box on each clipping axis (the other axis is
  unbounded) with a clip stack in the display list (a rounded padding edge is clipped through a clip-path group, see `border-radius`). Nested clips intersect; at
  most 256 nested clip entries (`MAX_CLIP_DEPTH`), deeper clips are folded into the innermost entry.
  Scrolling: a box with `hidden`, `scroll` or `auto` on an axis is a scroll container (see "Scroll containers"
  below); no scrollbars are painted and no gutter is reserved. Deviations: `overflow` other than
  `visible` and `clip` establishes a block formatting context (children's margins stay inside and its
  floats stay inside and grow its auto height), so `hidden` and `clip` also differ there;
  `overflow-clip-margin: <visual-box> || <length [0,inf)>` (default `padding-box`; not inherited) is
  implemented for `overflow: clip` only: the clip starts from the content, padding or border edge and
  grows outward by the length on every `clip` axis, and rounded corners (both axes `clip`) grow their
  radius by the same amount (a square corner stays square); `hidden`/`scroll`/`auto` ignore it. The
  computed length is clamped to 1e7 px; `calc()`, percentages and negative lengths are invalid.
- Scroll containers (CSS Overflow 3 §2): **Implemented** (partial). Boxes with `overflow-x/y` of `auto`,
  `scroll` or `hidden` have a scroll offset per element (`lode_layout::scroll_containers` gives each box's
  padding box and scrollable overflow area: padding box united with the descendants' border boxes and line
  extents, plus the end padding; a nested box clipping both axes contributes its border box only; start
  overflow and transforms are not scrollable/followed). Offsets are clamped, re-clamped after layout, kept
  across restyle and relayout (resize) and dropped on navigation; the content is painted translated inside
  the clip (`lode_layout::apply_scroll`) and hit tests agree. `InputEvent::WheelAt` (position and both
  deltas) chains innermost box, ancestors, page; `overflow: hidden` is not user-scrollable but
  `View::set_scroll_offset_of` scrolls it; keys scroll the container around the focused element; Tab focus
  and fragments scroll through the container ancestors. Not supported: scrollbars (none painted, no gutter),
  `scroll-behavior`, `overscroll-behavior`, scroll snapping, `overflow-anchor`, `scroll-padding` and
  `scroll-margin`, scrolling by dragging, horizontal scrolling of the page. `position: sticky` inside a
  container uses its scrolled padding box as scrollport; the viewport-level sticky offset is unchanged.
- `text-wrap-mode: wrap | nowrap`, `text-wrap-style: auto | balance` and the `text-wrap` shorthand
  (CSS Text 4 §5): **Implemented** (partial). `text-wrap-mode` and `text-wrap-style` are inherited. Soft
  wrapping follows `text-wrap-mode` alone; the `white-space` shorthand sets it as in Text 4 (`pre`
  and `nowrap` give `nowrap`, the others `wrap`) in declaration order, so `white-space: nowrap;
  text-wrap-mode: wrap` collapses spaces and wraps, and `white-space: pre-wrap; text-wrap-mode:
  nowrap` preserves spaces and does not wrap. `balance` applies to a block that breaks into 2 to 6
  lines (`MAX_BALANCE_LINES`, the cap Chrome uses): the block is laid out again at the narrowest
  width, found by 12 bisection steps, that keeps the line count (each trial stops once it has more
  lines), and the lines are aligned within the full width (`text-align` and `direction` as usual),
  also inside the range left beside floats. Over 6 lines, `text-align: justify`, a block with
  atomic inlines and `nowrap` blocks wrap as with `auto`. `stable` and `pretty` are invalid (not
  treated as `auto`).
- `white-space-collapse: collapse | preserve | preserve-breaks | preserve-spaces | break-spaces`
  (CSS Text 4 §4.1, inherited) and the `white-space` shorthand's Text 4 syntax `normal | pre |
  pre-wrap | pre-line | <'white-space-collapse'> || <'text-wrap-mode'>`: **Implemented**. The
  longhands are what the cascade stores and layout reads (`ComputedStyle::white_space_collapse`,
  `text_wrap_mode`); the shorthand sets both (`normal` = collapse + wrap, `pre` = preserve +
  nowrap, `pre-wrap` = preserve + wrap, `pre-line` = preserve-breaks + wrap, `nowrap` = collapse +
  nowrap, `break-spaces` = break-spaces + wrap) in declaration order, and the parts may come in
  either order (`nowrap preserve`). `preserve-spaces` keeps spaces and tabs and turns each line
  feed into a preserved space (preserved spaces hang at the end of a wrapped line, as with
  `preserve`). `pre`, `pre-wrap`, `pre-line` and `normal` cannot be combined with another keyword;
  a repeated or unknown keyword makes the declaration invalid. `white-space-trim` is not
  supported.
- `line-clamp: none | <integer>` and `-webkit-line-clamp` (CSS Overflow 4 §3, legacy): **Implemented**
  (partial). A block container (`block`, `flow-root`, `list-item`, `inline-block`) shows at most N
  lines, counted over its own lines and those of its in-flow block-level descendants in document
  order; lines and boxes after line N are dropped (they take no space or paint), the content (with
  `height: auto`) ends at the bottom of line N, boxes cut through lose their bottom padding, border
  and margin, and line N ends in U+2026 (the `text-overflow` ellipsis code, forced: the line is cut
  to make room; at the left end in a right-to-left block). With N at least the number of lines
  nothing changes. `-webkit-line-clamp` applies only with `display: -webkit-box` and
  `-webkit-box-orient: vertical` (the one use browsers support; a `-webkit-box` is laid out as a
  block, there is no legacy flex-like box layout, `-webkit-box-orient: horizontal` is accepted but
  makes the clamp inert). Not supported: `line-clamp: auto`, percentages and the block-ellipsis
  forms (invalid), lines in tables, flex or grid items and inline-blocks (they count as no lines),
  and floats that follow line N in the clamped block's own inline content stay.
- `text-overflow: clip | ellipsis` (CSS Overflow 3 §5.1): **Implemented** for the end of a line in a
  block with `overflow-x` other than `visible` (also in the anonymous blocks of such a block). Not
  inherited. A line whose content is wider than the content box loses whole shaping clusters from the
  end (an atomic inline that does not fit entirely is removed) until the U+2026 of the block's own
  font fits; it is appended as a text fragment, so painting and hit boxes see only the shortened line.
  Inline element backgrounds and borders end where the remaining content ends (their end edge goes
  with the removed content); an element that starts after the cut loses its box. With `white-space`
  other than `nowrap` it only affects lines that overflow (unbreakable words). If not even the
  ellipsis fits, it is placed at the line start and clipped. `clip` (initial) is the previous
  behaviour. Deviations: the two-value syntax and `<string>` values are invalid; the ellipsis has no
  text decoration; clusters are the shaper's, so ligature parts may separate. In a right-to-left block the end
  edge is the left one: an overflowing line (aligned to its right edge) loses whole clusters from its
  visual left end until the ellipsis fits to the left of what is left; mixed-direction lines are cut by
  position, not by logical order.
- Render culls and translates the display list per frame. `lodestone` builds a `DisplayIndex` (an
  interval tree over item vertical extents) once per display list, so a frame visits `O(log n + k)`
  leaf items for `k` visible ones, in paint order. Layer and clip push/pop items are always
  visited (they are cheap and keep nesting identical), as are items with NaN extents, so the
  remaining per-frame cost is linear only in the number of push/pop items. Output is
  pixel-identical to the unindexed `rasterize_viewport`.
- CPU rasterization with tiny-skia to RGBA. **Implemented**. Frame size is clamped to 1..=16384 px
  per side.
- PNG encode and decode, image diff for reftests. **Implemented**
- GPU rendering with wgpu: **Planned** (evaluation in phase 5)

### Embedding and shell

- `Engine`, `View`, `load_url`, `load_html`, `resize`, `render`, `drain_events`: **Implemented**
  (minimal scope; see [ENGINE_ARCHITECTURE.md](ENGINE_ARCHITECTURE.md))
- Session history (back, forward, reload): **Implemented**. Each entry remembers its scroll
  position; back and forward restore it (after the re-fetched page is laid out, or between
  fragment entries). Reload and new navigations start at the top or the URL fragment's target.
- Fragment navigation (M3.5): **Implemented**. A URL that only changes the fragment (link click,
  `load_url`, back/forward between such entries) pushes an entry, scrolls to the element with
  that `id`, else the first `<a name>` (percent-decoded; empty, `top` and a missing target go to
  the top), and emits `UrlChanged` only: no fetch, no rebuild, no `NavigationStarted` or
  `LoadFinished`. A fresh load scrolls to its fragment. Limits: an element without a box (empty
  inline anchor, `display: none`) scrolls to the next box in tree order; scroll containers other
  than the viewport are scrolled too: the target's scroll containers align it to their top edge and the page
  follows (horizontal alignment is not done).
- `EmbedderDelegate`: only `navigation_request` exists. **Implemented**. Resource and permission
  decisions are **Planned** with phase 6.
- `lode-shell` PNG output: **Implemented**
- Window mode in the shell (winit and softbuffer): **Implemented**; keys go to the engine (Tab, Enter, Space, arrows, Page, Home, End) next to the
  shell shortcuts (Esc and Ctrl+Q quit, Ctrl+R / F5 reload, Alt+arrows history); wheel handling (`WheelAt` with the pointer position and both deltas; see "Scroll containers")
  not exercised.
- Hit testing (`View::hit_test`): **Implemented** (partial): topmost element by display-list paint
  order, overflow clips, `visibility`, scroll offset and `border-radius`; text resolves to its element,
  misses return `<html>`. Follows 2D transforms (nested, with clips inside and outside groups; the
  returned point is in the element's local coordinates). Inline elements are targets through the
  text and the background/border fragments they have on each line, so a link wrapping across lines
  or nested spans hit per line fragment (M3.8; the design's `InlineFragment` table was not needed:
  the paint-order hit map already has per-line fragments). `pointer-events: auto | none` (inherited;
  the other SVG keywords are invalid); `HitTestResult` also carries `text` and the nearest `<a href>`
  as a resolved URL (`link`). No `opacity: 0` subtrees.
- Pointer input (M3.9): **Implemented** (partial). `InputEvent::PointerMove | PointerLeave |
  PointerDown | PointerUp` (CSS px in the viewport, scroll added by the view; `Modifiers`,
  `PointerButton`). Events: `CursorChanged` (computed `cursor` keyword, `auto` resolved to text over
  text and the arrow elsewhere; the UA sheet gives `a[href]` `cursor: pointer`; `cursor` keywords
  only, a `url()` list is invalid), `HoveredLinkChanged`, `OpenInNewViewRequested` (Ctrl or Meta
  click, middle click, `target=_blank`). A primary press and release on the same link navigates with
  `NavigationCause::LinkClick` through the delegate's `navigation_request` (which may deny); a press
  and release on different links, or the secondary button, does nothing. Only `http`, `https` and
  `file` links are followed; `javascript:`, `data:` (D10), `about:` and other schemes are ignored
  (no click, no hovered link). The window shell sets the window cursor and navigates on click.
  Keyboard (M3.10, `crates/lodestone/src/keyboard.rs`, `InputEvent::Key`): ArrowUp/Down scroll 40 CSS px,
  PageUp/PageDown/Space/Shift+Space a viewport minus 10%, Home/End the ends (clamped). Focus: `a[href]` and
  elements with an integer `tabindex` (negative: pointer-focusable only); Tab / Shift+Tab visit positive
  `tabindex` first, then 0 and links in tree order, wrapping, skipping `display: none`, non-visible
  `visibility` and box-less elements, and scroll the element into view. A press focuses the nearest
  focusable element or clears focus. `:focus-visible` (keyboard only) gets a UA ring (`outline: 2px solid
  #1A73E8`). Enter on a focused link activates it like a click (Ctrl/Meta+Enter: new view). No
  `FocusChanged` event (`View::focused_id` instead). **Implemented** (partial). Not done: text input,
  `accesskey`, `autofocus`, `target` names other than `_blank` (the `target` of `<base>` is ignored),
  `rel=noopener`, downloads, same-document fragment navigation (a `#frag` link reloads the page),
  drag, touch, selection, context menus. Dynamic event dispatch to scripts needs phase 7.
  `<base href>`: **Implemented** (`crates/lodestone/src/base_url.rs`). The base is the first `<base>` with an `href`
  in tree order (not inside `<template>`), resolved against the document URL; a value that does not parse or whose
  scheme is `data` or `javascript` leaves the document URL as the base (later `<base>` elements are not tried).
  `<a href>` (hover and click, fragment-only hrefs included), `<img src>`, `<link href>` and `<style>` `@import` /
  `url()` and `style=""` `url()` use it; the document URL stays the initiator for policy and mixed-content checks.
  A mutation that changes the base re-resolves everything in the next rendering update.
- `View::pump`, waker, `NavigationId` on navigation events, `LoadMode`: **Implemented** (phase 6,
  M3.0). Since M3.2, `http(s)` documents load asynchronously on the worker pool through an
  embedder `Fetcher` (`create_view_with`, `ViewServices`), `stop()`, a new navigation and dropping
  the view cancel for real; `file:` stays synchronous.
- Document mutation log, `DirtySet`, one coalesced rendering update per `pump()`/`render()`,
  `View::mutate`, debug counters: **Implemented** (step 2 of the invalidation design). Any style
  change still restyles and relays out the whole document (once per flush); text-only changes
  skip the restyle. Incremental restyle and relayout are **Planned** (steps 6 and 7).

### Later phases

- Images (phase 6, M3.7 part 1): **Implemented** without a network. `lode-image` decodes PNG, JPEG,
  GIF (first frame) and WebP under limits (16384 px per side, 2^25 px, 16 MiB encoded, checked from
  the header before allocating); `lodestone` loads `<img src>` from `data:` URLs and from `file:`
  URLs next to a `file:` document (when file access is enabled), through `lode_net::policy`
  (destination `Image`), synchronously while the page is built, with a per-page resource map keyed by
  URL (one decode per URL) and page caps (1024 URLs, 128 MiB encoded, 512 MiB decoded). `http(s)`
  images: see part 2b below.
  Part 2b, `http(s)` images: **Implemented**. Images and background images that need the network
  are fetched on the engine's worker pool through the view's `Fetcher` (redirects through
  `fetch_with_redirects`, mixed content upgraded to https, the embedder `ResourcePolicy` asked for
  the URL and every hop, `ResourceBlocked` events with destination `Image`) and decoded on the
  worker. Until `View::pump` applies the result the image is broken (specified size only); an
  arrival relayouts the page and invalidates the frame. One fetch per URL, at most 6 in flight per
  view (the pool has 4 threads), the rest queued; the page caps and the 16 MiB per image limit
  apply. A new document or `View::stop` cancels the page's fetches; late results are ignored by a
  per-page generation. `LoadFinished` waits until the page's images arrived, failed or were
  blocked; `View::pending_subresources()` tells how many are pending. No fetcher: they stay
  broken. Not done: no retry, no per-host connection limit, no `srcset`, no lazy loading, no
  `Content-Type` check (the type is sniffed); `<link>` sheets are fetched asynchronously too (see the stylesheet entry).
  Part 2a, `background-image: url()`: **Implemented**. `url()` (unquoted, quoted, with escapes; at
  most 8192 bytes, no modifiers) is a `background-image` layer value next to gradients and `none`,
  in several layers and in the `background` shorthand (computed as `ComputedStyle::background_urls`,
  indexed like `background_layers`). After the cascade the page build collects the `url()`s of the
  layout tree's boxes and loads them through the same loader, policy, limits and per-page resource
  map as `<img>` (one decode per URL, also when an `<img>` uses it); they are re-collected after
  each restyle. A `url()` in an external sheet is resolved against that sheet's URL, one in an imported sheet against the
  imported sheet's URL and one in a `<style>` element against the document base URL, all while the sheet is parsed
  (so `ComputedStyle::background_urls` holds absolute URLs for them); a relative one from a `style` attribute is
  resolved against the document base URL when it is loaded.
  Painting (`DisplayItem::BackgroundImage`): `background-size` `auto | cover | contain | <length-percentage>{1,2}`
  with the image's intrinsic size (1 image px = 1 CSS px) and ratio, `background-position`,
  `background-repeat` (`repeat`, `no-repeat`, `repeat-x/-y`, `space`, `round`), `background-origin`,
  `background-clip` and `border-radius` clipping, layers stacked in order over `background-colour`,
  bilinear filtering (`image-rendering` applies to `<img>` only). `repeat` and `round` are one
  repeating shader pattern (no tile cap); `space` paints tiles one by one, at most 10 000
  (`MAX_BACKGROUND_IMAGE_TILES`; a layer needing more paints only its first tile). A broken or unloaded image
  paints nothing for its layer; the other layers and the colour still paint. Not supported: `url()` in
  `list-style-image`, `border-image-source`, `mask-image` and `content` (invalid, as before), image
  sets, `background-attachment`, background images on inline elements' own fragments. Still to do: asynchronous loading with relayout on arrival.
  `object-fit`, `object-position`, `image-rendering` and images inserted or changed by DOM mutation
  are done for `<img>` (see Replaced elements).
- Resource loading and networking (`lode-net`): **In progress** (phase 6). M3.1 is **Implemented**:
  URL policy, origins, `data:` decoding, the `file:` loader, the `Fetcher` trait, limits and
  `MockFetcher`. M3.2 is **Implemented**: `ViewServices`, the `ResourcePolicy` trait (consulted for
  stylesheets since M3.6), the fixed worker pool, async document navigation,
  cancellation and limits. M3.3 is **Implemented** and wired into `View`: document navigation goes
  through the redirect driver (20 hops, URL policy per hop with destination `Document`; a redirect
  to `file:` or another blocked scheme fails with `LoadError::Blocked`, a loop with
  `LoadError::TooManyRedirects`), the final URL becomes the page URL and the history entry, and the
  response type is sniffed (`nosniff`, HTML and image signatures): `text/html` renders, `text/plain`
  renders as an escaped `<pre>` document, other types (images as documents included) fail with
  `NotRenderable`. The embedder delegate is asked about the first URL and, if redirects led
  elsewhere, about the final URL after the fetch (it is `!Send`, so not per hop on the worker);
  there is no `Redirected` event yet. M3.4 is **Implemented**: `HttpFetcher` (ureq 3, rustls with
  ring and the platform verifier, gzip/deflate/br) behind the non-default feature `http-client`,
  no way to disable certificate verification; HTTP/1.1 only, no cookies, cache or proxy;
  `lode-shell --allow-network` gives the shell view an `HttpFetcher` (compiled into the shell
  binary, unused without the flag). M3.5 is **partly Implemented**: `EngineConfig::error_pages`
  (off by default) shows a built-in minimal error page for a failed top-level navigation (failed
  URL and reason escaped as text, no subresources); reload retries the real URL. Still missing from
  M3.5 (now done, see "Embedding and shell"): scroll restore on back/forward, fragment navigation
  without a fetch, `View::load_error_page` for embedder-supplied pages, `View::document_origin`
  (opaque for `load_html`; reported only, not yet enforced). `http(s)` `<img>` is not loaded:
  images are decoded synchronously during the page build and the fetcher must not block there.
- URL validation, origin model, limits: **Implemented** as library code in `lode-net` (M3.1), not
  applied to document navigation and `<img>` requests. TLS verification: **Implemented** in
  `HttpFetcher` (platform verifier, no bypass; see [SECURITY_MODEL.md](SECURITY_MODEL.md)),
  reachable from `View` through an embedder-supplied fetcher and the shell's `--allow-network`. The `file:` gate and size limit are **Implemented**.
- Form controls, phase C part 1 (rendering only, `lode-dom::forms`, UA sheet, `box_gen`, `lode-paint::controls`):
  **Done** (partial; editing, toggling and submission are part 2). `<input>` types text, password,
  search, email, url, tel, number, checkbox, radio, submit, reset, button, hidden (`display: none`);
  every other `type` (including `file`, `color`, `date`, `range`, `image`) acts as text. `<textarea>`,
  `<button>` (lays out its children), `<select>` are inline-block boxes with UA styles (13.333px
  sans-serif, `2px inset` borders, `1px 2px` padding, a grey button face, the font not inherited).
  Intrinsic sizes: a text field is `size` characters wide (default 20, as `width: <n>ch`, a
  presentational hint below author rules; browsers use the average character width, `ch` is the
  advance of `0`), a textarea `cols` x `rows` (default 20 x 2, line-height 1.2), checkbox and radio
  13 x 13, a button or `input type=submit | reset | button` its label (`value`, else "Submit" /
  "Reset"), a select the selected option's label plus the arrow room. Content: the value (a password as
  U+2022 bullets, `number` only when it parses, line breaks removed), else the `placeholder` in grey
  (#757575), one line clipped to the content box; a textarea shows its text, wrapped; an empty
  control keeps one line (a no-break space). Checkbox and radio are replaced boxes
  (`ReplacedContent::control`) painted with a check or dot from rounded rects and discs, accent blue
  when checked, grey when disabled; a select draws a four-row arrow (`BoxExtra::Decor`). A select shows
  the last `selected` option, else the first that is not disabled. Selectors: `:checked`, `:disabled`,
  `:enabled` (including a disabled `fieldset` except its first `legend`), `:placeholder-shown`,
  `:default`, `:indeterminate` (radio groups without a checked member, `progress` without `value`),
  `:read-only`, `:read-write` (also `contenteditable`), `:required`, `:optional`, all from the
  attributes. Hit testing reports the controls like any element. Caps: see "Form controls" in
  SECURITY_MODEL.md. Not done: list boxes (`multiple` / `size` above 1 show one line and no arrow), the
  drop-down pop-up, `<option>` styling, `<optgroup>` labels, `<label>`, `<fieldset>` / `<legend>`
  borders beyond the generic block UA style, `<progress>`, `<meter>`, `<datalist>`, `appearance`
  (an author background or border on a checkbox is drawn around the mark, not instead of it), the
  `form` attribute, `:valid` / `:invalid` / `:in-range`, `:user-valid`.
- JavaScript (`lode-js`, Boa evaluation, DOM bindings): **Planned** (phase 7)
- Ferrite integration: **Planned** (phase 8, explicit approval required)

## Next steps

The plan from here to a working engine is [LONG_TERM_PLAN.md](LONG_TERM_PLAN.md). The decisions
behind it (networking dependencies, JavaScript engine, process model, GPU, Ferrite integration)
are D10 to D14 in [DECISIONS.md](DECISIONS.md).

Milestone 2 so far:

- **Done**: vendor the web-platform-tests html5lib-derived parsing tests and record the pass rate.
- **Done**: cargo-fuzz targets (`fuzz/`) and a stable grammar-aware fuzzer (`lode-fuzz`, 1M+
  iterations, 0 failures).
- **Done**: dirty-tracking design ([design/INVALIDATION_AND_NODE_IDS.md](design/INVALIDATION_AND_NODE_IDS.md)),
  and its step 2: a bounded mutation log, dirty bits and one coalesced rendering update per
  `pump()`. Every style change still means a full restyle and relayout (steps 6 and 7).
- **Done**: resize performance, steps 0 and 3 of that design. `lode-shell --timings` prints the
  time per layout stage; shaping was 80 percent of a resize. A `LayoutCache` (shaped text, 64 MiB
  cap, kept by the view across resizes, output identical) takes the resize of a generated 540 KB
  page from 514 to 175 ms; a 5.4 MB page only from 5.0 to 4.1 s because of the cap. White-space
  processing is not cached (1.5 percent). See ENGINE_TESTING "Resize timings".

Next: phase A of the long-term plan (node ids with generations, parent-relative layout, incremental
restyle, text), then phase 6 from M3.2 (async navigation and cancellation, networking and input,
[design/PHASE6_NETWORK_INPUT.md](design/PHASE6_NETWORK_INPUT.md); M3.0 and M3.1 are done).
