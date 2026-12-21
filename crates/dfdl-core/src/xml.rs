//! A minimal XML element tree.
//!
//! Schema documents reach the compiler in this form, so the compiler does not depend on
//! an XML parser. Adapters (see the `dfdl-xml` crate) build it from text.

use crate::{NamespaceScope, QName, SchemaLoc};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct XmlAttr {
    pub name: QName,
    pub value: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum XmlNode {
    Element(XmlElement),
    /// Character data, with CDATA sections included. Comments and processing
    /// instructions are dropped.
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct XmlElement {
    pub name: QName,
    pub attrs: Vec<XmlAttr>,
    pub children: Vec<XmlNode>,
    /// The namespace bindings in scope at this element.
    pub scope: Arc<NamespaceScope>,
    pub loc: SchemaLoc,
}

impl XmlElement {
    /// The value of an attribute in no namespace.
    pub fn attr(&self, local: &str) -> Option<&str> {
        self.attr_ns("", local)
    }

    pub fn attr_ns(&self, ns: &str, local: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.name.ns == ns && a.name.local == local).map(|a| a.value.as_str())
    }

    pub fn is(&self, ns: &str, local: &str) -> bool {
        self.name.ns == ns && self.name.local == local
    }

    /// The child elements in document order.
    pub fn elements(&self) -> impl Iterator<Item = &XmlElement> {
        self.children.iter().filter_map(|c| match c {
            XmlNode::Element(e) => Some(e),
            XmlNode::Text(_) => None,
        })
    }

    pub fn elements_named<'a>(&'a self, ns: &'a str, local: &'a str) -> impl Iterator<Item = &'a XmlElement> + 'a {
        self.elements().filter(move |e| e.is(ns, local))
    }

    pub fn first(&self, ns: &str, local: &str) -> Option<&XmlElement> {
        self.elements().find(|e| e.is(ns, local))
    }

    /// The concatenated character data of the direct children.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for c in &self.children {
            if let XmlNode::Text(t) = c {
                s.push_str(t);
            }
        }
        s
    }

    pub fn has_element_children(&self) -> bool {
        self.elements().next().is_some()
    }
}

/// A parsed XML document.
#[derive(Clone, Debug, PartialEq)]
pub struct XmlDocument {
    /// The identifier that the document was loaded from, such as a path.
    pub uri: Arc<str>,
    pub root: XmlElement,
}
