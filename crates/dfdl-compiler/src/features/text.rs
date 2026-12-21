//! Text representation properties (spec 13.2 to 13.6, 13.9, 13.11, 13.12).

use crate::lower::Lowerer;
use crate::props::PropSet;
use dfdl_core::props::{
    CalendarPatternKind, CheckPolicy, EscapeKind, GenerateEscape, Justification, RoundingMode, TextNumberRep,
    TextNumberRounding, TextPadKind, TextTrimKind, ZonedSignStyle,
};
use dfdl_core::qname::ns;
use dfdl_core::{Diagnostic, PrimType};
use dfdl_ir::literals::{EntityRules, LiteralPart, decode_text, parse_literal_list};
use dfdl_ir::text::{EscapeScheme, Padding, TextBoolean, TextCalendar, TextNumber};
use dfdl_ir::{Prop, TextRep};

pub fn lower(l: &mut Lowerer, ps: &PropSet, prim: PrimType) -> Result<TextRep, Diagnostic> {
    let class = if prim == PrimType::String {
        "String"
    } else if prim.is_numeric() {
        "Number"
    } else if prim == PrimType::Boolean {
        "Boolean"
    } else if prim.is_calendar() {
        "Calendar"
    } else {
        "String"
    };
    let pad_kind = ps.enum_or("textPadKind", TextPadKind::parse, TextPadKind::None)?;
    let trim_kind = ps.enum_or("textTrimKind", TextTrimKind::parse, TextTrimKind::None)?;
    let mut padding = Padding {
        pad: pad_kind == TextPadKind::PadChar,
        trim: trim_kind == TextTrimKind::PadChar,
        ..Default::default()
    };
    if padding.pad || padding.trim {
        let pc = ps.req(&format!("text{class}PadCharacter"))?;
        padding.pad_char = Some(pad_char(ps, &pc.value)?);
        padding.justification = Some(ps.req_enum(&format!("text{class}Justification"), Justification::parse)?);
    }
    if padding.pad {
        padding.output_min_length = ps.u64_or("textOutputMinLength", 0)?;
    }
    let truncate = prim == PrimType::String && ps.yes_no("truncateSpecifiedLengthString", false)?;
    let number = if prim.is_numeric() { Some(lower_number(ps)?) } else { None };
    let boolean = if prim == PrimType::Boolean { Some(lower_boolean(ps)?) } else { None };
    let calendar = if prim.is_calendar() { Some(lower_calendar(ps)?) } else { None };
    let escape_scheme = lower_escape_scheme(l, ps)?;
    Ok(TextRep { padding, truncate, escape_scheme, number, boolean, calendar })
}

fn pad_char(ps: &PropSet, v: &str) -> Result<char, Diagnostic> {
    let lit = dfdl_ir::literals::parse_literal(v.trim(), EntityRules::PLAIN).map_err(|m| ps.sde(m))?;
    match lit.parts.as_slice() {
        [LiteralPart::Char(c)] => Ok(*c),
        [LiteralPart::Byte(b)] => Ok(*b as char),
        _ => Err(ps.sde(format!("A pad character must be a single character, not '{v}'"))),
    }
}

fn lower_number(ps: &PropSet) -> Result<TextNumber, Diagnostic> {
    let rep = ps.req_enum("textNumberRep", TextNumberRep::parse)?;
    let pattern = ps.req("textNumberPattern")?.value.clone();
    let check = ps.enum_or("textNumberCheckPolicy", CheckPolicy::parse, CheckPolicy::Lax)?;
    let base = ps.u64_or("textStandardBase", 10)? as u32;
    if ![2, 8, 10, 16].contains(&base) {
        return Err(ps.sde(format!("textStandardBase must be 2, 8, 10 or 16, not {base}")));
    }
    let list = |name: &str, default: &str| -> Result<Vec<String>, Diagnostic> {
        let v = ps.str_or(name, default);
        v.split_whitespace().map(|s| decode_text(s).map_err(|m| ps.sde(m))).collect()
    };
    let decimal_separators = list("textStandardDecimalSeparator", ".")?;
    let grouping_separator = list("textStandardGroupingSeparator", ",")?.into_iter().next();
    let exponent_rep = decode_text(ps.str_or("textStandardExponentRep", "E")).unwrap_or_else(|_| "E".into());
    let infinity_rep = decode_text(ps.str_or("textStandardInfinityRep", "Inf")).map_err(|m| ps.sde(m))?;
    let nan_rep = decode_text(ps.str_or("textStandardNaNRep", "NaN")).map_err(|m| ps.sde(m))?;
    let zero_reps = parse_literal_list(ps.str_or("textStandardZeroRep", ""), EntityRules::DELIMITER)
        .map_err(|m| ps.sde(m))?
        .iter()
        .map(|l| l.unparse_text("\n"))
        .collect();
    let rounding = match ps.enum_or("textNumberRounding", TextNumberRounding::parse, TextNumberRounding::Pattern)? {
        TextNumberRounding::Pattern => None,
        TextNumberRounding::Explicit => {
            let mode = ps.enum_or("textNumberRoundingMode", RoundingMode::parse, RoundingMode::HalfEven)?;
            let inc = ps.str_or("textNumberRoundingIncrement", "0").trim().parse::<f64>().unwrap_or(0.0);
            Some((mode, inc))
        }
    };
    let zoned_sign_style = ps.enum_or("textZonedSignStyle", ZonedSignStyle::parse, ZonedSignStyle::AsciiStandard)?;
    Ok(TextNumber {
        rep,
        pattern,
        check,
        base,
        decimal_separators,
        grouping_separator,
        exponent_rep,
        infinity_rep,
        nan_rep,
        zero_reps,
        rounding,
        zoned_sign_style,
    })
}

fn lower_boolean(ps: &PropSet) -> Result<TextBoolean, Diagnostic> {
    let reps = |name: &str| -> Result<Vec<String>, Diagnostic> {
        let v = ps.req(name)?;
        let l = parse_literal_list(&v.value, EntityRules::DELIMITER).map_err(|m| ps.sde(m))?;
        if l.is_empty() {
            return Err(ps.sde(format!("Property {name} must not be empty")));
        }
        Ok(l.iter().map(|x| x.unparse_text("\n")).collect())
    };
    Ok(TextBoolean { true_reps: reps("textBooleanTrueRep")?, false_reps: reps("textBooleanFalseRep")? })
}

pub fn lower_calendar(ps: &PropSet) -> Result<TextCalendar, Diagnostic> {
    Ok(TextCalendar {
        pattern_kind: ps.enum_or("calendarPatternKind", CalendarPatternKind::parse, CalendarPatternKind::Implicit)?,
        pattern: ps.str_or("calendarPattern", "").to_string(),
        check: ps.enum_or("calendarCheckPolicy", CheckPolicy::parse, CheckPolicy::Strict)?,
        time_zone: ps.str_or("calendarTimeZone", "").to_string(),
    })
}

/// Resolves dfdl:escapeSchemeRef (spec 13.2.1). An empty reference means no escaping.
fn lower_escape_scheme(l: &mut Lowerer, ps: &PropSet) -> Result<Option<EscapeScheme>, Diagnostic> {
    let Some(v) = ps.get("escapeSchemeRef").cloned() else { return Ok(None) };
    if v.value.trim().is_empty() {
        return Ok(None);
    }
    let q = ps.qname(&l.set, &v)?;
    let g = l
        .set
        .escape_schemes
        .get(&q)
        .cloned()
        .ok_or_else(|| ps.sde(format!("dfdl:defineEscapeScheme {q} was not found")))?;
    let es = g
        .xml
        .first(ns::DFDL, "escapeScheme")
        .ok_or_else(|| ps.sde(format!("dfdl:defineEscapeScheme {q} has no dfdl:escapeScheme")))?;
    let get = |n: &str| -> Option<String> {
        es.attr(n)
            .map(str::to_string)
            .or_else(|| es.elements_named(ns::DFDL, "property").find(|p| p.attr("name") == Some(n)).map(|p| p.text()))
    };
    let kind = get("escapeKind")
        .and_then(|k| EscapeKind::parse(&k))
        .ok_or_else(|| ps.sde(format!("dfdl:escapeScheme {q} needs a valid escapeKind")))?;
    let opt_prop = |n: &str| -> Result<Option<Prop<String>>, Diagnostic> {
        match get(n) {
            Some(s) if !s.trim().is_empty() => {
                let pv =
                    crate::annotations::PropVal { value: s, loc: es.loc.clone(), scope: es.scope.clone(), doc: g.doc };
                Ok(Some(ps.prop(&pv, |t| decode_text(t.trim()))?))
            }
            _ => Ok(None),
        }
    };
    let escape_char = opt_prop("escapeCharacter")?;
    let escape_escape_char = opt_prop("escapeEscapeCharacter")?;
    let dec = |n: &str| get(n).map(|s| decode_text(s.trim()).unwrap_or_default()).unwrap_or_default();
    let extra: Vec<char> = get("extraEscapedCharacters")
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|s| decode_text(s).ok())
        .flat_map(|s| s.chars().collect::<Vec<_>>())
        .collect();
    let generate =
        get("generateEscapeBlock").and_then(|g| GenerateEscape::parse(&g)).unwrap_or(GenerateEscape::WhenNeeded);
    if kind == EscapeKind::EscapeCharacter && escape_char.is_none() {
        return Err(ps.sde("escapeKind 'escapeCharacter' requires dfdl:escapeCharacter"));
    }
    Ok(Some(EscapeScheme {
        kind,
        escape_char,
        escape_escape_char,
        block_start: dec("escapeBlockStart"),
        block_end: dec("escapeBlockEnd"),
        extra_escaped: extra,
        generate,
    }))
}
