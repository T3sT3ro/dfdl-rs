//! Ports: interfaces between the processor and the outside world.
//!
//! Adapters implement these traits; the compiler and the runtime only use the traits.

use crate::infoset::{Infoset, NodeId};
use crate::xml::XmlDocument;
use crate::{PrimType, QName, Value};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// Loads schema documents for `xs:include` and `xs:import`.
pub trait SchemaResolver {
    /// Resolves a `schemaLocation`. `base` is the URI of the document that contains the
    /// include or import, if any.
    fn resolve(&self, location: &str, base: Option<&str>) -> Result<Arc<XmlDocument>, String>;
}

/// A layer transform, the Daffodil extension `dfdlx:layer`. A layer decodes the data of a
/// sequence before the sequence is parsed, and encodes the data that the sequence writes
/// when it is unparsed. Layers compress data, for example, or compute checksums.
///
/// A layer exchanges values with the schema through the variables in its namespace: it reads
/// its parameters when it starts, and it sets its results when it ends. A schema that uses
/// the layer defines these variables, with the same types.
pub trait Layer: Send + Sync {
    /// The name that `dfdlx:layer` uses for the layer.
    fn name(&self) -> QName;

    /// The variables that the layer reads when it starts: their local names and types. Their
    /// values are passed to [`Layer::decode`] and [`Layer::encode`] in this order.
    fn parameters(&self) -> &[(&str, PrimType)] {
        &[]
    }

    /// The variables that the layer sets when it ends, in the order of [`Decoded::results`]
    /// and [`Encoded::results`].
    fn results(&self) -> &[(&str, PrimType)] {
        &[]
    }

    /// Decodes the data at the start of the layer. `data` holds the bytes up to the end of
    /// the enclosing length, or of all data.
    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError>;

    /// Encodes the data that the content of the layer wrote.
    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError>;
}

/// The data that a layer decoded.
#[derive(Clone, Debug, Default)]
pub struct Decoded {
    pub data: Vec<u8>,
    /// The number of input bytes that the layer used.
    pub consumed: usize,
    /// The values of the result variables.
    pub results: Vec<Value>,
}

/// The data that a layer encoded.
#[derive(Clone, Debug, Default)]
pub struct Encoded {
    pub data: Vec<u8>,
    /// The values of the result variables.
    pub results: Vec<Value>,
}

/// An error of a layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerError {
    /// The data does not fit the layer: a processing error.
    Processing(String),
    /// A parameter of the layer is not valid: a schema definition error.
    Schema(String),
}

/// The layers that schemas can use, by name.
#[derive(Clone, Default)]
pub struct Layers(BTreeMap<QName, Arc<dyn Layer>>);

impl Layers {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a layer. It replaces a layer with the same name.
    pub fn add(&mut self, layer: Arc<dyn Layer>) {
        self.0.insert(layer.name(), layer);
    }

    /// Adds the layers of `other`. They replace layers with the same names.
    pub fn extend(&mut self, other: Layers) {
        self.0.extend(other.0);
    }

    pub fn get(&self, name: &QName) -> Option<&Arc<dyn Layer>> {
        self.0.get(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &QName> {
        self.0.keys()
    }
}

impl fmt::Debug for Layers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

/// A function that expressions call by its expanded name, such as a user-defined function
/// of Daffodil. Calls with constant arguments are computed when the schema is compiled.
pub trait Function: Send + Sync {
    fn name(&self) -> QName;

    /// The types of the parameters. The arguments of a call are converted to them.
    fn parameters(&self) -> &[PrimType];

    /// The type of the result.
    fn result(&self) -> PrimType;

    /// Computes the result. An error is a processing error at run time.
    fn call(&self, args: &[Value]) -> Result<Value, String>;
}

/// The functions that expressions can call, in addition to the functions of DFDL. Copies
/// share the functions.
#[derive(Clone, Default)]
pub struct Functions(Arc<BTreeMap<QName, Arc<dyn Function>>>);

impl Functions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a function. It replaces a function with the same name.
    pub fn add(&mut self, function: Arc<dyn Function>) {
        Arc::make_mut(&mut self.0).insert(function.name(), function);
    }

    /// Adds the functions of `other`. They replace functions with the same names.
    pub fn extend(&mut self, other: &Functions) {
        Arc::make_mut(&mut self.0).extend(other.0.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    pub fn get(&self, name: &QName) -> Option<&Arc<dyn Function>> {
        self.0.get(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &QName> {
        self.0.keys()
    }
}

impl fmt::Debug for Functions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

/// Holds the data of large binary objects outside the infoset (Daffodil's
/// `dfdlx:objectKind="bytes"`). The infoset holds the URI of the data instead.
pub trait BlobStore: Send + Sync {
    /// Stores the data of an object that was parsed, and returns its URI.
    fn store(&self, data: &[u8]) -> Result<String, String>;

    /// Reads the data of an object to unparse it.
    fn load(&self, uri: &str) -> Result<Vec<u8>, String>;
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
