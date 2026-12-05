//! The html5lib-tests tree dump format.

use lode_dom::{Document, NodeData, NodeId};
use std::fmt::Write;

/// Serializes `doc` the way the html5lib tree-construction tests expect:
/// one `| ` line per node, two spaces of indentation per depth, attributes
/// sorted by name on their own lines. There is no trailing newline.
pub fn serialize_html5lib(doc: &Document) -> String {
    let mut out = String::new();
    // Explicit stack: no recursion, so a hand-built deep tree cannot overflow the call stack.
    let mut work: Vec<(NodeId, usize)> = doc
        .children(doc.root())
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
                let _ = write!(out, "| {indent}<{}>", e.name);
                let mut attrs: Vec<_> = e.attrs.iter().collect();
                attrs.sort_by(|a, b| a.name.cmp(&b.name));
                for a in attrs {
                    let _ = write!(out, "\n| {indent}  {}=\"{}\"", a.name, a.value);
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
