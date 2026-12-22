//! dfdl:defineVariable and the predefined variables (spec 7.7).

use crate::annotations::PropVal;
use crate::lower::Lowerer;
use crate::props::PropSet;
use dfdl_core::qname::ns;
use dfdl_core::{Diagnostic, PrimType, QName, SchemaLoc};
use dfdl_ir::{Prop, VarDirection, VariableDef};

/// Lowers all variable definitions. The predefined variables come first.
pub fn lower(l: &mut Lowerer) -> Result<Vec<VariableDef>, Diagnostic> {
    let predefined = |local: &str, default: &str| VariableDef {
        name: QName::new(ns::DFDL, local),
        prim: PrimType::String,
        default: Some(Prop::Const(default.to_string())),
        external: true,
        direction: VarDirection::Both,
        loc: SchemaLoc::default(),
    };
    let mut out = vec![
        predefined("encoding", "UTF-8"),
        predefined("byteOrder", "bigEndian"),
        predefined("binaryFloatRep", "ieee"),
        predefined("outputNewLine", "%LF;"),
    ];
    for (name, g) in l.set.variables.clone() {
        let x = &g.xml;
        let ps = PropSet::combine(
            &mut l.set,
            Vec::new(),
            format!("variable {name}"),
            x.loc.clone(),
            l.opts.unqualified_path_step_policy,
        )?;
        let prim = match x.attr("type") {
            Some(t) => {
                let q = l.qname_at(g.doc, x, t)?;
                if q.ns != ns::XSD {
                    return Err(ps.sde(format!("Variable type {q} must be a built-in type")));
                }
                PrimType::from_xsd_name(&q.local)
                    .ok_or_else(|| ps.sde(format!("Unsupported variable type xs:{}", q.local)))?
            }
            None => PrimType::String,
        };
        let body = x.text();
        let default_text = match (x.attr("defaultValue"), body.trim().is_empty()) {
            (Some(_), false) => {
                return Err(ps.sde(format!(
                    "dfdl:defineVariable {name} cannot have both a defaultValue attribute and an element value"
                )));
            }
            (Some(v), true) => Some(v.to_string()),
            (None, false) => Some(body),
            (None, true) => None,
        };
        let default = match default_text {
            Some(d) => {
                let pv = PropVal { value: d, loc: x.loc.clone(), scope: x.scope.clone(), doc: g.doc };
                let p = ps.prop(&pv, |s| Ok(s.to_string()))?;
                if let Prop::Const(s) = &p {
                    dfdl_core::Value::parse_lexical(prim, s)
                        .map_err(|m| ps.sde(format!("Invalid default value of variable {name}: {m}")))?;
                }
                Some(p)
            }
            None => None,
        };
        let direction = match x.attr_ns(ns::DFDLX, "direction") {
            None => VarDirection::Both,
            Some(d) => VarDirection::parse(d.trim()).ok_or_else(|| {
                ps.sde(format!(
                    "Unknown value '{d}' of dfdlx:direction of variable {name}. It must be 'both', 'parseOnly' or \
                     'unparseOnly'"
                ))
            })?,
        };
        if let Some(i) = out.iter().position(|v| v.name == name) {
            out.remove(i);
        }
        out.push(VariableDef {
            name,
            prim,
            default,
            external: x.attr("external").map(str::trim) == Some("true"),
            direction,
            loc: x.loc.clone(),
        });
    }
    l.variable_ids = out.iter().map(|v| v.name.clone()).collect();
    l.variable_prims = out.iter().map(|v| v.prim).collect();
    Ok(out)
}
