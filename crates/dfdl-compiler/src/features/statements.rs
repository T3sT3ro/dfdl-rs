//! dfdl:assert, dfdl:discriminator, dfdl:setVariable and dfdl:newVariableInstance (spec 7.5 to 7.7).

use crate::annotations::{self, PropVal};
use crate::lower::Lowerer;
use crate::props::PropSet;
use crate::schema_set::DocId;
use dfdl_core::Diagnostic;
use dfdl_core::props::{FailureType, TestKind};
use dfdl_core::xml::XmlElement;
use dfdl_ir::regex::DfdlRegex;
use dfdl_ir::statements::{Assertion, NewVariableInstance, SetVariable, Test};
use dfdl_ir::{Prop, Statements, VariableId};
use std::sync::Arc;

pub fn lower(l: &mut Lowerer, ps: &PropSet, sources: &[(Arc<XmlElement>, DocId)]) -> Result<Statements, Diagnostic> {
    let mut st = Statements::default();
    for (src, doc) in sources {
        for a in annotations::dfdl_annotation_elements(src) {
            let pv = |value: String| PropVal { value, loc: a.loc.clone(), scope: a.scope.clone(), doc: *doc };
            match a.name.local.as_str() {
                "assert" | "discriminator" => {
                    let is_disc = a.name.local == "discriminator";
                    let kind = match a.attr("testKind") {
                        Some(k) => TestKind::parse(k).ok_or_else(|| ps.sde(format!("Invalid testKind '{k}'")))?,
                        None => TestKind::Expression,
                    };
                    let test = match kind {
                        TestKind::Expression => {
                            let text =
                                a.attr("test").map(str::to_string).unwrap_or_else(|| a.text().trim().to_string());
                            if text.is_empty() {
                                return Err(ps
                                    .sde(format!("dfdl:{} needs a test expression", a.name.local))
                                    .with_loc(Some(a.loc.clone())));
                            }
                            Test::Expr(ps.expr(&pv(text))?)
                        }
                        TestKind::Pattern => {
                            let p = a.attr("testPattern").map(str::to_string).unwrap_or_else(|| a.text());
                            let re = DfdlRegex::new(&p).map_err(|e| ps.sde(format!("Invalid testPattern: {e}")))?;
                            Test::Pattern(re)
                        }
                    };
                    let message = match a.attr("message") {
                        Some(m) => Some(ps.prop(&pv(m.to_string()), |s| Ok(s.to_string()))?),
                        None => None,
                    };
                    let failure = match a.attr("failureType") {
                        Some(f) if !is_disc => {
                            FailureType::parse(f).ok_or_else(|| ps.sde(format!("Invalid failureType '{f}'")))?
                        }
                        _ => FailureType::ProcessingError,
                    };
                    let asn = Assertion { test, message, failure, loc: a.loc.clone() };
                    if is_disc {
                        st.discriminators.push(asn);
                    } else {
                        st.asserts.push(asn);
                    }
                }
                "setVariable" => {
                    let var = variable(l, ps, a, *doc)?;
                    let value = a.attr("value").map(str::to_string).unwrap_or_else(|| a.text());
                    let value = ps.prop(&pv(value), |s| Ok(s.to_string()))?;
                    st.set_variables.push(SetVariable { var, value, loc: a.loc.clone() });
                }
                "newVariableInstance" => {
                    let var = variable(l, ps, a, *doc)?;
                    let text = a.text();
                    let default = match a.attr("defaultValue").map(str::to_string).or(if text.trim().is_empty() {
                        None
                    } else {
                        Some(text)
                    }) {
                        Some(d) => Some(ps.prop(&pv(d), |s| Ok(s.to_string()))?),
                        None => None,
                    };
                    st.new_variables.push(NewVariableInstance { var, default, loc: a.loc.clone() });
                }
                _ => {}
            }
        }
    }
    if st.discriminators.len() > 1 {
        return Err(ps.sde("Only one dfdl:discriminator is allowed on a component"));
    }
    Ok(st)
}

fn variable(l: &Lowerer, ps: &PropSet, a: &XmlElement, doc: DocId) -> Result<VariableId, Diagnostic> {
    let r = a.attr("ref").ok_or_else(|| ps.sde(format!("dfdl:{} needs a ref", a.name.local)))?;
    let q = l.set.resolve_qname(doc, &a.scope, r).map_err(|m| ps.sde(m))?;
    l.variable_ids
        .iter()
        .position(|n| n == &q)
        .map(|i| VariableId(i as u32))
        .ok_or_else(|| ps.sde(format!("Variable {q} is not defined")).with_loc(Some(a.loc.clone())))
}

#[allow(dead_code)]
fn unused(_: Prop<String>) {}
