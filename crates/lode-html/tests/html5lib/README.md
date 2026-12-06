# Vendored html5lib tree-construction tests

The upstream html5lib-tests repository no longer carries the tree-construction tests
(its `README.md` says they are "now solely maintained on web-platform-tests"). The
original `.dat` files live in WPT, unmodified, and are vendored here byte-for-byte:

    https://raw.githubusercontent.com/web-platform-tests/wpt/master/html/syntax/parsing/resources/<name>.dat

Fetched 2026-12-05 from the `master` branch with `curl` (no commit hash was available
without the GitHub API; the files are exactly what `master` served on that date).

Contents: 55 `.dat` files (adoption01/02, blocks, comments01, doctype01, domjs-unsafe,
entities01/02, foreign-fragment, html5test-com, inbody01, isindex, main-element, math,
menuitem-element, namespace-sensitivity, noscript01, pending-spec-changes,
plain-text-unsafe, quirks01, ruby, scriptdata01, search-element, svg, tables01,
template, tests1-26 (minus 13), tests_innerHTML_1, tricky01, webkit01/02), about 580 KB.
No conversion is needed: `../conformance.rs` reads the `.dat` format directly.

Licence: the WPT files are BSD-3-Clause (`LICENSE`); the originating html5lib-tests
project is MIT (`LICENSE-html5lib-tests`).

See `FAILURES.md` for the current failure breakdown. Run with
`LODE_CONF_ALL=1 cargo test -p lode-html --test conformance -- --nocapture` to print
the per-file breakdown and every failing case.
