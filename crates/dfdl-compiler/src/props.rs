//! The combined properties of one schema component (spec 8.1.4) and typed access to them.

use crate::CompileOptions;
use crate::annotations::{self, PropMap, PropVal};
use crate::schema_set::{DocId, SchemaSet};
use dfdl_core::ports::Functions;
use dfdl_core::props::LengthUnits;
use dfdl_core::rules::Level;
use dfdl_core::{Check, Diagnostic, QName, Rules, SchemaLoc};
use dfdl_expr::ast::Expr;
use dfdl_expr::{CompiledExpr, StaticContext, UnqualifiedPathStepPolicy};
use dfdl_ir::Prop;
use std::cell::RefCell;
use std::sync::Arc;

/// The properties that apply to a component after combining a chain of references.
#[derive(Clone, Debug)]
pub struct PropSet {
    explicit: PropMap,
    defaults: PropMap,
    /// Description of the component for messages, such as `element ex:foo`.
    pub what: String,
    pub loc: SchemaLoc,
    pub policy: UnqualifiedPathStepPolicy,
    pub functions: Functions,
    pub rules: Rules,
    /// Warnings of the rules. The lowerer collects them.
    pub warnings: RefCell<Vec<Diagnostic>>,
    /// Problems that only matter if the schema is used to unparse.
    pub unparse_problems: RefCell<Vec<Diagnostic>>,
    /// The character sets that the schema defines.
    pub charsets: dfdl_io::Charsets,
    /// The expressions compiled so far, with the location of their property. The lowerer
    /// collects them to check their paths once the element tree is complete.
    pub compiled: RefCell<Vec<(Arc<CompiledExpr>, SchemaLoc)>>,
}

/// One link of a reference chain: the document of the component and its local properties.
pub struct ChainLink {
    pub doc: DocId,
    pub props: PropMap,
    pub what: String,
}

impl PropSet {
    /// Combines properties along a reference chain, innermost component first (spec 8.1.4):
    /// the same explicit property on two links is an SDE; for defaults the inner document wins.
    pub fn combine(
        set: &mut SchemaSet,
        chain: Vec<ChainLink>,
        what: String,
        loc: SchemaLoc,
        opts: &CompileOptions,
    ) -> Result<PropSet, Diagnostic> {
        let mut explicit = PropMap::new();
        let mut owner: std::collections::BTreeMap<String, String> = Default::default();
        let mut defaults = PropMap::new();
        for link in chain {
            let resolved = annotations::resolve_refs(set, link.props, &mut Vec::new())?;
            for (k, v) in resolved {
                if let Some(prev) = owner.get(&k) {
                    return Err(Diagnostic::sde(format!(
                        "Overlapping properties: {k} overlaps between {} and {prev}",
                        link.what
                    ))
                    .with_loc(Some(v.loc.clone())));
                }
                owner.insert(k.clone(), link.what.clone());
                explicit.insert(k, v);
            }
            let df = set.default_format(link.doc)?;
            for (k, v) in df.iter() {
                defaults.entry(k.clone()).or_insert_with(|| v.clone());
            }
        }
        let ps = PropSet {
            explicit,
            defaults,
            what,
            loc,
            policy: opts.unqualified_path_step_policy,
            functions: opts.functions.clone(),
            rules: opts.rules,
            warnings: RefCell::new(Vec::new()),
            unparse_problems: RefCell::new(Vec::new()),
            charsets: set.charsets.clone(),
            compiled: RefCell::new(Vec::new()),
        };
        ps.check_names()?;
        Ok(ps)
    }

    /// Reports the properties that dfdl-rs does not know.
    fn check_names(&self) -> Result<(), Diagnostic> {
        for (name, v) in self.explicit.iter().chain(&self.defaults) {
            if !dfdl_core::props::is_property(name) {
                let full = |n: &str| if n.contains(':') { n.to_string() } else { format!("dfdl:{n}") };
                let meant = dfdl_core::props::similar_property(name).map(full);
                let m = not_recognized(&format!("property {}", full(name)), meant);
                self.report(Check::UnknownProperty, Diagnostic::sde(m).with_loc(Some(v.loc.clone())))?;
            }
        }
        Ok(())
    }

    pub fn get(&self, name: &str) -> Option<&PropVal> {
        self.explicit.get(name).or_else(|| self.defaults.get(name))
    }

    /// True if the property is set on the component itself (not only by a default format).
    pub fn is_explicit(&self, name: &str) -> bool {
        self.explicit.contains_key(name)
    }

    pub fn sde(&self, msg: impl Into<String>) -> Diagnostic {
        Diagnostic::sde(msg).with_component(self.what.clone()).with_loc(Some(self.loc.clone()))
    }

    pub(crate) fn sde_at(&self, v: &PropVal, msg: impl Into<String>) -> Diagnostic {
        Diagnostic::sde(msg).with_component(self.what.clone()).with_loc(Some(v.loc.clone()))
    }

    /// A required property: an SDE if it is not defined.
    pub fn req(&self, name: &str) -> Result<&PropVal, Diagnostic> {
        self.get(name).ok_or_else(|| self.sde(format!("Property {name} is not defined.")))
    }

    /// Reports a problem that `check` found, with the level of the check.
    pub fn report(&self, check: Check, d: Diagnostic) -> Result<(), Diagnostic> {
        self.rules.report(check, d, &mut self.warnings.borrow_mut())
    }

    /// The value of a property that is needed to parse. The spec has no default values (spec
    /// 10), so this reports a property that is not defined, and returns `fallback`.
    pub fn needed<'a>(&'a self, name: &str, fallback: &'a str) -> Result<&'a str, Diagnostic> {
        if let Some(v) = self.get(name) {
            return Ok(v.value.as_str());
        }
        self.report(Check::UndefinedProperty, self.undefined(name, fallback))?;
        Ok(fallback)
    }

    /// Reports a property that is needed to unparse, but not to parse, if it is not defined.
    /// `fallback` is the value that the unparser uses.
    pub fn needed_to_unparse(&self, name: &str, fallback: &str) {
        if self.get(name).is_none() {
            let mut problems = self.unparse_problems.borrow_mut();
            if let Err(d) = self.rules.report(Check::UndefinedProperty, self.undefined(name, fallback), &mut problems) {
                problems.push(d);
            }
        }
    }

    fn undefined(&self, name: &str, fallback: &str) -> Diagnostic {
        self.sde(match self.rules.level(Check::UndefinedProperty) {
            Level::Error => format!("Property {name} is not defined"),
            _ => format!("Property {name} is not defined, so dfdl-rs uses '{fallback}'"),
        })
    }

    /// An enumerated property that is needed to parse; see [`needed`](Self::needed).
    pub fn needed_enum<T>(&self, name: &str, parse: fn(&str) -> Option<T>, fallback: &str) -> Result<T, Diagnostic> {
        self.needed(name, fallback)?;
        match self.get(name) {
            Some(_) => self.req_enum(name, parse),
            None => Ok(parse(fallback).expect("the fallback is a value of the property")),
        }
    }

    /// A property with the values 'yes' and 'no' that is needed to parse; see
    /// [`needed`](Self::needed).
    pub fn needed_yes_no(&self, name: &str, fallback: bool) -> Result<bool, Diagnostic> {
        self.needed(name, if fallback { "yes" } else { "no" })?;
        self.yes_no(name, fallback)
    }

    pub fn str_or<'a>(&'a self, name: &str, default: &'a str) -> &'a str {
        self.get(name).map(|v| v.value.as_str()).unwrap_or(default)
    }

    /// A required enumerated property.
    pub fn req_enum<T>(&self, name: &str, parse: fn(&str) -> Option<T>) -> Result<T, Diagnostic> {
        let v = self.req(name)?;
        parse(&v.value).ok_or_else(|| self.sde_at(v, format!("Property {name} has an invalid value '{}'", v.value)))
    }

    /// A required property with the values 'yes' and 'no'.
    pub fn req_yes_no(&self, name: &str) -> Result<bool, Diagnostic> {
        self.req(name)?;
        self.yes_no(name, false)
    }

    /// A required property that is a non-negative integer.
    pub fn req_u64(&self, name: &str) -> Result<u64, Diagnostic> {
        self.req(name)?;
        self.u64_or(name, 0)
    }

    /// An enumerated property that the schema may leave out, because it is not needed or
    /// because the caller reports it.
    pub fn enum_or<T>(&self, name: &str, parse: fn(&str) -> Option<T>, default: T) -> Result<T, Diagnostic> {
        match self.get(name) {
            None => Ok(default),
            Some(v) => parse(&v.value)
                .ok_or_else(|| self.sde_at(v, format!("Property {name} has an invalid value '{}'", v.value))),
        }
    }

    pub fn yes_no(&self, name: &str, default: bool) -> Result<bool, Diagnostic> {
        match self.get(name).map(|v| v.value.trim()) {
            None => Ok(default),
            Some("yes") => Ok(true),
            Some("no") => Ok(false),
            Some(other) => Err(self.sde(format!("Property {name} must be 'yes' or 'no', not '{other}'"))),
        }
    }

    pub fn u64_or(&self, name: &str, default: u64) -> Result<u64, Diagnostic> {
        match self.get(name) {
            None => Ok(default),
            Some(v) => v.value.trim().parse().map_err(|_| {
                self.sde_at(v, format!("Property {name} must be a non-negative integer, not '{}'", v.value))
            }),
        }
    }

    pub fn is_expression(&self, name: &str) -> bool {
        self.get(name).is_some_and(|v| dfdl_expr::is_expression(&v.value))
    }

    /// Compiles a property value that must be an expression.
    pub fn expr(&self, v: &PropVal) -> Result<Arc<CompiledExpr>, Diagnostic> {
        let sctx = StaticContext {
            namespaces: &v.scope,
            unqualified_path_step_policy: self.policy,
            functions: &self.functions,
        };
        // The property that holds the value, to name it in errors.
        let name = self.explicit.iter().chain(self.defaults.iter()).find(|(_, p)| std::ptr::eq(*p, v)).map(|(n, _)| n);
        let place = name.map(|n| format!(" in dfdl:{n}")).unwrap_or_default();
        let e = dfdl_expr::compile_property(&v.value, &sctx)
            .map_err(|e| self.sde_at(v, format!("Invalid expression '{}'{place}: {}", v.value.trim(), e.message)))?;
        // A constant expression is evaluated now; its failure is a schema definition error.
        if let Some(Err(err)) = e.constant_result() {
            return Err(self.sde_at(v, format!("Expression '{}' failed: {}", v.value.trim(), err.message)));
        }
        let local = self.explicit.values().any(|p| std::ptr::eq(p, v));
        if let (false, Some(name)) = (local, name)
            && let Some(path) = relative_path(&e.ast)
        {
            let m = format!(
                "dfdl:{name} in the default dfdl:format has the relative path '{path}', which has another meaning for \
                 each component that uses the format"
            );
            self.report(Check::RelativePathInFormat, self.sde_at(v, m))?;
        }
        let e = Arc::new(e);
        self.compiled.borrow_mut().push((e.clone(), v.loc.clone()));
        Ok(e)
    }

    /// A property that is either a literal (converted by `conv`) or an expression.
    /// Constant expressions are folded and converted too.
    pub fn prop<T>(&self, v: &PropVal, conv: impl Fn(&str) -> Result<T, String>) -> Result<Prop<T>, Diagnostic> {
        if dfdl_expr::is_expression(&v.value) {
            let e = self.expr(v)?;
            if let Some(c) = e.constant_value() {
                let s = c.to_canonical_string();
                return conv(&s).map(Prop::Const).map_err(|m| self.sde_at(v, m));
            }
            return Ok(Prop::Expr(e));
        }
        let lit = if v.value.trim_start().starts_with("{{") { &v.value.trim_start()[1..] } else { v.value.as_str() };
        conv(lit).map(Prop::Const).map_err(|m| self.sde_at(v, m))
    }

    /// Resolves a QName-valued property.
    pub fn qname(&self, set: &SchemaSet, v: &PropVal) -> Result<QName, Diagnostic> {
        set.resolve_qname(v.doc, &v.scope, v.value.trim()).map_err(|m| self.sde_at(v, m))
    }

    pub fn length_units(&self) -> Result<LengthUnits, Diagnostic> {
        self.req_enum("lengthUnits", LengthUnits::parse)
    }
}

/// The first relative path in `e`.
fn relative_path(e: &Expr) -> Option<String> {
    let mut found = None;
    e.walk(&mut |e| {
        if let (None, Expr::Path(p)) = (&found, e)
            && !p.absolute
        {
            found = Some(p.to_string());
        }
    });
    found
}

/// The message for a property or an attribute that dfdl-rs does not know, with the name that
/// was probably meant.
pub fn not_recognized(what: &str, meant: Option<String>) -> String {
    let hint = meant.map(|m| format!(". Did you mean {m}?")).unwrap_or_default();
    format!("The {what} is not recognized, so dfdl-rs ignores it{hint}")
}

/// Converts a literal to a non-negative integer.
pub fn parse_u64(s: &str) -> Result<u64, String> {
    s.trim().parse().map_err(|_| format!("'{}' is not a non-negative integer", s.trim()))
}
