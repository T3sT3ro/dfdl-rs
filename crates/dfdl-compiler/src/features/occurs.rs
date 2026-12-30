//! minOccurs, maxOccurs and dfdl:occursCountKind (spec 16).

use crate::features;
use crate::lower::Lowerer;
use crate::props::{PropSet, parse_u64};
use dfdl_core::props::OccursCountKind;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Diagnostic, PrimType, Value};
use dfdl_ir::{Occurs, Prop};

pub fn lower(_l: &mut Lowerer, ps: &PropSet, src: &XmlElement, global: bool) -> Result<Occurs, Diagnostic> {
    if global && src.attr("ref").is_none() && (src.attr("minOccurs").is_some() || src.attr("maxOccurs").is_some()) {
        return Err(ps.sde("minOccurs and maxOccurs are not allowed on a global element declaration"));
    }
    let min = match src.attr("minOccurs") {
        Some(v) => v.trim().parse::<u64>().map_err(|_| ps.sde(format!("Invalid minOccurs '{v}'")))?,
        None => 1,
    };
    let max = match src.attr("maxOccurs").map(str::trim) {
        Some("unbounded") => None,
        Some(v) => Some(v.parse::<u64>().map_err(|_| ps.sde(format!("Invalid maxOccurs '{v}'")))?),
        None => Some(1),
    };
    if max.is_some_and(|m| m < min) {
        return Err(ps.sde("maxOccurs must not be less than minOccurs"));
    }
    if min == 1 && max == Some(1) {
        return Ok(Occurs::ONE);
    }
    let kind = ps.req_enum("occursCountKind", OccursCountKind::parse)?;
    let mut count = None;
    let mut stop_values = Vec::new();
    match kind {
        OccursCountKind::Fixed if Some(min) != max => {
            return Err(ps.sde("occursCountKind 'fixed' requires minOccurs equal to maxOccurs"));
        }
        OccursCountKind::Expression => {
            let v = ps.req("occursCount")?;
            let c = ps.prop(v, parse_u64)?;
            if let Prop::Expr(e) = &c {
                // The occurrences are not parsed yet, so the count cannot come from them.
                features::paths::check_no_forward_paths(&e.ast).map_err(|m| ps.sde(m))?;
            }
            count = Some(c);
        }
        OccursCountKind::StopValue => {
            stop_values = ps.req("occursStopValue")?.value.split_whitespace().map(str::to_string).collect();
        }
        _ => {}
    }
    Ok(Occurs { min, max, kind, count, stop_values })
}

/// Checks that dfdl:occursStopValue has values of the element's type (spec 16.1). `prim` is
/// `None` for a complex element.
pub fn check_stop_values(ps: &PropSet, occurs: &Occurs, prim: Option<PrimType>) -> Result<(), Diagnostic> {
    if occurs.kind != OccursCountKind::StopValue {
        return Ok(());
    }
    let prim = prim.ok_or_else(|| ps.sde("occursCountKind 'stopValue' is not allowed on a complex element"))?;
    if occurs.stop_values.is_empty() {
        return Err(ps.sde("dfdl:occursStopValue must not be empty"));
    }
    for v in &occurs.stop_values {
        Value::parse_lexical(prim, v).map_err(|m| ps.sde(format!("Invalid dfdl:occursStopValue: {m}")))?;
    }
    Ok(())
}
