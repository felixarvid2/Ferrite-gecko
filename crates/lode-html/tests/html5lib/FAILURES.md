# html5lib conformance failures

Snapshot: 951 passed, 372 failed, 546 skipped (40 of the passes are `conformance/basic.dat`).
Skipped = `#script-on`, `#document-fragment`, template/svg/math cases. Counts are by a
heuristic classifier on the test input (first matching cause), so they are approximate.

| Count | Cause | Examples |
|---|---|---|
| 81 | Adoption agency / formatting elements (also `<nobr>`, `<font>`, Noah's Ark clause, reconstruction) | `<a><p></a></p>`; `<b><button></b></button></b>`; `<p><b><b><b><b><p>x` |
| 70 | Frameset / noframes: `<frameset>` never created (body is built instead), `after frameset` modes missing | `<frameset>`; `<frameset></frameset><html>`; `<html><frameset></frameset></html> ` |
| 53 | Script data escaped / double-escaped tokenizer states (`<!--<script>` ... `</script>`) | `<script><!--<script></script></script>`; `<script><!--<script </script>` |
| 49 | Tables / foster parenting: text and non-table elements inside `<table>`/`<tr>` are not foster-parented | `<table>A<td>B</td>C</table>`; `<table><tr>TEST`; `<table><tr><div>` |
| 35 | `<select>` / `<option>` / `<optgroup>` / `<hr>` nesting, in-select-in-table, `<selectedcontent>` | `<table><select><option>3</select></table>`; `<select><option><hr>` |
| 24 | Ruby (`<rb> <rt> <rtc> <rp>` implied end tags) | `<html><ruby>a<rb>b<rt></ruby></html>` |
| 23 | `<noscript>` in head with scripting off ("in head noscript" insertion mode missing; parsed as raw text) | `<head><noscript><!--foo--></noscript>`; `<noscript><iframe></noscript>X` |
| 13 | Entities missing from the table / prefix matching without semicolon | `&lang;&rang;`; `&NotEqualTilde;`; `I'm &notin; I tell you` |
| 4 | `<?...>` bogus comments serialise wrong / `<?` handling | `<?COMMENT?>`; `<?` |
| 2 | Quirks mode (`<p><table>` nesting under quirks doctypes) | `<!DOCTYPE html PUBLIC "html"><p><table>` |
| 18 | Other (mostly further adoption-agency variants, menuitem, NUL handling, `<plaintext>`) | `<!DOCTYPE html><p><b></p><menuitem>`; `<!DOCTYPE html><body>a<\0b` |

Whitespace/text merging failures appear inside the table and adoption rows (adjacent text
nodes not merged after foster parenting, e.g. `x<table>x`).

Fully passing files include blocks, comments01, doctype01, entities02, inbody01, isindex,
tests14, tests25 and tests3 (almost).
