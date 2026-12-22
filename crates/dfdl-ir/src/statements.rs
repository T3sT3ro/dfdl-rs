//! Assertions, discriminators and variables (spec 7.5 to 7.7).

use crate::{Prop, VariableId};
use dfdl_core::props::FailureType;
use dfdl_core::{PrimType, QName, SchemaLoc};
use dfdl_expr::CompiledExpr;
use std::sync::Arc;

/// The statement annotations of a term, in evaluation order.
#[derive(Clone, Debug, Default)]
pub struct Statements {
    pub new_variables: Vec<NewVariableInstance>,
    pub set_variables: Vec<SetVariable>,
    pub asserts: Vec<Assertion>,
    pub discriminators: Vec<Assertion>,
}

impl Statements {
    pub fn is_empty(&self) -> bool {
        self.new_variables.is_empty()
            && self.set_variables.is_empty()
            && self.asserts.is_empty()
            && self.discriminators.is_empty()
    }
}

#[derive(Clone, Debug)]
pub enum Test {
    Expr(Arc<CompiledExpr>),
    /// A regular expression that must match at the start of the term's data.
    Pattern(crate::regex::DfdlRegex),
}

/// A dfdl:assert or dfdl:discriminator.
#[derive(Clone, Debug)]
pub struct Assertion {
    pub test: Test,
    pub message: Option<Prop<String>>,
    pub failure: FailureType,
    pub loc: SchemaLoc,
}

/// A dfdl:setVariable.
#[derive(Clone, Debug)]
pub struct SetVariable {
    pub var: VariableId,
    /// A literal (lexical form) or an expression.
    pub value: Prop<String>,
    pub loc: SchemaLoc,
}

/// A dfdl:newVariableInstance.
#[derive(Clone, Debug)]
pub struct NewVariableInstance {
    pub var: VariableId,
    pub default: Option<Prop<String>>,
    pub loc: SchemaLoc,
}

/// A dfdl:defineVariable.
#[derive(Clone, Debug)]
pub struct VariableDef {
    pub name: QName,
    pub prim: PrimType,
    pub default: Option<Prop<String>>,
    pub external: bool,
    /// Daffodil's dfdlx:direction.
    pub direction: VarDirection,
    pub loc: SchemaLoc,
}

/// Whether a variable is used when parsing, unparsing or both (Daffodil's dfdlx:direction).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VarDirection {
    #[default]
    Both,
    ParseOnly,
    UnparseOnly,
}

impl VarDirection {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "both" => VarDirection::Both,
            "parseOnly" => VarDirection::ParseOnly,
            "unparseOnly" => VarDirection::UnparseOnly,
            _ => return None,
        })
    }

    /// Whether the variable is used when unparsing (`true`) or parsing (`false`).
    pub fn applies(self, unparsing: bool) -> bool {
        match self {
            VarDirection::Both => true,
            VarDirection::ParseOnly => !unparsing,
            VarDirection::UnparseOnly => unparsing,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            VarDirection::Both => "both",
            VarDirection::ParseOnly => "parseOnly",
            VarDirection::UnparseOnly => "unparseOnly",
        }
    }
}
