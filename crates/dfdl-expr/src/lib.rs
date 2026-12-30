//! The DFDL expression language (DFDL spec section 18): a subset of XPath 2.0.
//!
//! The crate is independent of any runtime. The schema compiler calls [`compile`] with the
//! namespace bindings that are in scope where the expression appears. The runtime (or any
//! other host, such as a test) evaluates the compiled expression with [`CompiledExpr::evaluate`]
//! and provides access to the infoset through the [`Context`] trait.
//!
//! The AST in [`ast`] is public, so that code generators can translate expressions.

pub mod ast;
mod eval;
mod functions;
mod lexer;
mod ops;
mod parser;

#[cfg(test)]
mod tests;

use dfdl_core::ports::Functions;
use dfdl_core::props::LengthUnits;
use dfdl_core::{NamespaceScope, PrimType, QName, Value};
use num_bigint::BigInt;
use std::fmt;

pub use ast::{Expr, Func};
pub use eval::constant_value;

/// How unprefixed names in path steps are resolved (Daffodil's `unqualifiedPathStepPolicy`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UnqualifiedPathStepPolicy {
    /// Unprefixed steps match elements in no namespace.
    NoNamespace,
    /// Unprefixed steps match elements in the default namespace.
    DefaultNamespace,
    /// Unprefixed steps match elements in the default namespace if one is bound, and
    /// otherwise elements in no namespace. This is Daffodil's default.
    #[default]
    PreferDefaultNamespace,
}

impl std::str::FromStr for UnqualifiedPathStepPolicy {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim() {
            "noNamespace" => Ok(Self::NoNamespace),
            "defaultNamespace" => Ok(Self::DefaultNamespace),
            "preferDefaultNamespace" => Ok(Self::PreferDefaultNamespace),
            _ => Err(format!("'{s}' is not a valid value for the tunable unqualifiedPathStepPolicy")),
        }
    }
}

/// What the compiler knows when it compiles an expression.
#[derive(Clone, Debug)]
pub struct StaticContext<'a> {
    /// The namespace bindings in scope where the expression is written.
    pub namespaces: &'a NamespaceScope,
    pub unqualified_path_step_policy: UnqualifiedPathStepPolicy,
    /// The functions that calls can name in addition to the functions of DFDL.
    pub functions: &'a Functions,
}

/// The class of an expression failure, mapped onto DFDL failure types by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExprErrorKind {
    /// Syntax error, unknown function, unbound prefix, static type error.
    /// The caller reports a Schema Definition Error.
    Static,
    /// A failure while evaluating, such as a path that matches no element, a division by
    /// zero or a failed type conversion. While parsing this is a Processing (Parse) Error.
    Dynamic,
    /// A failure that DFDL classifies as a Schema Definition Error even at runtime, such as
    /// reading a variable that has no value, or a path step that cannot match any element.
    RuntimeSde,
    /// A Schema Definition Error also in the test of a discriminator, where other failures
    /// only say that a branch is wrong: the expression depends on itself, for example on the
    /// length of an element that contains it, or it gives several values where one is
    /// required (spec appendix B).
    AlwaysSde,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExprError {
    pub kind: ExprErrorKind,
    pub message: String,
}

impl ExprError {
    pub fn static_err(m: impl Into<String>) -> Self {
        ExprError { kind: ExprErrorKind::Static, message: m.into() }
    }
    pub fn dynamic(m: impl Into<String>) -> Self {
        ExprError { kind: ExprErrorKind::Dynamic, message: m.into() }
    }
    pub fn runtime_sde(m: impl Into<String>) -> Self {
        ExprError { kind: ExprErrorKind::RuntimeSde, message: m.into() }
    }
    pub fn always_sde(m: impl Into<String>) -> Self {
        ExprError { kind: ExprErrorKind::AlwaysSde, message: m.into() }
    }
}

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ExprError {}

/// Access to the infoset and runtime state during evaluation.
///
/// The runtime implements this trait over its infoset tree. `Node` is a cheap handle,
/// such as an index into an arena.
pub trait Context {
    type Node: Copy + Eq + fmt::Debug;

    /// The context item `.`: the element that the expression belongs to.
    /// `None` when there is no infoset (for example, when evaluating a constant).
    fn current(&self) -> Option<Self::Node>;

    /// The root element of the infoset, used for absolute paths such as `/ex:root/ex:a`.
    fn root(&self) -> Option<Self::Node>;

    fn parent(&self, n: Self::Node) -> Option<Self::Node>;

    /// The child elements of `n` in document order.
    fn children(&self, n: Self::Node) -> Vec<Self::Node>;

    fn name(&self, n: Self::Node) -> QName;

    /// The typed value of a simple element. Fails for complex elements, nilled elements,
    /// and elements whose value is not known yet.
    fn value(&self, n: Self::Node) -> Result<Value, ExprError>;

    /// `Some(true)` if the element is nilled, `Some(false)` if it is not, `None` if the
    /// element is not nillable.
    fn nilled(&self, n: Self::Node) -> Option<bool>;

    /// Reads a variable (spec 7.7 and 18.2).
    fn variable(&self, name: &QName) -> Result<Value, ExprError>;

    /// `dfdl:occursIndex()`: the 1-based position of the current array or optional element.
    fn occurs_index(&self) -> Result<u64, ExprError>;

    /// `dfdl:valueLength(node, units)`.
    fn value_length(&self, n: Self::Node, units: LengthUnits) -> Result<u64, ExprError>;

    /// `dfdl:contentLength(node, units)`.
    fn content_length(&self, n: Self::Node, units: LengthUnits) -> Result<u64, ExprError>;

    /// `dfdl:checkConstraints(node)`: whether the value satisfies its XSD facets.
    fn check_constraints(&self, n: Self::Node) -> Result<bool, ExprError>;

    /// `dfdlx:lookAhead(offset, bits)`: the unsigned integer in the `bits` bits that start
    /// `offset` bits after the current position of the parser.
    fn look_ahead(&self, offset: u64, bits: u64) -> Result<BigInt, ExprError> {
        let _ = (offset, bits);
        Err(ExprError::dynamic("dfdlx:lookAhead can only be used while parsing"))
    }

    /// `dfdlx:currentPosition`: the number of bits that the parser or unparser has read or
    /// written.
    fn current_position(&self) -> Result<u64, ExprError> {
        Err(ExprError::dynamic("dfdlx:currentPosition can only be used while parsing or unparsing"))
    }

    /// The declared XSD type of a simple element, if known.
    ///
    /// The functions that depend on the width of an integer type use it: the `dfdlx:` bit
    /// functions and `dfdl:hexBinary`. Without it, values of elements are treated as
    /// `xs:long` (or `xs:unsignedLong` if they do not fit), so `dfdlx:bitNot` of an
    /// `xs:unsignedByte` element would give a wrong result.
    fn prim_type(&self, n: Self::Node) -> Option<PrimType> {
        let _ = n;
        None
    }

    /// Receives the output of `dfdlx:trace(value, label)`. `text` is the traced value in
    /// its canonical form (elements are written as `<name>`). The default ignores it.
    fn trace(&self, label: &str, text: &str) {
        let _ = (label, text);
    }
}

/// A parsed and checked expression.
#[derive(Clone, Debug)]
pub struct CompiledExpr {
    /// The expression text without the enclosing braces.
    pub source: String,
    pub ast: Expr,
}

/// True if a property value is a DFDL expression: it starts with `{` (and not with `{{`,
/// which escapes a literal brace; spec 6.3.2).
pub fn is_expression(property_value: &str) -> bool {
    let t = property_value.trim_start();
    t.starts_with('{') && !t.starts_with("{{")
}

/// Compiles a property value that is an expression, written with its braces: `{ ../len }`.
pub fn compile_property(property_value: &str, sctx: &StaticContext<'_>) -> Result<CompiledExpr, ExprError> {
    let t = property_value.trim();
    let inner = t
        .strip_prefix('{')
        .and_then(|r| r.strip_suffix('}'))
        .ok_or_else(|| ExprError::static_err(format!("Expression must be enclosed in braces: {property_value}")))?;
    compile(inner, sctx)
}

/// Compiles the text of an expression (without braces).
pub fn compile(text: &str, sctx: &StaticContext<'_>) -> Result<CompiledExpr, ExprError> {
    let tokens = lexer::tokenize(text)?;
    let ast = parser::parse(&tokens, sctx)?;
    Ok(CompiledExpr { source: text.to_string(), ast })
}

impl CompiledExpr {
    /// Evaluates the expression and atomizes the result into one value.
    ///
    /// It is a dynamic error if the result is an empty sequence or has more than one item.
    pub fn evaluate<C: Context>(&self, ctx: &C) -> Result<Value, ExprError> {
        eval::evaluate(&self.ast, ctx)
    }

    /// Evaluates the expression and takes the effective boolean value of the result
    /// (as for dfdl:assert and dfdl:discriminator).
    pub fn evaluate_bool<C: Context>(&self, ctx: &C) -> Result<bool, ExprError> {
        eval::evaluate_bool(&self.ast, ctx)
    }

    /// The value of the expression if it does not depend on the infoset or variables,
    /// such as `{ 6 }` or `{ 2 * 3 }`.
    pub fn constant_value(&self) -> Option<Value> {
        eval::constant_value(&self.ast)
    }

    /// Like [`CompiledExpr::constant_value`], but keeps the error of a constant expression
    /// that fails, such as `{ dfdl:byte(208) }` or `{ 1 div 0 }`. DFDL reports such errors as
    /// Schema Definition Errors. Returns `None` if the expression is not constant.
    pub fn constant_result(&self) -> Option<Result<Value, ExprError>> {
        eval::constant_result(&self.ast)
    }

    /// The type of the result, if it is known without the schema (see [`Expr::static_type`]).
    pub fn static_type(&self) -> Option<PrimType> {
        self.ast.static_type()
    }
}
