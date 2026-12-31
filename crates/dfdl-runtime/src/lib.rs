//! An interpreter that parses and unparses data with a compiled DFDL schema ([`dfdl_ir::Schema`]).
//!
//! The parser is a recursive descent over the schema IR. Points of uncertainty (choices
//! and optional occurrences) save the parser state and restore it when a branch fails
//! (spec 9.3). Unparsing first builds the augmented infoset from the input and then writes
//! it (spec 9.7). The code for each DFDL feature lives in its own module under [`features`].

pub mod expr_ctx;
pub mod features;
pub mod state;

use dfdl_core::infoset::{Infoset, InputElement};
use dfdl_core::ports::BlobStore;
use dfdl_core::props::ParseUnparsePolicy;
use dfdl_core::{DiagKind, Diagnostic, PrimType, Value};
use dfdl_io::BitReader;
use dfdl_ir::{ElementId, Schema};
use state::{PErr, PState};
use std::fmt;
use std::sync::Arc;

/// How to check the infoset against the schema's facets and occurrence bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ValidationMode {
    #[default]
    Off,
    /// Check facets and occurrence bounds of the infoset after parsing or unparsing.
    Limited,
    /// Like [`ValidationMode::Limited`]. Full XML Schema validation is not implemented.
    Full,
}

#[derive(Clone, Debug, Default)]
pub struct ParseOptions {
    pub validation: ValidationMode,
    /// The bit position in the data where the parse starts, such as the end of the previous
    /// parse when the data holds a stream of records. Positions, such as those that alignment
    /// uses, are counted from the start of the data.
    pub start_bit: u64,
    /// Values for external variables (spec 7.7.1).
    pub variables: Vec<ExternalVariable>,
    /// Where the data of blobs goes (Daffodil's `dfdlx:objectKind="bytes"`).
    pub blobs: Blobs,
}

/// The blob store of a parse or unparse, if any.
#[derive(Clone, Default)]
pub struct Blobs(pub Option<Arc<dyn BlobStore>>);

impl fmt::Debug for Blobs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() { "Blobs(Some(..))" } else { "Blobs(None)" })
    }
}

/// A value for an external variable.
#[derive(Clone, Debug)]
pub struct ExternalVariable {
    /// The namespace of the variable; `None` matches any namespace.
    pub ns: Option<String>,
    pub local: String,
    /// The value in its lexical form.
    pub value: String,
}

/// The result of a parse.
#[derive(Debug)]
pub struct ParseOutcome {
    /// The infoset; complete only if `error` is `None`.
    pub infoset: Infoset,
    /// The bit position after the root element: how much of the data the parse used,
    /// counted from the start of the data.
    pub bits_consumed: u64,
    /// Warnings and validation errors.
    pub diagnostics: Vec<Diagnostic>,
    /// The error that ended the parse, if any.
    pub error: Option<Diagnostic>,
}

/// Gives the data of each blob in the infoset to the blob store, and puts the URI from the
/// store in place of the data. The parser keeps the data of blobs in the infoset until the
/// parse succeeds, so that blobs of branches that fail are never stored.
fn store_blobs(st: &mut PState<'_>, store: Option<&dyn BlobStore>) -> Result<(), PErr> {
    let Some(root) = st.infoset.root() else { return Ok(()) };
    let mut todo = vec![root];
    while let Some(id) = todo.pop() {
        let n = st.infoset.node(id);
        todo.extend(n.children.iter().copied());
        let (Some(PrimType::AnyUri), Some(Value::HexBinary(bytes))) = (n.prim, &n.value) else { continue };
        let what = &st.schema.element(ElementId(n.decl)).common.description;
        let fail = |m: String| PErr::Parse(Diagnostic::parse_error(m).with_component(what.clone()));
        let store = store.ok_or_else(|| {
            fail("The element is a blob (dfdlx:objectKind='bytes'), but no blob store was given".to_string())
        })?;
        let uri = store.store(bytes).map_err(|m| fail(format!("Unable to store the blob: {m}")))?;
        st.infoset.node_mut(id).value = Some(Value::AnyUri(uri));
    }
    Ok(())
}

/// Parses `bit_len` bits of `data` as an instance of the root element `root`.
pub fn parse(schema: &Schema, root: ElementId, data: &[u8], bit_len: u64, opts: &ParseOptions) -> ParseOutcome {
    let buffers = state::Buffers::new();
    let mut st = PState::new(schema, BitReader::with_bit_len(data, bit_len), &buffers);
    st.pos = opts.start_bit.min(bit_len);
    let r = supports(schema, ParseUnparsePolicy::UnparseOnly, "parse")
        .and_then(|()| bind_variables(&mut st, &opts.variables))
        .and_then(|()| features::element::parse_element(&mut st, root, false))
        .and_then(|_| store_blobs(&mut st, opts.blobs.0.as_deref()));
    let mut diagnostics = std::mem::take(&mut st.warnings);
    let error = match r {
        Ok(_) => None,
        Err(PErr::Parse(d)) | Err(PErr::Sde(d)) => Some(d),
    };
    if error.is_none() && opts.validation != ValidationMode::Off {
        diagnostics.extend(features::validation::validate(&st));
    }
    ParseOutcome { bits_consumed: st.pos, infoset: st.infoset, diagnostics, error }
}

#[derive(Clone, Debug, Default)]
pub struct UnparseOptions {
    /// Checks the infoset with the default and calculated values (spec 9.6).
    pub validation: ValidationMode,
    /// Values for external variables (spec 7.7.1).
    pub variables: Vec<ExternalVariable>,
    /// Match the elements of the input by local name only, for infosets without namespaces
    /// such as JSON ones.
    pub match_local_names: bool,
    /// Where the data of blobs comes from (Daffodil's `dfdlx:objectKind="bytes"`).
    pub blobs: Blobs,
}

/// The result of an unparse.
#[derive(Debug)]
pub struct UnparseOutcome {
    /// The data; complete only if `error` is `None`.
    pub data: Vec<u8>,
    /// The number of bits written. The last byte may be used only in part.
    pub bit_len: u64,
    /// Warnings and validation errors.
    pub diagnostics: Vec<Diagnostic>,
    /// The error that ended the unparse, if any.
    pub error: Option<Diagnostic>,
}

/// Unparses the infoset `input`, an instance of the root element `root`.
pub fn unparse(schema: &Schema, root: ElementId, input: &InputElement, opts: &UnparseOptions) -> UnparseOutcome {
    let buffers = state::Buffers::new();
    let mut st = PState::new(schema, BitReader::new(&[]), &buffers);
    st.limit = u64::MAX;
    st.unparsing = true;
    st.blobs = opts.blobs.0.clone();
    st.match_local_names = opts.match_local_names;
    let r = supports(schema, ParseUnparsePolicy::ParseOnly, "unparse")
        .and_then(|()| report_unparse_problems(&mut st))
        .and_then(|()| bind_variables(&mut st, &opts.variables))
        .and_then(|()| features::augment::build(&mut st, root, input))
        .and_then(|node| unparse_passes(&mut st, root, node));
    let error = match r {
        Ok(()) => None,
        // Processing errors while unparsing are unparse errors.
        Err(PErr::Parse(d)) if d.kind == DiagKind::ParseError => Some(Diagnostic { kind: DiagKind::UnparseError, ..d }),
        Err(PErr::Parse(d)) | Err(PErr::Sde(d)) => Some(d),
    };
    let out = std::mem::take(&mut st.out);
    let mut diagnostics = std::mem::take(&mut st.warnings);
    if error.is_none() && opts.validation != ValidationMode::Off {
        diagnostics.extend(features::validation::validate(&st));
    }
    UnparseOutcome { bit_len: out.bit_len(), data: out.into_bytes(), diagnostics, error }
}

/// Reports the problems of the schema that only matter for unparsing.
fn report_unparse_problems(st: &mut PState<'_>) -> state::PResult<()> {
    let problems = &st.schema.unparse_problems;
    if let Some(e) = problems.iter().find(|d| d.kind.is_error()) {
        return Err(PErr::Sde(e.clone()));
    }
    st.warnings.extend(problems.iter().cloned());
    Ok(())
}

/// An error if the schema was compiled with the policy `without`, which does not support
/// `what` (dfdlx:parseUnparsePolicy).
fn supports(schema: &Schema, without: ParseUnparsePolicy, what: &str) -> state::PResult<()> {
    if schema.parse_unparse_policy != without {
        return Ok(());
    }
    Err(PErr::Sde(Diagnostic::sde(format!(
        "The schema was compiled without {what} support, because the dfdlx:parseUnparsePolicy of the root element is '{without}'"
    ))))
}

/// The most passes of one unparse. Each pass knows the lengths and values of the one before,
/// so lengths that contain other calculated lengths need about one pass per level.
const MAX_UNPARSE_PASSES: usize = 32;

/// Writes the augmented infoset. A dfdl:outputValueCalc that needs a length or value of data
/// that comes later gets a placeholder, and the next pass writes everything again with the
/// lengths and values of this pass. Values computed from placeholders can be wrong, so the
/// passes repeat until the output no longer changes.
fn unparse_passes(st: &mut PState<'_>, root: ElementId, node: dfdl_core::infoset::NodeId) -> state::PResult<()> {
    let vars = st.vars.borrow().clone();
    let warnings = st.warnings.len();
    // The output of the pass before, if no value was missing in it.
    let mut previous: Option<(Vec<u8>, u64)> = None;
    for pass in 1..=MAX_UNPARSE_PASSES {
        st.out = dfdl_io::BitWriter::new();
        st.pos = 0;
        st.bit_order = dfdl_io::BitOrder::MostSignificantBitFirst;
        *st.vars.borrow_mut() = vars.clone();
        st.warnings.truncate(warnings);
        st.occurs_index.clear();
        st.provisional.clear();
        st.outdated = false;
        st.pass = pass;
        st.placeholders = pass < MAX_UNPARSE_PASSES;
        let r = features::element::unparse_element(st, root, node);
        if !st.provisional.is_empty() || st.outdated {
            previous = None;
            continue;
        }
        let output = (st.out.as_bytes().to_vec(), st.out.bit_len());
        // The first pass uses nothing from an earlier pass, so its result is final. An error
        // of a later pass can come from a value that is out of date.
        if pass == 1 || previous.as_ref() == Some(&output) || (r.is_err() && !st.placeholders) {
            return r;
        }
        previous = Some(output);
    }
    Err(st.ue_for(
        &st.schema.element(root).common.description,
        format!("The calculated lengths and values still change after {MAX_UNPARSE_PASSES} passes"),
    ))
}

/// Gives the variables the values that the caller provides, and calculates the default values
/// of the others.
fn bind_variables(st: &mut PState<'_>, vars: &[ExternalVariable]) -> state::PResult<()> {
    let count = st.schema.variables.len();
    st.vars.get_mut().defaults.resize(count, None);
    for b in vars {
        let found = st
            .schema
            .variables
            .iter()
            .position(|v| v.name.local == b.local && b.ns.as_ref().is_none_or(|ns| &v.name.ns == ns));
        let Some(i) = found else {
            return Err(PErr::Sde(Diagnostic::new(
                dfdl_core::DiagKind::SchemaDefinitionError,
                format!("Unknown external variable: {}", b.local),
            )));
        };
        let def = &st.schema.variables[i];
        if !def.external {
            return Err(PErr::Sde(Diagnostic::new(
                dfdl_core::DiagKind::SchemaDefinitionError,
                format!("Variable {} is not external and cannot be set externally", def.name),
            )));
        }
        let v = dfdl_core::Value::parse_lexical(def.prim, &b.value).map_err(|m| {
            PErr::Sde(Diagnostic::new(
                dfdl_core::DiagKind::SchemaDefinitionError,
                format!("Variable {}: {m}", def.name),
            ))
        })?;
        let vars = st.vars.get_mut();
        vars.stacks[i][0].value = Some(v.clone());
        vars.defaults[i] = Some(v);
    }
    features::statements::evaluate_defaults(st)
}
