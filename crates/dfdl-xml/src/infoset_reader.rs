use crate::string_as_xml::wrapped_xml;
use crate::writer::from_xml_char;
use dfdl_core::QName;
use dfdl_core::infoset::InputElement;

const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

/// Reads an XML infoset, such as the output of [`infoset_to_xml`](crate::infoset_to_xml),
/// as input for the unparser. Characters that the writer moved into the Unicode private use
/// area are moved back (see [`from_xml_char`]). Elements that hold a string as XML get it in
/// [`InputElement::xml`] (see [`string_as_xml`](crate::string_as_xml)).
pub fn read_infoset(text: &str) -> Result<InputElement, String> {
    let doc = roxmltree::Document::parse(text).map_err(|e| e.to_string())?;
    Ok(element(doc.root_element()))
}

fn element(n: roxmltree::Node<'_, '_>) -> InputElement {
    let nil = n.attributes().find(|a| a.namespace() == Some(XSI) && a.name() == "nil").map(|a| a.value().to_string());
    let children: Vec<InputElement> = n.children().filter(|c| c.is_element()).map(element).collect();
    let text = if children.is_empty() {
        n.children().filter_map(|c| c.text()).flat_map(str::chars).map(from_xml_char).collect()
    } else {
        String::new()
    };
    let name = QName::new(n.tag_name().namespace().unwrap_or(""), n.tag_name().name());
    InputElement { name, nil, text, children, xml: wrapped_xml(n) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names_text_and_nil() {
        let x = r#"<ex:r xmlns:ex="urn:x" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <a>1&amp;2&#xE001;</a>
  <b xsi:nil="true"/>
</ex:r>"#;
        let r = read_infoset(x).unwrap();
        assert_eq!(r.name, QName::new("urn:x", "r"));
        assert_eq!(r.children.len(), 2);
        assert_eq!(r.children[0].name, QName::local("a"));
        assert_eq!(r.children[0].text, "1&2\u{1}");
        assert_eq!(r.children[1].nil.as_deref(), Some("true"));
    }

    #[test]
    fn reports_bad_xml() {
        assert!(read_infoset("<a><b></a>").is_err());
    }
}
