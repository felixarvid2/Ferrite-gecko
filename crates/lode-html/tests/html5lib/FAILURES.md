# html5lib conformance failures

Snapshot: 1319 passed, 4 failed, 546 skipped (40 of the passes are `conformance/basic.dat`).
Skipped = `#script-on`, `#document-fragment`, template/svg/math cases (the harness skips any
case whose expected tree contains `<template>`, `<svg ` or `<math `).

Earlier snapshot: 951 passed, 372 failed. The adoption agency, tables/foster parenting,
frameset, `select`/`selectedcontent`, ruby, in-head-noscript and quirks rows are fixed (tree
builder); the script-data escape and entity rows are fixed (tokenizer). Nine further cases
failed only because the harness did not recognise the `#description` section (fixed).

| Count | Cause | Cases |
|---|---|---|
| 4 | Processing instructions: the current spec tokenizes `<?target data?>` as a processing-instruction token and the DOM gets a PI node (`<?COMMENT ?>` in the dump); Lodestone still makes a bogus comment. Needs a tokenizer token, a DOM node kind and serializer support. | html5test-com #11 (`<?import ...>`); tests1 #39 (`<?`), #43 (`<?COMMENT?>`), #46 (`<?COM--MENT?>`) |

Fully passing files: every file not listed above, including adoption01/02, tables01,
tests1-26 (except tests1), plain-text-unsafe, search-element, webkit01/02, ruby, noscript01, quirks01, tricky01 and
menuitem-element.

Not covered by the run (skipped): `<template>` contents ("in template" mode is not
implemented: template children are parsed in body mode), foreign content (SVG/MathML),
fragment parsing and scripting-enabled cases.
