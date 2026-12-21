use dfdl_core::xml::{XmlAttr, XmlDocument, XmlElement, XmlNode};
use dfdl_core::{NamespaceScope, QName, SchemaLoc};
use std::path::Path;
use std::sync::Arc;

/// Parses XML text. `uri` identifies the document in diagnostics and resolves relative
/// schema locations.
pub fn read_document(text: &str, uri: &str) -> Result<XmlDocument, String> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opts).map_err(|e| format!("{uri}: {e}"))?;
    let uri: Arc<str> = Arc::from(uri);
    let root = convert(&doc, doc.root_element(), &uri, &Arc::new(NamespaceScope::new()));
    Ok(XmlDocument { uri, root })
}

/// Reads and parses an XML file.
pub fn read_document_from(path: &Path) -> Result<XmlDocument, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    read_document(&text, &path.to_string_lossy())
}

fn convert(
    doc: &roxmltree::Document<'_>,
    node: roxmltree::Node<'_, '_>,
    uri: &Arc<str>,
    parent_scope: &Arc<NamespaceScope>,
) -> XmlElement {
    let mut scope = NamespaceScope::new();
    for ns in node.namespaces() {
        scope.bind(ns.name().unwrap_or(""), ns.uri());
    }
    let scope = if &scope == parent_scope.as_ref() { parent_scope.clone() } else { Arc::new(scope) };
    let pos = doc.text_pos_at(node.range().start);
    let loc = SchemaLoc { doc: uri.clone(), line: pos.row, column: pos.col };
    let name = QName::new(node.tag_name().namespace().unwrap_or(""), node.tag_name().name());
    let attrs = node
        .attributes()
        .map(|a| XmlAttr { name: QName::new(a.namespace().unwrap_or(""), a.name()), value: a.value().to_string() })
        .collect();
    let mut children = Vec::new();
    for c in node.children() {
        if c.is_element() {
            children.push(XmlNode::Element(convert(doc, c, uri, &scope)));
        } else if c.is_text() {
            let t = c.text().unwrap_or("");
            match children.last_mut() {
                Some(XmlNode::Text(prev)) => prev.push_str(t),
                _ => children.push(XmlNode::Text(t.to_string())),
            }
        }
    }
    XmlElement { name, attrs, children, scope, loc }
}
