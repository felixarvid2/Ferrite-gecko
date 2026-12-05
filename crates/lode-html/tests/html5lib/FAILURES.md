# html5lib conformance failures

Snapshot: 1337 passed, 0 failed, 538 skipped (46 of the passes are the hand-written
`conformance/basic.dat` cases). Skipped = `#document-fragment` and template/svg/math cases (the
harness skips any case whose expected tree contains `<template>`, `<svg ` or `<math `). The eight
`#script-on` cases run with `ParserOptions { scripting: true }`.

There are no failing cases in the current run.

Earlier snapshots: 951 passed, 372 failed, then 1319 passed, 4 failed. The adoption agency,
tables/foster parenting, frameset, `select`/`selectedcontent`, ruby, in-head-noscript and quirks
rows are fixed (tree builder); the script-data escape and entity rows are fixed (tokenizer). Nine
further cases failed only because the harness did not recognise the `#description` section (fixed).
The last four failures were processing instructions (`<?target data?>`), now tokenized as the
current spec requires (a processing-instruction token, a `ProcessingInstruction` DOM node and
serializer support): html5test-com #11 (`<?import ...>`); tests1 #39 (`<?`), #43
(`<?COMMENT?>`), #46 (`<?COM--MENT?>`).

Fully passing files: every upstream file, including adoption01/02, tables01, tests1-26,
plain-text-unsafe, search-element, webkit01/02, ruby, noscript01, quirks01, tricky01 and
menuitem-element.

Not covered by the run (skipped): `<template>` contents ("in template" mode is not
implemented: template children are parsed in body mode), foreign content (SVG/MathML) and
fragment parsing.
