# Design: invalidation and node ids (preparing for JavaScript, phase 7)

Status: **Proposal** (2026-12-05); steps 0, 1, 2 and 3 of the migration plan are **implemented**
(2026-12-06, see below), the rest is not. It addresses four known design risks in
[../ENGINE_ARCHITECTURE.md](../ENGINE_ARCHITECTURE.md): no `NodeId` generation, no dirty tracking,
publicly mutable node data, and (indirectly) absolute layout coordinates. Changes to CONTRACT types
in `lode-dom`, `lode-css` and `lode-layout` need the architect's agreement.

## Decisions

| # | Topic | Decision |
|---|---|---|
| I1 | Node ids | Arena with free list + 32-bit generation: `NodeId { index: u32, gen: u32 }`. Slots are reused only after a DOM collection proves a detached component unreachable. |
| I2 | Side tables | Store the generation next to each entry; a stale id reads as absent. No cross-table cleanup protocol. |
| I3 | Liveness | `Document` owns nodes. Roots: the document tree, engine pins, JS wrapper pins. The unit of collection is a detached connected component. |
| I4 | JS engine | Boa first (pure Rust, MIT OR Unlicense), behind an engine-neutral DOM handle/pin API. QuickJS via rquickjs is the fallback; V8 rejected. |
| I5 | Mutation | `Node.data`, `data_mut`, `element_mut` stop being public. Mutation methods append to a bounded mutation log; `lodestone` turns it into dirty bits. |
| I6 | Restyle | Restyle dirty roots (self or subtree), stop where computed style and inherited inputs are unchanged; report change kind (paint / layout / box-tree). Sheet changes restyle everything. |
| I7 | Relayout | First: shaping cache plus full relayout. Then: parent-relative coordinates and per-box layout caching keyed by constraints, walking up to the nearest boundary. |
| I8 | Coalescing | All invalidation is applied once per rendering update (in `pump()`/`render()`), or synchronously when script forces layout. |
| I9 | Event loop | `pump()` runs tasks with a microtask checkpoint after each, under a time budget; `render()` runs the rendering steps. Scripts never call the embedder directly. |

## 1. Today

- `NodeId(u32)` is an arena index; slots are never reused and detached nodes live until the
  document is dropped (`crates/lode-dom/src/lib.rs`, D3).
- Side tables keyed by `NodeId::index()`: `StyledDocument.styles: Vec<Option<ComputedStyle>>`
  (`crates/lode-css/src/lib.rs`) and the cascade's `extras` (`cascade.rs`). Layout boxes and text
  fragments store `NodeId`.
- `Node.data` is a public field; `Document::data_mut` and `element_mut` are public. The only
  current mutating caller outside `lode-dom` is the tree builder's `merge_attrs`
  (`crates/lode-html/src/tree_builder.rs`).
- Every change is a full pipeline run (`View::build_page` in `crates/lodestone/src/lib.rs`).
  `View::resize` re-runs `lode_layout::layout` and `build_display_list`, not the cascade.
- Layout coordinates are absolute document pixels (`crates/lode-layout/src/lib.rs`), and inline
  layout reshapes every segment on every layout (`shape_segment` in `inline.rs`).

**Measured baseline** (2026-12-05 review; re-measured by step 0 on 2026-12-06, see
[../ENGINE_TESTING.md](../ENGINE_TESTING.md) "Resize timings": shaping is 80 percent of a resize): resize relayout of a
5.4 MB page took **6.9 s**; a 540 KB page **0.5 s**. (Correction from step 0: `View::resize` does recompute styles, because viewport units and media queries
depend on the size; the cascade is 7 to 8 percent of a resize.) Ten times the input cost about fourteen times the time. Where
the time goes (box generation, whitespace, shaping, line breaking, block layout, display list) has
not been measured; step 0 below does that before any optimisation is chosen.

## 2. Node ids and liveness

### Options

| Option | Pros | Cons |
|---|---|---|
| A. Never reuse, no compaction (today) | Simplest; ids are permanent | Unbounded growth: a page replacing `innerHTML` every second leaks forever |
| B. Free list + generation (chosen) | Bounded memory; stale handles detectable in O(1); side tables stay `Vec`s | `NodeId` grows to 8 bytes; every external access must be checked |
| C. Never reuse + periodic compaction (renumbering) | 4-byte ids | Every id held anywhere (styles, layout, JS wrappers, focus, pending image loads) must be remapped; needs an indirection table, which is B with extra steps |

`NodeId` becomes `{ index: u32, gen: u32 }`. Freeing a slot bumps its generation and pushes it on
the free list; `create_*` pops from the free list. A wrapped generation (2^32 reuses of one slot)
retires the slot instead of reusing it.

Access API: `Document::get(id) -> Option<&Node>` (checked) for anything that may hold an id across a
mutation (JS bindings, the focused element, hover target, pending loads). `Document::node(id)` keeps
panicking on a stale id and is for pipeline code that derived the id from the tree in the same pass.

### Side tables (I2)

`StyledDocument` and future per-node tables store `(gen, T)`. `get(id)` returns `None` when the
generations differ, so a reused slot never shows its previous owner's style. Cost: 4 bytes per
entry. The alternative, having `Document` publish a "freed" list that every table must process, was
rejected: one forgotten consumer is a silent use-after-free of data. Layout and display lists are
rebuilt from the tree and do not outlive a rendering update, so they need no check. Anything that
does (hover, focus, image-load targets) holds a checked id.

### Who owns liveness (I3)

The `Document` owns every node. A node is live if its connected component contains the document
node, or any node in it is **pinned**. Pins are counted per slot and come from:

- the engine (focused element, `<img>` with a load in flight, a running event dispatch path);
- JS wrappers (phase 7): creating the wrapper for a node pins it; the wrapper's finalizer unpins.

A component, not a node, is the unit: from a wrapped detached node, script can reach its parent and
children, so the whole detached tree must stay. `Document::collect()` runs at the end of a task when
detached-node bytes exceed a threshold: it finds detached components with zero pins and frees all
their slots.

### JS wrappers

- A per-document weak map `slot -> wrapper` gives identity (`a.firstChild === a.firstChild`).
  Wrappers hold the `NodeId`; every binding call goes through `Document::get` and throws on a stale id
  (which should not happen while the wrapper pins the node).
- Cross-heap cycles: if Rust held strong references to JS objects (listeners) on nodes, and those
  closures referenced the node's wrapper, neither GC could collect the cycle. Rule: **event
  listeners and expandos live on the JS side** (in the wrapper or a JS-side weak map), so these
  cycles stay inside one GC. Rust keeps strong roots only for wrappers of *attached* nodes that
  carry JS state, so listeners survive while script holds no reference; detaching a component
  releases those roots.

### JS engine (I4)

| Engine | Licence, language | For | Against |
|---|---|---|---|
| Boa | MIT OR Unlicense, pure Rust | No C toolchain; tracing GC (`boa_gc`) with `Trace` derives fits pins and weak maps; same safety story as the rest of the workspace | Much slower than JIT engines; conformance below the big engines; API still moving; whether it has an execution interrupt for runaway scripts must be checked |
| QuickJS via rquickjs | MIT, C | Small, mature, fast startup, interrupt handler exists | C memory-safety risk on hostile input (QuickJS has had CVEs); needs a C compiler; refcount + cycle collector interacts differently with pins; `unsafe` boundary must live in a separate crate exempt from `forbid(unsafe_code)` |
| V8 (rusty_v8) | BSD, C++ | Fastest, most conformant | Rejected: Chromium-adjacent (against D8's intent), very large prebuilt binaries, huge build |

Recommendation: Boa, gated by an evaluation in early phase 7 (startup time, a DOM micro-benchmark,
memory per wrapper, an interrupt or fuel mechanism). The DOM side (checked ids, pins, weak wrapper
map, JS-side listeners) is engine-neutral so a switch rewrites only the bindings crate.

## 3. Mutation API and invalidation

### API (I5)

`Node.data` becomes private; `data_mut` and `element_mut` become crate-private. New methods:
`set_attribute`, `remove_attribute`, `set_text` (text and comment data), plus the existing
`append_child`, `insert_before`, `detach`. Each appends a record:

```rust
pub enum Mutation {
    Attribute { node: NodeId, name: LocalName },
    Text { node: NodeId },
    Children { parent: NodeId, added: SmallList<NodeId>, removed: SmallList<NodeId> },
}
```

The parser does not log: logging starts after the initial parse (or after `merge_attrs` moves to a
crate-private parser API). The log is bounded: past `max(1024, nodes / 8)` records it collapses to
"everything dirty". A log rather than dirty bits inside `lode-dom` keeps the DOM ignorant of style
rules; the style crate decides what an attribute change invalidates. JS `MutationObserver` needs
the same records later.

### Dirty state (owned by `lodestone`'s page)

Per-node bits in a side table: `STYLE_SELF`, `STYLE_SUBTREE`, `STYLE_DESCENDANT` (some descendant is
dirty; set up the ancestor chain so traversal can skip clean subtrees), `BOX_TREE` (box generation
must re-run for this subtree), `LAYOUT_SELF`, `LAYOUT_DESCENDANT`. Paint has no per-node bit: any
paint change rebuilds the display list, which is linear and has no shaping.

Mapping from mutations (conservative for the current selector subset: descendant and child
combinators, `:first-child`, no `+`/`~`):

| Mutation | Invalidation |
|---|---|
| `style` attribute | `STYLE_SELF` |
| `class`, `id`, other attribute | `STYLE_SUBTREE` on the element (descendant selectors may depend on it). Later: only `STYLE_SELF` when the rule index shows the name never appears in a non-rightmost compound. |
| Text change | `LAYOUT_SELF` on the containing block; `STYLE_SUBTREE` if the parent is `<style>` (sheet change) |
| Insert/remove | `STYLE_SUBTREE` + `BOX_TREE` on the inserted node / parent; `STYLE_SELF` on the old and new first element child (`:first-child`) |
| `<style>`/`<link>` added, removed or loaded | Full restyle |

### Incremental restyle (I6)

`lode_css::restyle(doc, sheets, &mut StyledDocument, dirty) -> RestyleOutcome`:

1. For each dirty root in tree order, rebuild the ancestor path and Bloom filter by walking
   ancestors (O(depth)), then run the existing per-element cascade (`cascade::run` body) for the
   root.
2. Descend: a child is recomputed if it is dirty, its parent's inherited properties changed, or the
   root is `STYLE_SUBTREE`. Otherwise skip the child's subtree.
3. Compare old and new `ComputedStyle` and classify: **paint** (`color`, `background_color`,
   `border_color`), **box tree** (`display`), otherwise **layout**. Record per node.

Caching cascaded declarations (to skip re-matching on inheritance-only changes) waits until
measurements show matching dominates.

### Incremental relayout (I7)

Two obstacles in today's layout make fine-grained relayout expensive:

1. **Absolute coordinates.** Moving a box rewrites every descendant. Proposal: `LayoutBox` stores
   its border-box origin relative to its parent's content box; `build_display_list` and `hit_test`
   accumulate offsets during their (already iterative) walks. Shifting the siblings after a box
   that grew becomes O(siblings), not O(their subtrees). This changes the layout contract and every
   layout test that reads absolute positions.
2. **No identity across layouts.** Proposal: keep the previous `LayoutTree` and a per-box cache
   keyed by its inputs `(containing block width, definite height, incoming collapsed margin)`. A
   clean box with an equal key reuses its result.

Algorithm: re-run box generation only for `BOX_TREE` subtrees. Lay out each dirty box in its old
constraints. If its margin-box height and outgoing collapsed margin are unchanged, stop. Otherwise
the parent re-places its children (reusing cached children) and the change walks up. A **layout
boundary** is a box whose size cannot depend on its content: in today's subset, a block with
`px` width and height. Few pages have them, so the walk often reaches the root, but along the way
it costs O(children per ancestor), not O(document).

**Resize is different.** A viewport width change invalidates nearly every box, so per-box caching
does not help. What should help is caching work that does not depend on width: shaped segments and
whitespace processing per text node. Line breaking then sums cached widths. A
`LayoutCache` owned by the page and passed to `layout` holds them, keyed by `(NodeId, gen, font,
size)` with text-change invalidation from the log. Kerning is already lost across break points
(roadmap, Text), so caching per segment changes no output. Step 0 confirmed it: shaping is 80
percent of a resize.

**As built (step 3).** The key is `(node index, offset of the slice in its paragraph, font, size,
letter-spacing, word-spacing, direction)` and an entry is used only when its stored text equals the
text being shaped, so correctness does not depend on invalidation (there is no `gen` and no
mutation log yet; a rebuilt document gets a new empty cache, a resize keeps it). Only shaping is
cached; white-space processing (1.5 percent) is not. The cache is capped at 64 MiB, so a 5.4 MB
page is cached only for its first 40 percent and its resize is 4.1 s instead of 5.0 s; reaching
the 1 s target there needs a smaller per-word footprint (or a larger cap), and then the remaining
cascade (0.35 s) and line filling (1.2 s) dominate.

Full relayout stays the fallback and the reference: every incremental path is tested against it.
Targets, to confirm after step 0: resize of the 540 KB page under 100 ms; of the 5.4 MB page under
1 s. Interactive resize coalesces to the last size per `pump()`.

**As built (step 2).**

- `lode-dom`: `Document::enable_mutation_log()` (off after `Document::new()`; `lodestone` turns it
  on right after the parse), `take_mutations() -> MutationBatch { records, overflowed }`,
  `has_pending_mutations()`, `mutation_log_cap() = max(1024, nodes / 8)`. `Mutation` is
  `#[non_exhaustive]`: `Attribute { node, name: String }` (no `LocalName` type exists),
  `Text { node }`, `Children { parent, added: Vec<NodeId>, removed: Vec<NodeId> }` (a `Vec`, not a
  `SmallList`; the log is bounded). `set_attribute`, `remove_attribute`, `set_text`,
  `append_child`, `insert_before` and `detach` record; moving a node records the old and the new
  parent separately. Setting an attribute or text to the value it already has, removing an absent
  attribute and a failed insertion record nothing. Past the cap the records are freed and the batch
  says `overflowed`: the consumer marks everything dirty. The mutation methods and `detach` no
  longer panic on an id outside the arena; `Document::get` and `Document::id_at(index)` are the
  checked accessors. Generations do not exist yet (step 4), so an in-range id from another
  document is not detected.
- `lodestone` (`dirty.rs`): `DirtySet` with the bits from the design (`STYLE_SELF`,
  `STYLE_SUBTREE`, `STYLE_DESCENDANT`, `BOX_TREE`, `LAYOUT_SELF`, `LAYOUT_DESCENDANT`) and the
  mapping table. Mutations of nodes outside the document tree (a detached subtree) and of
  comments are ignored. A `<style>` or `<link>` (attribute change, text change, insertion or
  removal of one or of a subtree containing one) sets "everything dirty" and re-collects the author
  sheets; text changes mark `LAYOUT_SELF` on the parent element (not the containing block: layout
  reruns for the whole document anyway).
- `View::flush_rendering()` (private) runs in `pump()` and `render()` (and before a `resize`): it
  absorbs the log, and if nothing is dirty it returns without work. Otherwise, with any style bit
  (or a container-query document) it restyles the whole document and lays out, once however many
  mutations arrived; with layout bits only (text changed) it keeps the styles and runs layout
  alone. Either way the display list is rebuilt once. There is no paint-only flush: no mutation
  maps to "paint only" before step 6 (a change to `color` is only known to be paint-only after a
  restyle). A `TitleChanged` event is queued when a mutation changes the title.
- `LayoutCache` is kept across flushes (as across a resize). Its entries are verified by text
  equality, so a stale entry can never be used, and so keeping it is safe whatever the log says;
  `LayoutCache::forget_nodes` drops the entries of the nodes whose text changed to free memory (the
  arenas keep their bytes, which still count against the 64 MiB cap).
- `View::mutate(|editor| ...)` is the embedder and test interface: `DomEditor` takes and returns
  `NodeHandle`s (arena indices) and offers lookup (`element_by_id`, `elements_by_tag`, `children`,
  `text_content`), `create_element`, `create_text`, `set_attribute`, `remove_attribute`,
  `set_text`, `append_child`, `insert_before` and `detach`. A bad handle makes a call fail and never
  panics. After the closure the view is marked dirty and the waker called. `render()` is `&mut self`.
- `View::debug_counters()` returns `DebugCounters { restyles, relayouts, display_list_builds }`
  (`#[non_exhaustive]`), counting what the view ran for a load, a resize or a flush.

### Coalescing (I8)

Mutations and resource arrivals only mark dirty state. One **rendering update** (restyle, box
generation, relayout, display list) runs per `pump()` and in `render()`, which becomes `&mut self`
so it can flush (rejected alternative: keep `&self` and render stale content when the embedder
forgets to pump). Script layout queries (`offsetHeight`, `getBoundingClientRect`) force the same
update synchronously, which is why it is one function, `flush_rendering()`.

## 4. Event loop for scripts (I9)

Mapped onto the phase 6 API ([PHASE6_NETWORK_INPUT.md](PHASE6_NETWORK_INPUT.md)):

`View::pump(now) -> PumpStatus { next_wakeup: Option<Instant>, wants_frame: bool }`

1. Move worker results into task queues (networking source) and queued input into the
   user-interaction source.
2. Move due timers into the timer source.
3. Run tasks, input first, until the queues are empty or an 8 ms budget is used. After each task,
   run a **microtask checkpoint** (promise jobs, later `MutationObserver` delivery).
4. Optionally `Document::collect()`.
5. Return when the next timer is due and whether a frame is wanted; the embedder schedules
   accordingly. `FrameInvalidated` means "a rendering opportunity is wanted".

`View::render()` runs the **rendering steps**: `requestAnimationFrame` callbacks (each followed by a
microtask checkpoint), `flush_rendering()`, then rasterization.

Rules: scripts run on the embedder thread inside `pump()`/`render()` while the view is borrowed.
Anything that reaches the embedder (navigation, `window.open`, `alert`, permissions) becomes a
queued request or event, never a direct call, preserving the "no re-entry while borrowed" rule.
Runaway scripts are stopped by the engine's interrupt or fuel mechanism; a missing one blocks
untrusted content.

## 5. Migration plan

| Step | Change | Tests / evidence |
|---|---|---|
| 0 (**done**) | Timing breakdown of the resize path (`lode-shell --timings`, or a bench) on the 540 KB and 5.4 MB pages | Numbers recorded in ENGINE_TESTING; decides step 3's priority. Done: `lode-shell --timings` (generated pages, `lode_layout::LayoutTimings`, `Engine::time_resize`); shaping is 80 percent of a resize, so step 3 is the priority |
| 1 (**smallest first step**, **done**) | Make `Node.data` private; `data_mut`/`element_mut` crate-private; add `set_attribute`, `remove_attribute`, `set_text`; `merge_attrs` became the public `merge_attrs_if_absent` (and `append_text_data` serves the parser). No behaviour change. | Existing 226 tests pass; unit tests for the new methods |
| 2 (**done**) | Mutation log (off during parse, bounded); `DirtySet` in `lodestone`; one coalesced rendering update per `pump()`; phase 6 sheet/image arrivals use it | Two arrivals in one pump → one restyle (debug counters). Done, see "As built (step 2)" below; the sheet and image arrivals will use it when M3.6 and M3.7 land |
| 3 (**done**, shaping only) | `LayoutCache` for shaping and whitespace; resize uses it | Pixel-identical reftests; step 0 timing re-run. Done: `lode_layout::LayoutCache` (64 MiB cap) caches shaped slices, owned by the `View`'s page, kept on resize, dropped on rebuild; 540 KB resize 514 to 175 ms; all 17 demo pages byte-identical with `--png`. White-space processing is not cached: it is 1.5 percent of a resize |
| 4 | `NodeId { index, gen }`, free list, checked `get`, generation-tagged `StyledDocument`; `Document::collect()` with engine pins | Stale id after free reads `None`; reused slot never shows the old style; collection keeps pinned components |
| 5 | Parent-relative layout coordinates (contract change) | Reftests byte-identical; layout tests ported |
| 6 | Incremental restyle with change kinds; paint-only fast path skips layout | Differential test: random mutation sequences, incremental styles equal full restyle |
| 7 | Box-tree reuse and per-box layout cache | Differential test against full layout (boxes and display list equal) |
| 8 (phase 7) | `lode-js` on Boa: wrappers, pins, weak map, event loop, forced layout | Evaluation report; GC tests for wrapper identity and detached-tree collection |

Steps 1 to 3 pay off in phase 6 already. Step 5 must precede step 7.

## 6. Risks

- **Stale caches** are the main correctness risk of incremental work. Mitigation: differential
  tests and a debug option that runs the full pipeline after every incremental update and compares.
- **Contract churn**: steps 4, 5 and 7 touch the CONTRACT types and most of
  `crates/lode-layout/src/tests.rs` (about 1500 lines).
- **Memory**: 8-byte ids, generation tags, the shaping cache and the kept layout tree.
- **Cross-heap leaks** if any Rust code stores strong JS references outside the documented roots.
- **Boa performance or missing interrupt** could force QuickJS, which brings C and `unsafe`.
- **The resize hypothesis may be wrong**; step 0 exists so effort goes where the time is.

## Answered questions (2026-12-06)

The owner left the JavaScript engine and the process model to the lead (D11 and D12 in
[../DECISIONS.md](../DECISIONS.md)). The former open questions are settled as follows. The owner
can still change a policy answer.

1. An 8-byte `NodeId { index, gen }` is accepted. Detecting a stale handle is worth 4 bytes per id.
2. Boa is the phase 7 engine, subject to the evaluation gate. QuickJS through rquickjs is the
   fallback, in a separate crate that is exempt from `forbid(unsafe_code)` (D11).
3. The resize targets stand: 540 KB under 100 ms, 5.4 MB under 1 s. After step 3 the generated
   540 KB page takes 175 ms (ENGINE_TESTING, "Resize timings"), so the targets are not met yet.
4. `View::render()` may become `&mut self` when step 2 lands. The API is pre-1.0 and has no
   external users besides the shell.
5. `alert`, `confirm` and `prompt` become queued embedder requests in phase 7. The script waits
   for the answer at the next task boundary instead of blocking the engine thread. The exact
   shape is decided with the event loop.
6. Detached-node collection waits for phase 7. In phase 6 only the parser and the embedder
   mutate the tree, so there is little to collect, and a navigation drops the whole document.
