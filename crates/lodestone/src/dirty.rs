//! Dirty bits for one page, filled from the document's mutation log and consumed by one
//! coalesced rendering update (`View::flush_rendering`). See
//! `docs/design/INVALIDATION_AND_NODE_IDS.md`, "Mutation API and invalidation" and "Coalescing".
//!
//! There is no incremental restyle yet (step 6), so any style bit means "restyle the whole
//! document and lay it out again", once per flush however many mutations arrived. The per-node
//! bits are kept anyway: they are what the incremental restyle will walk, and they already tell
//! a text-only flush (layout bits only) from a restyle.

use std::collections::HashSet;

use lode_dom::{Document, Mutation, MutationBatch, NodeData, NodeId};

/// This element's own style must be recomputed (its `style` attribute changed).
pub(crate) const STYLE_SELF: u8 = 1;
/// This element and everything below it must be restyled (a selector may depend on it).
pub(crate) const STYLE_SUBTREE: u8 = 2;
/// Some descendant has a style bit, so traversals cannot skip this subtree.
pub(crate) const STYLE_DESCENDANT: u8 = 4;
/// Box generation must run again for this subtree (children were inserted or removed).
pub(crate) const BOX_TREE: u8 = 8;
/// This box's layout must be redone (its text changed).
pub(crate) const LAYOUT_SELF: u8 = 16;
/// Some descendant has a layout bit.
pub(crate) const LAYOUT_DESCENDANT: u8 = 32;

/// Bits that need the cascade to run again.
const STYLE_BITS: u8 = STYLE_SELF | STYLE_SUBTREE;
/// Bits that are caused by a mutation of the node itself (not "something below").
const OWN_BITS: u8 = STYLE_BITS | BOX_TREE | LAYOUT_SELF;

#[derive(Default)]
pub(crate) struct DirtySet {
    /// Per node (by arena index), grown on demand.
    bits: Vec<u8>,
    /// Union of the own bits set since the last clear: lets the common questions skip the table.
    seen: u8,
    /// Everything is dirty: the log overflowed or the sheets changed.
    everything: bool,
    /// A `<style>` or `<link>` element, its text, or its attributes changed: the author sheets
    /// must be collected again.
    sheets: bool,
    /// Arena indices of text nodes whose data changed, for the layout cache.
    text: HashSet<u32>,
}

impl DirtySet {
    pub(crate) fn is_clean(&self) -> bool {
        !self.everything && !self.sheets && self.seen == 0
    }

    pub(crate) fn needs_restyle(&self) -> bool {
        self.everything || self.sheets || self.seen & (STYLE_BITS | BOX_TREE) != 0
    }

    pub(crate) fn sheets_dirty(&self) -> bool {
        self.sheets
    }

    /// The bits of `node` (0 for a node never marked).
    #[cfg(test)]
    pub(crate) fn bits(&self, node: NodeId) -> u8 {
        self.bits.get(node.index()).copied().unwrap_or(0)
    }

    /// Takes the indices of the nodes whose text changed.
    pub(crate) fn take_text(&mut self) -> HashSet<u32> {
        std::mem::take(&mut self.text)
    }

    pub(crate) fn clear(&mut self) {
        self.bits.fill(0);
        self.seen = 0;
        self.everything = false;
        self.sheets = false;
        self.text.clear();
    }

    /// Marks `node` with `bits` and sets the matching `*_DESCENDANT` bit on its ancestors, stopping
    /// at the first ancestor that already has it.
    fn mark(&mut self, doc: &Document, node: NodeId, bits: u8) {
        if self.bits.len() < doc.len() {
            self.bits.resize(doc.len(), 0);
        }
        self.bits[node.index()] |= bits;
        self.seen |= bits & OWN_BITS;
        let mut up = 0;
        if bits & (STYLE_BITS | BOX_TREE) != 0 {
            up |= STYLE_DESCENDANT;
        }
        if bits & (BOX_TREE | LAYOUT_SELF) != 0 {
            up |= LAYOUT_DESCENDANT;
        }
        let mut cur = doc.get(node).and_then(|n| n.parent());
        while let Some(a) = cur {
            let b = &mut self.bits[a.index()];
            if *b & up == up {
                break;
            }
            *b |= up;
            cur = doc.get(a).and_then(|n| n.parent());
        }
    }

    /// Requests a layout pass (no restyle) although no mutation happened, for an image that
    /// arrived: the page's [`crate::images`] map changed under the existing styles.
    pub(crate) fn relayout(&mut self, doc: &Document) {
        self.mark(doc, doc.root(), LAYOUT_SELF);
    }

    /// Requests collecting the author sheets again (and the restyle that follows) although no
    /// mutation happened, for an external stylesheet that arrived or was given up.
    pub(crate) fn sheets_changed(&mut self) {
        self.sheets = true;
    }

    fn everything(&mut self) {
        self.everything = true;
        self.sheets = true;
    }

    /// Turns the records of `batch` into dirty bits. Mutations of nodes that are not in the
    /// document tree any more (a detached subtree being edited) are ignored: nothing renders them.
    pub(crate) fn absorb(&mut self, doc: &Document, batch: &MutationBatch) {
        if batch.overflowed {
            self.everything();
            return;
        }
        for m in &batch.records {
            match m {
                Mutation::Attribute { node, name } => {
                    if !connected(doc, *node) {
                        continue;
                    }
                    if is_sheet_source(doc, *node) {
                        self.everything();
                    } else if name == "style" {
                        self.mark(doc, *node, STYLE_SELF);
                    } else {
                        // `class`, `id` and the rest: a descendant combinator may depend on them.
                        self.mark(doc, *node, STYLE_SUBTREE);
                    }
                }
                Mutation::State { node } => {
                    // `:hover` / `:active` rules can restyle the element and anything a
                    // combinator reaches from it.
                    if connected(doc, *node) {
                        self.mark(doc, *node, STYLE_SUBTREE);
                    }
                }
                Mutation::Text { node } => {
                    if !connected(doc, *node) {
                        continue;
                    }
                    // A comment renders nothing; text under `<style>` is a sheet.
                    let Some(n) = doc.get(*node) else { continue };
                    if !matches!(n.data(), NodeData::Text(_)) {
                        continue;
                    }
                    let Some(parent) = n.parent() else { continue };
                    if doc.is_element(parent, "style") {
                        self.everything();
                    } else {
                        // The design says "the containing block"; layout reruns for the whole
                        // document anyway, so the parent element is as good a mark.
                        self.mark(doc, parent, LAYOUT_SELF);
                        self.text
                            .insert(u32::try_from(node.index()).unwrap_or(u32::MAX));
                    }
                }
                Mutation::Children {
                    parent,
                    added,
                    removed,
                } => {
                    if !connected(doc, *parent) {
                        continue;
                    }
                    // `:first-child` and friends depend on the siblings, so the parent's whole
                    // subtree is restyled (design table: "STYLE_SUBTREE + BOX_TREE").
                    self.mark(doc, *parent, STYLE_SUBTREE | BOX_TREE);
                    if is_sheet_source(doc, *parent)
                        || added
                            .iter()
                            .chain(removed)
                            .any(|n| contains_sheet_source(doc, *n))
                    {
                        self.everything();
                    }
                }
                // `Mutation` is non_exhaustive: an unknown kind is treated as "anything changed".
                _ => self.everything(),
            }
        }
    }
}

/// Whether `node` is in the document tree (its ancestors reach the document node).
fn connected(doc: &Document, node: NodeId) -> bool {
    let mut cur = node;
    loop {
        match doc.get(cur) {
            None => return false,
            Some(n) => match n.parent() {
                Some(p) => cur = p,
                None => return cur == doc.root(),
            },
        }
    }
}

fn is_sheet_source(doc: &Document, node: NodeId) -> bool {
    doc.get(node).is_some()
        && (doc.is_element(node, "style")
            || doc.is_element(node, "link")
            || doc.is_element(node, "base"))
}

/// Whether `node` or one of its descendants is a `<style>`, `<link>` or `<base>`.
fn contains_sheet_source(doc: &Document, node: NodeId) -> bool {
    doc.get(node).is_some()
        && (is_sheet_source(doc, node) || doc.descendants(node).any(|n| is_sheet_source(doc, n)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> (Document, NodeId, NodeId, NodeId, NodeId) {
        let mut d = Document::new();
        let html = d.create_element("html", vec![]);
        let body = d.create_element("body", vec![]);
        let div = d.create_element("div", vec![]);
        let p = d.create_element("p", vec![]);
        d.append_child(d.root(), html).unwrap();
        d.append_child(html, body).unwrap();
        d.append_child(body, div).unwrap();
        d.append_child(div, p).unwrap();
        d.enable_mutation_log();
        (d, html, body, div, p)
    }

    fn dirty(d: &mut Document) -> DirtySet {
        let mut s = DirtySet::default();
        let batch = d.take_mutations();
        s.absorb(d, &batch);
        s
    }

    #[test]
    fn style_attribute_is_self_other_attributes_are_subtree() {
        let (mut d, html, body, div, p) = page();
        d.set_attribute(div, "style", "color: red");
        let s = dirty(&mut d);
        assert_eq!(s.bits(div), STYLE_SELF);
        assert_eq!(s.bits(p), 0);
        for a in [html, body] {
            assert_eq!(s.bits(a), STYLE_DESCENDANT, "ancestors know");
        }
        assert!(s.needs_restyle() && !s.is_clean());

        d.set_attribute(p, "class", "x");
        let s = dirty(&mut d);
        assert_eq!(s.bits(p), STYLE_SUBTREE);
        assert_eq!(s.bits(div), STYLE_DESCENDANT);
    }

    #[test]
    fn text_marks_layout_only_and_remembers_the_node() {
        let (mut d, _, body, div, _) = page();
        let t = d.create_text("a");
        d.append_child(div, t).unwrap();
        d.take_mutations();
        d.set_text(t, "b");
        let mut s = dirty(&mut d);
        assert_eq!(s.bits(div), LAYOUT_SELF);
        assert_eq!(s.bits(body), LAYOUT_DESCENDANT);
        assert!(
            !s.needs_restyle(),
            "text alone needs layout, not the cascade"
        );
        assert!(!s.is_clean());
        assert_eq!(s.take_text(), HashSet::from([t.index() as u32]));
        s.clear();
        assert!(s.is_clean());
        assert_eq!(s.bits(div), 0);
    }

    #[test]
    fn children_mark_the_parent_subtree_and_box_tree() {
        let (mut d, _, _, div, p) = page();
        let n = d.create_element("span", vec![]);
        d.append_child(div, n).unwrap();
        d.detach(p);
        let s = dirty(&mut d);
        assert_eq!(
            s.bits(div) & (STYLE_SUBTREE | BOX_TREE),
            STYLE_SUBTREE | BOX_TREE
        );
        assert!(s.needs_restyle());
    }

    #[test]
    fn style_and_link_changes_dirty_everything() {
        let (mut d, _, body, ..) = page();
        let style = d.create_element("style", vec![]);
        d.append_child(body, style).unwrap();
        assert!(dirty(&mut d).sheets_dirty(), "inserting a <style>");
        let t = d.create_text("p{}");
        d.append_child(style, t).unwrap();
        assert!(dirty(&mut d).sheets_dirty(), "children of <style>");
        d.set_text(t, "div{}");
        assert!(dirty(&mut d).sheets_dirty(), "text of <style>");
        let wrap = d.create_element("div", vec![]);
        d.append_child(wrap, style).unwrap();
        d.append_child(body, wrap).unwrap();
        d.take_mutations();
        d.detach(wrap);
        assert!(
            dirty(&mut d).sheets_dirty(),
            "removing a subtree with a <style>"
        );
        let link = d.create_element("link", vec![]);
        d.append_child(body, link).unwrap();
        d.take_mutations();
        d.set_attribute(link, "href", "a.css");
        assert!(dirty(&mut d).sheets_dirty(), "<link> attribute");
    }

    #[test]
    fn overflow_is_everything() {
        let (mut d, _, _, _, p) = page();
        for i in 0..=d.mutation_log_cap() {
            d.set_attribute(p, "data-i", i.to_string());
        }
        let s = dirty(&mut d);
        assert!(s.needs_restyle() && s.sheets_dirty());
    }

    #[test]
    fn detached_and_comment_mutations_are_ignored() {
        let (mut d, _, _, div, p) = page();
        let c = d.create_comment("x");
        d.append_child(div, c).unwrap();
        d.detach(p);
        d.take_mutations();
        d.set_attribute(p, "class", "x"); // detached
        let t = d.create_text("a");
        d.append_child(p, t).unwrap(); // detached parent
        d.set_text(t, "b");
        d.set_text(c, "y"); // comment
        let s = dirty(&mut d);
        assert!(s.is_clean());
    }
}
