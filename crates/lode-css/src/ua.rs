//! The built-in user-agent stylesheet, modelled on the HTML standard's "Rendering" section.
//!
//! Limitations: links use `a[href]` rather than `:any-link` (same match, no `:visited`); `sub`/`sup`
//! the presentational table attributes (`border`, `cellpadding`, `valign`, ...) are not mapped; `big`/`small` use `larger`/`smaller` (x1.2).

pub(crate) const UA_CSS: &str = r#"
head, script, style, title, meta, link, base, template, noscript, [hidden] { display: none }

html, body, address, article, aside, blockquote, center, details, dialog, dd, dl, dt, div,
figure, figcaption, footer, form, h1, h2, h3, h4, h5, h6, header, hgroup, hr, main, menu, nav,
ol, p, pre, section, summary, ul, legend, fieldset { display: block }

li { display: list-item }

table { display: table; box-sizing: border-box; border-spacing: 2px }
caption { display: table-caption; text-align: center }
colgroup { display: table-column-group }
col { display: table-column }
thead { display: table-header-group }
tbody { display: table-row-group }
tfoot { display: table-footer-group }
tr { display: table-row }
thead, tbody, tfoot, tr { vertical-align: middle }
td, th { display: table-cell; padding: 1px; vertical-align: inherit }
th { font-weight: bold; text-align: center }
q::before { content: open-quote }
q::after { content: close-quote }

body { margin: 8px }

p, dl, figure, ul, ol, pre { margin-top: 1em; margin-bottom: 1em }
blockquote { margin: 1em 40px }
dd { margin-left: 40px }
ul, ol { padding-inline-start: 40px }

ul { list-style-type: disc }
ol { list-style-type: decimal }
ul ul, ol ul { list-style-type: circle }
ul ul ul, ul ol ul, ol ul ul, ol ol ul { list-style-type: square }

h1 { font-size: 2em; margin-top: 0.67em; margin-bottom: 0.67em }
h2 { font-size: 1.5em; margin-top: 0.83em; margin-bottom: 0.83em }
h3 { font-size: 1.17em; margin-top: 1em; margin-bottom: 1em }
h4 { font-size: 1em; margin-top: 1.33em; margin-bottom: 1.33em }
h5 { font-size: 0.83em; margin-top: 1.67em; margin-bottom: 1.67em }
h6 { font-size: 0.67em; margin-top: 2.33em; margin-bottom: 2.33em }
h1, h2, h3, h4, h5, h6 { font-weight: bold }

b, strong { font-weight: bolder }
i, em, cite, var, dfn { font-style: italic }
a[href] { color: #0000EE; text-decoration: underline; cursor: pointer }
:focus-visible { outline: 2px solid #1A73E8; outline-offset: 1px }
u, ins { text-decoration: underline }
s, strike, del { text-decoration: line-through }

pre, code, kbd, samp, tt { font-family: monospace }
pre { white-space: pre }

hr { border: 1px solid gray; margin: 0.5em auto }
center { text-align: center }
big { font-size: larger }

[dir=ltr i], [dir=rtl i], [dir=auto i], bdi, output { unicode-bidi: isolate }
[dir=ltr i] { direction: ltr }
[dir=rtl i] { direction: rtl }
bdo, bdo[dir] { unicode-bidi: isolate-override }
small { font-size: smaller }
"#;
