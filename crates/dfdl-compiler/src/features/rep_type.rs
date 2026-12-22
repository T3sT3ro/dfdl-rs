//! dfdlx:repType, dfdlx:repValues and dfdlx:repValueRanges, which are Daffodil extensions.
//! The data holds a value of the representation type, and that value selects one of the
//! enumerations of the element's type.

use crate::lower::{Ctx, Lowerer};
use crate::props::PropSet;
use crate::schema_set::DocId;
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Diagnostic, PrimType, Value};
use dfdl_ir::{RepEnum, RepType};
use std::cmp::Ordering;
use std::sync::Arc;

/// Reads dfdlx:repType for an element whose simple type is `chain`, most derived first.
pub fn lower(
    l: &mut Lowerer,
    ps: &PropSet,
    chain: &[(Arc<XmlElement>, DocId)],
    prim: PrimType,
) -> Result<Option<RepType>, Diagnostic> {
    let Some(v) = ps.get("dfdlx:repType").cloned() else { return Ok(None) };
    let name = v.value.trim().to_string();
    check_lists(chain)?;
    if ps.get("outputValueCalc").is_some() {
        return Err(ps.sde("dfdl:outputValueCalc and dfdlx:repType cannot be defined on the same element"));
    }
    let q = ps.qname(&l.set, &v)?;
    if q.ns == ns::XSD {
        return Err(ps.sde(format!("dfdlx:repType {name} must be a user-defined simple type, not a primitive type")));
    }
    let g = l
        .set
        .simple_types
        .get(&q)
        .cloned()
        .ok_or_else(|| ps.sde(format!("dfdlx:repType {name} is not a global simple type")))?;
    // The enumerations of the most derived restriction that has any (XSD 4.3.5).
    let restrictions: Vec<&XmlElement> = chain.iter().filter_map(|(t, _)| t.first(ns::XSD, "restriction")).collect();
    if restrictions.is_empty() {
        return Err(ps.sde(format!(
            "dfdlx:repType {name} is used, so the type of the element must be a restriction with enumerations"
        )));
    }
    let enums: Vec<&XmlElement> = restrictions
        .iter()
        .map(|r| r.elements_named(ns::XSD, "enumeration").collect::<Vec<_>>())
        .find(|e| !e.is_empty())
        .unwrap_or_default();
    if enums.is_empty() {
        return Err(
            ps.sde(format!("dfdlx:repType {name} requires at least one enumeration in the type of the element"))
        );
    }

    let element = crate::features::simple::lower_type_element(
        l,
        &format!("_rep_{}", q.local),
        g,
        Ctx { hidden: true, prefix: false },
    )?;
    let rep_prim = l.elements[element.0 as usize].as_ref().and_then(|e| e.simple()).map(|s| s.prim);
    let rep_prim = rep_prim.ok_or_else(|| ps.sde(format!("dfdlx:repType {name} must be a simple type")))?;
    if !rep_prim.is_integer() {
        return Err(
            ps.sde(format!("dfdlx:repType {name} must be derived from xs:integer, not xs:{}", rep_prim.xsd_name()))
        );
    }

    let mut out = Vec::new();
    for c in enums {
        let sde = |m: String| Diagnostic::sde(m).with_loc(Some(c.loc.clone()));
        let text = c.attr("value").unwrap_or("");
        let value = Value::parse_lexical(prim, text).map_err(|m| sde(format!("Invalid enumeration value: {m}")))?;
        let rep = |prop: &str| -> Result<Vec<Value>, Diagnostic> {
            let raw = c.attr_ns(ns::DFDLX, prop).or(c.attr_ns(ns::DAF, prop)).unwrap_or("");
            raw.split_whitespace()
                .map(|t| {
                    Value::parse_lexical(rep_prim, t)
                        .map_err(|m| sde(format!("dfdlx:{prop} '{t}' is not a value of dfdlx:repType {name}: {m}")))
                })
                .collect()
        };
        let rep_values = rep("repValues")?;
        let bounds = rep("repValueRanges")?;
        if rep_values.is_empty() && bounds.is_empty() {
            return Err(sde(format!(
                "dfdlx:repType {name} is used, so all enumerations must define dfdlx:repValues or dfdlx:repValueRanges"
            )));
        }
        if bounds.len() % 2 != 0 {
            return Err(sde("dfdlx:repValueRanges must have an even number of values".to_string()));
        }
        let mut rep_ranges = Vec::new();
        for pair in bounds.chunks(2) {
            let (lo, hi) = (pair[0].clone(), pair[1].clone());
            if lo.compare(&hi) == Some(Ordering::Greater) {
                return Err(sde(format!(
                    "In dfdlx:repValueRanges, the low value {} must be less than or equal to the high value {}",
                    lo.to_canonical_string(),
                    hi.to_canonical_string()
                )));
            }
            rep_ranges.push((lo, hi));
        }
        out.push(RepEnum { value, rep_values, rep_ranges });
    }
    check_overlaps(ps, &out)?;
    Ok(Some(RepType { element, enums: out }))
}

/// The representation values of an enumeration must not be an empty list.
fn check_lists(chain: &[(Arc<XmlElement>, DocId)]) -> Result<(), Diagnostic> {
    let restrictions = chain.iter().filter_map(|(t, _)| t.first(ns::XSD, "restriction"));
    for c in restrictions.flat_map(|r| r.elements_named(ns::XSD, "enumeration")) {
        for prop in ["repValues", "repValueRanges"] {
            if let Some(raw) = c.attr_ns(ns::DFDLX, prop).or(c.attr_ns(ns::DAF, prop))
                && raw.trim().is_empty()
            {
                return Err(Diagnostic::sde(format!(
                    "dfdlx:{prop} '{raw}' is not a valid value: it must be a non-empty list of integers"
                ))
                .with_loc(Some(c.loc.clone())));
            }
        }
    }
    Ok(())
}

/// A representation value must select only one enumeration.
fn check_overlaps(ps: &PropSet, enums: &[RepEnum]) -> Result<(), Diagnostic> {
    // Every value and range as an interval, with a description for the message.
    let mut all: Vec<(&Value, &Value, String)> = Vec::new();
    for e in enums {
        let of = e.value.to_canonical_string();
        for v in &e.rep_values {
            all.push((v, v, format!("dfdlx:repValues {} (enumeration '{of}')", v.to_canonical_string())));
        }
        for (lo, hi) in &e.rep_ranges {
            let range = format!("{} {}", lo.to_canonical_string(), hi.to_canonical_string());
            all.push((lo, hi, format!("dfdlx:repValueRanges {range} (enumeration '{of}')")));
        }
    }
    all.sort_by(|a, b| a.0.compare(b.0).unwrap_or(Ordering::Equal));
    // The interval that reaches furthest so far.
    let mut furthest: Option<&(&Value, &Value, String)> = None;
    for cur in &all {
        if let Some(f) = furthest {
            if cur.0.compare(f.1) != Some(Ordering::Greater) {
                return Err(ps.sde(format!("Overlapping representation values: {} and {}", f.2, cur.2)));
            }
            if cur.1.compare(f.1) != Some(Ordering::Greater) {
                continue;
            }
        }
        furthest = Some(cur);
    }
    Ok(())
}
