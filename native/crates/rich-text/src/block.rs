//! Atomic formatted blocks: a host-sanitized HTML fragment (for example a signature table)
//! carried as one opaque block node in the document.
//!
//! The editor never invents HTML for a block. It stores only what the host's [`BlockImporter`]
//! returned (canonical safe HTML and its plain text), serializes that HTML back out, and asks
//! the importer again whenever markup enters the document (paste, draft reload, block edit).
//! Without an importer the default editor parses tables exactly as before.

use crate::html::dom::{Dom, DomData, NodeId};
use crate::html::serialize::{escape_attr, escape_text};
use crate::model::{Attrs, Fragment, Node};
use crate::schema::NodeType;
use crate::state::Selection;

/// Turns an HTML fragment containing a table into the host's canonical safe HTML fragment and
/// its plain text (table cells included). `None` when the fragment has no table or is rejected.
pub type BlockImporter = fn(&str) -> Option<(String, String)>;

/// The maximum element nesting accepted before the recursive DOM-to-document parser runs.
pub(crate) const MAX_HTML_DEPTH: usize = 64;

/// The importer and what to do when a table in the markup is rejected.
#[derive(Clone, Copy)]
pub struct BlockImport {
    pub importer: BlockImporter,
    /// `true` aborts the whole parse (`BlockRejected`); `false` parses the table as ordinary
    /// content, which is how a draft keeps its text when a stored table is no longer accepted.
    pub reject_on_failure: bool,
}

/// Markup was refused (a rejected table or nesting beyond [`MAX_HTML_DEPTH`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockRejected;

/// A new formatted block node holding the importer's canonical HTML and plain text.
pub(crate) fn block_node(html: String, text: String) -> Node {
    let attrs = Attrs { block_html: Some(html), block_text: Some(text), ..Attrs::default() };
    Node::new(NodeType::FormattedBlock, attrs, Fragment::empty(), Vec::new())
}

/// Whether a fragment contains a formatted block.
pub(crate) fn contains_block(fragment: &Fragment) -> bool {
    fragment.nodes().iter().any(|n| n.node_type() == NodeType::FormattedBlock)
}

/// The position of the selected formatted block, if the selection is one (as a node, or a range
/// covering exactly one block).
pub(crate) fn selected_block_pos(doc: &Node, sel: &Selection) -> Option<usize> {
    match sel {
        Selection::Node { pos } => doc
            .node_at(*pos)
            .filter(|n| n.node_type() == NodeType::FormattedBlock)
            .map(|_| *pos),
        _ => {
            let (from, to) = (sel.from(doc), sel.to(doc));
            if from >= to {
                return None;
            }
            let node = doc.node_at(from)?;
            (node.node_type() == NodeType::FormattedBlock && from + node.node_size() == to).then_some(from)
        }
    }
}

/// Whether the DOM under `root` stays within `max` element levels (iterative, so an adversarial
/// fragment is bounded before the recursive document parser sees it).
pub(crate) fn dom_within_depth(dom: &Dom, root: NodeId, max: usize) -> bool {
    let mut stack = vec![(root, 0usize)];
    while let Some((id, depth)) = stack.pop() {
        if !dom.is_element(id) {
            continue;
        }
        let next = depth + 1;
        if next > max {
            return false;
        }
        for &child in dom.children(id) {
            stack.push((child, next));
        }
    }
    true
}

/// Whether the DOM under `root` contains an HTML `table` element (iterative).
pub(crate) fn dom_contains_table(dom: &Dom, root: NodeId) -> bool {
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if dom.is_html_element(id) && dom.tag(id).is_some_and(|t| t.eq_ignore_ascii_case("table")) {
            return true;
        }
        stack.extend_from_slice(dom.children(id));
    }
    false
}

const VOID_TAGS: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr",
];

/// Serializes an element subtree of the parsed DOM back to HTML for the importer. Comments and
/// other non-element nodes are dropped; text and attribute values are escaped.
pub(crate) fn serialize_dom_element(dom: &Dom, id: NodeId) -> String {
    let mut out = String::new();
    write_node(dom, id, &mut out);
    out
}

fn write_node(dom: &Dom, id: NodeId, out: &mut String) {
    match &dom.nodes[id].data {
        DomData::Element { name, attrs, .. } => {
            let tag = name.local.to_ascii_lowercase();
            out.push('<');
            out.push_str(&tag);
            for (key, value) in attrs {
                out.push(' ');
                out.push_str(key);
                out.push_str("=\"");
                escape_attr(value, out);
                out.push('"');
            }
            out.push('>');
            if VOID_TAGS.contains(&tag.as_str()) {
                return;
            }
            for &child in dom.children(id) {
                write_node(dom, child, out);
            }
            out.push_str("</");
            out.push_str(&tag);
            out.push('>');
        }
        DomData::Text(text) => escape_text(text, out),
        _ => {}
    }
}
