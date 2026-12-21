//! The parser, one module per feature slice.

pub mod binary;
pub mod calendar;
pub mod choice;
pub mod element;
pub mod length;
pub mod markup;
pub mod nil;
pub mod number;
pub mod occurs;
pub mod sequence;
pub mod statements;
pub mod text;
pub mod validation;

use crate::state::{PResult, PState};
use dfdl_ir::Term;

/// Parses a member of a model group.
pub fn parse_term(st: &mut PState<'_>, t: &Term, initiated: bool) -> PResult<()> {
    match t {
        Term::Element(id) => occurs::parse(st, *id, &mut None, initiated),
        Term::Sequence(s) => sequence::parse(st, s, initiated),
        Term::Choice(c) => choice::parse(st, c, initiated),
    }
}
