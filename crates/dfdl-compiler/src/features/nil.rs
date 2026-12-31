//! Nillable elements (spec 13.16).

use crate::props::PropSet;
use dfdl_core::props::{DelimiterPolicy, NilKind, Representation};
use dfdl_core::{Check, Diagnostic};
use dfdl_ir::literals::{EntityRules, parse_literal, parse_literal_list};
use dfdl_ir::{Length, Markup, NilSpec, Prop};

pub fn lower(ps: &PropSet, simple: Option<&dfdl_ir::SimpleType>, markup: &Markup) -> Result<NilSpec, Diagnostic> {
    let kind = ps.req_enum("nilKind", NilKind::parse)?;
    let v = ps.req("nilValue")?;
    if dfdl_expr::is_expression(&v.value) {
        return Err(ps.sde("Expressions are not supported for dfdl:nilValue"));
    }
    let mut literals = Vec::new();
    let mut logical_values = Vec::new();
    let disallowed =
        |m: String| ps.sde(format!("dfdl:nilValue '{}' contains a disallowed entity: {m}", v.value.trim()));
    match kind {
        NilKind::LiteralValue => {
            // With binary representation, %ES; is the only character class (spec 13.16).
            let binary = simple.is_some_and(|s| s.representation == Representation::Binary);
            let rules = if binary {
                EntityRules { allow_char_classes: false, ..EntityRules::DELIMITER }
            } else {
                EntityRules::DELIMITER
            };
            literals = parse_literal_list(&v.value, rules).map_err(disallowed)?;
            if simple.is_none() && !(literals.len() == 1 && literals[0].is_es()) {
                return Err(ps.sde("A nillable complex element must have dfdl:nilValue '%ES;'"));
            }
        }
        NilKind::LiteralCharacter => {
            let l = parse_literal(v.value.trim(), EntityRules::PLAIN).map_err(disallowed)?;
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
    let has_markup = markup.initiator.is_some() || markup.terminator.is_some();
    let delimiter_policy = if has_markup && kind != NilKind::LogicalValue {
        ps.needed_enum("nilValueDelimiterPolicy", DelimiterPolicy::parse, "both")?
    } else {
        ps.enum_or("nilValueDelimiterPolicy", DelimiterPolicy::parse, DelimiterPolicy::Both)?
    };
    // Only simple elements can have a default.
    let use_nil_for_default = if simple.is_some() {
        ps.needed_yes_no("useNilForDefault", false)?
    } else {
        ps.yes_no("useNilForDefault", false)?
    };
    Ok(NilSpec { kind, literals, logical_values, delimiter_policy, use_nil_for_default })
}

pub fn check_complex(ps: &PropSet) -> Result<(), Diagnostic> {
    // The length of the nil representation is 0, which lengthKind 'implicit' cannot give.
    if ps.get("lengthKind").is_some_and(|k| k.value.trim() == "implicit") {
        let m = "A nillable complex element must not have dfdl:lengthKind 'implicit'";
        ps.report(Check::NillableImplicitLength, ps.sde(m))?;
    }
    if ps.get("nilKind").is_some_and(|k| k.value.trim() != "literalValue") {
        return Err(ps.sde("A nillable complex element must have nilKind 'literalValue'"));
    }
    Ok(())
}

/// nilKind 'literalCharacter' fills the element with a character, so the length must be
/// fixed (spec 13.16).
pub fn check_fixed_length(ps: &PropSet, nil: &NilSpec, length: &Length) -> Result<(), Diagnostic> {
    if nil.kind == NilKind::LiteralCharacter && !matches!(length, Length::Explicit { length: Prop::Const(_), .. }) {
        return Err(ps.sde("dfdl:nilKind 'literalCharacter' can only be used for an element with a fixed length"));
    }
    Ok(())
}
