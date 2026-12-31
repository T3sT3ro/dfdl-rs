//! dfdl:assert, dfdl:discriminator, dfdl:setVariable and dfdl:newVariableInstance (spec 7.5 to 7.7).

use crate::annotations::{self, PropVal};
use crate::lower::Lowerer;
use crate::props::PropSet;
use crate::schema_set::DocId;
use dfdl_core::props::{FailureType, TestKind};
use dfdl_core::xml::XmlElement;
use dfdl_core::{Check, Diagnostic};
use dfdl_ir::regex::DfdlRegex;
use dfdl_ir::statements::{Assertion, NewVariableInstance, SetVariable, Test};
use dfdl_ir::{Statements, VariableId};
use std::sync::Arc;

/// The kind of component that statement annotations are on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// A sequence, a choice or a group reference.
    Group,
    SimpleElement,
    ComplexElement,
}

/// The value of a statement, from an attribute or from the body of the annotation, which
/// cannot both be present (spec 7.7).
fn attr_or_body(ps: &PropSet, a: &XmlElement, attr: &str) -> Result<Option<String>, Diagnostic> {
    let body = a.text();
    match (a.attr(attr), body.trim().is_empty()) {
        (Some(_), false) => Err(ps
            .sde(format!("dfdl:{} cannot have both a {attr} attribute and an element value", a.name.local))
            .with_loc(Some(a.loc.clone()))),
        (Some(v), true) => Ok(Some(v.to_string())),
        (None, false) => Ok(Some(body)),
        (None, true) => Ok(None),
    }
}

pub fn lower(
    l: &mut Lowerer,
    ps: &PropSet,
    sources: &[(Arc<XmlElement>, DocId)],
    owner: Owner,
) -> Result<Statements, Diagnostic> {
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
                    // The test is either an attribute or the body, not both, and either an
                    // expression or a pattern, not both (spec 7.3.1).
                    let name = &a.name.local;
                    let err = |m: String| ps.sde(m).with_loc(Some(a.loc.clone()));
                    let body = a.text();
                    let body = (!body.trim().is_empty()).then_some(body);
                    if a.attr("test").is_some() && a.attr("testPattern").is_some() {
                        return Err(err(format!("dfdl:{name} cannot have both a test expression and a test pattern")));
                    }
                    let (attr, other) = match kind {
                        TestKind::Expression => ("test", "testPattern"),
                        TestKind::Pattern => ("testPattern", "test"),
                    };
                    if let Some(v) = a.attr(other) {
                        return Err(err(format!(
                            "dfdl:{name} with testKind '{kind}' cannot have the {other} attribute '{v}'"
                        )));
                    }
                    if a.attr(attr).is_some() && body.is_some() {
                        return Err(err(format!(
                            "dfdl:{name} has both the {attr} attribute and a body; give the test in only one of them"
                        )));
                    }
                    let given = a.attr(attr).map(str::to_string).or(body);
                    let test = match kind {
                        TestKind::Expression => {
                            let text = given.map(|t| t.trim().to_string()).unwrap_or_default();
                            if text.is_empty() {
                                return Err(err(format!("dfdl:{name} needs a test expression")));
                            }
                            Test::Expr(ps.expr(&pv(text))?)
                        }
                        TestKind::Pattern => {
                            let p = given.unwrap_or_default();
                            if p.is_empty() {
                                return Err(err(
                                    "The attribute testPattern must not be empty for testKind='pattern'".into()
                                ));
                            }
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
                    if owner == Owner::ComplexElement {
                        return Err(ps
                            .sde("dfdl:setVariable cannot be used on an element of complex type")
                            .with_loc(Some(a.loc.clone())));
                    }
                    let var = variable(l, ps, a, *doc)?;
                    // Spec 7.7: the dfdl:setVariable statements of one annotation point must
                    // be for distinct variables.
                    if st.set_variables.iter().any(|s| s.var == var) {
                        let name = a.attr("ref").unwrap_or_default().trim();
                        return Err(ps
                            .sde(format!(
                                "Variables set with dfdl:setVariable at the same location must be distinct, but \
                                 {name} is set more than once"
                            ))
                            .with_loc(Some(a.loc.clone())));
                    }
                    let value = attr_or_body(ps, a, "value")?
                        .ok_or_else(|| ps.sde("dfdl:setVariable needs a value").with_loc(Some(a.loc.clone())))?;
                    let value = ps.prop(&pv(value), |s| Ok(s.to_string()))?;
                    st.set_variables.push(SetVariable { var, value, loc: a.loc.clone() });
                }
                "newVariableInstance" => {
                    if owner != Owner::Group {
                        return Err(ps
                            .sde("dfdl:newVariableInstance can be used only on a group reference, a sequence or a choice")
                            .with_loc(Some(a.loc.clone())));
                    }
                    let var = variable(l, ps, a, *doc)?;
                    if st.new_variables.iter().any(|v| v.var == var) {
                        let name = &l.variable_ids[var.0 as usize];
                        return Err(ps
                            .sde(format!(
                                "The dfdl:newVariableInstances must all be distinct within the same scope, but variable {name} has two"
                            ))
                            .with_loc(Some(a.loc.clone())));
                    }
                    let default = match attr_or_body(ps, a, "defaultValue")? {
                        Some(d) => Some(ps.prop(&pv(d), |s| Ok(s.to_string()))?),
                        None => None,
                    };
                    st.new_variables.push(NewVariableInstance { var, default, loc: a.loc.clone() });
                }
                _ => {}
            }
        }
    }
    // One discriminator or any number of asserts, but not both (spec 7.6).
    if st.discriminators.len() > 1 {
        return Err(ps.sde("Only one dfdl:discriminator is allowed on a component"));
    }
    if !st.discriminators.is_empty() && !st.asserts.is_empty() {
        return Err(ps.sde("A component cannot have both a dfdl:discriminator and a dfdl:assert"));
    }
    if st.asserts.iter().chain(&st.discriminators).any(|a| matches!(a.test, Test::Pattern(_))) {
        check_pattern_test(ps)?;
    }
    Ok(st)
}

/// A test pattern applies to the data where the component starts, so the component needs an
/// encoding, and nothing can come before its content (spec 7.5, 7.6).
fn check_pattern_test(ps: &PropSet) -> Result<(), Diagnostic> {
    ps.req("encoding")?;
    for (name, allowed) in [("leadingSkip", &["0"][..]), ("alignment", &["1", "implicit"])] {
        let value = ps.get(name).map(|v| v.value.trim()).filter(|v| !allowed.contains(v));
        if let Some(v) = value {
            let m = format!(
                "A component with a test pattern must have dfdl:{name} '{}', not '{v}', because the pattern applies to \
                 the data before the {}",
                allowed[0],
                if name == "alignment" { "alignment" } else { "skipped data" }
            );
            ps.report(Check::PatternTestPosition, ps.sde(m))?;
        }
    }
    Ok(())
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
