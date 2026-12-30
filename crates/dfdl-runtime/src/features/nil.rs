//! Nil representations (spec 13.16).

use crate::features::markup::literal_matches_text;
use dfdl_core::Value;
use dfdl_core::props::NilKind;
use dfdl_io::charset::Charset;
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
            // dfdl:ignoreCase applies to dfdl:nilValue too (spec 11).
            let same = |x: char, c: char| x == c || ignore_case && x.to_lowercase().eq(c.to_lowercase());
            c.is_some_and(|c| !raw.is_empty() && raw.chars().all(|x| same(x, c)))
        }
        NilKind::LogicalValue => false,
    }
}

/// True if fixed-length binary data is a literal nil representation (spec 13.16). With
/// nilKind 'literalCharacter' every byte is the nil byte; with 'literalValue' the data is
/// one of the nil values. Characters are encoded in the element's encoding, one byte each.
pub fn binary_is_nil(e: &Element, bytes: &[u8], charset: Option<Charset>) -> bool {
    let Some(n) = &e.nil else { return false };
    if bytes.is_empty() {
        return false;
    }
    let byte = |p: &LiteralPart| match p {
        LiteralPart::Byte(b) => Some(*b),
        LiteralPart::Char(c) => match charset {
            Some(cs) => {
                let mut units = Vec::new();
                cs.encode(*c, |u, w| units.push((u, w)));
                match units[..] {
                    [(u, 8)] => u8::try_from(u).ok(),
                    _ => None,
                }
            }
            None => u8::try_from(*c as u32).ok(),
        },
        _ => None,
    };
    match n.kind {
        NilKind::LiteralCharacter => {
            let nil_byte = n.literals.first().and_then(|l| l.parts.first()).and_then(byte);
            nil_byte.is_some_and(|b| bytes.iter().all(|x| *x == b))
        }
        NilKind::LiteralValue => n.literals.iter().any(|l| {
            let lit: Option<Vec<u8>> = l.parts.iter().map(byte).collect();
            lit.is_some_and(|lit| lit == bytes)
        }),
        NilKind::LogicalValue => false,
    }
}

/// True if a parsed value is one of the nil logical values (nilKind 'logicalValue').
pub fn value_is_nil(e: &Element, v: &Value) -> bool {
    let Some(n) = &e.nil else { return false };
    if n.kind != NilKind::LogicalValue {
        return false;
    }
    is_one_of(v, &n.logical_values)
}

/// True if `v` equals one of `logical_values`, which are given in their lexical form.
pub fn is_one_of(v: &Value, logical_values: &[String]) -> bool {
    let prim = v.prim_type();
    logical_values.iter().any(|lv| Value::parse_lexical(prim, lv).is_ok_and(|x| x.compare(v) == Some(Ordering::Equal)))
}

/// True if a complex element may be nil: its only nil value is `%ES;`.
pub fn complex_can_be_nil(e: &Element) -> bool {
    e.nil.as_ref().is_some_and(|n| n.kind == NilKind::LiteralValue && n.literals.iter().any(|l| l.is_es()))
}
