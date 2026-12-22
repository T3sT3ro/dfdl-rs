//! Text representation properties (spec 13.2 to 13.6, 13.9, 13.11, 13.12).

use crate::lower::Lowerer;
use crate::props::PropSet;
use dfdl_core::props::{
    BinaryCalendarRep, CalendarPatternKind, CheckPolicy, EscapeKind, GenerateEscape, Justification, RoundingMode,
    TextNumberRep, TextNumberRounding, TextPadKind, TextTrimKind, Weekday, ZonedSignStyle,
};
use dfdl_core::qname::ns;
use dfdl_core::{Diagnostic, PrimType};
use dfdl_ir::literals::{EntityRules, LiteralPart, decode_text_with, is_dfdl_whitespace};
use dfdl_ir::text::{self, EscapeScheme, Padding, TextBoolean, TextCalendar, TextNumber};
use dfdl_ir::{Prop, TextRep};
use dfdl_ir::{calendar_pattern, number_pattern};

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
        let name = format!("text{class}PadCharacter");
        let pc = ps.req(&name)?;
        padding.pad_char = Some(pad_char(ps, &name, &pc.value)?);
        padding.justification = Some(ps.req_enum(&format!("text{class}Justification"), Justification::parse)?);
    }
    if padding.pad {
        padding.output_min_length = ps.u64_or("textOutputMinLength", 0)?;
    }
    let truncate = prim == PrimType::String && ps.yes_no("truncateSpecifiedLengthString", false)?;
    let number = if prim.is_numeric() { Some(lower_number(ps, prim)?) } else { None };
    let boolean = if prim == PrimType::Boolean {
        let fixed = matches!(ps.get("lengthKind").map(|v| v.value.trim()), Some("explicit" | "implicit"));
        Some(lower_boolean(ps, fixed && (pad_kind == TextPadKind::None || trim_kind == TextTrimKind::None))?)
    } else {
        None
    };
    let calendar = if prim.is_calendar() { Some(lower_calendar(ps, prim, None)?) } else { None };
    let escape_scheme = lower_escape_scheme(l, ps)?;
    Ok(TextRep { padding, truncate, escape_scheme, number, boolean, calendar })
}

/// A pad character: one character or one byte entity.
/// The error for a string literal that holds only whitespace, which DFDL does not allow:
/// whitespace characters are written with entities such as %SP;.
pub fn whitespace_literal(ps: &PropSet, name: &str) -> Diagnostic {
    ps.sde(format!(
        "dfdl:{name} contains only whitespace, which is not a valid DFDL string literal. \
         Use DFDL entities such as %SP; for whitespace characters"
    ))
}

fn pad_char(ps: &PropSet, name: &str, v: &str) -> Result<char, Diagnostic> {
    if !v.is_empty() && v.trim().is_empty() {
        return Err(whitespace_literal(ps, name));
    }
    let lit = dfdl_ir::literals::parse_literal(v.trim(), EntityRules::DELIMITER)
        .map_err(|m| ps.sde(format!("Invalid dfdl:{name}: {m}")))?;
    let classes = lit.class_names();
    if !classes.is_empty() {
        return Err(ps.sde(format!("{name} contains disallowed character class(es): {}", classes.join(", "))));
    }
    match lit.parts.as_slice() {
        [LiteralPart::Char(c)] => Ok(*c),
        [LiteralPart::Byte(b)] => Ok(*b as char),
        _ => Err(ps.sde(format!("A pad character must be a string of exactly 1 character, not '{v}'"))),
    }
}

/// A zoned number uses a subset of the pattern language (spec 13.6.1.2).
fn check_zoned_pattern(ps: &PropSet, pattern: &str, prim: PrimType, check: CheckPolicy) -> Result<(), Diagnostic> {
    // Spec 13.6: zoned is not supported for float and double numbers.
    if matches!(prim, PrimType::Float | PrimType::Double) {
        return Err(ps.sde(format!(
            "dfdl:textNumberRep 'zoned' cannot be used with xs:{}. Use 'standard' instead",
            prim.xsd_name()
        )));
    }
    if pattern.contains(';') {
        return Err(ps.sde(format!(
            "dfdl:textNumberPattern '{pattern}' has a negative pattern, which is not allowed with \
             dfdl:textNumberRep 'zoned'"
        )));
    }
    if let Some(c) = pattern.chars().find(|c| !matches!(c, '+' | 'V' | 'P' | '#' | '0'..='9')) {
        return Err(ps.sde(format!(
            "The '{c}' symbol may not be used in dfdl:textNumberPattern '{pattern}' with dfdl:textNumberRep 'zoned'"
        )));
    }
    let (starts, ends) = (pattern.starts_with('+'), pattern.len() > 1 && pattern.ends_with('+'));
    if starts && ends {
        return Err(ps.sde("The textNumberPattern may either begin or end with a '+', not both"));
    }
    let required = if !prim.is_unsigned() {
        Some("for signed numbers")
    } else if check == CheckPolicy::Lax {
        Some("for unsigned numbers when dfdl:textNumberCheckPolicy is 'lax'")
    } else {
        None
    };
    if let Some(when) = required
        && !starts
        && !ends
    {
        return Err(ps.sde(format!(
            "With dfdl:textNumberRep 'zoned', the textNumberPattern must have '+' at the beginning or the end {when}"
        )));
    }
    Ok(())
}

fn lower_number(ps: &PropSet, prim: PrimType) -> Result<TextNumber, Diagnostic> {
    let rep = ps.req_enum("textNumberRep", TextNumberRep::parse)?;
    let pattern_text = ps.req("textNumberPattern")?.value.clone();
    let pattern =
        number_pattern::parse(&pattern_text).map_err(|m| ps.sde(format!("Invalid textNumberPattern: {m}")))?;
    let check = ps.enum_or("textNumberCheckPolicy", CheckPolicy::parse, CheckPolicy::Lax)?;
    // Spec 13.6.1.1: 'V' and 'P' are only used with decimal, float and double types.
    let scaled = pattern.virtual_decimals > 0 || pattern.leading_p > 0 || pattern.trailing_p > 0;
    if scaled && !matches!(prim, PrimType::Decimal | PrimType::Float | PrimType::Double) {
        return Err(ps.sde(format!(
            "dfdl:textNumberPattern '{}' has 'V' or 'P', which can only be used with xs:decimal, xs:float and \
             xs:double, not with {prim}",
            pattern_text.trim()
        )));
    }
    if rep == TextNumberRep::Zoned {
        check_zoned_pattern(ps, &pattern_text, prim, check)?;
    }
    let base = ps.u64_or("textStandardBase", 10)? as u32;
    if ![2, 8, 10, 16].contains(&base) {
        return Err(ps.sde(format!("textStandardBase must be 2, 8, 10 or 16, not {base}")));
    }
    if rep == TextNumberRep::Standard && base != 10 && !prim.is_integer() {
        return Err(ps.sde(format!("dfdl:textStandardBase=\"{base}\" is only allowed for integer types, not {prim}")));
    }
    let standard = rep == TextNumberRep::Standard && base == 10;
    let separator =
        |name: &str| -> Result<Prop<char>, Diagnostic> { ps.prop(ps.req(name)?, |v| text::separator_char(name, v)) };
    let decimal_separator = if standard && (!prim.is_integer() || pattern.has_decimal_point) {
        Some(separator("textStandardDecimalSeparator")?)
    } else {
        None
    };
    let grouping_separator =
        if standard && pattern.grouping > 0 { Some(separator("textStandardGroupingSeparator")?) } else { None };
    let exponent_rep = if standard && (matches!(prim, PrimType::Float | PrimType::Double) || pattern.has_exponent) {
        let v = ps.req("textStandardExponentRep")?;
        Some(ps.prop(v, |v| text::plain_text("textStandardExponentRep", v, true))?)
    } else {
        None
    };
    let rep_text = |name: &str, default: &str| text::plain_text(name, ps.str_or(name, default), false);
    let infinity_rep = rep_text("textStandardInfinityRep", "Inf").map_err(|m| ps.sde(m))?;
    let nan_rep = rep_text("textStandardNaNRep", "NaN").map_err(|m| ps.sde(m))?;
    let zero_reps = text::zero_reps(ps.str_or("textStandardZeroRep", "")).map_err(|m| ps.sde(m))?;
    let rounding = match ps.enum_or("textNumberRounding", TextNumberRounding::parse, TextNumberRounding::Pattern)? {
        TextNumberRounding::Pattern => None,
        TextNumberRounding::Explicit => {
            let mode = ps.enum_or("textNumberRoundingMode", RoundingMode::parse, RoundingMode::HalfEven)?;
            let inc = ps.str_or("textNumberRoundingIncrement", "0").trim().parse::<f64>().unwrap_or(0.0);
            Some((mode, inc))
        }
    };
    let zoned_sign_style = ps.enum_or("textZonedSignStyle", ZonedSignStyle::parse, ZonedSignStyle::AsciiStandard)?;
    let zoned_ebcdic = rep == TextNumberRep::Zoned
        && ps.get("encoding").and_then(|v| dfdl_io::Charset::from_name(&v.value)) == Some(dfdl_io::Charset::Ibm037);
    let n = TextNumber {
        rep,
        pattern_text,
        pattern,
        check,
        base,
        decimal_separator,
        grouping_separator,
        exponent_rep,
        infinity_rep,
        nan_rep,
        zero_reps,
        ignore_case: ps.yes_no("ignoreCase", false)?,
        rounding,
        zoned_sign_style,
        zoned_ebcdic,
    };
    if standard {
        let c = |p: &Option<Prop<char>>| p.as_ref().and_then(Prop::as_const).map(|c| c.to_string());
        text::check_distinct(
            &n,
            c(&n.decimal_separator),
            c(&n.grouping_separator),
            n.exponent_rep.as_ref().and_then(Prop::as_const).cloned(),
        )
        .map_err(|m| ps.sde(m))?;
    }
    Ok(n)
}

/// Boolean properties. With `same_length`, all representations must have the same length
/// (spec 13.11).
fn lower_boolean(ps: &PropSet, same_length: bool) -> Result<TextBoolean, Diagnostic> {
    let reps = |name: &str| ps.prop(ps.req(name)?, |v| text::boolean_reps(name, v));
    let b = TextBoolean {
        true_reps: reps("textBooleanTrueRep")?,
        false_reps: reps("textBooleanFalseRep")?,
        ignore_case: ps.yes_no("ignoreCase", false)?,
        same_length,
    };
    if same_length && let (Prop::Const(t), Prop::Const(f)) = (&b.true_reps, &b.false_reps) {
        text::check_boolean_lengths(t, f).map_err(|m| ps.sde(m))?;
    }
    Ok(b)
}

/// Calendar properties. `packed` is the binaryCalendarRep of packed and BCD calendars,
/// whose patterns may only give digits.
pub fn lower_calendar(
    ps: &PropSet,
    prim: PrimType,
    packed: Option<BinaryCalendarRep>,
) -> Result<TextCalendar, Diagnostic> {
    let pattern_kind = ps.enum_or("calendarPatternKind", CalendarPatternKind::parse, CalendarPatternKind::Implicit)?;
    let mut context = format!("for {prim}");
    if let Some(rep) = packed {
        if pattern_kind == CalendarPatternKind::Implicit {
            return Err(ps.sde(format!("calendarPatternKind must be 'explicit' when binaryCalendarRep='{rep}'")));
        }
        context = format!("for {prim} with a binaryCalendarRep of '{rep}'");
    }
    let (pattern, tokens) = if pattern_kind == CalendarPatternKind::Explicit {
        let pattern = ps.req("calendarPattern")?.value.clone();
        let kind = match prim {
            PrimType::Date => calendar_pattern::Kind::Date,
            PrimType::Time => calendar_pattern::Kind::Time,
            _ => calendar_pattern::Kind::DateTime,
        };
        let tokens = calendar_pattern::parse(&pattern, kind, &context, packed.is_some()).map_err(|m| ps.sde(m))?;
        (pattern, tokens)
    } else {
        (String::new(), Vec::new())
    };
    let days_in_first_week = ps.u64_or("calendarDaysInFirstWeek", 1)?;
    if !(1..=7).contains(&days_in_first_week) {
        return Err(ps.sde(format!("calendarDaysInFirstWeek must be from 1 to 7, not {days_in_first_week}")));
    }
    let century_start = ps.u64_or("calendarCenturyStart", 53)?;
    if century_start > 99 {
        return Err(ps.sde(format!("calendarCenturyStart must be from 0 to 99, not {century_start}")));
    }
    Ok(TextCalendar {
        pattern_kind,
        pattern,
        tokens,
        check: ps.enum_or("calendarCheckPolicy", CheckPolicy::parse, CheckPolicy::Strict)?,
        time_zone: calendar_pattern::parse_time_zone(ps.str_or("calendarTimeZone", "")).map_err(|m| ps.sde(m))?,
        first_day_of_week: ps.enum_or("calendarFirstDayOfWeek", Weekday::parse, Weekday::Sunday)?.number(),
        days_in_first_week: days_in_first_week as u8,
        century_start: century_start as u8,
        language: match ps.get("calendarLanguage") {
            Some(v) => ps.prop(v, |s| dfdl_ir::text::calendar_language(s.trim()))?,
            None => Prop::Const("en".to_string()),
        },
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
    // A DFDL String Literal cannot contain the space character (spec 6.3.1), but surrounding
    // whitespace is removed as for xs:token.
    let check_space = |n: &str, s: &str| -> Result<(), Diagnostic> {
        let t = s.trim();
        if !t.starts_with('{') && t.chars().any(is_dfdl_whitespace) {
            return Err(ps.sde(format!(
                "The string ({}) of dfdl:{n} in dfdl:escapeScheme {q} must not contain any whitespace. Use DFDL \
                 entities such as %SP; for whitespace",
                t
            )));
        }
        Ok(())
    };
    let opt_prop = |n: &str| -> Result<Option<Prop<String>>, Diagnostic> {
        if let Some(s) = get(n) {
            check_space(n, &s)?;
        }
        match get(n) {
            Some(s) if !s.is_empty() && s.trim().is_empty() => Err(whitespace_literal(ps, n)),
            Some(s) if !s.trim().is_empty() => {
                let pv =
                    crate::annotations::PropVal { value: s, loc: es.loc.clone(), scope: es.scope.clone(), doc: g.doc };
                Ok(Some(ps.prop(&pv, |t| decode_text_with(t.trim(), EntityRules::ESCAPE))?))
            }
            _ => Ok(None),
        }
    };
    let escape_char = opt_prop("escapeCharacter")?;
    let escape_escape_char = opt_prop("escapeEscapeCharacter")?;
    let dec = |n: &str| -> Result<String, Diagnostic> {
        let Some(s) = get(n) else { return Ok(String::new()) };
        check_space(n, &s)?;
        decode_text_with(s.trim(), EntityRules::ESCAPE).map_err(|m| ps.sde(m))
    };
    let mut extra = Vec::new();
    for s in get("extraEscapedCharacters").unwrap_or_default().split_whitespace() {
        let t = decode_text_with(s, EntityRules::ESCAPE).map_err(|m| ps.sde(m))?;
        let mut cs = t.chars();
        match (cs.next(), cs.next()) {
            (Some(c), None) => extra.push(c),
            _ => {
                return Err(
                    ps.sde(format!("Each entry of dfdl:extraEscapedCharacters must be exactly 1 character, not '{s}'"))
                );
            }
        }
    }
    let generate =
        get("generateEscapeBlock").and_then(|g| GenerateEscape::parse(&g)).unwrap_or(GenerateEscape::WhenNeeded);
    if kind == EscapeKind::EscapeCharacter && escape_char.is_none() {
        return Err(ps.sde("escapeKind 'escapeCharacter' requires dfdl:escapeCharacter"));
    }
    Ok(Some(EscapeScheme {
        kind,
        escape_char,
        escape_escape_char,
        block_start: dec("escapeBlockStart")?,
        block_end: dec("escapeBlockEnd")?,
        extra_escaped: extra,
        generate,
    }))
}
