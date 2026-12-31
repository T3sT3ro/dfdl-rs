//! Sequences and choices (spec 14, 15).

use crate::features::{common, layer, statements};
use crate::lower::{BranchKey, Ctx, Lowerer};
use crate::props::{ChainLink, PropSet, parse_u64};
use crate::schema_set::DocId;
use dfdl_core::props::{
    ChoiceLengthKind, DelimiterPolicy, OccursCountKind, SeparatorPosition, SeparatorSuppressionPolicy, SequenceKind,
};
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Check, Diagnostic, QName};
use dfdl_ir::Prop;
use dfdl_ir::group::{Choice, Dispatch, Sequence};
use dfdl_ir::literals::{EntityRules, decode_text_with};
use dfdl_ir::markup::{Separator, zero_length_initiator};
use dfdl_ir::{Content, Length, Term};
use std::sync::Arc;

/// Lowers an xs:sequence or xs:choice. `outer` holds the property links of a group
/// reference that points at it, and `reference` the group reference, whose statement
/// annotations apply to the group too.
pub fn lower_model_group(
    l: &mut Lowerer,
    x: &XmlElement,
    doc: DocId,
    outer: Vec<ChainLink>,
    reference: Option<(Arc<XmlElement>, DocId)>,
    ctx: Ctx,
    hidden: bool,
) -> Result<Term, Diagnostic> {
    let kind = x.name.local.clone();
    let what = format!("{kind} in {}", l.set.docs[doc].uri.rsplit('/').next().unwrap_or(""));
    let mut chain = vec![ChainLink { doc, props: l.component_props(x, &kind, doc)?, what: kind.clone() }];
    chain.extend(outer);
    let ps = l.combine(chain, what.clone(), x.loc.clone())?;
    let mut sources = vec![(Arc::new(x.clone()), doc)];
    sources.extend(reference);
    let stmts = statements::lower(l, &ps, &sources, statements::Owner::Group)?;

    let mut children = Vec::new();
    let mut failed = None;
    for c in x.elements() {
        if c.is(ns::XSD, "annotation") {
            continue;
        }
        let (place, errors) = (l.place(), l.errors.len());
        match l.lower_term(c, doc, ctx) {
            Ok(child) => children.push(child),
            // The errors of the other children are reported with this one. The lowering of
            // the child can have added more errors, which come after its first one.
            Err(d) => {
                l.go_back(place);
                match failed {
                    None => failed = Some(d),
                    Some(_) => crate::insert_error(&mut l.errors, errors, d),
                }
            }
        }
    }
    if let Some(d) = failed {
        return Err(d);
    }

    if kind == "sequence" {
        let mut separator = match common::delimiters(&ps, "separator") {
            Ok(Some(d)) => Some(Separator {
                delims: d,
                position: ps.req_enum("separatorPosition", SeparatorPosition::parse)?,
                suppression: match ps.get("separatorSuppressionPolicy") {
                    Some(_) => ps.req_enum("separatorSuppressionPolicy", SeparatorSuppressionPolicy::parse)?,
                    None => legacy_separator_policy(&ps)?,
                },
            }),
            Ok(None) => None,
            Err(_) if ps.get("separator").is_none() => {
                ps.needed("separator", "")?;
                None
            }
            Err(e) => return Err(e),
        };
        if let Some(sep) = &mut separator
            && sep.suppression != SeparatorSuppressionPolicy::AnyEmpty
            && let Some(name) = parsed_array(l, &children)
        {
            ps.report(
                Check::ParsedSeparatorPolicy,
                ps.sde(format!(
                    "The separatorSuppressionPolicy of the sequence must be 'anyEmpty', not '{}', because the element \
                     {name} has occursCountKind 'parsed'. It is treated as 'anyEmpty'",
                    sep.suppression.as_str()
                )),
            )?;
            // Such a sequence is not positional (spec 14.2).
            sep.suppression = SeparatorSuppressionPolicy::AnyEmpty;
        }
        let seq_kind = ps.req_enum("sequenceKind", SequenceKind::parse)?;
        let floating = floating_element(l, &children);
        match (&floating, seq_kind) {
            (Some(name), SequenceKind::Unordered) => {
                return Err(ps.sde(format!(
                    "An unordered sequence must not contain an element with dfdl:floating 'yes', such as {name}"
                )));
            }
            (Some(_), SequenceKind::Ordered) => {
                check_floating(l, &ps, &children)?;
                // The position of an occurrence does not say which element it belongs to, so
                // the sequence is not positional. The same is implied for an unordered one.
                if let Some(sep) = &mut separator {
                    sep.suppression = SeparatorSuppressionPolicy::AnyEmpty;
                }
            }
            (None, SequenceKind::Unordered) => check_unordered(l, &ps, &children)?,
            (None, SequenceKind::Ordered) => {}
        }
        if let Some(Prop::Const(list)) = separator.as_ref().map(|s| &s.delims)
            && let Some(s) = list.iter().find(|s| s.can_match_empty())
            && children.iter().any(|(t, _)| is_scanned(l, t))
        {
            return Err(ps.sde(format!(
                "dfdl:separator '{s}' can match zero characters, so it cannot end a child whose length is found by \
                 scanning for delimiters"
            )));
        }
        if let Some(sep) = &separator
            && sep.suppression != SeparatorSuppressionPolicy::AnyEmpty
        {
            check_positional(l, &ps, &children, sep.suppression == SeparatorSuppressionPolicy::Never)?;
        }
        let layer = layer::lower(l, &ps, separator.is_some())?;
        let common = common::lower_term_common(l, &ps, what, stmts, true, separator.is_some())?;
        if separator.is_some() && common::uses_new_line(&ps, "separator") {
            ps.needed_to_unparse("outputNewLine", "%LF;");
        }
        let initiated_content = ps.req_yes_no("initiatedContent")?;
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
            floating: floating.is_some(),
            hidden,
            layer,
        })))
    } else {
        if children.is_empty() {
            return Err(ps.sde("A choice must have at least one branch"));
        }
        if let Some(name) = floating_element(l, &children) {
            return Err(
                ps.sde(format!("A choice must not contain an element with dfdl:floating 'yes', such as {name}"))
            );
        }
        for (t, _) in &children {
            if let Term::Element(id) = t
                && let Some(Some(e)) = l.elements.get(id.0 as usize)
                && e.input_value_calc.is_some()
            {
                let m = format!(
                    "Daffodil does not allow dfdl:inputValueCalc on a branch of a choice, such as the element {}",
                    e.name.local
                );
                ps.report(Check::CalculatedChoiceBranch, ps.sde(m))?;
            }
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
        check_unique_branches(l, &ps, &children, ctx.hidden)?;
        let common = common::lower_term_common(l, &ps, what, stmts, true, false)?;
        let dispatch = match ps.get("choiceDispatchKey") {
            Some(v) => {
                let key = ps.expr(v)?;
                let keys: Vec<&BranchKey> = children.iter().map(|(_, k)| k).collect();
                let (branch_keys, branch_ranges) = branch_keys(&ps, &keys)?;
                Some(Dispatch { key, branch_keys, branch_ranges })
            }
            None => None,
        };
        let length = match ps.req_enum("choiceLengthKind", ChoiceLengthKind::parse)? {
            ChoiceLengthKind::Implicit => None,
            ChoiceLengthKind::Explicit => {
                let v = ps.req("choiceLength")?;
                Some((ps.prop(v, parse_u64)?, dfdl_core::props::LengthUnits::Bytes))
            }
        };
        let initiated_content = ps.req_yes_no("initiatedContent")?;
        // Spec 15.1.2.
        if initiated_content && dispatch.is_some() {
            return Err(
                ps.sde("dfdl:initiatedContent 'yes' and dfdl:choiceDispatchKey cannot both be used on a choice")
            );
        }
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

/// The Unique Particle Attribution constraint of XSD for a choice: two branches cannot start
/// with elements of the same name. `hidden` is true for a choice in a hidden group.
fn check_unique_branches(
    l: &Lowerer,
    ps: &PropSet,
    children: &[(Term, BranchKey)],
    hidden: bool,
) -> Result<(), Diagnostic> {
    let firsts: Vec<Vec<&QName>> = children
        .iter()
        .map(|(t, _)| {
            let mut names = Vec::new();
            first_elements(l, t, hidden, &mut names);
            names
        })
        .collect();
    for (i, a) in firsts.iter().enumerate() {
        for b in &firsts[i + 1..] {
            if let Some(n) = a.iter().find(|n| b.contains(n)) {
                return Err(ps.sde(format!(
                    "Multiple elements with the name '{}' can start a branch of the choice model group, so a parser \
                     cannot tell which branch the data is for. This violates the Unique Particle Attribution (UPA) \
                     constraint",
                    l.display_name(n)
                )));
            }
        }
    }
    Ok(())
}

/// Collects the names of the elements that can come first in a term. Returns true if the term
/// can be empty. To XML Schema, a hidden group reference is an empty sequence, so its
/// elements do not count unless the choice is itself in a hidden group.
fn first_elements<'a>(l: &'a Lowerer, t: &Term, hidden: bool, out: &mut Vec<&'a QName>) -> bool {
    match t {
        Term::Element(id) => {
            let Some(Some(e)) = l.elements.get(id.0 as usize) else { return false };
            if e.hidden && !hidden {
                return true;
            }
            out.push(&e.name);
            e.occurs.min == 0
        }
        Term::Sequence(s) => s.children.iter().all(|c| first_elements(l, c, hidden, out)),
        Term::Choice(c) => {
            let mut empty = false;
            for b in &c.branches {
                empty |= first_elements(l, b, hidden, out);
            }
            empty
        }
    }
}

/// True if the length of a part of `t` is found by scanning for delimiters.
fn is_scanned(l: &Lowerer, t: &Term) -> bool {
    match t {
        Term::Element(id) => match l.elements.get(id.0 as usize) {
            Some(Some(e)) if e.input_value_calc.is_some() => false,
            Some(Some(e)) => match (&e.length, &e.content) {
                (Length::Delimited, _) => true,
                (Length::Implicit, Content::Complex(t)) => is_scanned(l, t),
                _ => false,
            },
            _ => false,
        },
        Term::Sequence(s) => s.children.iter().any(|t| is_scanned(l, t)),
        Term::Choice(c) => c.branches.iter().any(|t| is_scanned(l, t)),
    }
}

/// With dfdl:initiatedContent 'yes', every child needs an initiator that cannot match
/// zero-length data (spec 12.2, 14.2.2). The runtime checks initiators from expressions.
fn check_initiated(l: &Lowerer, ps: &PropSet, children: &[(Term, BranchKey)]) -> Result<(), Diagnostic> {
    for (t, _) in children {
        let common = match t {
            Term::Element(id) => match l.elements.get(id.0 as usize) {
                Some(Some(e)) => &e.common,
                _ => continue,
            },
            Term::Sequence(q) => &q.common,
            Term::Choice(c) => &c.common,
        };
        // The empty and the nil representation of an element need the initiator too.
        if let Term::Element(id) = t
            && let Some(Some(e)) = l.elements.get(id.0 as usize)
        {
            let policies = [
                ("emptyValueDelimiterPolicy", Some(e.empty_value_delimiter_policy)),
                ("nilValueDelimiterPolicy", e.nil.as_ref().map(|n| n.delimiter_policy)),
            ];
            for (name, policy) in policies {
                if let Some(p @ (DelimiterPolicy::None | DelimiterPolicy::Terminator)) = policy {
                    let m = format!(
                        "dfdl:initiatedContent is 'yes', but dfdl:{name} of {} is '{p}', so the element can have no \
                         initiator",
                        common.description
                    );
                    ps.report(Check::DelimiterPolicy, ps.sde(m))?;
                }
            }
        }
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

/// The first array or optional element of a sequence that has dfdl:occursCountKind 'parsed'.
fn parsed_array(l: &Lowerer, children: &[(Term, BranchKey)]) -> Option<String> {
    children.iter().find_map(|(t, _)| {
        let Term::Element(id) = t else { return None };
        let e = l.elements.get(id.0 as usize)?.as_ref()?;
        (e.occurs.kind == OccursCountKind::Parsed && e.is_array_or_optional()).then(|| e.name.local.clone())
    })
}

/// In a positional sequence an unbounded array with occursCountKind 'implicit' must be
/// the last element: there is no way to tell where it ends otherwise. With
/// separatorSuppressionPolicy 'never' it is not allowed at all (spec 14.2.2). Elements with
/// dfdl:inputValueCalc after the array do not count, because they have no representation.
fn check_positional(l: &Lowerer, ps: &PropSet, children: &[(Term, BranchKey)], never: bool) -> Result<(), Diagnostic> {
    let element = |t: &Term| match t {
        Term::Element(id) => l.elements.get(id.0 as usize).and_then(Option::as_ref),
        _ => None,
    };
    let represented = |t: &Term| element(t).is_none_or(|e| e.input_value_calc.is_none());
    let mut followed = false;
    for (t, _) in children.iter().rev() {
        if let Some(e) = element(t)
            && e.occurs.kind == OccursCountKind::Implicit
            && e.occurs.max.is_none()
        {
            if never {
                return Err(ps.sde(format!(
                    "occursCountKind='implicit' with unbounded maxOccurs is not allowed when \
                     separatorSuppressionPolicy is 'never', but element {} has it",
                    e.name.local
                )));
            }
            if followed {
                return Err(ps.sde(format!(
                    "occursCountKind='implicit' with unbounded maxOccurs only allowed for last element of a \
                     positional sequence, but element {} is followed by other terms",
                    e.name.local
                )));
            }
        }
        followed |= represented(t);
    }
    Ok(())
}

/// Unparsing a hidden group fills in its elements, so every required element needs a
/// default value or dfdl:outputValueCalc (spec 14.6). Of a hidden choice, only the first
/// branch is unparsed (spec 15.1.4). Elements with dfdl:inputValueCalc have no
/// representation (spec 17), so unparsing needs no value for them. The check is static, so
/// it also applies to parsing.
pub fn check_hidden(l: &Lowerer, t: &Term, in_choice: bool) -> Result<(), String> {
    match t {
        Term::Element(id) => {
            let Some(Some(e)) = l.elements.get(id.0 as usize) else { return Ok(()) };
            // Spec 14.5 names only a default value and dfdl:outputValueCalc, so an element with
            // dfdl:inputValueCalc is not defaultable.
            if e.occurs.min == 0 || e.output_value_calc.is_some() || e.default_value().is_some() {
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
        // Spec 15.6 unparses the first branch, but like Daffodil, any branch that defaults can
        // fill is accepted. The unparser then uses the first such branch.
        Term::Choice(c) => {
            let mut first = None;
            for b in &c.branches {
                match check_hidden(l, b, true) {
                    Ok(()) => return Ok(()),
                    Err(m) => {
                        first.get_or_insert(m);
                    }
                }
            }
            first.map_or(Ok(()), Err)
        }
    }
}

/// The first element of a group that has dfdl:floating 'yes'.
fn floating_element(l: &Lowerer, children: &[(Term, BranchKey)]) -> Option<String> {
    children.iter().find_map(|(t, _)| {
        let Term::Element(id) = t else { return None };
        let e = l.elements.get(id.0 as usize)?.as_ref()?;
        e.floating.then(|| e.name.local.clone())
    })
}

/// The restrictions on an ordered sequence that has floating elements (spec 14.4).
fn check_floating(l: &Lowerer, ps: &PropSet, children: &[(Term, BranchKey)]) -> Result<(), Diagnostic> {
    let mut names = Vec::new();
    for (t, _) in children {
        let Term::Element(id) = t else {
            return Err(ps.sde(
                "A sequence that contains an element with dfdl:floating 'yes' must contain only elements, not \
                 choices or other sequences",
            ));
        };
        let Some(Some(e)) = l.elements.get(id.0 as usize) else { continue };
        if !e.floating {
            continue;
        }
        if e.is_array_or_optional() && e.occurs.kind != OccursCountKind::Parsed {
            return Err(ps.sde(format!(
                "The element {} has dfdl:floating 'yes' and is an optional or array element, so it must have \
                 dfdl:occursCountKind='parsed'",
                e.name.local
            )));
        }
        if names.contains(&&e.name) {
            return Err(ps.sde(format!(
                "Two elements of a sequence that have dfdl:floating 'yes' have the same name and the same \
                 namespace: {}",
                e.name.local
            )));
        }
        names.push(&e.name);
    }
    Ok(())
}

/// The restrictions on the members of an unordered sequence (spec 14.3.1).
fn check_unordered(l: &Lowerer, ps: &PropSet, children: &[(Term, BranchKey)]) -> Result<(), Diagnostic> {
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

/// The dfdl:choiceBranchKey values and dfdlx:choiceBranchKeyRanges of the branches of a
/// choice. A key must select only one branch (spec 15.1.2).
#[allow(clippy::type_complexity)]
fn branch_keys(
    ps: &PropSet,
    branches: &[&BranchKey],
) -> Result<(Vec<(String, usize)>, Vec<(i128, i128, usize)>), Diagnostic> {
    let mut keys: Vec<(String, usize)> = Vec::new();
    let mut ranges: Vec<(i128, i128, usize)> = Vec::new();
    for (i, b) in branches.iter().enumerate() {
        if b.keys.is_none() && b.ranges.is_none() {
            return Err(ps.sde(
                "Every branch of a choice with dfdl:choiceDispatchKey needs dfdl:choiceBranchKey or dfdlx:choiceBranchKeyRanges",
            ));
        }
        for key in b.keys.iter().flat_map(|k| k.split_whitespace()) {
            // Only characters and character entities (spec 15.1.2).
            let decoded = decode_text_with(key, EntityRules::ESCAPE)
                .map_err(|m| ps.sde(format!("Invalid dfdl:choiceBranchKey '{key}': {m}")))?;
            if keys.iter().any(|(k, _)| *k == decoded) {
                return Err(ps.sde(format!("dfdl:choiceBranchKey '{key}' is not unique: more than one branch uses it")));
            }
            keys.push((decoded, i));
        }
        if let Some(raw) = &b.ranges {
            let bounds = raw
                .split_whitespace()
                .map(|t| t.parse::<i128>())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| ps.sde(format!("dfdlx:choiceBranchKeyRanges '{raw}' must be a list of integers")))?;
            if bounds.len() % 2 != 0 {
                return Err(ps.sde(format!(
                    "dfdlx:choiceBranchKeyRanges '{raw}' is not a list of integer ranges: it must have an even number of values"
                )));
            }
            for pair in bounds.chunks(2) {
                if pair[0] > pair[1] {
                    return Err(ps.sde(format!(
                        "In dfdlx:choiceBranchKeyRanges, the min value ({}) is greater than the max value ({})",
                        pair[0], pair[1]
                    )));
                }
                ranges.push((pair[0], pair[1], i));
            }
        }
    }
    // A key or range must not overlap a range of another branch.
    let range = |lo: i128, hi: i128| format!("dfdlx:choiceBranchKeyRanges '{lo} {hi}'");
    for (n, &(lo, hi, i)) in ranges.iter().enumerate() {
        if let Some((key, _)) =
            keys.iter().find(|(k, j)| *j != i && k.parse::<i128>().is_ok_and(|k| (lo..=hi).contains(&k)))
        {
            return Err(ps.sde(format!("dfdl:choiceBranchKey '{key}' conflicts with {}", range(lo, hi))));
        }
        if let Some(&(lo2, hi2, _)) = ranges[n + 1..].iter().find(|(lo2, hi2, j)| *j != i && *lo2 <= hi && lo <= *hi2) {
            return Err(ps.sde(format!("{} conflicts with {}", range(lo, hi), range(lo2, hi2))));
        }
    }
    Ok((keys, ranges))
}
