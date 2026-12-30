//! Diagnostics: the failure types of DFDL spec section 3.2.

use std::fmt;
use std::sync::Arc;

/// The kinds of failure that DFDL distinguishes (spec 2.3 and 3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DiagKind {
    /// The schema is not valid DFDL. Detected while compiling the schema.
    SchemaDefinitionError,
    /// A schema definition error that could only be detected while processing data.
    RuntimeSchemaDefinitionError,
    /// A problem in the schema that does not stop processing.
    SchemaDefinitionWarning,
    /// The data does not match the format while parsing.
    ParseError,
    /// The infoset does not match the format while unparsing.
    UnparseError,
    /// The infoset violates XSD facets or occurrence bounds (only when validation is on).
    ValidationError,
    /// A problem with the data that does not stop processing.
    Warning,
}

impl DiagKind {
    pub fn label(self) -> &'static str {
        match self {
            DiagKind::SchemaDefinitionError => "Schema Definition Error",
            DiagKind::RuntimeSchemaDefinitionError => "Runtime Schema Definition Error",
            DiagKind::SchemaDefinitionWarning => "Schema Definition Warning",
            DiagKind::ParseError => "Parse Error",
            DiagKind::UnparseError => "Unparse Error",
            DiagKind::ValidationError => "Validation Error",
            DiagKind::Warning => "Warning",
        }
    }

    pub fn is_error(self) -> bool {
        !matches!(self, DiagKind::SchemaDefinitionWarning | DiagKind::Warning)
    }

    /// True for both compile-time and runtime schema definition errors.
    pub fn is_sde(self) -> bool {
        matches!(self, DiagKind::SchemaDefinitionError | DiagKind::RuntimeSchemaDefinitionError)
    }
}

/// A position in a schema document.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct SchemaLoc {
    /// The document identifier, usually a path or URI.
    pub doc: Arc<str>,
    pub line: u32,
    pub column: u32,
}

impl fmt::Display for SchemaLoc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {} column {} in {}", self.line, self.column, self.doc)
    }
}

/// One diagnostic message.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub kind: DiagKind,
    pub message: String,
    /// Where in the schema the problem was found, if known.
    pub schema_loc: Option<SchemaLoc>,
    /// A description of the schema component, such as `element ex:foo`.
    pub component: Option<String>,
    /// The data position in bits, for processing errors.
    pub bit_pos: Option<u64>,
    /// The name of the [`Check`](crate::rules::Check) that reported it, if any.
    pub rule: Option<&'static str>,
}

impl Diagnostic {
    pub fn new(kind: DiagKind, message: impl Into<String>) -> Self {
        Diagnostic { kind, message: message.into(), schema_loc: None, component: None, bit_pos: None, rule: None }
    }

    pub fn sde(message: impl Into<String>) -> Self {
        Self::new(DiagKind::SchemaDefinitionError, message)
    }

    pub fn sdw(message: impl Into<String>) -> Self {
        Self::new(DiagKind::SchemaDefinitionWarning, message)
    }

    pub fn parse_error(message: impl Into<String>) -> Self {
        Self::new(DiagKind::ParseError, message)
    }

    pub fn with_loc(mut self, loc: Option<SchemaLoc>) -> Self {
        if self.schema_loc.is_none() {
            self.schema_loc = loc;
        }
        self
    }

    pub fn with_component(mut self, c: impl Into<String>) -> Self {
        if self.component.is_none() {
            self.component = Some(c.into());
        }
        self
    }

    pub fn at_bit(mut self, pos: u64) -> Self {
        if self.bit_pos.is_none() {
            self.bit_pos = Some(pos);
        }
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.kind.label(), self.message)?;
        if let Some(r) = self.rule {
            write!(f, " [{r}]")?;
        }
        if let Some(c) = &self.component {
            write!(f, "\nSchema context: {c}")?;
        }
        if let Some(l) = &self.schema_loc {
            write!(f, " Location {l}")?;
        }
        if let Some(p) = self.bit_pos {
            write!(f, "\nData location: byte {} (bit {})", p / 8, p)?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}

/// A collection of diagnostics, for example all errors and warnings of a schema compilation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Diagnostics(pub Vec<Diagnostic>);

impl Diagnostics {
    pub fn push(&mut self, d: Diagnostic) {
        self.0.push(d);
    }

    pub fn has_errors(&self) -> bool {
        self.0.iter().any(|d| d.kind.is_error())
    }

    pub fn errors(&self) -> impl Iterator<Item = &Diagnostic> {
        self.0.iter().filter(|d| d.kind.is_error())
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Diagnostic> {
        self.0.iter().filter(|d| !d.kind.is_error())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.0.iter()
    }
}

impl fmt::Display for Diagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for d in &self.0 {
            writeln!(f, "{d}")?;
        }
        Ok(())
    }
}
