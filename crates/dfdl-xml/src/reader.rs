use dfdl_core::xml::{XmlAttr, XmlDocument, XmlElement, XmlNode};
use dfdl_core::{NamespaceScope, QName, SchemaLoc};
use std::path::Path;
use std::sync::Arc;

/// Parses XML text. `uri` identifies the document in diagnostics and resolves relative
/// schema locations.
pub fn read_document(text: &str, uri: &str) -> Result<XmlDocument, String> {
    // A DOCTYPE is disallowed, so that entities cannot expand or read other files.
    let opts = roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, opts).map_err(|e| match e {
        roxmltree::Error::DtdDetected => format!("{uri}: DOCTYPE is disallowed in DFDL schemas and XML infosets"),
        e => format!("{uri}: {e}"),
    })?;
    // Namespaces in XML 1.0, section 3: roxmltree checks the URI of xmlns, but not the prefix.
    if doc.descendants().any(|n| n.namespaces().any(|ns| ns.name() == Some("xmlns"))) {
        return Err(format!("{uri}: The prefix \"xmlns\" cannot be bound to a namespace explicitly"));
    }
    let uri: Arc<str> = Arc::from(uri);
    let root = convert(&doc, doc.root_element(), &uri, &Arc::new(NamespaceScope::new()));
    Ok(XmlDocument { uri, root })
}

/// Reads and parses an XML file.
pub fn read_document_from(path: &Path) -> Result<XmlDocument, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let text = decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    read_document(&text, &path.to_string_lossy())
}

/// Decodes the bytes of an XML document. The encoding comes from the byte order mark or
/// the first characters, as in Appendix F of the XML 1.0 spec, and otherwise from the
/// encoding declaration. UTF-8, UTF-16 and ISO-8859-1 are supported.
pub fn decode(bytes: &[u8]) -> Result<String, String> {
    let utf16 = |data: &[u8], be: bool| -> Result<String, String> {
        let units = data.chunks(2).map(|c| {
            let pair = [c[0], *c.get(1).unwrap_or(&0)];
            if be { u16::from_be_bytes(pair) } else { u16::from_le_bytes(pair) }
        });
        char::decode_utf16(units).collect::<Result<String, _>>().map_err(|e| format!("invalid UTF-16: {e}"))
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => return String::from_utf8(rest.to_vec()).map_err(|e| e.to_string()),
        [0xFE, 0xFF, rest @ ..] => return utf16(rest, true),
        [0xFF, 0xFE, rest @ ..] => return utf16(rest, false),
        [0x00, b'<', 0x00, b'?', ..] => return utf16(bytes, true),
        [b'<', 0x00, b'?', 0x00, ..] => return utf16(bytes, false),
        _ => {}
    }
    let head = &bytes[..bytes.len().min(200)];
    let decl = head.split(|b| *b == b'>').next().map(String::from_utf8_lossy).unwrap_or_default();
    let latin1 = decl.starts_with("<?xml")
        && ["iso-8859-1", "latin1", "iso8859-1"].iter().any(|e| decl.to_ascii_lowercase().contains(e));
    if latin1 {
        return Ok(bytes.iter().map(|b| *b as char).collect());
    }
    String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doctype_is_disallowed() {
        let e = read_document("<!DOCTYPE a [<!ENTITY x \"y\">]><a>&x;</a>", "t.xsd").unwrap_err();
        assert!(e.contains("DOCTYPE is disallowed"), "{e}");
    }

    #[test]
    fn decodes_utf16_and_latin1() {
        let text = "<?xml version='1.0' encoding='UTF-16BE'?><a>é</a>";
        let be: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        let le: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode(&be).unwrap(), text);
        assert_eq!(decode(&le).unwrap(), text);
        assert_eq!(
            decode(b"<?xml version='1.0' encoding='ISO-8859-1'?><a>\xE9</a>").unwrap(),
            "<?xml version='1.0' encoding='ISO-8859-1'?><a>é</a>"
        );
        assert!(read_document(&decode(&be).unwrap(), "t").is_ok());
    }
}
