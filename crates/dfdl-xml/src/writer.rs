use crate::string_as_xml;
use dfdl_core::infoset::{Infoset, NodeId};
use dfdl_core::ports::InfosetOutputter;
use dfdl_core::{QName, Value};
use std::collections::BTreeMap;

/// Maps characters that XML 1.0 cannot represent into the Unicode private use area, as
/// Daffodil does: U+0000-U+001F (except tab, LF and CR) move to U+E000 + c, and U+FFFE and
/// U+FFFF move to U+F0FE and U+F0FF.
pub fn to_xml_char(c: char) -> char {
    let cp = c as u32;
    if cp < 0x20 && !matches!(cp, 0x9 | 0xA | 0xD) {
        char::from_u32(0xE000 + cp).unwrap_or(c)
    } else if cp == 0xFFFE || cp == 0xFFFF {
        char::from_u32(cp - 0xF00).unwrap_or(c)
    } else {
        c
    }
}

/// The inverse of [`to_xml_char`]. U+E00D also gives CR, because an XML reader turns a CR
/// in text into LF, so an infoset can only hold a CR in the private use area.
pub fn from_xml_char(c: char) -> char {
    let cp = c as u32;
    if (0xE000..0xE020).contains(&cp) && !matches!(cp - 0xE000, 0x9 | 0xA) {
        char::from_u32(cp - 0xE000).unwrap_or(c)
    } else if cp == 0xF0FE || cp == 0xF0FF {
        char::from_u32(cp + 0xF00).unwrap_or(c)
    } else {
        c
    }
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars().map(to_xml_char) {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
}

/// Writes an infoset as indented XML text.
pub struct XmlInfosetWriter {
    out: String,
    depth: usize,
    prefixes: BTreeMap<String, String>,
    /// Where the namespace declarations of the root element go, once it is started.
    root_decls_at: Option<usize>,
    /// The namespaces that the root element declares so far.
    declared: Vec<String>,
    /// Some element is nil, so the root must declare the xsi prefix.
    uses_xsi: bool,
    has_children: Vec<bool>,
    pretty: bool,
}

impl XmlInfosetWriter {
    /// `prefixes` maps namespace URIs to the prefixes to use; other namespaces get
    /// generated prefixes.
    pub fn new(prefixes: BTreeMap<String, String>, pretty: bool) -> Self {
        XmlInfosetWriter {
            out: String::new(),
            depth: 0,
            prefixes,
            root_decls_at: None,
            declared: Vec::new(),
            uses_xsi: false,
            has_children: Vec::new(),
            pretty,
        }
    }

    /// Returns the XML. Namespaces that first appear below the root, and the xsi prefix
    /// of nil elements, are declared on the root element.
    pub fn finish(mut self) -> String {
        if let Some(at) = self.root_decls_at {
            let mut decls = self.namespace_decls();
            if self.uses_xsi {
                decls.push_str(" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"");
            }
            self.out.insert_str(at, &decls);
        }
        self.out
    }

    /// Declarations for the namespaces that the root element does not declare yet.
    fn namespace_decls(&mut self) -> String {
        let mut decls = String::new();
        for (u, p) in &self.prefixes {
            if !self.declared.contains(u) {
                decls.push_str(&format!(" xmlns:{p}=\"{u}\""));
                self.declared.push(u.clone());
            }
        }
        decls
    }

    fn qname(&mut self, n: &QName) -> String {
        if n.ns.is_empty() {
            return n.local.clone();
        }
        let len = self.prefixes.len();
        let p = self.prefixes.entry(n.ns.clone()).or_insert_with(|| format!("ns{}", len + 1)).clone();
        format!("{p}:{}", n.local)
    }

    /// Writes the value of a string as XML, in a `stringAsXml` element, as Daffodil does (see
    /// [`string_as_xml`](crate::string_as_xml)). Fails if the value is not a well-formed XML
    /// document, or if it has a DTD.
    pub fn xml_value(&mut self, xml: &str) -> Result<(), String> {
        let content = string_as_xml::content(xml)?;
        if let Some(h) = self.has_children.last_mut() {
            *h = true;
        }
        self.indent();
        self.out.push_str(&format!("<{} xmlns=\"\">", string_as_xml::WRAPPER));
        if self.pretty {
            self.out.push('\n');
        }
        self.out.push_str(content);
        self.indent();
        self.out.push_str(&format!("</{}>", string_as_xml::WRAPPER));
        Ok(())
    }

    fn indent(&mut self) {
        if self.pretty {
            self.out.push('\n');
            for _ in 0..self.depth {
                self.out.push_str("  ");
            }
        }
    }
}

impl InfosetOutputter for XmlInfosetWriter {
    fn start_element(&mut self, name: &QName, nilled: bool) {
        if let Some(h) = self.has_children.last_mut() {
            *h = true;
        }
        if !self.out.is_empty() {
            self.indent();
        }
        let q = self.qname(name);
        self.out.push('<');
        self.out.push_str(&q);
        if self.root_decls_at.is_none() {
            let decls = self.namespace_decls();
            self.out.push_str(&decls);
            self.root_decls_at = Some(self.out.len());
        }
        if nilled {
            self.uses_xsi = true;
            self.out.push_str(" xsi:nil=\"true\"");
        }
        self.out.push('>');
        self.depth += 1;
        self.has_children.push(false);
    }

    fn simple_value(&mut self, value: &Value) {
        let s = value.to_canonical_string();
        escape(&s, &mut self.out);
    }

    fn end_element(&mut self, name: &QName) {
        self.depth -= 1;
        if self.has_children.pop() == Some(true) {
            self.indent();
        }
        let q = self.qname(name);
        self.out.push_str("</");
        self.out.push_str(&q);
        self.out.push('>');
    }
}

/// Writes an infoset as XML. Namespace prefixes are declared on the root element.
/// `preferred` gives prefixes to use by namespace; other namespaces get `ns1`, `ns2`, ...
pub fn infoset_to_xml(infoset: &Infoset, preferred: &BTreeMap<String, String>) -> String {
    let mut w = XmlInfosetWriter::new(prefixes(infoset, preferred), true);
    infoset.walk(&mut w);
    w.finish()
}

/// Writes an infoset as XML, like [`infoset_to_xml`], but writes the strings of the element
/// declarations for which `as_xml` is true as XML (see [`string_as_xml`](crate::string_as_xml)).
/// Fails if such a string is not a well-formed XML document.
pub fn infoset_to_xml_with(
    infoset: &Infoset,
    preferred: &BTreeMap<String, String>,
    as_xml: &dyn Fn(u32) -> bool,
) -> Result<String, String> {
    let mut w = XmlInfosetWriter::new(prefixes(infoset, preferred), true);
    if let Some(root) = infoset.root() {
        write_node(infoset, root, &mut w, as_xml)?;
    }
    Ok(w.finish())
}

fn write_node(
    infoset: &Infoset,
    id: NodeId,
    w: &mut XmlInfosetWriter,
    as_xml: &dyn Fn(u32) -> bool,
) -> Result<(), String> {
    let n = infoset.node(id);
    if n.hidden {
        return Ok(());
    }
    w.start_element(&n.name, n.nilled);
    match &n.value {
        Some(Value::String(s)) if as_xml(n.decl) => {
            w.xml_value(s).map_err(|m| format!("Element {} has stringAsXml=true, but {m}", n.name))?
        }
        Some(v) => w.simple_value(v),
        None => {}
    }
    for c in &n.children {
        write_node(infoset, *c, w, as_xml)?;
    }
    w.end_element(&n.name);
    Ok(())
}

/// Prefixes for the namespaces of the infoset, collected first so that all declarations go on
/// the root element.
fn prefixes(infoset: &Infoset, preferred: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut prefixes = BTreeMap::new();
    let mut n = 0;
    for i in 0..infoset.len() {
        let ns = &infoset.node(NodeId(i as u32)).name.ns;
        if ns.is_empty() || prefixes.contains_key(ns) {
            continue;
        }
        let p = match preferred.get(ns).filter(|p| !prefixes.values().any(|q| q == *p)) {
            Some(p) => p.clone(),
            None => loop {
                n += 1;
                let p = format!("ns{n}");
                if !preferred.values().any(|q| *q == p) {
                    break p;
                }
            },
        };
        prefixes.insert(ns.clone(), p);
    }
    prefixes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_declares_xsi_for_nil_children() {
        let mut w = XmlInfosetWriter::new(BTreeMap::new(), false);
        let root = QName::new("urn:x", "r");
        let child = QName::new("", "e");
        w.start_element(&root, false);
        w.start_element(&child, true);
        w.end_element(&child);
        w.end_element(&root);
        assert_eq!(
            w.finish(),
            r#"<ns1:r xmlns:ns1="urn:x" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"><e xsi:nil="true"></e></ns1:r>"#
        );
    }
}
