//! The parser, one module per feature slice.

pub mod augment;
pub mod binary;
pub mod calendar;
pub mod choice;
pub mod element;
pub mod layer;
pub mod length;
pub mod markup;
pub mod nil;
pub mod number;
pub mod occurs;
pub mod rep_type;
pub mod sequence;
pub mod statements;
pub mod text;
pub mod validation;

use crate::state::{PResult, PState};
use dfdl_ir::Term;

/// Parses a member of a model group.
pub fn parse_term(st: &mut PState<'_>, t: &Term, initiated: bool) -> PResult<()> {
    match t {
        Term::Element(id) => occurs::parse(st, *id, &mut None, initiated, &mut 0),
        Term::Sequence(s) => sequence::parse(st, s, initiated),
        Term::Choice(c) => choice::parse(st, c, initiated),
    }
}

/// Writes a member of a model group: the children of `st.parent` from `cursor` on that
/// belong to it (unparsing).
pub fn unparse_term(st: &mut PState<'_>, t: &Term, cursor: &mut usize) -> PResult<()> {
    match t {
        Term::Element(id) => {
            let nodes = occurs::nodes_of(st, *id, cursor);
            let stop = occurs::needs_stop_value(st, *id, &nodes)?;
            for (i, n) in nodes.iter().enumerate() {
                occurs::unparse_occurrence(st, *id, *n, i)?;
            }
            if stop { occurs::unparse_stop_value(st, *id, nodes.len()) } else { Ok(()) }
        }
        Term::Sequence(s) => sequence::unparse(st, s, cursor),
        Term::Choice(c) => choice::unparse(st, c, cursor),
    }
}
