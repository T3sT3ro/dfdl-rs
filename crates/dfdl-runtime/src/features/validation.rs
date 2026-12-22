//! Validation of the infoset against XSD facets and occurrence bounds (spec 2.2, 5.3).

use crate::state::PState;
use dfdl_core::infoset::NodeId;
use dfdl_core::{DiagKind, Diagnostic, PrimType, Value};
use dfdl_ir::{Content, ElementId, Facets, Term};
use std::cmp::Ordering;

/// Checks the facets of one simple element. Returns a description of the first violation,
/// which follows "failed facet checks".
pub fn check_node(st: &PState<'_>, id: NodeId) -> Result<(), String> {
    let node = st.infoset.node(id);
    let decl = st.schema.element(ElementId(node.decl));
    let (Some(s), Some(v)) = (decl.simple(), node.value.as_ref()) else { return Ok(()) };
    check_value(&s.facets, s.prim, v)
}

fn check_value(f: &Facets, prim: PrimType, v: &Value) -> Result<(), String> {
    check_facets(f, prim, v)?;
    if !f.union_members.is_empty() && !f.union_members.iter().any(|m| check_value(m, prim, v).is_ok()) {
        return Err(format!("due to: value '{}' is not one of the union members", v.to_canonical_string()));
    }
    Ok(())
}

/// The description of a failed facet.
fn failed(facet: &str, facet_value: impl std::fmt::Display, detail: String) -> String {
    format!("due to: facet {facet} ({facet_value}): {detail}")
}

fn check_facets(f: &Facets, prim: PrimType, v: &Value) -> Result<(), String> {
    let len = match v {
        Value::String(s) | Value::AnyUri(s) => Some(s.chars().count() as u64),
        Value::HexBinary(b) => Some(b.len() as u64),
        _ => None,
    };
    if let Some(n) = len {
        if let Some(l) = f.length.filter(|l| n != *l) {
            return Err(failed("length", l, format!("the length is {n}")));
        }
        if let Some(l) = f.min_length.filter(|l| n < *l) {
            return Err(failed("minLength", l, format!("the length is {n}")));
        }
        if let Some(l) = f.max_length.filter(|l| n > *l) {
            return Err(failed("maxLength", l, format!("the length is {n}")));
        }
    }
    let text = v.to_canonical_string();
    if !f.patterns.is_empty() {
        let ok = f.patterns.iter().any(|p| regex::Regex::new(&format!("^(?:{p})$")).is_ok_and(|re| re.is_match(&text)));
        if !ok {
            return Err(failed("pattern", f.patterns.join("|"), format!("value '{text}' does not match")));
        }
    }
    if !f.enumerations.is_empty() {
        let ok = f
            .enumerations
            .iter()
            .any(|e| Value::parse_lexical(prim, e).is_ok_and(|x| x.compare(v) == Some(Ordering::Equal)));
        if !ok {
            return Err(failed(
                "enumeration",
                f.enumerations.join(", "),
                format!("value '{text}' is not one of the enumeration values"),
            ));
        }
    }
    let cmp = |b: &Option<Value>, ok: fn(Ordering) -> bool, name: &str| -> Result<(), String> {
        if let Some(b) = b {
            match v.compare(b) {
                Some(o) if ok(o) => {}
                _ => return Err(failed(name, b.to_canonical_string(), format!("value '{text}' is out of range"))),
            }
        }
        Ok(())
    };
    cmp(&f.min_inclusive, |o| o != Ordering::Less, "minInclusive")?;
    cmp(&f.max_inclusive, |o| o != Ordering::Greater, "maxInclusive")?;
    cmp(&f.min_exclusive, |o| o == Ordering::Greater, "minExclusive")?;
    cmp(&f.max_exclusive, |o| o == Ordering::Less, "maxExclusive")?;
    if f.total_digits.is_some() || f.fraction_digits.is_some() {
        let digits = text.trim_start_matches('-');
        let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
        let int = int.trim_start_matches('0');
        let frac = frac.trim_end_matches('0');
        if let Some(t) = f.total_digits
            && (int.len() + frac.len()) as u32 > t
        {
            return Err(failed("totalDigits", t, format!("value '{text}' has more digits")));
        }
        if let Some(fd) = f.fraction_digits
            && frac.len() as u32 > fd
        {
            return Err(failed("fractionDigits", fd, format!("value '{text}' has more fraction digits")));
        }
    }
    Ok(())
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
    if let Err(m) = check_node(st, id) {
        out.push(err(format!("Element {name} failed facet checks {m}")));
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
                out.push(err(format!(
                    "Element {name} failed check of minOccurs and maxOccurs: it occurs {n} times, outside the \
                     bounds {}..{}",
                    child.occurs.min,
                    child.occurs.max.map(|m| m.to_string()).unwrap_or("unbounded".into())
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
