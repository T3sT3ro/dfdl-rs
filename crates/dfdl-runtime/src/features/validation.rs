//! Validation of the infoset against XSD facets and occurrence bounds (spec 2.2, 5.3).

use crate::state::PState;
use dfdl_core::infoset::NodeId;
use dfdl_core::{DiagKind, Diagnostic, PrimType, Value};
use dfdl_ir::{Content, ElementId, Facets, Term};
use std::cmp::Ordering;

/// Checks the facets of one simple element. Returns a description of the first violation,
/// which says why the element is not valid. The words follow the XSD spec: a value that
/// satisfies a facet is "facet-valid" with respect to it.
pub fn check_node(st: &PState<'_>, id: NodeId) -> Result<(), String> {
    node_failures(st, id).into_iter().next().map_or(Ok(()), Err)
}

/// Every facet of one simple element that its value does not satisfy, and its fixed value.
fn node_failures(st: &PState<'_>, id: NodeId) -> Vec<String> {
    let node = st.infoset.node(id);
    let decl = st.schema.element(ElementId(node.decl));
    let (Some(s), Some(v)) = (decl.simple(), node.value.as_ref()) else { return Vec::new() };
    let mut out = value_failures(&s.facets, s.prim, v);
    if let Some(f) = &decl.fixed
        && !Value::parse_lexical(s.prim, f).is_ok_and(|x| x.compare(v) == Some(Ordering::Equal))
    {
        out.push(format!("value '{}' is not the fixed value '{f}'", v.to_canonical_string()));
    }
    out
}

fn value_failures(f: &Facets, prim: PrimType, v: &Value) -> Vec<String> {
    let mut out = Vec::new();
    facet_failures(f, prim, v, &mut out);
    if !f.union_members.is_empty() && !f.union_members.iter().any(|m| value_failures(m, prim, v).is_empty()) {
        out.push(format!("value '{}' is not valid for any member type of the union", v.to_canonical_string()));
    }
    out
}

/// The description of a failed facet. `value` describes the value, such as "value 'abc'
/// with length 3".
fn failed(facet: &str, facet_value: impl std::fmt::Display, value: String) -> String {
    format!("{value} is not facet-valid with respect to facet {facet} ({facet_value})")
}

fn facet_failures(f: &Facets, prim: PrimType, v: &Value, out: &mut Vec<String>) {
    let len = match v {
        Value::String(s) | Value::AnyUri(s) => Some(s.chars().count() as u64),
        Value::HexBinary(b) => Some(b.len() as u64),
        _ => None,
    };
    let text = v.to_canonical_string();
    if let Some(n) = len {
        let value = || format!("value '{text}' with length {n}");
        if let Some(l) = f.length.filter(|l| n != *l) {
            out.push(failed("length", l, value()));
        }
        if let Some(l) = f.min_length.filter(|l| n < *l) {
            out.push(failed("minLength", l, value()));
        }
        if let Some(l) = f.max_length.filter(|l| n > *l) {
            out.push(failed("maxLength", l, value()));
        }
    }
    for step in &f.patterns {
        let ok = step.iter().any(|p| regex::Regex::new(&format!("^(?:{p})$")).is_ok_and(|re| re.is_match(&text)));
        if !ok {
            out.push(failed("pattern", step.join("|"), format!("value '{text}'")));
        }
    }
    if !f.enumerations.is_empty() {
        let ok = f
            .enumerations
            .iter()
            .any(|e| Value::parse_lexical(prim, e).is_ok_and(|x| x.compare(v) == Some(Ordering::Equal)));
        if !ok {
            out.push(failed("enumeration", f.enumerations.join(", "), format!("value '{text}'")));
        }
    }
    range_failures(f, v, out);
    if f.total_digits.is_some() || f.fraction_digits.is_some() {
        let digits = text.trim_start_matches('-');
        let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
        let int = int.trim_start_matches('0');
        let frac = frac.trim_end_matches('0');
        if let Some(t) = f.total_digits
            && (int.len() + frac.len()) as u32 > t
        {
            out.push(failed("totalDigits", t, format!("value '{text}' with {} total digits", int.len() + frac.len())));
        }
        if let Some(fd) = f.fraction_digits
            && frac.len() as u32 > fd
        {
            out.push(failed("fractionDigits", fd, format!("value '{text}' with {} fraction digits", frac.len())));
        }
    }
}

/// Checks the facets minInclusive, maxInclusive, minExclusive and maxExclusive.
pub fn check_range(f: &Facets, v: &Value) -> Result<(), String> {
    let mut out = Vec::new();
    range_failures(f, v, &mut out);
    out.into_iter().next().map_or(Ok(()), Err)
}

fn range_failures(f: &Facets, v: &Value, out: &mut Vec<String>) {
    let text = v.to_canonical_string();
    let mut cmp = |b: &Option<Value>, ok: fn(Ordering) -> bool, name: &str| {
        if let Some(b) = b
            && !v.compare(b).is_some_and(ok)
        {
            out.push(failed(name, b.to_canonical_string(), format!("value '{text}'")));
        }
    };
    // The upper bounds come first, so that NaN, which fails all bounds, is reported as
    // above the range, as by other XSD validators.
    cmp(&f.max_inclusive, |o| o != Ordering::Greater, "maxInclusive");
    cmp(&f.max_exclusive, |o| o == Ordering::Less, "maxExclusive");
    cmp(&f.min_inclusive, |o| o != Ordering::Less, "minInclusive");
    cmp(&f.min_exclusive, |o| o == Ordering::Greater, "minExclusive");
}

/// Validates the whole infoset: facets of simple elements and the number of
/// occurrences of each element.
pub fn validate(st: &PState<'_>) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let Some(root) = st.infoset.root() else { return out };
    walk(st, root, &mut out);
    out
}

fn walk(st: &PState<'_>, id: NodeId, out: &mut Vec<Diagnostic>) {
    let node = st.infoset.node(id);
    let decl = st.schema.element(ElementId(node.decl));
    let err = |m: String| Diagnostic::new(DiagKind::ValidationError, m).with_component(decl.common.description.clone());
    let name = decl.common.description.strip_prefix("element ").unwrap_or(&decl.common.description);
    for m in node_failures(st, id) {
        out.push(err(format!("Element {name} is not valid: {m}")));
    }
    if node.nilled && !decl.nillable {
        out.push(err(format!("Element {} is nilled but not nillable", node.name)));
    }
    if let Content::Complex(t) = &decl.content {
        let mut decls = Vec::new();
        collect_elements(t, &mut decls);
        for d in decls {
            let child = st.schema.element(d);
            let n = node.children.iter().filter(|c| st.infoset.node(**c).decl == d.0).count() as u64;
            let in_choice_branch_not_taken = n == 0 && child.occurs.min > 0;
            if in_choice_branch_not_taken {
                continue;
            }
            if n < child.occurs.min || child.occurs.max.is_some_and(|m| n > m) {
                let name = child.common.description.strip_prefix("element ").unwrap_or(&child.common.description);
                let expected = match child.occurs.max {
                    Some(m) => format!("a minimum of {} and a maximum of {m}", child.occurs.min),
                    None => format!("a minimum of {}", child.occurs.min),
                };
                let times = if n == 1 { "time" } else { "times" };
                out.push(err(format!(
                    "Element {name} is not valid: it occurred {n} {times}, but the expected number of occurrences \
                     is {expected}"
                )));
            }
        }
        for c in &node.children {
            walk(st, *c, out);
        }
    }
}

fn collect_elements(t: &Term, out: &mut Vec<ElementId>) {
    match t {
        Term::Element(id) => out.push(*id),
        Term::Sequence(s) => s.children.iter().for_each(|c| collect_elements(c, out)),
        Term::Choice(c) => c.branches.iter().for_each(|b| collect_elements(b, out)),
    }
}
