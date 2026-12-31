//! Model groups: sequences and choices (spec 14, 15).

use crate::markup::Separator;
use crate::{ElementId, Prop, TermCommon, VariableId};
use dfdl_core::QName;
use dfdl_core::ports::Layer;
use dfdl_core::props::{LengthUnits, SequenceKind};
use dfdl_expr::CompiledExpr;
use std::fmt;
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
    /// An ordered sequence that has elements with dfdl:floating 'yes'.
    pub floating: bool,
    /// The sequence is the target of dfdl:hiddenGroupRef.
    pub hidden: bool,
    /// The layer that transforms the data of the sequence (dfdlx:layer, a Daffodil
    /// extension).
    pub layer: Option<LayerUse>,
}

/// A layer of a sequence, with the variables that it reads and sets.
#[derive(Clone)]
pub struct LayerUse {
    pub name: QName,
    pub layer: Arc<dyn Layer>,
    /// The parameter variables, in the order of [`Layer::parameters`].
    pub params: Vec<VariableId>,
    /// The result variables, in the order of [`Layer::results`].
    pub results: Vec<VariableId>,
}

impl fmt::Debug for LayerUse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayerUse")
            .field("name", &self.name)
            .field("params", &self.params)
            .field("results", &self.results)
            .finish()
    }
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
    /// Each range of dfdlx:choiceBranchKeyRanges (a Daffodil extension), with inclusive
    /// bounds and the index of its branch.
    pub branch_ranges: Vec<(i128, i128, usize)>,
}

impl Dispatch {
    /// The index of the branch that the dispatch key `key` selects.
    pub fn branch(&self, key: &str) -> Option<usize> {
        let by_key = self.branch_keys.iter().find(|(k, _)| k == key).map(|(_, i)| *i);
        by_key.or_else(|| {
            let n: i128 = key.parse().ok()?;
            self.branch_ranges.iter().find(|(lo, hi, _)| (*lo..=*hi).contains(&n)).map(|(_, _, i)| *i)
        })
    }
}
