//! dfdl:defineVariable and the predefined variables (spec 7.7).

use crate::annotations::PropVal;
use crate::lower::Lowerer;
use dfdl_core::qname::ns;
use dfdl_core::{Diagnostic, PrimType, QName, SchemaLoc};
use dfdl_expr::ast::{Expr, VarRef};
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
        let ps = l.combine(Vec::new(), format!("variable {name}"), x.loc.clone())?;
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
                if let Prop::Expr(e) = &p
                    && let Some(path) = first_path(&e.ast)
                {
                    return Err(ps.sde(format!(
                        "The default value of variable {name} must not have a path such as '{path}', because it is \
                         evaluated before the data is processed"
                    )));
                }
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
    check_references(&out)?;
    l.variable_ids = out.iter().map(|v| v.name.clone()).collect();
    l.variable_prims = out.iter().map(|v| v.prim).collect();
    Ok(out)
}

/// The first path in `e`.
fn first_path(e: &Expr) -> Option<String> {
    let mut found = None;
    e.walk(&mut |e| {
        if let (None, Expr::Path(p)) = (&found, e) {
            found = Some(p.to_string());
        }
    });
    found
}

/// The variables that the default value of `v` refers to.
fn references(v: &VariableDef) -> Vec<VarRef> {
    let mut out = Vec::new();
    if let Some(Prop::Expr(e)) = &v.default {
        e.ast.walk(&mut |e| {
            if let Expr::Variable(r) = e {
                out.push(r.clone());
            }
        });
    }
    out
}

/// A default value can only refer to variables that have a default value or are external, and
/// not to itself (spec 7.7.1).
fn check_references(all: &[VariableDef]) -> Result<(), Diagnostic> {
    for v in all {
        let sde = |m: String| Diagnostic::sde(m).with_loc(Some(v.loc.clone()));
        let (mut todo, mut seen) = (vec![v], Vec::new());
        while let Some(x) = todo.pop() {
            for r in references(x) {
                let Some(target) = all.iter().find(|t| t.name == r.name) else {
                    return Err(sde(format!("Variable {} is not defined", r.name)));
                };
                if target.name == v.name {
                    return Err(sde(format!(
                        "Variable {} is part of a circular definition: its default value refers to itself",
                        v.name
                    )));
                }
                if target.default.is_none() && !target.external {
                    return Err(sde(format!(
                        "The default value of variable {} refers to variable {}, which has no default value and is not \
                         external",
                        x.name, target.name
                    )));
                }
                if !seen.contains(&&target.name) {
                    seen.push(&target.name);
                    todo.push(target);
                }
            }
        }
    }
    Ok(())
}
