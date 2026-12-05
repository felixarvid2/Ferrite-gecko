# html5lib conformance failures

Snapshot: 1577 passed, 0 failed, 298 skipped (46 of the passes are the hand-written
`conformance/basic.dat` cases). Skipped = `#document-fragment` cases whose context element is an
SVG or MathML element, and cases whose expected tree contains an SVG or MathML element (the
harness skips any case whose expected tree contains `<svg ` or `<math `). Template contents are a
`content` node, so `template.dat` and the template cases in `tests18.dat` now run. The eight
`#script-on` cases run with `ParserOptions { scripting: true }`.

Fragment parsing (`parse_fragment`, section 13.4) runs the `#document-fragment` cases with an HTML
context element: the harness parses them with `parse_fragment_with_options(context, data)` and
serializes the root `html` element's children (`serialize_html5lib_fragment`), which is the format
the files expect.

There are no failing cases in the current run.

Earlier snapshots: 951 passed, 372 failed, then 1319 passed, 4 failed, then 1337 passed, then
1457 passed. The
adoption agency, tables/foster parenting, frameset, `select`/`selectedcontent`, ruby,
in-head-noscript and quirks rows are fixed (tree builder); the script-data escape and entity rows
are fixed (tokenizer). Nine further cases failed only because the harness did not recognise the
`#description` section (fixed). The last four failures were processing instructions
(`<?target data?>`), now tokenized as the current spec requires (a processing-instruction token, a
`ProcessingInstruction` DOM node and serializer support): html5test-com #11 (`<?import ...>`);
tests1 #39 (`<?`), #43 (`<?COMMENT?>`), #46 (`<?COM--MENT?>`). The `template` row is fixed by the
"in template" insertion mode, the stack of template insertion modes and the template contents
fragment (`template.dat`, 121 cases; tests18 #15). The fragment row is fixed by the fragment parsing
algorithm: the context element sets the tokenizer state and the insertion mode, a template context
pushes "in template" and counts as template contents for form start tags, and a `select` context
ignores `input` and `select` start tags ("fragment case"). Nine `plain-text-unsafe` cases cover the
tokenizer states and NULL handling per context.

Files with no failing or skipped cases: adoption02, blocks, comments01, doctype01, entities01,
entities02, inbody01, isindex, menuitem-element, noscript01, quirks01, ruby, scriptdata01, tests1,
tests2, tests3, tests5, tests8, tests14, tests15, tests16, tests17, tests22, tests23, tests24,
tests25 and tricky01.

Not covered by the run (skipped): foreign content (SVG/MathML), including fragment cases whose
context element is an SVG or MathML element; fragment parsing is otherwise covered.
