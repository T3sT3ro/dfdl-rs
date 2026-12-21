//! Nil representations (spec 13.16).

use crate::features::markup::literal_matches_text;
use dfdl_core::Value;
use dfdl_core::props::NilKind;
use dfdl_ir::Element;
use dfdl_ir::literals::LiteralPart;
use std::cmp::Ordering;

/// True if the text of a simple element is one of its nil representations
/// (nilKind 'literalValue' or 'literalCharacter').
pub fn text_is_nil(e: &Element, raw: &str, trimmed: &str, ignore_case: bool) -> bool {
    let Some(n) = &e.nil else { return false };
    match n.kind {
        NilKind::LiteralValue => n
            .literals
            .iter()
            .any(|l| literal_matches_text(l, trimmed, ignore_case) || literal_matches_text(l, raw, ignore_case)),
        NilKind::LiteralCharacter => {
            let c = n.literals.first().and_then(|l| match l.parts.first() {
                Some(LiteralPart::Char(c)) => Some(*c),
                Some(LiteralPart::Byte(b)) => Some(*b as char),
                _ => None,
            });
            c.is_some_and(|c| !raw.is_empty() && raw.chars().all(|x| x == c))
        }
        NilKind::LogicalValue => false,
    }
}

/// True if a parsed value is one of the nil logical values (nilKind 'logicalValue').
pub fn value_is_nil(e: &Element, v: &Value) -> bool {
    let Some(n) = &e.nil else { return false };
    if n.kind != NilKind::LogicalValue {
        return false;
    }
    let prim = v.prim_type();
    n.logical_values
        .iter()
        .any(|lv| Value::parse_lexical(prim, lv).is_ok_and(|x| x.compare(v) == Some(Ordering::Equal)))
}

/// True if a complex element may be nil: its only nil value is `%ES;`.
pub fn complex_can_be_nil(e: &Element) -> bool {
    e.nil.as_ref().is_some_and(|n| n.kind == NilKind::LiteralValue && n.literals.iter().any(|l| l.is_es()))
}
