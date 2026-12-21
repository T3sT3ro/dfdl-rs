//! Model groups: sequences and choices (spec 14, 15).

use crate::markup::Separator;
use crate::{ElementId, Prop, TermCommon};
use dfdl_core::props::{LengthUnits, SequenceKind};
use dfdl_expr::CompiledExpr;
use std::sync::Arc;

/// A member of a model group.
#[derive(Clone, Debug)]
pub enum Term {
    Element(ElementId),
    Sequence(Box<Sequence>),
    Choice(Box<Choice>),
}

#[derive(Clone, Debug)]
pub struct Sequence {
    pub common: TermCommon,
    pub kind: SequenceKind,
    pub separator: Option<Separator>,
    pub children: Vec<Term>,
    /// dfdl:initiatedContent 'yes': a found initiator resolves the point of uncertainty.
    pub initiated_content: bool,
    /// The sequence is the target of dfdl:hiddenGroupRef.
    pub hidden: bool,
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub common: TermCommon,
    pub branches: Vec<Term>,
    /// Direct dispatch by dfdl:choiceDispatchKey, if present.
    pub dispatch: Option<Dispatch>,
    /// dfdl:choiceLengthKind 'explicit': the choice always occupies this length.
    pub length: Option<(Prop<u64>, LengthUnits)>,
    pub initiated_content: bool,
}

/// Direct dispatch (spec 15.1.2).
#[derive(Clone, Debug)]
pub struct Dispatch {
    pub key: Arc<CompiledExpr>,
    /// Each dfdl:choiceBranchKey value with the index of its branch.
    pub branch_keys: Vec<(String, usize)>,
}
