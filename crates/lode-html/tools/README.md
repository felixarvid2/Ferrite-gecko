# lode-html tools

`gen_entities.py` generates `src/entities_table.rs` (all 2231 named character
references) from the WHATWG `entities.json`:

    curl -sO https://html.spec.whatwg.org/entities.json
    python3 -I tools/gen_entities.py entities.json src/entities_table.rs

Licence: the entity data is from the WHATWG HTML Standard, (c) WHATWG, licensed
under CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/). The generated
file carries the same notice in its header.

`gen_single_byte.py` generates `src/single_byte_tables.rs` (the high-half `[u16; 128]` tables of the
WHATWG single-byte encodings, used by `encoding.rs`) from the Encoding standard's `indexes.json`:

    curl -sO https://encoding.spec.whatwg.org/indexes.json
    python3 -I tools/gen_single_byte.py indexes.json src/single_byte_tables.rs

`gen_multi_byte.py` generates `src/multi_byte_tables.rs` (the pointer tables of gb18030, Big5, jis0208,
jis0212 and euc-kr, the `gb18030-ranges` index, and the labels of the multi-byte encodings,
`replacement` and `x-user-defined`, plus every label of the standard for a unit test) from
`indexes.json` and `encodings.json`:

    curl -sO https://encoding.spec.whatwg.org/indexes.json
    curl -sO https://encoding.spec.whatwg.org/encodings.json
    python3 -I tools/gen_multi_byte.py indexes.json encodings.json src/multi_byte_tables.rs

Same licence note as above (WHATWG data, CC BY 4.0).
