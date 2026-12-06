//! The Lodestone document object model.
//!
//! Nodes live in an arena owned by [`Document`] and are addressed by [`NodeId`].
//! A node removed from the tree stays in the arena (detached) so that ids held
//! elsewhere never dangle; it can be re-inserted. There is no garbage collection
//! of detached nodes yet.
//!
//! HTML element and attribute names are stored lower-cased; elements in the SVG
//! and MathML namespaces keep the case the parser adjusted them to, and their
//! attributes may carry a namespace prefix (`xlink`, `xml`, `xmlns`).

pub mod forms;

use std::fmt;

/// Index of a node inside its [`Document`]'s arena.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct NodeId(u32);

impl NodeId {
    /// Position of the node in the arena; stable for the life of the document.
    /// Useful for side tables (`Vec<T>` indexed by node).
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl fmt::Debug for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// The namespace of an element (WHATWG HTML section 13.1.2).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum Namespace {
    /// The HTML namespace.
    #[default]
    Html,
    /// The SVG namespace.
    Svg,
    /// The MathML namespace.
    MathMl,
}

/// One attribute of an element. `name` is the local name (lower-case for HTML
/// attributes and for the names the parser adjusts); `prefix` is the namespace
/// prefix of an XML attribute (`xlink`, `xml` or `xmlns`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attribute {
    pub prefix: Option<String>,
    pub name: String,
    pub value: String,
}

impl Attribute {
    /// An attribute without a namespace prefix; the name is lower-cased.
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Attribute {
            prefix: None,
            name: name.into().to_ascii_lowercase(),
            value: value.into(),
        }
    }

    /// An attribute whose name the parser already adjusted: no case change.
    pub fn adjusted(prefix: Option<&str>, name: &str, value: impl Into<String>) -> Self {
        Attribute {
            prefix: prefix.map(str::to_string),
            name: name.to_string(),
            value: value.into(),
        }
    }

    /// `prefix:name` (or `name` without a prefix), the qualified name in
    /// XML serialization.
    pub fn qualified_name(&self) -> String {
        match &self.prefix {
            Some(p) => format!("{p}:{}", self.name),
            None => self.name.clone(),
        }
    }

    /// True if `name` (which may be a qualified name such as `xlink:href`)
    /// names this attribute, ASCII case-insensitively.
    pub fn matches(&self, name: &str) -> bool {
        match &self.prefix {
            Some(p) => {
                // Byte-wise: `name` may hold non-ASCII text, so it must not
                // be sliced at the prefix length.
                let n = name.as_bytes();
                n.len() == p.len() + 1 + self.name.len()
                    && n[p.len()] == b':'
                    && n[..p.len()].eq_ignore_ascii_case(p.as_bytes())
                    && n[p.len() + 1..].eq_ignore_ascii_case(self.name.as_bytes())
            }
            None => self.name.eq_ignore_ascii_case(name),
        }
    }

    /// Whether two attributes have the same qualified name (case-insensitive).
    pub fn same_name(&self, other: &Attribute) -> bool {
        match (&self.prefix, &other.prefix) {
            (Some(a), Some(b)) => {
                a.eq_ignore_ascii_case(b) && self.name.eq_ignore_ascii_case(&other.name)
            }
            (None, None) => self.name.eq_ignore_ascii_case(&other.name),
            _ => false,
        }
    }
}

/// Data carried by an element node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementData {
    /// The element's namespace.
    pub namespace: Namespace,
    /// Local name, e.g. `"div"`, lower-case for HTML elements.
    pub name: String,
    /// Attributes in source order, without duplicates (first one wins, as in HTML).
    pub attrs: Vec<Attribute>,
}

impl ElementData {
    /// An HTML element: the name is lower-cased.
    pub fn new(name: impl Into<String>, attrs: Vec<Attribute>) -> Self {
        Self::new_in(Namespace::Html, name, attrs)
    }

    /// An element in `namespace`. HTML names are lower-cased; foreign names
    /// keep their case (the parser already adjusted SVG tag names).
    pub fn new_in(namespace: Namespace, name: impl Into<String>, attrs: Vec<Attribute>) -> Self {
        let mut out: Vec<Attribute> = Vec::with_capacity(attrs.len());
        for a in attrs {
            if !out.iter().any(|b| b.same_name(&a)) {
                out.push(a);
            }
        }
        let name = name.into();
        let name = if namespace == Namespace::Html {
            name.to_ascii_lowercase()
        } else {
            name
        };
        ElementData {
            namespace,
            name,
            attrs: out,
        }
    }

    /// Value of the attribute `name` (case-insensitive; `name` may be a
    /// qualified name such as `xlink:href`).
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|a| a.matches(name))
            .map(|a| a.value.as_str())
    }

    /// Sets or replaces an unqualified attribute (lower-cased name).
    pub fn set_attr(&mut self, name: &str, value: impl Into<String>) {
        let attr = Attribute::new(name, value);
        match self.attrs.iter_mut().find(|a| a.same_name(&attr)) {
            Some(a) => a.value = attr.value,
            None => self.attrs.push(attr),
        }
    }

    /// The `id` attribute, if present and non-empty.
    pub fn id(&self) -> Option<&str> {
        self.attr("id").filter(|s| !s.is_empty())
    }

    /// The whitespace-separated tokens of the `class` attribute.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attr("class").unwrap_or("").split_ascii_whitespace()
    }

    pub fn has_class(&self, class: &str) -> bool {
        self.classes().any(|c| c == class)
    }
}

/// What a node is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeData {
    Document,
    Doctype {
        name: String,
        public_id: String,
        system_id: String,
    },
    Element(ElementData),
    Text(String),
    Comment(String),
    /// A processing instruction (`<?target data?>`). `target` keeps its case.
    ProcessingInstruction {
        target: String,
        data: String,
    },
    /// The contents of a `template` element: a separate fragment that holds
    /// the template's children (WHATWG HTML "template contents"). It is the
    /// only child of its `template` element.
    TemplateContents,
}

/// A node and its tree links.
#[derive(Clone, Debug)]
pub struct Node {
    data: NodeData,
    parent: Option<NodeId>,
    first_child: Option<NodeId>,
    last_child: Option<NodeId>,
    prev_sibling: Option<NodeId>,
    next_sibling: Option<NodeId>,
}

impl Node {
    /// What this node is.
    pub fn data(&self) -> &NodeData {
        &self.data
    }

    pub fn parent(&self) -> Option<NodeId> {
        self.parent
    }
    pub fn first_child(&self) -> Option<NodeId> {
        self.first_child
    }
    pub fn last_child(&self) -> Option<NodeId> {
        self.last_child
    }
    pub fn prev_sibling(&self) -> Option<NodeId> {
        self.prev_sibling
    }
    pub fn next_sibling(&self) -> Option<NodeId> {
        self.next_sibling
    }
}

/// Errors from tree mutation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DomError {
    /// The operation would make a node its own ancestor.
    HierarchyRequest,
    /// The reference node is not a child of the given parent.
    NotFound,
    /// The document node cannot be inserted anywhere.
    InvalidNode,
}

impl fmt::Display for DomError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DomError::HierarchyRequest => "insertion would create a cycle",
            DomError::NotFound => "reference node is not a child of the parent",
            DomError::InvalidNode => "the document node cannot be inserted",
        })
    }
}

impl std::error::Error for DomError {}

/// One recorded change to a document's tree or data, see [`Document::take_mutations`].
///
/// Records name nodes, not rules: deciding what a change invalidates is the consumer's job
/// (`lodestone` maps them to dirty bits). Ids are the arena ids the mutation methods were given.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Mutation {
    /// An attribute of the element `node` was set (to a different value), added or removed.
    /// `name` is the attribute's local name as passed to the mutation method, lower-cased.
    Attribute { node: NodeId, name: String },
    /// The character data of the text or comment node `node` changed.
    Text { node: NodeId },
    /// The interaction state of the element `node` (`:hover`, `:active` or the focus pseudo-classes,
    /// see [`Document::set_hover`], [`Document::set_focus`]) changed.
    State { node: NodeId },
    /// `added` were inserted into, and `removed` were taken out of, the children of `parent`.
    /// Moving a node produces one record for the old parent and one for the new one.
    Children {
        parent: NodeId,
        added: Vec<NodeId>,
        removed: Vec<NodeId>,
    },
}

/// What [`Document::take_mutations`] returns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MutationBatch {
    /// The records in the order the changes happened. Empty when `overflowed`.
    pub records: Vec<Mutation>,
    /// More than [`Document::mutation_log_cap`] records piled up since the last take: the log was
    /// dropped and the consumer must treat the whole document as changed.
    pub overflowed: bool,
}

/// Fewest records the log keeps before it collapses to "everything changed".
pub const MIN_MUTATION_LOG_CAP: usize = 1024;

#[derive(Clone, Debug, Default)]
struct MutationLog {
    enabled: bool,
    records: Vec<Mutation>,
    overflowed: bool,
}

/// A document: the arena of nodes plus its root (the document node).
#[derive(Clone, Debug)]
pub struct Document {
    nodes: Vec<Node>,
    log: MutationLog,
    /// The innermost element under the pointer; it and its ancestors match `:hover`.
    hover: Option<NodeId>,
    /// The innermost element being pressed; it and its ancestors match `:active`.
    active: Option<NodeId>,
    /// The focused element (`:focus`; it and its ancestors match `:focus-within`).
    focus: Option<NodeId>,
    /// Focus came from the keyboard, so the focused element matches `:focus-visible`.
    focus_visible: bool,
}

impl Default for Document {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    /// A new document containing only the document node.
    pub fn new() -> Self {
        Document {
            nodes: vec![Self::raw(NodeData::Document)],
            log: MutationLog::default(),
            hover: None,
            active: None,
            focus: None,
            focus_visible: false,
        }
    }

    fn raw(data: NodeData) -> Node {
        Node {
            data,
            parent: None,
            first_child: None,
            last_child: None,
            prev_sibling: None,
            next_sibling: None,
        }
    }

    /// The document node.
    pub fn root(&self) -> NodeId {
        NodeId(0)
    }

    /// Number of nodes in the arena (attached or not). Valid indices are `0..len()`.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Always false: a document has at least its document node.
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Panics if `id` does not belong to this document.
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.index()]
    }

    /// The node `id`, or `None` if `id` is out of range for this document (an id from another
    /// document, or a document that was rebuilt). Ids are not generation-checked yet (see
    /// `docs/design/INVALIDATION_AND_NODE_IDS.md`, step 4), so an in-range id that was meant for
    /// another document is not detected: holding ids across documents is the caller's job.
    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(id.index())
    }

    /// The id of the node at arena position `index`, if there is one (the inverse of
    /// [`NodeId::index`]; for embedders that keep indices, see `lodestone::NodeHandle`).
    pub fn id_at(&self, index: usize) -> Option<NodeId> {
        (index < self.nodes.len())
            .then(|| u32::try_from(index).ok().map(NodeId))
            .flatten()
    }

    pub fn data(&self, id: NodeId) -> &NodeData {
        &self.node(id).data
    }

    // ---- interaction state ----

    /// The element the pointer is over (it and its ancestors match `:hover`).
    pub fn hover(&self) -> Option<NodeId> {
        self.hover
    }

    /// The element being pressed (it and its ancestors match `:active`).
    pub fn active(&self) -> Option<NodeId> {
        self.active
    }

    /// Sets the `:hover` target. Returns whether it changed; every element whose `:hover` state
    /// changed (the symmetric difference of the old and new ancestor chains) is logged as
    /// [`Mutation::State`].
    pub fn set_hover(&mut self, node: Option<NodeId>) -> bool {
        let old = std::mem::replace(&mut self.hover, node);
        self.log_state_change(old, node)
    }

    /// Sets the `:active` target, like [`Document::set_hover`].
    pub fn set_active(&mut self, node: Option<NodeId>) -> bool {
        let old = std::mem::replace(&mut self.active, node);
        self.log_state_change(old, node)
    }

    /// The focused element (`:focus`; it and its ancestors match `:focus-within`).
    pub fn focus(&self) -> Option<NodeId> {
        self.focus
    }

    /// Whether the focused element matches `:focus-visible` (focus moved by the keyboard).
    pub fn focus_visible(&self) -> bool {
        self.focus_visible
    }

    /// Sets the focused element and whether it shows focus (`:focus-visible`). Returns whether
    /// anything changed; the elements whose `:focus`, `:focus-visible` or `:focus-within` state
    /// changed are logged as [`Mutation::State`].
    pub fn set_focus(&mut self, node: Option<NodeId>, visible: bool) -> bool {
        let visible = visible && node.is_some();
        let old = std::mem::replace(&mut self.focus, node);
        let old_visible = std::mem::replace(&mut self.focus_visible, visible);
        if self.log_state_change(old, node) {
            return true;
        }
        if old_visible != visible
            && let Some(n) = node
        {
            self.record(Mutation::State { node: n });
            return true;
        }
        false
    }

    /// Whether `node` is `target` or one of its ancestors (the `:hover` / `:active` rule).
    pub fn in_chain_of(&self, node: NodeId, target: Option<NodeId>) -> bool {
        let mut cur = target;
        while let Some(c) = cur {
            if c == node {
                return true;
            }
            cur = self.get(c).and_then(|n| n.parent());
        }
        false
    }

    fn log_state_change(&mut self, old: Option<NodeId>, new: Option<NodeId>) -> bool {
        if old == new {
            return false;
        }
        let chain = |doc: &Document, from: Option<NodeId>| {
            let mut v = Vec::new();
            let mut cur = from.filter(|&n| doc.get(n).is_some());
            while let Some(c) = cur {
                v.push(c);
                cur = doc.get(c).and_then(|n| n.parent());
            }
            v
        };
        let (a, b) = (chain(self, old), chain(self, new));
        for n in a.iter().filter(|n| !b.contains(n)) {
            self.record(Mutation::State { node: *n });
        }
        for n in b.iter().filter(|n| !a.contains(n)) {
            self.record(Mutation::State { node: *n });
        }
        true
    }

    // ---- mutation log ----

    /// Starts recording mutations (they are not recorded before: the parser builds the tree
    /// without a log, and a document nobody observes pays nothing). `lodestone` turns it on once
    /// the initial parse is done. Idempotent.
    pub fn enable_mutation_log(&mut self) {
        self.log.enabled = true;
    }

    /// Whether mutations are being recorded.
    pub fn mutation_log_enabled(&self) -> bool {
        self.log.enabled
    }

    /// Most records the log keeps for this document right now: `max(1024, nodes / 8)`. One more
    /// record collapses the log (see [`MutationBatch::overflowed`]), so a script that changes
    /// the tree in a loop cannot make the log grow without bound.
    pub fn mutation_log_cap(&self) -> usize {
        MIN_MUTATION_LOG_CAP.max(self.nodes.len() / 8)
    }

    /// Whether there is anything for [`Document::take_mutations`] to return.
    pub fn has_pending_mutations(&self) -> bool {
        self.log.overflowed || !self.log.records.is_empty()
    }

    /// Takes the recorded mutations and starts a new log.
    pub fn take_mutations(&mut self) -> MutationBatch {
        let overflowed = std::mem::take(&mut self.log.overflowed);
        MutationBatch {
            records: std::mem::take(&mut self.log.records),
            overflowed,
        }
    }

    fn record(&mut self, m: Mutation) {
        if !self.log.enabled || self.log.overflowed {
            return;
        }
        if self.log.records.len() >= self.mutation_log_cap() {
            self.log.records = Vec::new();
            self.log.overflowed = true;
        } else {
            self.log.records.push(m);
        }
    }

    pub fn element(&self, id: NodeId) -> Option<&ElementData> {
        match self.data(id) {
            NodeData::Element(e) => Some(e),
            _ => None,
        }
    }

    /// Sets or replaces the unqualified attribute `name` on the element `id`
    /// (ASCII lower-cased, like [`ElementData::set_attr`]). Returns false and
    /// changes nothing if `id` is not an element.
    pub fn set_attribute(&mut self, id: NodeId, name: &str, value: impl Into<String>) -> bool {
        let value = value.into();
        let lowered = name.to_ascii_lowercase();
        let Some(NodeData::Element(e)) = self.nodes.get_mut(id.index()).map(|n| &mut n.data) else {
            return false;
        };
        // Setting the value an attribute already has changes nothing and logs nothing.
        let unchanged = e
            .attrs
            .iter()
            .any(|a| a.prefix.is_none() && a.name.eq_ignore_ascii_case(name) && a.value == value);
        if !unchanged {
            e.set_attr(name, value);
            self.record(Mutation::Attribute {
                node: id,
                name: lowered,
            });
        }
        true
    }

    /// Removes the attribute `name` (ASCII case-insensitive; may be a qualified
    /// name such as `xlink:href`) from the element `id`. Returns true if an
    /// attribute was removed; false if there was none or `id` is not an element.
    pub fn remove_attribute(&mut self, id: NodeId, name: &str) -> bool {
        let Some(NodeData::Element(e)) = self.nodes.get_mut(id.index()).map(|n| &mut n.data) else {
            return false;
        };
        match e.attrs.iter().position(|a| a.matches(name)) {
            Some(i) => {
                let removed = e.attrs.remove(i);
                self.record(Mutation::Attribute {
                    node: id,
                    name: removed.name.to_ascii_lowercase(),
                });
                true
            }
            None => false,
        }
    }

    /// Adds each `(name, value)` pair that the element `id` does not have yet
    /// (the HTML parser's "add attributes to an existing element" step), while
    /// the element holds fewer than `max_attrs` attributes. Returns false if
    /// `id` is not an element.
    pub fn merge_attrs_if_absent(
        &mut self,
        id: NodeId,
        attrs: impl IntoIterator<Item = (String, String)>,
        max_attrs: usize,
    ) -> bool {
        let Some(NodeData::Element(e)) = self.nodes.get_mut(id.index()).map(|n| &mut n.data) else {
            return false;
        };
        let mut added = Vec::new();
        for (n, v) in attrs {
            if e.attr(&n).is_none() && e.attrs.len() < max_attrs {
                let a = Attribute::new(n, v);
                added.push(a.name.clone());
                e.attrs.push(a);
            }
        }
        for name in added {
            self.record(Mutation::Attribute { node: id, name });
        }
        true
    }

    /// Replaces the character data of a text or comment node. Returns false
    /// and changes nothing for any other node kind.
    ///
    /// Setting text equal to the current text succeeds and logs nothing.
    pub fn set_text(&mut self, id: NodeId, text: impl Into<String>) -> bool {
        let text = text.into();
        let Some(NodeData::Text(t) | NodeData::Comment(t)) =
            self.nodes.get_mut(id.index()).map(|n| &mut n.data)
        else {
            return false;
        };
        if *t != text {
            *t = text;
            self.record(Mutation::Text { node: id });
        }
        true
    }

    /// Appends to the character data of a text node. Returns false and changes
    /// nothing if `id` is not a text node.
    pub fn append_text_data(&mut self, id: NodeId, text: &str) -> bool {
        match self.nodes.get_mut(id.index()).map(|n| &mut n.data) {
            Some(NodeData::Text(t)) => {
                t.push_str(text);
                if !text.is_empty() {
                    self.record(Mutation::Text { node: id });
                }
                true
            }
            _ => false,
        }
    }

    /// True if `id` is an element with local name `name` (case-insensitive).
    pub fn is_element(&self, id: NodeId, name: &str) -> bool {
        self.element(id)
            .is_some_and(|e| e.name.eq_ignore_ascii_case(name))
    }

    fn push(&mut self, data: NodeData) -> NodeId {
        let id = NodeId(u32::try_from(self.nodes.len()).expect("too many DOM nodes"));
        self.nodes.push(Self::raw(data));
        id
    }

    /// Creates a detached HTML element.
    pub fn create_element(&mut self, name: &str, attrs: Vec<Attribute>) -> NodeId {
        self.create_element_in(name, Namespace::Html, attrs)
    }

    /// Creates a detached element in `namespace`.
    pub fn create_element_in(
        &mut self,
        name: &str,
        namespace: Namespace,
        attrs: Vec<Attribute>,
    ) -> NodeId {
        self.push(NodeData::Element(ElementData::new_in(
            namespace, name, attrs,
        )))
    }

    /// The namespace of the element `id` (HTML for non-elements).
    pub fn namespace(&self, id: NodeId) -> Namespace {
        self.element(id).map_or(Namespace::Html, |e| e.namespace)
    }

    /// Whether `id` is an element in the HTML namespace.
    pub fn is_html_element(&self, id: NodeId) -> bool {
        self.element(id)
            .is_some_and(|e| e.namespace == Namespace::Html)
    }

    /// Creates a detached text node.
    pub fn create_text(&mut self, text: impl Into<String>) -> NodeId {
        self.push(NodeData::Text(text.into()))
    }

    /// Creates a detached comment node.
    pub fn create_comment(&mut self, text: impl Into<String>) -> NodeId {
        self.push(NodeData::Comment(text.into()))
    }

    /// Creates a detached processing instruction node.
    pub fn create_processing_instruction(
        &mut self,
        target: impl Into<String>,
        data: impl Into<String>,
    ) -> NodeId {
        self.push(NodeData::ProcessingInstruction {
            target: target.into(),
            data: data.into(),
        })
    }

    /// Creates a detached template contents node.
    pub fn create_template_contents(&mut self) -> NodeId {
        self.push(NodeData::TemplateContents)
    }

    /// The template contents node of the `template` element `template`, if any.
    /// It is the element's first child; it is created with the element itself.
    pub fn template_contents(&self, template: NodeId) -> Option<NodeId> {
        let first = self.node(template).first_child?;
        match self.data(first) {
            NodeData::TemplateContents => Some(first),
            _ => None,
        }
    }

    /// Whether `id` is a template contents node or is inside one. Those nodes
    /// are not part of the document in the HTML sense: they are never
    /// rendered, and their `title` and `style` elements do not affect it.
    pub fn in_template_contents(&self, id: NodeId) -> bool {
        std::iter::once(id)
            .chain(self.ancestors(id))
            .any(|n| matches!(self.data(n), NodeData::TemplateContents))
    }

    /// Creates a detached doctype node.
    pub fn create_doctype(&mut self, name: &str, public_id: &str, system_id: &str) -> NodeId {
        self.push(NodeData::Doctype {
            name: name.to_string(),
            public_id: public_id.to_string(),
            system_id: system_id.to_string(),
        })
    }

    /// True if `ancestor` is `node` or one of its ancestors.
    pub fn is_inclusive_ancestor(&self, ancestor: NodeId, node: NodeId) -> bool {
        let mut cur = Some(node);
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            cur = self.node(c).parent;
        }
        false
    }

    /// Removes `id` from its parent. The node (and its subtree) stays in the arena.
    /// Detaching a node without a parent (or an id outside the arena) does nothing.
    pub fn detach(&mut self, id: NodeId) {
        let Some(parent) = self.unlink(id) else {
            return;
        };
        self.record(Mutation::Children {
            parent,
            added: Vec::new(),
            removed: vec![id],
        });
    }

    /// Unlinks `id` from its parent without logging; returns the old parent.
    fn unlink(&mut self, id: NodeId) -> Option<NodeId> {
        let (parent, prev, next) = {
            let n = self.get(id)?;
            (n.parent, n.prev_sibling, n.next_sibling)
        };
        let parent = parent?;
        match prev {
            Some(p) => self.nodes[p.index()].next_sibling = next,
            None => self.nodes[parent.index()].first_child = next,
        }
        match next {
            Some(n) => self.nodes[n.index()].prev_sibling = prev,
            None => self.nodes[parent.index()].last_child = prev,
        }
        let n = &mut self.nodes[id.index()];
        n.parent = None;
        n.prev_sibling = None;
        n.next_sibling = None;
        Some(parent)
    }

    /// Appends `child` as the last child of `parent`, detaching it first.
    pub fn append_child(&mut self, parent: NodeId, child: NodeId) -> Result<(), DomError> {
        self.insert_before(parent, child, None)
    }

    /// Inserts `child` before `reference` (or at the end when `None`), detaching it first.
    pub fn insert_before(
        &mut self,
        parent: NodeId,
        child: NodeId,
        reference: Option<NodeId>,
    ) -> Result<(), DomError> {
        if child == self.root() {
            return Err(DomError::InvalidNode);
        }
        if self.get(child).is_none() || self.get(parent).is_none() {
            return Err(DomError::NotFound);
        }
        // A node without children can only be an ancestor of `parent` by being it;
        // this keeps parser-style appends of fresh nodes O(1) in deep trees.
        let cycle = if self.node(child).first_child.is_none() {
            child == parent
        } else {
            self.is_inclusive_ancestor(child, parent)
        };
        if cycle {
            return Err(DomError::HierarchyRequest);
        }
        if let Some(r) = reference {
            if self.get(r).is_none_or(|n| n.parent != Some(parent)) {
                return Err(DomError::NotFound);
            }
            if r == child {
                return Ok(());
            }
        }
        if let Some(old) = self.unlink(child) {
            self.record(Mutation::Children {
                parent: old,
                added: Vec::new(),
                removed: vec![child],
            });
        }
        let prev = match reference {
            Some(r) => self.node(r).prev_sibling,
            None => self.node(parent).last_child,
        };
        {
            let c = &mut self.nodes[child.index()];
            c.parent = Some(parent);
            c.prev_sibling = prev;
            c.next_sibling = reference;
        }
        match prev {
            Some(p) => self.nodes[p.index()].next_sibling = Some(child),
            None => self.nodes[parent.index()].first_child = Some(child),
        }
        match reference {
            Some(r) => self.nodes[r.index()].prev_sibling = Some(child),
            None => self.nodes[parent.index()].last_child = Some(child),
        }
        self.record(Mutation::Children {
            parent,
            added: vec![child],
            removed: Vec::new(),
        });
        Ok(())
    }

    /// Appends text to `parent`: merged into the last child if that is a text node,
    /// otherwise a new text node is created. This is what an HTML parser needs.
    pub fn append_text(&mut self, parent: NodeId, text: &str) {
        if let Some(last) = self.node(parent).last_child
            && let NodeData::Text(t) = &mut self.nodes[last.index()].data
        {
            t.push_str(text);
            if !text.is_empty() {
                self.record(Mutation::Text { node: last });
            }
            return;
        }
        let t = self.create_text(text);
        self.append_child(parent, t)
            .expect("a fresh text node can always be appended");
    }

    /// The children of `id`, in order.
    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            doc: self,
            next: self.node(id).first_child,
        }
    }

    /// `id` and all its descendants in tree (pre-)order.
    pub fn descendants(&self, id: NodeId) -> Descendants<'_> {
        Descendants {
            doc: self,
            root: id,
            next: Some(id),
        }
    }

    /// The ancestors of `id`, nearest first (excluding `id`).
    pub fn ancestors(&self, id: NodeId) -> Ancestors<'_> {
        Ancestors {
            doc: self,
            next: self.node(id).parent,
        }
    }

    /// The previous sibling that is an element.
    pub fn prev_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let mut cur = self.node(id).prev_sibling;
        while let Some(c) = cur {
            if self.element(c).is_some() {
                return Some(c);
            }
            cur = self.node(c).prev_sibling;
        }
        None
    }

    /// The concatenated text of all text-node descendants.
    pub fn text_content(&self, id: NodeId) -> String {
        let mut s = String::new();
        for d in self.descendants(id) {
            if let NodeData::Text(t) = self.data(d) {
                s.push_str(t);
            }
        }
        s
    }

    /// The first HTML child element of `parent` named `name`.
    pub fn child_element(&self, parent: NodeId, name: &str) -> Option<NodeId> {
        self.children(parent)
            .find(|&c| self.is_html_element(c) && self.is_element(c, name))
    }

    /// The root element (`<html>`), if any.
    pub fn document_element(&self) -> Option<NodeId> {
        self.children(self.root())
            .find(|&c| self.is_html_element(c))
    }

    pub fn head(&self) -> Option<NodeId> {
        self.child_element(self.document_element()?, "head")
    }

    pub fn body(&self) -> Option<NodeId> {
        self.child_element(self.document_element()?, "body")
    }

    /// The document title: text of the first HTML `<title>` element that is not
    /// inside template contents, with whitespace collapsed and trimmed, as the
    /// HTML standard specifies.
    pub fn title(&self) -> Option<String> {
        let t = self.descendants(self.root()).find(|&n| {
            self.is_html_element(n) && self.is_element(n, "title") && !self.in_template_contents(n)
        })?;
        Some(
            self.text_content(t)
                .split_ascii_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
        )
    }

    /// All elements named `name` under `id` (inclusive), in tree order.
    pub fn elements_by_tag_name<'a>(
        &'a self,
        id: NodeId,
        name: &'a str,
    ) -> impl Iterator<Item = NodeId> + 'a {
        self.descendants(id)
            .filter(move |&n| self.is_element(n, name))
    }
}

/// Iterator over a node's children.
#[derive(Debug)]
pub struct Children<'a> {
    doc: &'a Document,
    next: Option<NodeId>,
}

impl Iterator for Children<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let cur = self.next?;
        self.next = self.doc.node(cur).next_sibling;
        Some(cur)
    }
}

/// Pre-order iterator over a subtree (iterative; deep trees cannot overflow the stack).
#[derive(Debug)]
pub struct Descendants<'a> {
    doc: &'a Document,
    root: NodeId,
    next: Option<NodeId>,
}

impl Iterator for Descendants<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let cur = self.next?;
        let n = self.doc.node(cur);
        self.next = if let Some(c) = n.first_child {
            Some(c)
        } else {
            let mut at = cur;
            loop {
                if at == self.root {
                    break None;
                }
                let a = self.doc.node(at);
                if let Some(s) = a.next_sibling {
                    break Some(s);
                }
                match a.parent {
                    Some(p) => at = p,
                    None => break None,
                }
            }
        };
        Some(cur)
    }
}

/// Iterator over a node's ancestors, nearest first.
#[derive(Debug)]
pub struct Ancestors<'a> {
    doc: &'a Document,
    next: Option<NodeId>,
}

impl Iterator for Ancestors<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        let cur = self.next?;
        self.next = self.doc.node(cur).parent;
        Some(cur)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(doc: &mut Document, name: &str) -> NodeId {
        doc.create_element(name, vec![])
    }

    fn names(doc: &Document, it: impl Iterator<Item = NodeId>) -> Vec<String> {
        it.map(|n| match doc.data(n) {
            NodeData::Element(e) => e.name.clone(),
            NodeData::Text(t) => format!("\"{t}\""),
            NodeData::Comment(c) => format!("<!--{c}-->"),
            NodeData::ProcessingInstruction { target, data } => {
                format!("<?{target} {data}?>")
            }
            NodeData::Document => "#document".into(),
            NodeData::Doctype { name, .. } => format!("<!DOCTYPE {name}>"),
            NodeData::TemplateContents => "#content".into(),
        })
        .collect()
    }

    #[test]
    fn build_and_traverse() {
        let mut d = Document::new();
        let html = el(&mut d, "HTML");
        let head = el(&mut d, "head");
        let body = el(&mut d, "body");
        let p = el(&mut d, "p");
        d.append_child(d.root(), html).unwrap();
        d.append_child(html, head).unwrap();
        d.append_child(html, body).unwrap();
        d.append_child(body, p).unwrap();
        d.append_text(p, "Hello, ");
        d.append_text(p, "world");
        assert_eq!(d.document_element(), Some(html));
        assert_eq!(d.head(), Some(head));
        assert_eq!(d.body(), Some(body));
        assert_eq!(d.children(p).count(), 1, "adjacent text is merged");
        assert_eq!(d.text_content(html), "Hello, world");
        assert_eq!(
            names(&d, d.descendants(d.root())),
            ["#document", "html", "head", "body", "p", "\"Hello, world\""]
        );
        assert_eq!(names(&d, d.ancestors(p)), ["body", "html", "#document"]);
    }

    #[test]
    fn insert_before_and_detach() {
        let mut d = Document::new();
        let ul = el(&mut d, "ul");
        let (a, b, c) = (el(&mut d, "a"), el(&mut d, "b"), el(&mut d, "c"));
        d.append_child(ul, a).unwrap();
        d.append_child(ul, c).unwrap();
        d.insert_before(ul, b, Some(c)).unwrap();
        assert_eq!(names(&d, d.children(ul)), ["a", "b", "c"]);
        d.detach(b);
        assert_eq!(names(&d, d.children(ul)), ["a", "c"]);
        assert_eq!(d.node(b).parent(), None);
        // Moving a node detaches it from its old place.
        d.append_child(ul, a).unwrap();
        assert_eq!(names(&d, d.children(ul)), ["c", "a"]);
        assert_eq!(d.node(ul).first_child(), Some(c));
        assert_eq!(d.node(ul).last_child(), Some(a));
        assert_eq!(d.prev_element_sibling(a), Some(c));
        // Inserting before itself is a no-op.
        d.insert_before(ul, a, Some(a)).unwrap();
        assert_eq!(names(&d, d.children(ul)), ["c", "a"]);
    }

    #[test]
    fn mutation_errors() {
        let mut d = Document::new();
        let a = el(&mut d, "a");
        let b = el(&mut d, "b");
        let c = el(&mut d, "c");
        d.append_child(a, b).unwrap();
        assert_eq!(d.append_child(b, a), Err(DomError::HierarchyRequest));
        assert_eq!(d.append_child(a, a), Err(DomError::HierarchyRequest));
        assert_eq!(d.insert_before(a, c, Some(c)), Err(DomError::NotFound));
        assert_eq!(d.append_child(a, d.root()), Err(DomError::InvalidNode));
    }

    #[test]
    fn attributes() {
        let e = ElementData::new(
            "DIV",
            vec![
                Attribute::new("ID", "main"),
                Attribute::new("class", " a  b\tc "),
                Attribute::new("id", "dup"),
            ],
        );
        assert_eq!(e.name, "div");
        assert_eq!(e.id(), Some("main"), "first duplicate wins");
        assert_eq!(e.classes().collect::<Vec<_>>(), ["a", "b", "c"]);
        assert!(e.has_class("b") && !e.has_class("d"));
        let mut e = e;
        e.set_attr("Title", "x");
        assert_eq!(e.attr("title"), Some("x"));
    }

    #[test]
    fn namespaces_and_foreign_attributes() {
        let mut d = Document::new();
        // An HTML name is lower-cased; a foreign name keeps its case.
        assert_eq!(ElementData::new("DIV", vec![]).name, "div");
        let svg = ElementData::new_in(Namespace::Svg, "foreignObject", vec![]);
        assert_eq!(svg.name, "foreignObject");
        assert_eq!(svg.namespace, Namespace::Svg);
        // Attributes carry a namespace prefix and a qualified name.
        let a = Attribute::adjusted(Some("xlink"), "href", "x");
        assert_eq!(a.qualified_name(), "xlink:href");
        assert!(a.matches("xlink:href") && a.matches("XLINK:HREF"));
        assert!(!a.matches("href"), "a prefixed attribute is not local");
        assert!(!a.matches("xlink:hrefé"), "non-ASCII names do not panic");
        let e = ElementData::new_in(Namespace::Svg, "g", vec![a]);
        assert_eq!(e.attr("xlink:href"), Some("x"));

        // Only HTML elements are the document element, head, body or a title.
        let foreign = d.create_element_in("html", Namespace::Svg, vec![]);
        d.append_child(d.root(), foreign).unwrap();
        assert_eq!(d.document_element(), None);
        assert!(!d.is_html_element(foreign));
        assert_eq!(d.namespace(foreign), Namespace::Svg);
        let html = el(&mut d, "html");
        d.append_child(d.root(), html).unwrap();
        assert_eq!(d.document_element(), Some(html));
        assert!(d.is_html_element(html));
    }

    #[test]
    fn processing_instruction_node() {
        let mut d = Document::new();
        let html = el(&mut d, "html");
        d.append_child(d.root(), html).unwrap();
        let pi = d.create_processing_instruction("target", "data");
        d.append_child(html, pi).unwrap();
        match d.data(pi) {
            NodeData::ProcessingInstruction { target, data } => {
                assert_eq!(target, "target");
                assert_eq!(data, "data");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(d.text_content(html), "", "a PI is not text");
        assert_eq!(names(&d, d.descendants(html)), ["html", "<?target data?>"]);
    }

    #[test]
    fn title_collapses_whitespace() {
        let mut d = Document::new();
        let html = el(&mut d, "html");
        let t = el(&mut d, "title");
        d.append_child(d.root(), html).unwrap();
        d.append_child(html, t).unwrap();
        d.append_text(t, "  Hello \n  Lodestone ");
        assert_eq!(d.title().as_deref(), Some("Hello Lodestone"));
    }

    #[test]
    fn template_contents_are_a_separate_fragment() {
        let mut d = Document::new();
        let html = el(&mut d, "html");
        let t = el(&mut d, "template");
        d.append_child(d.root(), html).unwrap();
        d.append_child(html, t).unwrap();
        let contents = d.create_template_contents();
        d.append_child(t, contents).unwrap();
        assert_eq!(d.template_contents(t), Some(contents));
        assert_eq!(d.template_contents(html), None, "not a template");
        let p = el(&mut d, "p");
        d.append_child(contents, p).unwrap();
        assert_eq!(
            d.template_contents(t),
            Some(contents),
            "still the first child"
        );
        assert_eq!(names(&d, d.children(t)), ["#content"]);
        assert_eq!(names(&d, d.descendants(t)), ["template", "#content", "p"]);
        assert!(d.in_template_contents(p));
        assert!(d.in_template_contents(contents));
        assert!(!d.in_template_contents(t));
        // A title inside template contents is not the document title.
        let title = el(&mut d, "title");
        d.append_child(contents, title).unwrap();
        d.append_text(title, "inside");
        assert_eq!(d.title(), None);
        let outer = el(&mut d, "title");
        d.append_child(html, outer).unwrap();
        d.append_text(outer, "outside");
        assert_eq!(d.title().as_deref(), Some("outside"));
    }

    #[test]
    fn deep_tree_does_not_overflow() {
        let mut d = Document::new();
        let mut parent = d.root();
        for _ in 0..100_000 {
            let n = el(&mut d, "div");
            d.append_child(parent, n).unwrap();
            parent = n;
        }
        assert_eq!(d.descendants(d.root()).count(), 100_001);
        assert_eq!(d.ancestors(parent).count(), 100_000);
    }

    #[test]
    fn set_attribute_adds_replaces_and_lowercases() {
        let mut d = Document::new();
        let e = el(&mut d, "div");
        assert!(d.set_attribute(e, "ID", "a"));
        assert_eq!(d.element(e).unwrap().attr("id"), Some("a"));
        assert_eq!(d.element(e).unwrap().attrs[0].name, "id");
        assert!(d.set_attribute(e, "id", "b"));
        assert!(d.set_attribute(e, "Class", "x  y"));
        let el_ref = d.element(e).unwrap();
        assert_eq!(el_ref.attrs.len(), 2);
        assert_eq!(el_ref.id(), Some("b"));
        assert!(el_ref.has_class("y"));
        assert!(d.set_attribute(e, "class", "z"));
        assert!(!d.element(e).unwrap().has_class("y"));
        assert!(d.element(e).unwrap().has_class("z"));
    }

    #[test]
    fn remove_attribute_cases() {
        let mut d = Document::new();
        let e = d.create_element(
            "svg",
            vec![
                Attribute::new("id", "a"),
                Attribute::adjusted(Some("xlink"), "href", "#x"),
            ],
        );
        assert!(!d.remove_attribute(e, "missing"));
        assert!(d.remove_attribute(e, "ID"));
        assert_eq!(d.element(e).unwrap().id(), None);
        assert!(!d.remove_attribute(e, "id"));
        assert!(d.remove_attribute(e, "XLINK:href"));
        assert!(d.element(e).unwrap().attrs.is_empty());
    }

    #[test]
    fn attribute_methods_reject_non_elements() {
        let mut d = Document::new();
        let t = d.create_text("x");
        let root = d.root();
        for n in [t, root] {
            assert!(!d.set_attribute(n, "id", "a"));
            assert!(!d.remove_attribute(n, "id"));
            assert!(!d.merge_attrs_if_absent(n, vec![("a".into(), "b".into())], 8));
        }
        assert_eq!(d.data(t), &NodeData::Text("x".into()));
    }

    #[test]
    fn merge_attrs_keeps_existing_and_honours_cap() {
        let mut d = Document::new();
        let e = d.create_element("div", vec![Attribute::new("a", "1")]);
        let add = vec![
            ("A".to_string(), "2".to_string()),
            ("b".to_string(), "3".to_string()),
            ("c".to_string(), "4".to_string()),
        ];
        assert!(d.merge_attrs_if_absent(e, add, 2));
        let el_ref = d.element(e).unwrap();
        assert_eq!(el_ref.attr("a"), Some("1"));
        assert_eq!(el_ref.attr("b"), Some("3"));
        assert_eq!(el_ref.attr("c"), None);
    }

    #[test]
    fn set_text_on_text_and_comment() {
        let mut d = Document::new();
        let t = d.create_text("old");
        let c = d.create_comment("old");
        assert!(d.set_text(t, "new"));
        assert!(d.set_text(c, String::from("c2")));
        assert_eq!(d.data(t), &NodeData::Text("new".into()));
        assert_eq!(d.data(c), &NodeData::Comment("c2".into()));
        assert_eq!(d.node(t).data(), d.data(t));
    }

    #[test]
    fn set_text_rejects_other_kinds() {
        let mut d = Document::new();
        let e = el(&mut d, "p");
        let pi = d.create_processing_instruction("t", "d");
        let dt = d.create_doctype("html", "", "");
        let root = d.root();
        for n in [e, pi, dt, root] {
            let before = d.data(n).clone();
            assert!(!d.set_text(n, "x"));
            assert!(!d.append_text_data(n, "x"));
            assert_eq!(d.data(n), &before);
        }
    }

    #[test]
    fn append_text_data_extends_text_only() {
        let mut d = Document::new();
        let t = d.create_text("a");
        let c = d.create_comment("a");
        assert!(d.append_text_data(t, "b"));
        assert_eq!(d.data(t), &NodeData::Text("ab".into()));
        assert!(!d.append_text_data(c, "b"));
        assert_eq!(d.data(c), &NodeData::Comment("a".into()));
    }

    fn tree() -> (Document, NodeId, NodeId, NodeId) {
        let mut d = Document::new();
        let html = el(&mut d, "html");
        let body = el(&mut d, "body");
        let p = el(&mut d, "p");
        d.append_child(d.root(), html).unwrap();
        d.append_child(html, body).unwrap();
        d.append_child(body, p).unwrap();
        (d, html, body, p)
    }

    #[test]
    fn log_is_off_until_enabled() {
        let (mut d, _, body, p) = tree();
        assert!(!d.mutation_log_enabled());
        d.set_attribute(p, "class", "a");
        d.append_text(p, "x");
        d.detach(p);
        d.append_child(body, p).unwrap();
        assert!(!d.has_pending_mutations());
        assert_eq!(d.take_mutations(), MutationBatch::default());
    }

    #[test]
    fn mutation_methods_log_records() {
        let (mut d, _, body, p) = tree();
        d.enable_mutation_log();
        assert!(d.set_attribute(p, "CLASS", "a"));
        assert!(
            d.set_attribute(p, "class", "a"),
            "same value: ok, no record"
        );
        assert!(d.remove_attribute(p, "class"));
        assert!(!d.remove_attribute(p, "class"), "absent: false, no record");
        let t = d.create_text("hi");
        d.append_child(p, t).unwrap();
        assert!(d.set_text(t, "yo"));
        assert!(d.set_text(t, "yo"), "same text: ok, no record");
        d.detach(p);
        d.insert_before(body, p, None).unwrap();
        let b = d.take_mutations();
        assert!(!b.overflowed);
        assert_eq!(
            b.records,
            vec![
                Mutation::Attribute {
                    node: p,
                    name: "class".into()
                },
                Mutation::Attribute {
                    node: p,
                    name: "class".into()
                },
                Mutation::Children {
                    parent: p,
                    added: vec![t],
                    removed: vec![]
                },
                Mutation::Text { node: t },
                Mutation::Children {
                    parent: body,
                    added: vec![],
                    removed: vec![p]
                },
                Mutation::Children {
                    parent: body,
                    added: vec![p],
                    removed: vec![]
                },
            ]
        );
        assert!(!d.has_pending_mutations(), "taking starts a new log");
    }

    #[test]
    fn moving_a_node_logs_old_and_new_parent() {
        let (mut d, html, body, p) = tree();
        d.enable_mutation_log();
        d.append_child(html, p).unwrap();
        let b = d.take_mutations();
        assert_eq!(
            b.records,
            vec![
                Mutation::Children {
                    parent: body,
                    added: vec![],
                    removed: vec![p]
                },
                Mutation::Children {
                    parent: html,
                    added: vec![p],
                    removed: vec![]
                },
            ]
        );
    }

    #[test]
    fn failed_mutations_log_nothing() {
        let (mut d, html, _, p) = tree();
        d.enable_mutation_log();
        assert_eq!(d.append_child(p, p), Err(DomError::HierarchyRequest));
        assert_eq!(d.append_child(p, html), Err(DomError::HierarchyRequest));
        assert_eq!(d.append_child(p, d.root()), Err(DomError::InvalidNode));
        assert!(!d.set_text(p, "x"));
        assert!(!d.set_attribute(d.root(), "a", "b"));
        d.detach(html);
        d.detach(html); // second detach: no parent
        assert_eq!(d.take_mutations().records.len(), 1, "only the first detach");
    }

    #[test]
    fn log_overflow_collapses() {
        let (mut d, _, _, p) = tree();
        d.enable_mutation_log();
        let cap = d.mutation_log_cap();
        assert_eq!(cap, MIN_MUTATION_LOG_CAP);
        for i in 0..cap {
            d.set_attribute(p, "data-i", i.to_string());
        }
        assert!(!d.take_mutations().overflowed, "exactly the cap still fits");
        for i in 0..=cap {
            d.set_attribute(p, "data-i", format!("v{i}"));
        }
        let b = d.take_mutations();
        assert!(b.overflowed);
        assert!(b.records.is_empty(), "memory is released on overflow");
        assert!(!d.has_pending_mutations());
        d.set_attribute(p, "x", "y");
        assert_eq!(d.take_mutations().records.len(), 1, "logging resumes");
    }

    #[test]
    fn log_cap_grows_with_the_document() {
        let mut d = Document::new();
        for _ in 0..16_000 {
            el(&mut d, "i");
        }
        assert_eq!(d.mutation_log_cap(), d.len() / 8);
    }

    #[test]
    fn bad_ids_never_panic() {
        let (mut d, _, _, p) = tree();
        let (mut other, ..) = tree();
        for _ in 0..50 {
            el(&mut other, "x");
        }
        let far = other.id_at(other.len() - 1).unwrap();
        assert!(d.get(far).is_none());
        assert!(d.id_at(d.len()).is_none());
        assert_eq!(d.id_at(p.index()), Some(p));
        assert!(!d.set_attribute(far, "a", "b"));
        assert!(!d.remove_attribute(far, "a"));
        assert!(!d.set_text(far, "x"));
        assert!(!d.append_text_data(far, "x"));
        assert!(!d.merge_attrs_if_absent(far, [], 8));
        d.detach(far);
        assert_eq!(d.append_child(p, far), Err(DomError::NotFound));
        assert_eq!(d.append_child(far, p), Err(DomError::NotFound));
        let fresh = el(&mut d, "b");
        assert_eq!(
            d.insert_before(p, fresh, Some(far)),
            Err(DomError::NotFound)
        );
    }
}
