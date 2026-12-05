//! A persistent (immutable, structurally shared) map from custom property names to their
//! computed values, used for the inherited custom properties of each element.
//!
//! Custom properties inherit, so most elements have exactly their parent's map. Copying a
//! map per element would make `n` nested elements with `v` inherited variables cost
//! `O(n * v)` memory, and `O(n^2)` when every level adds a variable. Instead the map is a
//! hash array mapped trie (16-way branching on 64-bit hashes) behind [`Arc`]s:
//!
//! - Cloning a map (an element that declares no custom property) is one reference-count
//!   increment.
//! - Inserting copies only the path from the root to the changed leaf (at most 17 nodes of at
//!   most 16 children each), and nodes the map owns exclusively are updated in place, so
//!   building a fresh map of `k` entries costs `O(k)` nodes.
//! - Lookups walk at most 16 branch levels.
//!
//! Keys are hashed with a per-style-computation [`RandomState`](std::hash::RandomState), so a
//! page cannot choose names that collide (hash collisions would degrade a leaf to a linear
//! list). Values are [`Slot`]s: `None` is the guaranteed-invalid value, stored explicitly so an
//! element can shadow a valid inherited value (for example with `--x: initial`).

use std::sync::Arc;

use crate::tokenizer::Token;

/// A computed custom property value: its token sequence, or `None` for the guaranteed-invalid
/// value.
pub(crate) type Slot = Option<Arc<[Token]>>;

const BITS: u32 = 4;
const MASK: u64 = (1 << BITS) - 1;

#[derive(Clone, Debug)]
enum Node {
    Leaf {
        hash: u64,
        key: Arc<str>,
        value: Slot,
    },
    /// Several keys with the same full 64-bit hash.
    Collision {
        hash: u64,
        entries: Vec<(Arc<str>, Slot)>,
    },
    Branch {
        bitmap: u16,
        children: Vec<Arc<Node>>,
    },
}

impl Node {
    fn hash(&self) -> Option<u64> {
        match self {
            Node::Leaf { hash, .. } | Node::Collision { hash, .. } => Some(*hash),
            Node::Branch { .. } => None,
        }
    }
}

/// The 4-bit chunk of `hash` used at `shift`. Shifts of 64 and more give 0 (never reached for
/// distinct hashes, which always differ in some chunk below 64 bits).
fn chunk(hash: u64, shift: u32) -> u32 {
    (hash.checked_shr(shift).unwrap_or(0) & MASK) as u32
}

/// A persistent map of custom property values. See the module documentation.
#[derive(Clone, Debug, Default)]
pub(crate) struct VarMap {
    root: Option<Arc<Node>>,
    len: usize,
}

impl VarMap {
    /// Number of entries, guaranteed-invalid shadows included.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// True when both maps share the same root (the cheap clone of an element that declares
    /// no custom property).
    #[cfg(test)]
    pub(crate) fn ptr_eq(&self, other: &VarMap) -> bool {
        match (&self.root, &other.root) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }

    /// The entry for `key` (whose hash is `hash`), if any.
    pub(crate) fn get(&self, hash: u64, key: &str) -> Option<&Slot> {
        let mut node: &Node = self.root.as_deref()?;
        let mut shift = 0u32;
        loop {
            match node {
                Node::Leaf {
                    hash: h,
                    key: k,
                    value,
                } => {
                    return (*h == hash && &**k == key).then_some(value);
                }
                Node::Collision { hash: h, entries } => {
                    if *h != hash {
                        return None;
                    }
                    return entries.iter().find(|(k, _)| &**k == key).map(|(_, v)| v);
                }
                Node::Branch { bitmap, children } => {
                    let bit = 1u16 << chunk(hash, shift);
                    if bitmap & bit == 0 {
                        return None;
                    }
                    let idx = (bitmap & (bit - 1)).count_ones() as usize;
                    node = children.get(idx)?;
                    shift += BITS;
                }
            }
        }
    }

    /// Inserts or replaces `key`. `nodes_allocated` is increased by the number of trie nodes
    /// created or copied (a memory proxy for tests and budgets).
    pub(crate) fn insert(
        &mut self,
        hash: u64,
        key: Arc<str>,
        value: Slot,
        nodes_allocated: &mut u64,
    ) {
        match &mut self.root {
            None => {
                *nodes_allocated += 1;
                self.root = Some(Arc::new(Node::Leaf { hash, key, value }));
                self.len = 1;
            }
            Some(root) => {
                if insert_at(root, 0, hash, key, value, nodes_allocated) {
                    self.len += 1;
                }
            }
        }
    }
}

/// Inserts into the subtree at `node` (at depth `shift / BITS`). Returns true when a new key
/// was added (false when an existing key was replaced). The recursion depth is at most 17.
fn insert_at(
    node: &mut Arc<Node>,
    shift: u32,
    hash: u64,
    key: Arc<str>,
    value: Slot,
    nodes_allocated: &mut u64,
) -> bool {
    if let Some(h) = node.hash()
        && h != hash
    {
        // A leaf or collision list with a different hash: split into branches. The old node
        // is moved, not copied.
        *nodes_allocated += 1;
        let new_leaf = Arc::new(Node::Leaf { hash, key, value });
        let old = node.clone();
        *node = merge(old, h, new_leaf, hash, shift, nodes_allocated);
        return true;
    }
    if Arc::get_mut(node).is_none() {
        // Shared with another map: `make_mut` below copies this node (shallowly).
        *nodes_allocated += 1;
    }
    let node = Arc::make_mut(node);
    if let Node::Leaf {
        key: k, value: v, ..
    } = node
    {
        if *k == key {
            *v = value;
            return false;
        }
        let entries = vec![(k.clone(), v.clone()), (key, value)];
        *node = Node::Collision { hash, entries };
        return true;
    }
    match node {
        Node::Leaf { .. } => false,
        Node::Collision { entries, .. } => {
            if let Some(e) = entries.iter_mut().find(|(k, _)| *k == key) {
                e.1 = value;
                false
            } else {
                entries.push((key, value));
                true
            }
        }
        Node::Branch { bitmap, children } => {
            let bit = 1u16 << chunk(hash, shift);
            let idx = (*bitmap & (bit - 1)).count_ones() as usize;
            if *bitmap & bit != 0
                && let Some(child) = children.get_mut(idx)
            {
                insert_at(child, shift + BITS, hash, key, value, nodes_allocated)
            } else {
                *nodes_allocated += 1;
                *bitmap |= bit;
                let at = idx.min(children.len());
                children.insert(at, Arc::new(Node::Leaf { hash, key, value }));
                true
            }
        }
    }
}

/// Builds the smallest subtree holding `a` and `b`, whose (distinct) hashes are `ha` and `hb`.
fn merge(
    a: Arc<Node>,
    ha: u64,
    b: Arc<Node>,
    hb: u64,
    shift: u32,
    nodes_allocated: &mut u64,
) -> Arc<Node> {
    *nodes_allocated += 1;
    let (ca, cb) = (chunk(ha, shift), chunk(hb, shift));
    if ca == cb && shift < 64 {
        let child = merge(a, ha, b, hb, shift + BITS, nodes_allocated);
        return Arc::new(Node::Branch {
            bitmap: 1 << ca,
            children: vec![child],
        });
    }
    // Distinct hashes differ in some chunk below bit 64, so `ca != cb` here. If they did not
    // (impossible), the branch would hold two children under one bit: lookups could miss `b`
    // but never index out of bounds or panic.
    let bitmap = (1u16 << ca) | (1u16 << cb);
    let children = if ca < cb { vec![a, b] } else { vec![b, a] };
    Arc::new(Node::Branch { bitmap, children })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, RandomState};

    fn val(s: &str) -> Slot {
        Some(Arc::from(vec![Token::Ident(s.into())]))
    }

    #[test]
    fn insert_get_replace_and_share() {
        let rs = RandomState::new();
        let h = |k: &str| rs.hash_one(k);
        let mut nodes = 0;
        let mut a = VarMap::default();
        for i in 0..2000 {
            let k = format!("--v{i}");
            a.insert(h(&k), Arc::from(k.as_str()), val(&k), &mut nodes);
        }
        assert_eq!(a.len(), 2000);
        // Building a fresh map allocates O(entries) nodes, not O(entries * depth * width).
        assert!(nodes < 2000 * 4, "{nodes}");
        let b = a.clone();
        assert!(a.ptr_eq(&b));
        let mut c = a.clone();
        let before = nodes;
        c.insert(h("--v5"), Arc::from("--v5"), None, &mut nodes);
        c.insert(h("--new"), Arc::from("--new"), val("n"), &mut nodes);
        // Path copying: a handful of nodes per insert into a shared map.
        assert!(nodes - before <= 2 * 18, "{}", nodes - before);
        assert_eq!(c.len(), 2001);
        for i in 0..2000 {
            let k = format!("--v{i}");
            assert_eq!(a.get(h(&k), &k), Some(&val(&k)));
        }
        assert_eq!(c.get(h("--v5"), "--v5"), Some(&None));
        assert_eq!(a.get(h("--v5"), "--v5"), Some(&val("--v5")));
        assert_eq!(c.get(h("--new"), "--new"), Some(&val("n")));
        assert_eq!(a.get(h("--new"), "--new"), None);
        assert_eq!(c.get(h("--v7"), "--v7"), Some(&val("--v7")));
    }

    #[test]
    fn full_hash_collisions_are_kept_apart() {
        let mut nodes = 0;
        let mut m = VarMap::default();
        for i in 0..50 {
            let k = format!("--c{i}");
            m.insert(42, Arc::from(k.as_str()), val(&k), &mut nodes);
        }
        m.insert(43, Arc::from("--other"), val("o"), &mut nodes);
        m.insert(42 | (1 << 63), Arc::from("--high"), val("h"), &mut nodes);
        assert_eq!(m.len(), 52);
        for i in 0..50 {
            let k = format!("--c{i}");
            assert_eq!(m.get(42, &k), Some(&val(&k)));
        }
        assert_eq!(m.get(42, "--missing"), None);
        assert_eq!(m.get(43, "--other"), Some(&val("o")));
        assert_eq!(m.get(42 | (1 << 63), "--high"), Some(&val("h")));
        m.insert(42, Arc::from("--c3"), None, &mut nodes);
        assert_eq!(m.get(42, "--c3"), Some(&None));
        assert_eq!(m.len(), 52);
    }
}
