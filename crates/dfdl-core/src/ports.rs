//! Ports: interfaces between the processor and the outside world.
//!
//! Adapters implement these traits; the compiler and the runtime only use the traits.

use crate::infoset::{Infoset, NodeId};
use crate::xml::XmlDocument;
use crate::{QName, Value};
use std::sync::Arc;

/// Loads schema documents for `xs:include` and `xs:import`.
pub trait SchemaResolver {
    /// Resolves a `schemaLocation`. `base` is the URI of the document that contains the
    /// include or import, if any.
    fn resolve(&self, location: &str, base: Option<&str>) -> Result<Arc<XmlDocument>, String>;
}

/// Receives the infoset as a stream of events, for example to write XML or JSON.
pub trait InfosetOutputter {
    fn start_element(&mut self, name: &QName, nilled: bool);
    fn simple_value(&mut self, value: &Value);
    fn end_element(&mut self, name: &QName);
}

impl Infoset {
    /// Sends the visible part of the infoset to an outputter, in document order.
    pub fn walk(&self, out: &mut dyn InfosetOutputter) {
        if let Some(root) = self.root() {
            self.walk_node(root, out);
        }
    }

    fn walk_node(&self, id: NodeId, out: &mut dyn InfosetOutputter) {
        let n = self.node(id);
        if n.hidden {
            return;
        }
        out.start_element(&n.name, n.nilled);
        if let Some(v) = &n.value {
            out.simple_value(v);
        }
        for c in &n.children {
            self.walk_node(*c, out);
        }
        out.end_element(&n.name);
    }
}
