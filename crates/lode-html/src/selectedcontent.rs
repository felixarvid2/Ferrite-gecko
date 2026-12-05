//! `<selectedcontent>` (HTML section 4.10.17): after parsing, each enabled
//! `selectedcontent` element holds a copy of the children of its `select`'s
//! selected `option` (or, for `select multiple`, a copy of every option).
//!
//! The spec updates these elements from DOM insertion steps while parsing; the
//! parser runs no scripts, so one pass over the finished tree gives the same
//! result. The pass is iterative (no recursion on tree depth) and copies at
//! most [`MAX_CLONED_NODES`] nodes per document, so many `selectedcontent`
//! elements cannot multiply a large option without bound.

use lode_dom::{Document, NodeData, NodeId};

/// Cap on the nodes created by one [`update`] call.
const MAX_CLONED_NODES: usize = 100_000;

fn name(doc: &Document, id: NodeId) -> &str {
    doc.element(id).map_or("", |e| e.name.as_str())
}

fn has_attr(doc: &Document, id: NodeId, attr: &str) -> bool {
    doc.element(id).is_some_and(|e| e.attr(attr).is_some())
}

/// The `select` a `selectedcontent` element reflects, or `None` if it is
/// disabled (nested in an `option`, a `selectedcontent` or two `select`s).
fn selectedcontent_select(doc: &Document, sc: NodeId) -> Option<NodeId> {
    let mut nearest = None;
    for a in doc.ancestors(sc) {
        match name(doc, a) {
            "select" if nearest.is_none() => nearest = Some(a),
            "select" | "option" | "selectedcontent" => return None,
            _ => {}
        }
    }
    nearest
}

/// The next node after `node` within `root` in tree order, skipping `node`'s
/// descendants when `skip_children` is set.
fn next_in(doc: &Document, root: NodeId, node: NodeId, skip_children: bool) -> Option<NodeId> {
    if !skip_children && let Some(c) = doc.node(node).first_child() {
        return Some(c);
    }
    let mut cur = node;
    loop {
        if cur == root {
            return None;
        }
        if let Some(s) = doc.node(cur).next_sibling() {
            return Some(s);
        }
        cur = doc.node(cur).parent()?;
    }
}

/// The select's list of options.
fn list_of_options(doc: &Document, select: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut node = doc.node(select).first_child();
    while let Some(n) = node {
        let nm = name(doc, n);
        if nm == "option" {
            out.push(n);
        }
        let nested_optgroup = nm == "optgroup"
            && doc
                .ancestors(n)
                .take_while(|&a| a != select)
                .any(|a| name(doc, a) == "optgroup");
        let skip = matches!(
            nm,
            "select" | "hr" | "option" | "datalist" | "selectedcontent"
        ) || nested_optgroup;
        node = next_in(doc, select, n, skip);
    }
    out
}

fn display_size(doc: &Document, select: NodeId, multiple: bool) -> u64 {
    let parsed = doc
        .element(select)
        .and_then(|e| e.attr("size"))
        .and_then(|v| {
            let v = v.trim_start_matches(['\t', '\n', '\x0c', '\r', ' ']);
            let v = v.strip_prefix('+').unwrap_or(v);
            let digits: String = v.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u64>().ok()
        });
    parsed.unwrap_or(if multiple { 4 } else { 1 })
}

fn option_disabled(doc: &Document, option: NodeId) -> bool {
    has_attr(doc, option, "disabled")
        || doc
            .node(option)
            .parent()
            .is_some_and(|p| name(doc, p) == "optgroup" && has_attr(doc, p, "disabled"))
}

fn excluded(doc: &Document, id: NodeId) -> bool {
    matches!(
        name(doc, id),
        "script" | "frame" | "iframe" | "embed" | "object"
    )
}

fn shallow_clone(doc: &mut Document, id: NodeId) -> NodeId {
    match doc.data(id).clone() {
        NodeData::Element(e) => {
            let new = doc.create_element(&e.name, Vec::new());
            if let Some(n) = doc.element_mut(new) {
                n.attrs = e.attrs;
            }
            new
        }
        NodeData::Text(t) => doc.create_text(t),
        NodeData::Comment(c) => doc.create_comment(c),
        NodeData::ProcessingInstruction { target, data } => {
            doc.create_processing_instruction(target, data)
        }
        // Doctype/document nodes never occur inside an option.
        _ => doc.create_comment(String::new()),
    }
}

/// Appends deep copies of `src`'s children (minus excluded elements) to `dst`.
fn clone_children(doc: &mut Document, src: NodeId, dst: NodeId, budget: &mut usize) {
    let mut work = vec![(src, dst)];
    while let Some((from, to)) = work.pop() {
        let kids: Vec<NodeId> = doc.children(from).collect();
        for k in kids {
            if excluded(doc, k) {
                continue;
            }
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let c = shallow_clone(doc, k);
            let _ = doc.append_child(to, c);
            work.push((k, c));
        }
    }
}

/// Fills every enabled `selectedcontent` element of `doc` (see the module docs).
pub(crate) fn update(doc: &mut Document) {
    let root = doc.root();
    let all: Vec<NodeId> = doc
        .descendants(root)
        .filter(|&n| name(doc, n) == "selectedcontent")
        .collect();
    let mut budget = MAX_CLONED_NODES;
    for sc in all {
        let Some(select) = selectedcontent_select(doc, sc) else {
            continue;
        };
        let options = list_of_options(doc, select);
        let multiple = has_attr(doc, select, "multiple");
        let old: Vec<NodeId> = doc.children(sc).collect();
        for c in old {
            doc.detach(c);
        }
        if multiple {
            for o in options {
                if budget == 0 {
                    return;
                }
                budget -= 1;
                let copy = shallow_clone(doc, o);
                clone_children(doc, o, copy, &mut budget);
                let _ = doc.append_child(sc, copy);
            }
            continue;
        }
        let selected = options
            .iter()
            .rev()
            .find(|&&o| has_attr(doc, o, "selected"))
            .copied()
            .or_else(|| {
                (display_size(doc, select, false) == 1)
                    .then(|| options.iter().find(|&&o| !option_disabled(doc, o)).copied())
                    .flatten()
            });
        if let Some(o) = selected {
            clone_children(doc, o, sc, &mut budget);
        }
    }
}
