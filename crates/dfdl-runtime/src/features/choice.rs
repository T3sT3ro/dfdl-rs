//! Choices: direct dispatch and speculative parsing (spec 15).

use crate::expr_ctx::{self, NodeRef};
use crate::features::markup::{self, TextCtx};
use crate::features::sequence::{
    group_end, group_markup, group_start, group_statements, potentially_empty, unparse_group_end, unparse_group_start,
    unparse_terminator_frame,
};
use crate::features::{parse_term, statements, unparse_term};
use crate::state::{PErr, PResult, PState, Pou};
use dfdl_core::props::LengthUnits;
use dfdl_core::{DiagKind, Diagnostic};
use dfdl_ir::{Choice, ElementId, Term};

pub fn parse(st: &mut PState<'_>, c: &Choice, initiated: bool) -> PResult<()> {
    let owns_pous = std::mem::take(&mut st.pous_for_next_term);
    let cur = st.parent.map(NodeRef::Real);
    let tc = match group_start(st, &c.common, cur) {
        Ok(tc) => tc,
        Err(e) => {
            let e = statements::after_error(st, &c.common.statements, cur, &c.common.description, e);
            return Err(e.with_loc(&c.common.loc));
        }
    };
    let r = body(st, c, tc.as_ref(), cur, initiated, owns_pous);
    let r = group_statements(st, &c.common, cur, r);
    statements::after_group(st, &c.common.statements);
    r.map_err(|e| e.with_loc(&c.common.loc))
}

fn body(
    st: &mut PState<'_>,
    c: &Choice,
    tc: Option<&TextCtx>,
    cur: Option<NodeRef>,
    initiated: bool,
    owns_pous: usize,
) -> PResult<()> {
    let terminator = group_markup(st, &c.common, tc, cur, initiated, owns_pous)?;
    let r = boxed(st, c, cur);
    if terminator.is_some() {
        st.delims.pop();
    }
    r?;
    group_end(st, &c.common, tc, terminator.as_deref())
}

/// Applies dfdl:choiceLength 'explicit' around the branches.
fn boxed(st: &mut PState<'_>, c: &Choice, cur: Option<NodeRef>) -> PResult<()> {
    let what = c.common.description.as_str();
    let Some((len, units)) = &c.length else { return branches(st, c, cur) };
    let n = expr_ctx::prop(st, len, cur, what, expr_ctx::non_negative("dfdl:choiceLength"))?;
    let bits = match units {
        LengthUnits::Bits => n,
        LengthUnits::Bytes => n * 8,
        LengthUnits::Characters => return Err(st.sde(what, "dfdl:choiceLength must be in bits or bytes")),
    };
    let end = st.pos + bits;
    if end > st.limit {
        return Err(st.pe_for(
            what,
            format!("Insufficient bits in data. Needed {bits} bit(s) but found only {} available", st.remaining()),
        ));
    }
    let saved = st.limit;
    st.limit = end;
    let r = branches(st, c, cur);
    st.limit = saved;
    r?;
    st.pos = end;
    Ok(())
}

fn branches(st: &mut PState<'_>, c: &Choice, cur: Option<NodeRef>) -> PResult<()> {
    let what = c.common.description.as_str();
    if let Some(d) = &c.dispatch {
        let key = expr_ctx::eval(st, &d.key, cur, what)?.to_canonical_string();
        let key = key.trim();
        if key.is_empty() {
            return Err(st.sde(what, "dfdl:choiceDispatchKey returned an empty string. Non-empty string required."));
        }
        let Some(i) = d.branch(key) else {
            return Err(st.pe_for(what, format!("Choice dispatch key ({key}) does not match the key of any branch")));
        };
        return parse_term(st, &c.branches[i], c.initiated_content).map_err(|e| match e {
            PErr::Parse(d) => {
                PErr::Parse(Diagnostic { message: format!("Choice dispatch branch failed: {}", d.message), ..d })
            }
            other => other,
        });
    }
    let mut failures = Vec::new();
    for b in &c.branches {
        let m = st.mark();
        st.pous.push(Pou::default());
        st.pous_for_next_term = 1;
        let r = parse_term(st, b, c.initiated_content);
        let pou = st.pous.pop().expect("pushed above");
        st.pous_for_next_term = 0;
        match r {
            Ok(()) => return Ok(()),
            Err(PErr::Parse(d)) if !pou.resolved => {
                st.reset(&m);
                failures.push(d);
            }
            Err(e) => return Err(e),
        }
    }
    let detail: Vec<String> = failures.iter().map(|d| d.message.clone()).collect();
    Err(PErr::Parse(
        Diagnostic::new(DiagKind::ParseError, format!("All choice alternatives failed: {}", detail.join("; ")))
            .with_component(what.to_string())
            .at_bit(st.pos),
    ))
}

/// Writes the branch of a choice that holds the next node (unparsing).
pub fn unparse(st: &mut PState<'_>, c: &Choice, cursor: &mut usize) -> PResult<()> {
    let cur = st.parent.map(NodeRef::Real);
    let r = unparse_body(st, c, cursor, cur);
    statements::after_group(st, &c.common.statements);
    r.map_err(|e| e.with_loc(&c.common.loc))
}

fn unparse_body(st: &mut PState<'_>, c: &Choice, cursor: &mut usize, cur: Option<NodeRef>) -> PResult<()> {
    let tc = unparse_group_start(st, &c.common, cur)?;
    let terminator = unparse_terminator_frame(st, &c.common, tc.as_ref(), cur)?;
    let r = unparse_branch(st, c, cursor, cur);
    if terminator.is_some() {
        st.delims.pop();
    }
    r?;
    unparse_group_end(st, &c.common, tc.as_ref(), terminator.as_deref(), cur)
}

fn unparse_branch(st: &mut PState<'_>, c: &Choice, cursor: &mut usize, cur: Option<NodeRef>) -> PResult<()> {
    let what = c.common.description.as_str();
    let schema = st.schema;
    let next = st.parent.and_then(|p| st.infoset.node(p).children.get(*cursor).copied());
    let next_decl = next.map(|n| ElementId(st.infoset.node(n).decl));
    let chosen = st.parent.and_then(|p| st.choice_branches.get(&(p, *cursor, c as *const Choice)));
    let branch = match (chosen, next_decl) {
        (Some(n), _) => c.branches.get(*n),
        (None, Some(d)) => c.branches.iter().find(|b| owns(b, d)),
        (None, None) => None,
    };
    let branch = branch.or_else(|| c.branches.iter().find(|b| potentially_empty(schema, b)));
    let Some(branch) = branch else {
        let found = next.map(|n| st.infoset.node(n).name.to_string()).unwrap_or_else(|| "no element".into());
        return Err(st.ue_for(what, format!("No choice branch matches the infoset: found {found}")));
    };
    let start = st.pos;
    unparse_term(st, branch, cursor)?;
    if let Some((len, units)) = &c.length {
        let n = expr_ctx::prop(st, len, cur, what, expr_ctx::non_negative("dfdl:choiceLength"))?;
        let bits = match units {
            LengthUnits::Bits => n,
            LengthUnits::Bytes => n * 8,
            LengthUnits::Characters => return Err(st.sde(what, "dfdl:choiceLength must be in bits or bytes")),
        };
        let used = st.pos - start;
        if used > bits {
            return Err(
                st.ue_for(what, format!("The choice branch is {used} bits long, but dfdl:choiceLength is {bits} bits"))
            );
        }
        let fill = markup::fill_byte(st, &c.common, cur)?;
        st.write_fill(bits - used, fill, what)?;
    }
    Ok(())
}

/// True if the element declaration `id` is part of the term, outside nested elements.
fn owns(t: &Term, id: ElementId) -> bool {
    match t {
        Term::Element(e) => *e == id,
        Term::Sequence(s) => s.children.iter().any(|c| owns(c, id)),
        Term::Choice(c) => c.branches.iter().any(|b| owns(b, id)),
    }
}
