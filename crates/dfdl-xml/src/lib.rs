//! XML adapters: schema documents in, infosets in and out.
//!
//! * [`read_document`] parses XML text into the core [`XmlDocument`] tree.
//! * [`FileResolver`], [`MemoryResolver`] and [`EmbeddedResolver`] implement the
//!   [`SchemaResolver`](dfdl_core::ports::SchemaResolver) port.
//! * [`XmlInfosetWriter`] implements the [`InfosetOutputter`](dfdl_core::ports::InfosetOutputter) port.
//! * [`read_infoset`] reads an XML infoset as input for the unparser.
//! * [`string_as_xml`] holds strings as XML in infosets (Daffodil's `stringAsXml`).

mod infoset_reader;
mod reader;
mod resolver;
pub mod string_as_xml;
mod writer;

pub use infoset_reader::read_infoset;
pub use reader::{read_document, read_document_from};
pub use resolver::{ChainResolver, EmbeddedResolver, FileResolver, MemoryResolver};
pub use writer::{XmlInfosetWriter, from_xml_char, infoset_to_xml, infoset_to_xml_with, to_xml_char};

pub use dfdl_core::xml::{XmlAttr, XmlDocument, XmlElement, XmlNode};
