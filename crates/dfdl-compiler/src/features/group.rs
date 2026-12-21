//! Sequences and choices (spec 14, 15).

use crate::annotations;
use crate::features::{common, statements};
use crate::lower::{Ctx, Lowerer};
use crate::props::{ChainLink, PropSet, parse_u64};
use crate::schema_set::DocId;
use dfdl_core::Diagnostic;
use dfdl_core::props::{ChoiceLengthKind, SeparatorPosition, SeparatorSuppressionPolicy, SequenceKind};
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_ir::Term;
use dfdl_ir::group::{Choice, Dispatch, Sequence};
use dfdl_ir::markup::Separator;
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
    let stmts = statements::lower(l, &ps, &[(Arc::new(x.clone()), doc)])?;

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
        let common = common::lower_term_common(l, &ps, what, stmts, true, separator.is_some())?;
        let seq_kind = ps.enum_or("sequenceKind", SequenceKind::parse, SequenceKind::Ordered)?;
        let initiated_content = ps.yes_no("initiatedContent", false)?;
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
        Ok(Term::Choice(Box::new(Choice {
            common,
            branches: children.into_iter().map(|(t, _)| t).collect(),
            dispatch,
            length,
            initiated_content: ps.yes_no("initiatedContent", false)?,
        })))
    }
}

/// Maps the deprecated dfdl:separatorPolicy to a suppression policy.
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
