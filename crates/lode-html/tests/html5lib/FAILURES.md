# html5lib conformance failures

Snapshot: 1875 passed, 0 failed, 0 skipped (46 of the passes are the hand-written
`conformance/basic.dat` cases). Foreign content (SVG and MathML) is parsed as the WHATWG spec
describes, so the cases whose expected tree contains `<svg ` or `<math ` and the
`#document-fragment` cases whose context element is an SVG or MathML element now run. Template
contents are a `content` node, so `template.dat` and the template cases in `tests18.dat` run. The
eight `#script-on` cases run with `ParserOptions { scripting: true }`.

Fragment parsing (`parse_fragment`, section 13.4) runs every `#document-fragment` case: the harness
parses them with `parse_fragment_with_options(context, data)` (the context's namespace prefix, such
as `svg` or `math`, and local name) and serializes the root `html` element's children
(`serialize_html5lib_fragment`), which is the format the files expect.

There are no failing cases in the current run.

Earlier snapshots: 951 passed, 372 failed, then 1319 passed, 4 failed, then 1337 passed, then
1457 passed, then 1577 passed. The foreign-content rows are fixed by namespaces in the DOM, the
SVG tag-name and attribute adjustments, the MathML `definitionurl` adjustment, the adjusted foreign
attributes, CDATA sections in foreign content, the breakout start tags (and `br`/`p` end tags),
MathML text integration points and HTML integration points. The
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

Every vendored file now passes in full, including `svg.dat`, `math.dat`,
`foreign-fragment.dat`, `namespace-sensitivity.dat` and `plain-text-unsafe.dat`.

Nothing is skipped any more: foreign content (SVG and MathML), including fragment cases whose
context element is an SVG or MathML element, runs.
