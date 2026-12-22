//! Sequences and choices (spec 14, 15).

use crate::annotations;
use crate::features::{common, statements};
use crate::lower::{Ctx, Lowerer};
use crate::props::{ChainLink, PropSet, parse_u64};
use crate::schema_set::DocId;
use dfdl_core::Diagnostic;
use dfdl_core::SchemaLoc;
use dfdl_core::props::{
    ChoiceLengthKind, OccursCountKind, SeparatorPosition, SeparatorSuppressionPolicy, SequenceKind,
};
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_ir::Prop;
use dfdl_ir::group::{Choice, Dispatch, Sequence};
use dfdl_ir::markup::{Separator, zero_length_initiator};
use dfdl_ir::{Content, Term};
use std::sync::Arc;

/// Lowers an xs:sequence or xs:choice. `outer` holds the property links of a group
/// reference that points at it.
pub fn lower_model_group(
    l: &mut Lowerer,
    x: &XmlElement,
    doc: DocId,
    outer: Vec<ChainLink>,
    ctx: Ctx,
    hidden: bool,
) -> Result<Term, Diagnostic> {
    let kind = x.name.local.clone();
    let what = format!("{kind} in {}", l.set.docs[doc].uri.rsplit('/').next().unwrap_or(""));
    let mut chain = vec![ChainLink { doc, props: annotations::component_props(x, &kind, doc)?, what: kind.clone() }];
    chain.extend(outer);
    let ps = PropSet::combine(&mut l.set, chain, what.clone(), x.loc.clone(), l.opts.unqualified_path_step_policy)?;
    let stmts = statements::lower(l, &ps, &[(Arc::new(x.clone()), doc)], statements::Owner::Group)?;

    let mut children = Vec::new();
    for c in x.elements() {
        if c.is(ns::XSD, "annotation") {
            continue;
        }
        children.push(l.lower_term(c, doc, ctx)?);
    }

    if kind == "sequence" {
        let separator = match common::delimiters(&ps, "separator") {
            Ok(Some(d)) => Some(Separator {
                delims: d,
                position: ps.enum_or("separatorPosition", SeparatorPosition::parse, SeparatorPosition::Infix)?,
                suppression: match ps.get("separatorSuppressionPolicy") {
                    Some(_) => ps.req_enum("separatorSuppressionPolicy", SeparatorSuppressionPolicy::parse)?,
                    None => legacy_separator_policy(&ps)?,
                },
            }),
            Ok(None) => None,
            Err(e) if ps.get("separator").is_none() => {
                let _ = e;
                None
            }
            Err(e) => return Err(e),
        };
        if let Some(sep) = &separator
            && sep.suppression != SeparatorSuppressionPolicy::AnyEmpty
        {
            check_positional(l, &ps, &children)?;
        }
        let seq_kind = ps.enum_or("sequenceKind", SequenceKind::parse, SequenceKind::Ordered)?;
        if seq_kind == SequenceKind::Unordered {
            check_unordered(l, &ps, &children)?;
        }
        let common = common::lower_term_common(l, &ps, what, stmts, true, separator.is_some())?;
        let initiated_content = ps.yes_no("initiatedContent", false)?;
        if initiated_content {
            check_initiated(l, &ps, &children)?;
        }
        l.record(&ps);
        Ok(Term::Sequence(Box::new(Sequence {
            common,
            kind: seq_kind,
            separator,
            children: children.into_iter().map(|(t, _)| t).collect(),
            initiated_content,
            hidden,
        })))
    } else {
        if children.is_empty() {
            return Err(ps.sde("A choice must have at least one branch"));
        }
        // The root of a branch must not be optional (spec 15).
        for (t, _) in &children {
            if let Term::Element(id) = t
                && let Some(Some(e)) = l.elements.get(id.0 as usize)
                && e.occurs.min == 0
            {
                return Err(ps.sde(format!(
                    "Branch of choice {} has minOccurs 0, but the root of a branch must be non-optional",
                    e.name.local
                )));
            }
        }
        let common = common::lower_term_common(l, &ps, what, stmts, true, false)?;
        let dispatch = match ps.get("choiceDispatchKey") {
            Some(v) => {
                let key = ps.expr(v)?;
                let mut branch_keys = Vec::new();
                for (i, (_, k)) in children.iter().enumerate() {
                    let (keys, _) = k.clone().ok_or_else(|| {
                        ps.sde("Every branch of a choice with dfdl:choiceDispatchKey needs dfdl:choiceBranchKey")
                    })?;
                    for key in keys.split_whitespace() {
                        if branch_keys.iter().any(|(k, _): &(String, usize)| k == key) {
                            return Err(ps.sde(format!("dfdl:choiceBranchKey '{key}' is used by more than one branch")));
                        }
                        branch_keys.push((key.to_string(), i));
                    }
                }
                Some(Dispatch { key, branch_keys })
            }
            None => None,
        };
        let length = match ps.enum_or("choiceLengthKind", ChoiceLengthKind::parse, ChoiceLengthKind::Implicit)? {
            ChoiceLengthKind::Implicit => None,
            ChoiceLengthKind::Explicit => {
                let v = ps.req("choiceLength")?;
                Some((ps.prop(v, parse_u64)?, dfdl_core::props::LengthUnits::Bytes))
            }
        };
        let initiated_content = ps.yes_no("initiatedContent", false)?;
        if initiated_content {
            check_initiated(l, &ps, &children)?;
        }
        l.record(&ps);
        Ok(Term::Choice(Box::new(Choice {
            common,
            branches: children.into_iter().map(|(t, _)| t).collect(),
            dispatch,
            length,
            initiated_content,
        })))
    }
}

/// With dfdl:initiatedContent 'yes', every child needs an initiator that cannot match
/// zero-length data (spec 12.2, 14.2.2). The runtime checks initiators from expressions.
fn check_initiated(
    l: &Lowerer,
    ps: &PropSet,
    children: &[(Term, Option<(String, SchemaLoc)>)],
) -> Result<(), Diagnostic> {
    for (t, _) in children {
        let common = match t {
            Term::Element(id) => match l.elements.get(id.0 as usize) {
                Some(Some(e)) => &e.common,
                _ => continue,
            },
            Term::Sequence(q) => &q.common,
            Term::Choice(c) => &c.common,
        };
        match &common.markup.initiator {
            None => {
                return Err(ps.sde(format!(
                    "dfdl:initiatedContent is 'yes', but the initiator of {} is not defined",
                    common.description
                )));
            }
            Some(Prop::Const(list)) => {
                if let Some(m) = zero_length_initiator(list) {
                    return Err(ps.sde(format!("{m} ({})", common.description)));
                }
            }
            Some(Prop::Expr(_)) => {}
        }
    }
    Ok(())
}

/// Maps the deprecated dfdl:separatorPolicy to a suppression policy.
/// In a positional sequence an unbounded array with occursCountKind 'implicit' must be
/// the last element: there is no way to tell where it ends otherwise.
fn check_positional(
    l: &Lowerer,
    ps: &PropSet,
    children: &[(Term, Option<(String, SchemaLoc)>)],
) -> Result<(), Diagnostic> {
    for (t, _) in children.iter().rev().skip(1) {
        if let Term::Element(id) = t
            && let Some(Some(e)) = l.elements.get(id.0 as usize)
            && e.occurs.kind == OccursCountKind::Implicit
            && e.occurs.max.is_none()
        {
            return Err(ps.sde(format!(
                "occursCountKind='implicit' with unbounded maxOccurs only allowed for last element of a \
                 positional sequence, but element {} is followed by other terms",
                e.name.local
            )));
        }
    }
    Ok(())
}

/// The restrictions on the members of an unordered sequence (spec 14.3.1).
/// Unparsing a hidden group fills in its elements, so every required element needs a
/// default value or dfdl:outputValueCalc (spec 14.6). Of a hidden choice, only the first
/// branch is unparsed (spec 15.1.4). Elements with dfdl:inputValueCalc have no
/// representation (spec 17), so unparsing needs no value for them. The check is static, so
/// it also applies to parsing.
pub fn check_hidden(l: &Lowerer, t: &Term, in_choice: bool) -> Result<(), String> {
    match t {
        Term::Element(id) => {
            let Some(Some(e)) = l.elements.get(id.0 as usize) else { return Ok(()) };
            if e.occurs.min == 0
                || e.output_value_calc.is_some()
                || e.input_value_calc.is_some()
                || e.default.is_some()
                || e.fixed.is_some()
            {
                return Ok(());
            }
            match &e.content {
                Content::Complex(inner) => check_hidden(l, inner, in_choice),
                Content::Simple(_) => {
                    let what = if in_choice { "hidden choice" } else { "hidden group" };
                    Err(format!(
                        "Element(s) of {what} must define dfdl:outputValueCalc or a default value, or be optional: \
                         the required element {} is not defaultable",
                        e.name.expanded()
                    ))
                }
            }
        }
        Term::Sequence(s) => s.children.iter().try_for_each(|c| check_hidden(l, c, in_choice)),
        Term::Choice(c) => c.branches.first().map_or(Ok(()), |b| check_hidden(l, b, true)),
    }
}

fn check_unordered(
    l: &Lowerer,
    ps: &PropSet,
    children: &[(Term, Option<(String, SchemaLoc)>)],
) -> Result<(), Diagnostic> {
    if children.is_empty() {
        return Err(ps.sde("Unordered sequences must not be empty"));
    }
    let mut names = Vec::new();
    for (t, _) in children {
        let Term::Element(id) = t else {
            return Err(ps.sde("Members of an unordered sequence must be an element declaration or element reference"));
        };
        let Some(Some(e)) = l.elements.get(id.0 as usize) else { continue };
        if (e.occurs.min != 1 || e.occurs.max != Some(1)) && e.occurs.kind != OccursCountKind::Parsed {
            return Err(ps.sde(format!(
                "Member {} of an unordered sequence is an optional or array element, so it must have \
                 dfdl:occursCountKind='parsed'",
                e.name.local
            )));
        }
        if names.contains(&&e.name) {
            return Err(ps.sde(format!(
                "Two members of an unordered sequence have the same name and the same namespace: {}",
                e.name.local
            )));
        }
        names.push(&e.name);
    }
    Ok(())
}

fn legacy_separator_policy(ps: &PropSet) -> Result<SeparatorSuppressionPolicy, Diagnostic> {
    Ok(match ps.get("separatorPolicy").map(|v| v.value.trim()) {
        Some("required") => SeparatorSuppressionPolicy::Never,
        Some("suppressed") => SeparatorSuppressionPolicy::AnyEmpty,
        Some("suppressedAtEndLax") => SeparatorSuppressionPolicy::TrailingEmpty,
        Some("suppressedAtEndStrict") => SeparatorSuppressionPolicy::TrailingEmptyStrict,
        Some(other) => return Err(ps.sde(format!("Invalid separatorPolicy '{other}'"))),
        None => ps.req_enum("separatorSuppressionPolicy", SeparatorSuppressionPolicy::parse)?,
    })
}
