//! dfdl-rs: compile DFDL schemas, and parse and unparse data with them.
//!
//! This crate wires the adapters (file-based schema loading, XML output) to the schema
//! compiler and the runtime:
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

pub use dfdl_compiler::CompileOptions;
pub use dfdl_core::infoset::{Infoset, InputElement};
pub use dfdl_core::ports::{Layer, Layers, SchemaResolver};
pub use dfdl_core::{DiagKind, Diagnostic};
pub use dfdl_expr::UnqualifiedPathStepPolicy;
pub use dfdl_ir::Tunables;
pub use dfdl_runtime::ExternalVariable;
pub use dfdl_runtime::{ParseOptions, ParseOutcome, UnparseOptions, UnparseOutcome, ValidationMode};
pub use dfdl_xml::{FileResolver, MemoryResolver};

/// Options for compiling a schema from files.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub compile: CompileOptions,
    /// Directories that absolute schema locations (such as
    /// `/org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd`) are resolved against.
    pub resource_roots: Vec<PathBuf>,
}

/// A compiled schema that is ready to parse data.
#[derive(Debug)]
pub struct Processor {
    schema: Schema,
    root: ElementId,
    warnings: Vec<Diagnostic>,
}

impl Processor {
    /// Compiles a schema file; includes and imports are loaded from the file system.
    pub fn compile_file(path: &Path, opts: &Options) -> Result<Processor, Diagnostics> {
        let resolver = FileResolver::new(opts.resource_roots.clone());
        let doc = resolver.resolve(&path.to_string_lossy(), None).map_err(|m| Diagnostics(vec![Diagnostic::sde(m)]))?;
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
    pub fn to_xml(&self, infoset: &Infoset) -> String {
        dfdl_xml::infoset_to_xml(infoset, &self.schema.prefixes)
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

/// Writes the visible part of an infoset as indented XML.
pub fn to_xml(infoset: &Infoset) -> String {
    dfdl_xml::infoset_to_xml(infoset, &BTreeMap::new())
}
