//! The DFDL schema compiler: XML Schema documents with DFDL annotations in, the schema IR
//! ([`dfdl_ir::Schema`]) out.
//!
//! Schema documents come in through the [`SchemaResolver`] port, so the compiler does no
//! I/O of its own. The work is split into:
//!
//! * [`schema_set`]: loading documents (includes, imports) and indexing global components;
//! * [`xsd_rules`]: rules of XML Schema that each document must follow;
//! * [`annotations`] and [`props`]: reading DFDL properties and combining them along
//!   reference chains (spec 8);
//! * [`lower`]: walking elements, types and groups;
//! * [`features`]: one module per feature slice that turns properties into IR.

pub mod annotations;
pub mod features;
pub mod lower;
pub mod props;
pub mod schema_set;
pub mod xsd_rules;

use dfdl_core::ports::{Functions, Layers, SchemaResolver};
use dfdl_core::xml::XmlDocument;
use dfdl_core::{Diagnostic, Diagnostics, QName, Rules};
use dfdl_expr::UnqualifiedPathStepPolicy;
use dfdl_ir::Schema;
use std::sync::Arc;

/// Options for [`compile`].
#[derive(Clone, Debug, Default)]
pub struct CompileOptions {
    /// The root element: a local name and optionally its namespace. Without it, the
    /// first global element of the main schema document is the root.
    pub root: Option<(Option<String>, String)>,
    pub unqualified_path_step_policy: UnqualifiedPathStepPolicy,
    pub tunables: dfdl_ir::Tunables,
    /// How the compiler and the processor treat problems in the schema, and which side they
    /// follow where Daffodil differs from the spec.
    pub rules: Rules,
    /// The layers that dfdlx:layer can name.
    pub layers: Layers,
    /// The functions that expressions can call in addition to the functions of DFDL.
    pub functions: Functions,
    /// The character sets that dfdl:encoding can name in addition to the predefined ones.
    pub charsets: dfdl_io::Charsets,
}

impl CompileOptions {
    /// Sets the Daffodil tunable `name` to `value`: `unqualifiedPathStepPolicy`,
    /// `escalateWarningsToErrors` or one of the [`Tunables`](dfdl_ir::Tunables).
    pub fn set_tunable(&mut self, name: &str, value: &str) -> Result<(), String> {
        match name {
            "unqualifiedPathStepPolicy" => self.unqualified_path_step_policy = value.parse()?,
            "escalateWarningsToErrors" => {
                self.rules.deny_warnings = value
                    .trim()
                    .parse()
                    .map_err(|_| format!("'{value}' is not a valid value for the tunable {name}"))?
            }
            _ => self.tunables.set(name, value)?,
        }
        Ok(())
    }
}

/// A successful compilation.
#[derive(Debug)]
pub struct Compiled {
    pub schema: Schema,
    pub warnings: Vec<Diagnostic>,
}

/// The most errors of one schema that are reported.
const MAX_ERRORS: usize = 20;

/// Adds an error, unless it was already found.
fn push_error(errors: &mut Vec<Diagnostic>, d: Diagnostic) {
    insert_error(errors, errors.len(), d);
}

/// Inserts an error at `index`, unless it was already found. Keeps [`MAX_ERRORS`] at most.
fn insert_error(errors: &mut Vec<Diagnostic>, index: usize, d: Diagnostic) {
    if !errors.contains(&d) {
        errors.insert(index, d);
        errors.truncate(MAX_ERRORS);
    }
}

/// Compiles the schema that starts at document `main`. Includes and imports are loaded
/// through `resolver`. If the schema has errors, the result has up to [`MAX_ERRORS`] of them,
/// followed by the warnings found so far.
pub fn compile(
    resolver: &dyn SchemaResolver,
    main: Arc<XmlDocument>,
    opts: CompileOptions,
) -> Result<Compiled, Diagnostics> {
    let one = |d: Diagnostic| Diagnostics(vec![d]);
    let mut set = schema_set::SchemaSet::load(resolver, main).map_err(Diagnostics)?;
    set.charsets = features::charsets::define(&set, &opts.charsets).map_err(one)?;
    let root_name = match pick_root(&set, &opts) {
        Ok(q) => q,
        Err(missing) => {
            // Errors in the global elements of the main document can say more about the schema
            // than a root that is not there, so they are reported with it.
            let globals: Vec<QName> = set
                .element_order
                .iter()
                .filter(|q| set.elements.get(*q).is_some_and(|g| g.doc == 0))
                .cloned()
                .collect();
            let mut l = lower::Lowerer::new(set, opts);
            features::variables::lower(&mut l).map_err(one)?;
            for q in &globals {
                let errors = l.errors.len();
                if let Err(d) = l.lower_root(q) {
                    insert_error(&mut l.errors, errors, d);
                }
                l.go_back((0, 0));
            }
            return Err(l.failed(missing));
        }
    };
    let mut l = lower::Lowerer::new(set, opts);
    let (variables, root, policy) = match lower(&mut l, &root_name) {
        Ok(r) => r,
        Err(d) => return Err(l.failed(d)),
    };
    let exprs = std::mem::take(&mut l.exprs);
    let (mut schema, mut warnings) = l.finish(vec![root], variables);
    schema.parse_unparse_policy = policy;
    features::paths::check(&schema, &exprs, &mut warnings).map_err(one)?;
    features::end_of_parent::check(&schema, &mut warnings).map_err(one)?;
    Ok(Compiled { schema, warnings })
}

/// Lowers the variables and the root element.
fn lower(
    l: &mut lower::Lowerer,
    root: &QName,
) -> Result<(Vec<dfdl_ir::VariableDef>, dfdl_ir::ElementId, dfdl_core::props::ParseUnparsePolicy), Diagnostic> {
    features::appinfo::check_schemas(l)?;
    let variables = features::variables::lower(l)?;
    let root = l.lower_root(root)?;
    let policy = features::policy::check(l, root)?;
    Ok((variables, root, policy))
}

fn pick_root(set: &schema_set::SchemaSet, opts: &CompileOptions) -> Result<QName, Diagnostic> {
    match &opts.root {
        Some((ns, local)) => {
            let found: Vec<&QName> = set
                .element_order
                .iter()
                .filter(|q| &q.local == local && ns.as_ref().is_none_or(|n| &q.ns == n))
                .collect();
            match found.as_slice() {
                [q] => Ok((*q).clone()),
                [] => {
                    let same_name: Vec<String> =
                        set.element_order.iter().filter(|q| &q.local == local).map(|q| q.expanded()).collect();
                    let mut msg = format!("No global element named '{local}' was found to use as the root");
                    if let Some(n) = ns
                        && !same_name.is_empty()
                    {
                        let in_ns =
                            if n.is_empty() { "in no namespace".to_string() } else { format!("in namespace '{n}'") };
                        msg = format!(
                            "No global element named '{local}' {in_ns} was found to use as the root; the schema has {}",
                            same_name.join(", ")
                        );
                    }
                    Err(Diagnostic::sde(msg))
                }
                [first, ..] => {
                    // Prefer the main document's namespace when the name is ambiguous.
                    let main_ns = &set.docs[0].tns;
                    Ok(found.iter().find(|q| &q.ns == main_ns).copied().unwrap_or(first).clone())
                }
            }
        }
        None => set
            .element_order
            .iter()
            .find(|q| set.elements.get(*q).is_some_and(|g| g.doc == 0))
            .or_else(|| set.element_order.first())
            .cloned()
            .ok_or_else(|| Diagnostic::sde("The schema has no global element")),
    }
}
