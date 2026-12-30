//! dfdl-rs: compile DFDL schemas, and parse and unparse data with them.
//!
//! This crate wires the adapters (file-based schema loading, XML and JSON infosets) to the schema
//! compiler and the runtime. With the feature `daffodil`, which is on by default, it also
//! adds the extensions of Apache Daffodil: its layers (`dfdlx:layer`) and their schemas.
//!
//! ```no_run
//! let p = dfdl::Processor::compile_file("format.dfdl.xsd".as_ref(), &dfdl::Options::default()).unwrap();
//! let out = p.parse(&std::fs::read("data.bin").unwrap(), &Default::default());
//! println!("{}", dfdl::to_xml(&out.infoset));
//! ```

use dfdl_core::Diagnostics;
use dfdl_core::xml::XmlDocument;
use dfdl_ir::{ElementId, Schema};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod blobs;

pub use blobs::FileBlobs;
pub use dfdl_compiler::CompileOptions;
pub use dfdl_core::infoset::{Infoset, InputElement};
pub use dfdl_core::ports::{BlobStore, Function, Functions, Layer, Layers, SchemaResolver};
pub use dfdl_core::rules::{self, Behavior, Category, Check, Level, Profile, Rules};
pub use dfdl_core::{DiagKind, Diagnostic};
pub use dfdl_expr::UnqualifiedPathStepPolicy;
pub use dfdl_io::{CharTable, Charset, Charsets};
pub use dfdl_ir::{InvalidRestrictionPolicy, Tunables};
pub use dfdl_runtime::ExternalVariable;
pub use dfdl_runtime::{Blobs, ParseOptions, ParseOutcome, UnparseOptions, UnparseOutcome, ValidationMode};
pub use dfdl_xml::{ChainResolver, EmbeddedResolver, FileResolver, MemoryResolver};

/// Options for compiling a schema from files.
#[derive(Clone, Debug)]
pub struct Options {
    /// Compile options. By default, they have the [`extension_layers`].
    pub compile: CompileOptions,
    /// Directories that absolute schema locations (such as
    /// `/org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd`) are resolved against.
    pub resource_roots: Vec<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            compile: CompileOptions { layers: extension_layers(), ..Default::default() },
            resource_roots: Vec::new(),
        }
    }
}

/// The layers of the enabled extensions: the layers of Daffodil with the feature `daffodil`.
pub fn extension_layers() -> Layers {
    #[cfg(feature = "daffodil")]
    return dfdl_daffodil::layers();
    #[cfg(not(feature = "daffodil"))]
    return Layers::new();
}

/// The schemas of the enabled extensions, such as the schemas that define the variables of
/// layers, by absolute schema location.
pub fn extension_schemas() -> EmbeddedResolver {
    #[cfg(feature = "daffodil")]
    return EmbeddedResolver::new(dfdl_daffodil::SCHEMAS);
    #[cfg(not(feature = "daffodil"))]
    return EmbeddedResolver::new(&[]);
}

/// A compiled schema that is ready to parse data.
#[derive(Debug)]
pub struct Processor {
    schema: Schema,
    root: ElementId,
    warnings: Vec<Diagnostic>,
}

impl Processor {
    /// Compiles a schema file; includes and imports are loaded from the file system, and
    /// from the [`extension_schemas`].
    pub fn compile_file(path: &Path, opts: &Options) -> Result<Processor, Diagnostics> {
        let files = FileResolver::new(opts.resource_roots.clone());
        let extensions = extension_schemas();
        let resolver = ChainResolver(vec![&files, &extensions]);
        let doc = files.resolve(&path.to_string_lossy(), None).map_err(|m| Diagnostics(vec![Diagnostic::sde(m)]))?;
        Self::compile(&resolver, doc, opts.compile.clone())
    }

    /// Compiles a schema document that is already loaded.
    pub fn compile(
        resolver: &dyn SchemaResolver,
        main: Arc<XmlDocument>,
        opts: CompileOptions,
    ) -> Result<Processor, Diagnostics> {
        let c = dfdl_compiler::compile(resolver, main, opts)?;
        let root = c.schema.roots[0];
        Ok(Processor { schema: c.schema, root, warnings: c.warnings })
    }

    pub fn schema(&self) -> &Schema {
        &self.schema
    }

    pub fn root(&self) -> ElementId {
        self.root
    }

    /// Schema definition warnings found while compiling.
    pub fn warnings(&self) -> &[Diagnostic] {
        &self.warnings
    }

    pub fn parse(&self, data: &[u8], opts: &ParseOptions) -> ParseOutcome {
        self.parse_bits(data, data.len() as u64 * 8, opts)
    }

    /// Parses the first `bit_len` bits of `data`.
    pub fn parse_bits(&self, data: &[u8], bit_len: u64, opts: &ParseOptions) -> ParseOutcome {
        dfdl_runtime::parse(&self.schema, self.root, data, bit_len, opts)
    }

    /// Writes the visible part of an infoset as indented XML, with the namespace prefixes
    /// of the schema.
    ///
    /// Strings with Daffodil's `dfdlx:runtimeProperties="stringAsXml=true"` are written as XML,
    /// so this fails if one of them is not a well-formed XML document.
    pub fn to_xml(&self, infoset: &Infoset) -> Result<String, String> {
        dfdl_xml::infoset_to_xml_with(infoset, &self.schema.prefixes, &|decl| self.is_string_as_xml(decl))
    }

    /// Whether an XML infoset holds the value of the element declaration `decl` as XML.
    pub fn is_string_as_xml(&self, decl: u32) -> bool {
        self.schema.element(ElementId(decl)).simple().is_some_and(|s| s.string_as_xml())
    }

    /// Writes the visible part of an infoset as indented JSON, in the format of Daffodil.
    pub fn to_json(&self, infoset: &Infoset) -> String {
        let schema = &self.schema;
        dfdl_json::infoset_to_json(infoset, &|decl| schema.element(ElementId(decl)).is_array())
    }

    /// Writes an infoset as data.
    pub fn unparse(&self, input: &InputElement, opts: &UnparseOptions) -> UnparseOutcome {
        dfdl_runtime::unparse(&self.schema, self.root, input, opts)
    }
}

/// Reads an XML infoset as input for [`Processor::unparse`].
pub fn from_xml(text: &str) -> Result<InputElement, String> {
    dfdl_xml::read_infoset(text)
}

/// Reads a JSON infoset as input for [`Processor::unparse`]. Its elements have no namespace,
/// so unparse it with [`UnparseOptions::match_local_names`].
pub fn from_json(text: &str) -> Result<InputElement, String> {
    dfdl_json::read_infoset(text)
}

/// Writes the visible part of an infoset as indented XML.
pub fn to_xml(infoset: &Infoset) -> String {
    dfdl_xml::infoset_to_xml(infoset, &BTreeMap::new())
}

/// Compiles the Rust example in the README.
#[cfg(doctest)]
#[doc = include_str!("../../../README.md")]
struct Readme;
