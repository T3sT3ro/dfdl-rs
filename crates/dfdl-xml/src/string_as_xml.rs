//! Strings that XML infosets hold as XML: Daffodil's `dfdlx:runtimeProperties="stringAsXml=true"`.
//!
//! The XML infoset holds such a string in an element named `stringAsXml`, which resets the
//! default namespace:
//!
//! ```xml
//! <xmlStr>
//!   <stringAsXml xmlns="">
//! <p:root xmlns:p="urn:payload">...</p:root>
//!   </stringAsXml>
//! </xmlStr>
//! ```
//!
//! An XML declaration and a DTD cannot be inside another document, so the infoset leaves
//! out the XML declaration of the string, and does not accept a DTD. As in Daffodil, a string
//! that is read back from an infoset starts with the declaration
//! `<?xml version='1.0' encoding='UTF-8'?>`.

use roxmltree::{Document, Node, NodeType};

/// The name of the element that holds the XML of a string.
pub const WRAPPER: &str = "stringAsXml";

/// The XML declaration that a string read from an infoset starts with.
const DECLARATION: &str = "<?xml version='1.0' encoding='UTF-8'?>";

/// The part of the XML document `xml` that goes into an infoset: all but the XML declaration.
/// Fails if `xml` is not a well-formed XML document, or if it has a DTD.
pub(crate) fn content(xml: &str) -> Result<&str, String> {
    let doc = Document::parse(xml).map_err(|e| match e {
        roxmltree::Error::DtdDetected => "the value has a DTD, which an XML infoset cannot hold".to_string(),
        e => format!("the value is not well-formed XML: {}", describe_error(e)),
    })?;
    let mut kids = doc.root().children();
    let first = kids.next().ok_or("The document is empty")?;
    let last = kids.next_back().unwrap_or(first);
    Ok(&xml[first.range().start..last.range().end])
}

fn describe_error(e: roxmltree::Error) -> String {
    use roxmltree::Error as E;
    match e {
        E::InvalidChar(expected, found, pos) => {
            format!("unexpected character '{}' at {pos}, where '{}' is expected", found as char, expected as char)
        }
        E::InvalidChar2(expected, found, pos) => {
            format!("unexpected character '{}' at {pos}, where {expected} is expected", found as char)
        }
        e => e.to_string(),
    }
}

/// The string that the element `n` of an infoset holds as XML: if its only child element is
/// a `stringAsXml` element without a namespace, and its other children are whitespace, this is
/// an XML declaration followed by the content of that element.
pub fn wrapped_xml(n: Node<'_, '_>) -> Option<String> {
    let mut wrapper = None;
    for c in n.children() {
        match c.node_type() {
            NodeType::Element
                if wrapper.is_none()
                    && c.tag_name().name() == WRAPPER
                    && c.tag_name().namespace().unwrap_or("").is_empty() =>
            {
                wrapper = Some(c);
            }
            NodeType::Text if c.text().is_some_and(|t| t.trim().is_empty()) => {}
            _ => return None,
        }
    }
    let wrapper = wrapper?;
    let source = n.document().input_text();
    // The content ends where the end tag of the wrapper starts.
    let content = match wrapper.first_child() {
        Some(first) => {
            let end = wrapper.range().start + source[wrapper.range()].rfind("</")?;
            &source[first.range().start..end]
        }
        None => "",
    };
    Some(format!("{DECLARATION}\n{}", content.trim()))
}

/// Compares two XML documents. Elements must have the same names and attributes, and the
/// same text and comments in the same places. CDATA sections count as text, and processing
/// instructions are not compared.
pub fn same_xml(expected: &str, actual: &str) -> Result<(), String> {
    let e = Document::parse(expected).map_err(|m| format!("the expected XML is not well-formed: {m}"))?;
    let a = Document::parse(actual).map_err(|m| format!("the XML is not well-formed: {m}"))?;
    same_children(e.root(), a.root(), "")
}

/// A child that is compared: an element, a comment, or text with adjacent text joined.
#[derive(Debug)]
enum Part<'a, 'i> {
    Element(Node<'a, 'i>),
    Comment(&'a str),
    Text(String),
}

fn parts<'a, 'i>(n: Node<'a, 'i>) -> Vec<Part<'a, 'i>> {
    let mut parts = Vec::new();
    for c in n.children() {
        match c.node_type() {
            NodeType::Element => parts.push(Part::Element(c)),
            NodeType::Comment => parts.push(Part::Comment(c.text().unwrap_or(""))),
            NodeType::Text => match parts.last_mut() {
                Some(Part::Text(t)) => t.push_str(c.text().unwrap_or("")),
                _ => parts.push(Part::Text(c.text().unwrap_or("").to_string())),
            },
            NodeType::Root | NodeType::PI => {}
        }
    }
    parts
}

fn describe(p: &Part<'_, '_>) -> String {
    match p {
        Part::Element(e) => format!("element {}", e.tag_name().name()),
        Part::Comment(c) => format!("comment '{c}'"),
        Part::Text(t) => format!("text '{t}'"),
    }
}

fn same_children(e: Node<'_, '_>, a: Node<'_, '_>, path: &str) -> Result<(), String> {
    let (ep, ap) = (parts(e), parts(a));
    for (x, y) in ep.iter().zip(&ap) {
        match (x, y) {
            (Part::Element(x), Part::Element(y)) => {
                let path = format!("{path}/{}", x.tag_name().name());
                same_element(*x, *y, &path)?;
            }
            (Part::Comment(x), Part::Comment(y)) if x == y => {}
            (Part::Text(x), Part::Text(y)) if x == y => {}
            _ => return Err(format!("{path}: expected {}, found {}", describe(x), describe(y))),
        }
    }
    match (ep.get(ap.len()), ap.get(ep.len())) {
        (Some(x), _) => Err(format!("{path}: {} is missing", describe(x))),
        (_, Some(y)) => Err(format!("{path}: unexpected {}", describe(y))),
        _ => Ok(()),
    }
}

fn same_element(e: Node<'_, '_>, a: Node<'_, '_>, path: &str) -> Result<(), String> {
    let name = |n: Node<'_, '_>| (n.tag_name().namespace().unwrap_or("").to_string(), n.tag_name().name().to_string());
    if name(e) != name(a) {
        let (en, an) = (name(e), name(a));
        return Err(format!("{path}: expected element {{{}}}{}, found {{{}}}{}", en.0, en.1, an.0, an.1));
    }
    let attrs = |n: Node<'_, '_>| {
        let mut v: Vec<String> = n
            .attributes()
            .map(|a| format!("{{{}}}{}=\"{}\"", a.namespace().unwrap_or(""), a.name(), a.value()))
            .collect();
        v.sort();
        v.join(" ")
    };
    if attrs(e) != attrs(a) {
        return Err(format!("{path}: expected the attributes {}, found {}", attrs(e), attrs(a)));
    }
    same_children(e, a, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_leaves_out_the_declaration() {
        let xml = "<?xml version='1.0'?>\n<!-- c -->\n<r a='1'><![CDATA[x]]></r>";
        assert_eq!(content(xml).unwrap(), "<!-- c -->\n<r a='1'><![CDATA[x]]></r>");
        assert!(content("<r><x></r>").is_err());
        assert!(content("<!DOCTYPE r [<!ENTITY e 'x'>]><r>&e;</r>").is_err());
    }

    #[test]
    fn reads_the_wrapper() {
        let infoset = "<e>\n  <stringAsXml xmlns=\"\">\n<r>a<![CDATA[<b>]]></r>\n  </stringAsXml>\n</e>";
        let doc = Document::parse(infoset).unwrap();
        let xml = wrapped_xml(doc.root_element()).unwrap();
        assert_eq!(xml, "<?xml version='1.0' encoding='UTF-8'?>\n<r>a<![CDATA[<b>]]></r>");
        let other = Document::parse("<e><stringAsXml/><x/></e>").unwrap();
        assert_eq!(wrapped_xml(other.root_element()), None);
    }

    #[test]
    fn compares_documents() {
        assert!(
            same_xml("<r b='2' a='1'>x<![CDATA[y]]><?pi?></r>", "<?xml version='1.0'?><r a='1' b='2'>xy</r>").is_ok()
        );
        assert!(same_xml("<p:r xmlns:p='urn:p'/>", "<q:r xmlns:q='urn:p'/>").is_ok());
        let e = same_xml("<r><f>1</f><f>2</f></r>", "<r><f>1</f><f>3</f></r>").unwrap_err();
        assert_eq!(e, "/r/f: expected text '2', found text '3'");
        assert!(same_xml("<r><!--a--></r>", "<r/>").is_err());
    }
}
