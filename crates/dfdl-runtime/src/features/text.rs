//! Text content: decoding, trimming, and converting text to typed values
//! (spec 13.2 to 13.6, 13.9, 13.11, 13.12).

use crate::features::markup::{TextCtx, content_char};
use crate::features::{calendar, number};
use crate::state::{PResult, PState};
use dfdl_core::infoset::NodeId;
use dfdl_core::props::Justification;
use dfdl_core::{Behavior, PrimType, Value};
use dfdl_io::{Charset, Decoded};
use dfdl_ir::TextRep;
use dfdl_ir::text::Padding;

/// Decodes all characters in `[start, end)`. `in_bytes` says that the length of the text is
/// given in bytes: then part of a character at the end is skipped (spec 11.2.1).
pub fn decode_region(
    st: &PState<'_>,
    tc: &TextCtx,
    start: u64,
    end: u64,
    in_bytes: bool,
    what: &str,
) -> PResult<String> {
    let like_daffodil = st.schema.rules.like_daffodil(Behavior::DecodingErrors);
    let mut s = String::new();
    let mut p = start;
    while p < end {
        match content_char(st, tc, p, end).map_err(|m| st.pe_for(what, m))? {
            Decoded::Char(c, n) => {
                s.push(c);
                p += n as u64;
            }
            _ if in_bytes && !like_daffodil => break,
            _ if tc.decoding_errors => {
                return Err(st.pe_for(
                    what,
                    format!("Unable to decode a complete character at bit {p} of a {}-bit text field", end - start),
                ));
            }
            _ => {
                s.push(char::REPLACEMENT_CHARACTER);
                break;
            }
        }
    }
    Ok(s)
}

/// Decodes `n` characters from `start`. Returns the text and its end position.
pub fn decode_chars(st: &PState<'_>, tc: &TextCtx, start: u64, n: u64, what: &str) -> PResult<(String, u64)> {
    let mut s = String::new();
    let mut p = start;
    for i in 0..n {
        match content_char(st, tc, p, st.limit).map_err(|m| st.pe_for(what, m))? {
            Decoded::Char(c, w) => {
                s.push(c);
                p += w as u64;
            }
            _ => {
                return Err(st.pe_for(what, format!("Insufficient data: needed {n} characters but found only {i}")));
            }
        }
    }
    Ok((s, p))
}

/// Removes pad characters according to the justification (spec 13.2, textTrimKind).
pub fn trim<'s>(s: &'s str, p: &Padding) -> &'s str {
    if !p.trim {
        return s;
    }
    let Some(c) = p.pad_char else { return s };
    match p.justification.unwrap_or(Justification::Left) {
        Justification::Left => s.trim_end_matches(c),
        Justification::Right => s.trim_start_matches(c),
        Justification::Center => s.trim_matches(c),
    }
}

/// Converts the text of a simple element to its typed value.
pub fn convert(
    st: &PState<'_>,
    prim: PrimType,
    rep: &TextRep,
    charset: Charset,
    text: &str,
    node: NodeId,
    what: &str,
) -> PResult<Value> {
    let fail = |m: String| st.pe_for(what, m);
    match prim {
        PrimType::String => Ok(Value::String(text.to_string())),
        PrimType::AnyUri => Ok(Value::AnyUri(text.to_string())),
        PrimType::HexBinary => Value::parse_lexical(PrimType::HexBinary, text).map_err(fail),
        PrimType::Boolean => {
            let b = rep.boolean.as_ref().expect("text booleans have reps");
            let cur = Some(crate::expr_ctx::NodeRef::Real(node));
            let reps = |p, name| {
                crate::expr_ctx::prop(st, p, cur, what, |v| dfdl_ir::text::boolean_reps(name, &v.to_canonical_string()))
            };
            let matches = |reps: Vec<String>| {
                reps.iter().any(|r| if b.ignore_case { r.to_lowercase() == text.to_lowercase() } else { r == text })
            };
            let (true_reps, false_reps) =
                (reps(&b.true_reps, "textBooleanTrueRep")?, reps(&b.false_reps, "textBooleanFalseRep")?);
            if b.same_length {
                dfdl_ir::text::check_boolean_lengths(&true_reps, &false_reps).map_err(|m| st.sde(what, m))?;
            }
            if matches(true_reps) {
                Ok(Value::Boolean(true))
            } else if matches(false_reps) {
                Ok(Value::Boolean(false))
            } else {
                Err(fail(format!("Unable to parse xs:boolean from text '{text}'")))
            }
        }
        p if p.is_numeric() => {
            let n = rep.number.as_ref().expect("text numbers have number properties");
            let sym = number::symbols(st, n, charset, node, what)?;
            number::parse(text, p, n, &sym).map_err(fail)
        }
        p if p.is_calendar() => {
            let c = rep.calendar.as_ref().expect("text calendars have calendar properties");
            let language = calendar::language(st, c, Some(crate::expr_ctx::NodeRef::Real(node)), what)?;
            let v = calendar::parse(text, p, c, &language).map_err(fail)?;
            calendar::check_year(st, &v, what)?;
            Ok(v)
        }
        other => Err(fail(format!("Text representation of {other} is not supported"))),
    }
}

/// The text of a simple value (unparsing), the inverse of [`convert`].
pub fn format(
    st: &PState<'_>,
    prim: PrimType,
    rep: &TextRep,
    charset: Charset,
    v: &Value,
    node: NodeId,
    what: &str,
) -> PResult<String> {
    let fail = |m: String| st.ue_for(what, m);
    match (prim, v) {
        (_, Value::String(s) | Value::AnyUri(s)) => Ok(s.clone()),
        (PrimType::Boolean, Value::Boolean(x)) => {
            let b = rep.boolean.as_ref().expect("text booleans have reps");
            let cur = Some(crate::expr_ctx::NodeRef::Real(node));
            let (p, name) =
                if *x { (&b.true_reps, "textBooleanTrueRep") } else { (&b.false_reps, "textBooleanFalseRep") };
            let reps = crate::expr_ctx::prop(st, p, cur, what, |v| {
                dfdl_ir::text::boolean_reps(name, &v.to_canonical_string())
            })?;
            reps.into_iter().next().ok_or_else(|| fail(format!("{name} has no value")))
        }
        (p, v) if p.is_numeric() => {
            let n = rep.number.as_ref().expect("text numbers have number properties");
            let sym = number::symbols(st, n, charset, node, what)?;
            number::format(v, p, n, &sym).map_err(fail)
        }
        (p, v) if p.is_calendar() => {
            let c = rep.calendar.as_ref().expect("text calendars have calendar properties");
            let language = calendar::language(st, c, Some(crate::expr_ctx::NodeRef::Real(node)), what)?;
            calendar::format(v, p, c, &language).map_err(fail)
        }
        (_, v) => Ok(v.to_canonical_string()),
    }
}

/// Pads text to `width` characters with the pad character (unparsing, spec 13.2).
pub fn pad(s: &str, p: &Padding, width: u64) -> String {
    let Some(c) = p.pad_char else { return s.to_string() };
    let (left, right) = pad_split(s.chars().count() as u64, p, width);
    let rep = |k: u64| std::iter::repeat_n(c, k as usize).collect::<String>();
    format!("{}{s}{}", rep(left), rep(right))
}

/// The number of pad characters that [`pad`] puts before and after a text of `n`
/// characters.
pub fn pad_split(n: u64, p: &Padding, width: u64) -> (u64, u64) {
    if p.pad_char.is_none() || n >= width {
        return (0, 0);
    }
    let fill = width - n;
    match p.justification.unwrap_or(Justification::Left) {
        Justification::Left => (0, fill),
        Justification::Right => (fill, 0),
        // An odd pad character goes on the left, as in Daffodil.
        Justification::Center => (fill - fill / 2, fill / 2),
    }
}
