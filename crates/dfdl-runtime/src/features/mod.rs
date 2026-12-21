//! The parser, one module per feature slice.

pub mod augment;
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

/// Writes a member of a model group: the children of `st.parent` from `cursor` on that
/// belong to it (unparsing).
pub fn unparse_term(st: &mut PState<'_>, t: &Term, cursor: &mut usize) -> PResult<()> {
    match t {
        Term::Element(id) => {
            for (i, n) in occurs::nodes_of(st, *id, cursor).into_iter().enumerate() {
                st.occurs_index.push(i as u64 + 1);
                let r = element::unparse_element(st, *id, n);
                st.occurs_index.pop();
                r?;
            }
            Ok(())
        }
        Term::Sequence(s) => sequence::unparse(st, s, cursor),
        Term::Choice(c) => choice::unparse(st, c, cursor),
    }
}
