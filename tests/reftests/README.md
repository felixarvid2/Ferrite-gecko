# Lodestone reftests

Each `*.html` here is rendered by `crates/lodestone/tests/reftests.rs` at 400x300,
scale 1, and compared with the `*.png` of the same name (per-channel tolerance 2,
at most 0.1% differing pixels).

The references are **Lodestone's own output that a person reviewed**, not images
verified against another browser. They are regression tests: they catch
unintended changes, not spec deviations that were present when they were made.

On failure the actual render is written to `<name>.actual.png` (gitignored) next
to the reference, and the differing pixel count is printed.

To (re)generate references after an intended change:

    LODE_UPDATE_REFTESTS=1 cargo test -p lodestone --test reftests

then open every changed PNG and check it shows what the page intends before
committing it.
