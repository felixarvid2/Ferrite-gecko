//! The html5lib-tests tree dump format.

use lode_dom::{Document, Namespace, NodeData, NodeId};
use std::fmt::Write;

/// Serializes `doc` the way the html5lib tree-construction tests expect:
/// one `| ` line per node, two spaces of indentation per depth, attributes
/// sorted by name on their own lines. There is no trailing newline.
pub fn serialize_html5lib(doc: &Document) -> String {
    serialize_children(doc, doc.root())
}

/// Serializes a fragment as [`crate::parse_fragment`] returns it: the children
/// of the root `html` element at depth 0, in the same format as
/// [`serialize_html5lib`].
pub fn serialize_html5lib_fragment(doc: &Document) -> String {
    match doc.document_element() {
        Some(root) => serialize_children(doc, root),
        None => String::new(),
    }
}

fn serialize_children(doc: &Document, parent: NodeId) -> String {
    let mut out = String::new();
    // Explicit stack: no recursion, so a hand-built deep tree cannot overflow the call stack.
    let mut work: Vec<(NodeId, usize)> = doc
        .children(parent)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|c| (c, 0))
        .collect();
    while let Some((id, depth)) = work.pop() {
        if !out.is_empty() {
            out.push('\n');
        }
        let indent = "  ".repeat(depth);
        match doc.data(id) {
            NodeData::Document => {}
            NodeData::Doctype {
                name,
                public_id,
                system_id,
            } => {
                let _ = write!(out, "| {indent}<!DOCTYPE {name}");
                if !public_id.is_empty() || !system_id.is_empty() {
                    let _ = write!(out, " \"{public_id}\" \"{system_id}\"");
                }
                out.push('>');
            }
            NodeData::Comment(c) => {
                let _ = write!(out, "| {indent}<!-- {c} -->");
            }
            NodeData::ProcessingInstruction { target, data } => {
                let _ = write!(out, "| {indent}<?{target} {data}?>");
            }
            NodeData::TemplateContents => {
                let _ = write!(out, "| {indent}content");
            }
            NodeData::Text(t) => {
                let _ = write!(out, "| {indent}\"{t}\"");
            }
            NodeData::Element(e) => {
                // Foreign elements are dumped with their namespace prefix.
                match e.namespace {
                    Namespace::Html => {
                        let _ = write!(out, "| {indent}<{}>", e.name);
                    }
                    Namespace::Svg => {
                        let _ = write!(out, "| {indent}<svg {}>", e.name);
                    }
                    Namespace::MathMl => {
                        let _ = write!(out, "| {indent}<math {}>", e.name);
                    }
                }
                // An attribute with a namespace prefix is dumped as
                // `prefix local`; the list is sorted by that name.
                let mut attrs: Vec<(String, &str)> = e
                    .attrs
                    .iter()
                    .map(|a| {
                        let name = match &a.prefix {
                            Some(p) => format!("{p} {}", a.name),
                            None => a.name.clone(),
                        };
                        (name, a.value.as_str())
                    })
                    .collect();
                attrs.sort_by(|a, b| a.0.cmp(&b.0));
                for (name, value) in attrs {
                    let _ = write!(out, "\n| {indent}  {name}=\"{value}\"");
                }
            }
        }
        let kids: Vec<NodeId> = doc.children(id).collect();
        for k in kids.into_iter().rev() {
            work.push((k, depth + 1));
        }
    }
    out
}
