//! Nillable elements (spec 13.16).

use crate::lower::Lowerer;
use crate::props::PropSet;
use dfdl_core::Diagnostic;
use dfdl_core::props::{DelimiterPolicy, NilKind};
use dfdl_ir::NilSpec;
use dfdl_ir::literals::{EntityRules, parse_literal, parse_literal_list};

pub fn lower(_l: &mut Lowerer, ps: &PropSet, simple: Option<&dfdl_ir::SimpleType>) -> Result<NilSpec, Diagnostic> {
    let kind = ps.req_enum("nilKind", NilKind::parse)?;
    let v = ps.req("nilValue")?;
    if dfdl_expr::is_expression(&v.value) {
        return Err(ps.sde("Expressions are not supported for dfdl:nilValue"));
    }
    let mut literals = Vec::new();
    let mut logical_values = Vec::new();
    match kind {
        NilKind::LiteralValue => {
            literals = parse_literal_list(&v.value, EntityRules::DELIMITER).map_err(|m| ps.sde(m))?;
            if simple.is_none() && !(literals.len() == 1 && literals[0].is_es()) {
                return Err(ps.sde("A nillable complex element must have dfdl:nilValue '%ES;'"));
            }
        }
        NilKind::LiteralCharacter => {
            let l = parse_literal(v.value.trim(), EntityRules::PLAIN).map_err(|m| ps.sde(m))?;
            if l.parts.len() != 1 {
                return Err(ps.sde("dfdl:nilValue for nilKind 'literalCharacter' must be a single character"));
            }
            literals.push(l);
        }
        NilKind::LogicalValue => {
            logical_values = v.value.split_whitespace().map(str::to_string).collect();
            if let Some(s) = simple {
                for lv in &logical_values {
                    dfdl_core::Value::parse_lexical(s.prim, lv)
                        .map_err(|m| ps.sde(format!("Invalid dfdl:nilValue: {m}")))?;
                }
            }
        }
    }
    if literals.is_empty() && logical_values.is_empty() {
        return Err(ps.sde("dfdl:nilValue must not be empty"));
    }
    let delimiter_policy = ps.enum_or("nilValueDelimiterPolicy", DelimiterPolicy::parse, DelimiterPolicy::Both)?;
    let use_nil_for_default = ps.yes_no("useNilForDefault", false)?;
    Ok(NilSpec { kind, literals, logical_values, delimiter_policy, use_nil_for_default })
}

pub fn check_complex_nillable(ps: &PropSet) -> Result<(), Diagnostic> {
    if ps.get("nilKind").is_some_and(|k| k.value.trim() != "literalValue") {
        return Err(ps.sde("A nillable complex element must have nilKind 'literalValue'"));
    }
    Ok(())
}
