//! JSON adapters: infosets out and in, in the JSON format of Apache Daffodil.
//!
//! * [`infoset_to_json`] writes an infoset. The document is an object with the root element
//!   as its only member. The occurrences of an array are a JSON array, a nilled element is
//!   `null`, and numbers and booleans are JSON numbers and booleans. Names have no namespaces.
//! * [`read_infoset`] reads a JSON infoset as input for the unparser. Its elements have no
//!   namespace, so the unparser has to match them by local name.

mod reader;
mod writer;

pub use reader::read_infoset;
pub use writer::infoset_to_json;
