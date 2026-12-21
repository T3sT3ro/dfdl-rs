//! Text content: decoding, trimming, and converting text to typed values
//! (spec 13.2 to 13.6, 13.9, 13.11, 13.12).

use crate::features::markup::{TextCtx, char_at};
use crate::state::{PResult, PState};
use bigdecimal::BigDecimal;
use dfdl_core::props::{CalendarPatternKind, Justification, TextNumberRep, ZonedSignStyle};
use dfdl_core::value::check_integer_range;
use dfdl_core::{Calendar, PrimType, Value};
use dfdl_ir::TextRep;
use dfdl_ir::text::{Padding, TextCalendar, TextNumber};
use num_bigint::BigInt;
use std::str::FromStr;

/// Decodes all characters in `[start, end)`.
pub fn decode_region(st: &PState<'_>, tc: &TextCtx, start: u64, end: u64, what: &str) -> PResult<String> {
    let mut s = String::new();
    let mut p = start;
    while p < end {
        match char_at(st, tc, p) {
            Some((c, n)) if p + n <= end => {
                s.push(c);
                p += n;
            }
            _ => {
                return Err(st.pe_for(
                    what,
                    format!("Unable to decode a complete character at bit {p} of a {}-bit text field", end - start),
                ));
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
        match char_at(st, tc, p) {
            Some((c, w)) => {
                s.push(c);
                p += w;
            }
            None => {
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
pub fn convert(st: &PState<'_>, prim: PrimType, rep: &TextRep, text: &str, what: &str) -> PResult<Value> {
    let fail = |m: String| st.pe_for(what, m);
    match prim {
        PrimType::String => Ok(Value::String(text.to_string())),
        PrimType::AnyUri => Ok(Value::AnyUri(text.to_string())),
        PrimType::HexBinary => Value::parse_lexical(PrimType::HexBinary, text).map_err(fail),
        PrimType::Boolean => {
            let b = rep.boolean.as_ref().expect("text booleans have reps");
            if b.true_reps.iter().any(|r| r == text) {
                Ok(Value::Boolean(true))
            } else if b.false_reps.iter().any(|r| r == text) {
                Ok(Value::Boolean(false))
            } else {
                Err(fail(format!("Unable to parse xs:boolean from text '{text}'")))
            }
        }
        p if p.is_numeric() => {
            let n = rep.number.as_ref().expect("text numbers have number properties");
            parse_number(text, p, n).map_err(fail)
        }
        p if p.is_calendar() => {
            let c = rep.calendar.as_ref().expect("text calendars have calendar properties");
            parse_calendar(text, p, c).map_err(fail)
        }
        other => Err(fail(format!("Text representation of {other} is not supported"))),
    }
}

/// Prefixes and suffixes of the positive and negative parts of a number pattern.
#[derive(Debug, Default)]
struct PatternParts {
    pos_prefix: String,
    pos_suffix: String,
    neg_prefix: String,
    neg_suffix: String,
    /// Digits after a 'V' (implied decimal point).
    virtual_decimals: u32,
}

fn is_pattern_char(c: char) -> bool {
    matches!(c, '#' | '0'..='9' | ',' | '.' | '@' | 'E' | 'V' | 'P' | '*' | '+')
}

fn split_subpattern(p: &str) -> (String, String, String) {
    // Quoted text is literal; returns prefix, body, suffix.
    let chars: Vec<char> = p.chars().collect();
    let mut prefix = String::new();
    let mut i = 0;
    let mut in_quote = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            if i + 1 < chars.len() && chars[i + 1] == '\'' {
                prefix.push('\'');
                i += 2;
                continue;
            }
            in_quote = !in_quote;
            i += 1;
            continue;
        }
        if !in_quote && is_pattern_char(c) && c != '+' {
            break;
        }
        prefix.push(c);
        i += 1;
    }
    let mut j = chars.len();
    let mut suffix_chars = Vec::new();
    while j > i {
        let c = chars[j - 1];
        if c == '\'' || is_pattern_char(c) {
            break;
        }
        suffix_chars.push(c);
        j -= 1;
    }
    suffix_chars.reverse();
    let body: String = chars[i..j].iter().collect();
    (prefix, body, suffix_chars.into_iter().collect())
}

fn pattern_parts(pattern: &str) -> PatternParts {
    let mut parts = pattern.splitn(2, ';');
    let pos = parts.next().unwrap_or("");
    let (pp, body, ps) = split_subpattern(pos);
    let (np, ns) = match parts.next() {
        Some(neg) => {
            let (np, _, ns) = split_subpattern(neg);
            (np, ns)
        }
        None => (format!("-{pp}"), ps.clone()),
    };
    let virtual_decimals = body
        .split_once('V')
        .map(|(_, r)| r.chars().filter(|c| *c == '#' || c.is_ascii_digit()).count() as u32)
        .unwrap_or(0);
    PatternParts { pos_prefix: pp, pos_suffix: ps, neg_prefix: np, neg_suffix: ns, virtual_decimals }
}

/// Parses a number in text representation (spec 13.6).
pub fn parse_number(text: &str, prim: PrimType, n: &TextNumber) -> Result<Value, String> {
    let fail = || format!("Unable to parse {prim} from text '{text}'");
    if n.rep == TextNumberRep::Zoned {
        return parse_zoned(text, prim, n).ok_or_else(fail);
    }
    if n.base != 10 {
        if !prim.is_integer() {
            return Err(format!("textStandardBase {} is only allowed for integer types", n.base));
        }
        let i = BigInt::parse_bytes(text.trim().as_bytes(), n.base).ok_or_else(fail)?;
        check_integer_range(prim, &i)?;
        return Ok(Value::Integer(i));
    }
    let t = text.trim();
    let is_float = matches!(prim, PrimType::Float | PrimType::Double);
    if is_float {
        if t == n.nan_rep {
            return Ok(finish_float(prim, f64::NAN));
        }
        if t == n.infinity_rep {
            return Ok(finish_float(prim, f64::INFINITY));
        }
    }
    if n.zero_reps.iter().any(|z| z == t) {
        return Value::Integer(BigInt::from(0)).cast_to(prim).map_err(|_| fail());
    }
    let pp = pattern_parts(&n.pattern);
    let (neg, body) = if !pp.neg_prefix.is_empty() || !pp.neg_suffix.is_empty() {
        match t.strip_prefix(pp.neg_prefix.as_str()).and_then(|r| r.strip_suffix(pp.neg_suffix.as_str())) {
            Some(b) if !pp.neg_prefix.is_empty() || !pp.neg_suffix.is_empty() => (true, b),
            _ => (
                false,
                t.strip_prefix(pp.pos_prefix.as_str())
                    .and_then(|r| r.strip_suffix(pp.pos_suffix.as_str()))
                    .ok_or_else(fail)?,
            ),
        }
    } else {
        (false, t)
    };
    let body = body.strip_prefix('+').unwrap_or(body);
    if is_float && body == n.infinity_rep {
        return Ok(finish_float(prim, if neg { f64::NEG_INFINITY } else { f64::INFINITY }));
    }
    // Normalize separators: grouping removed, decimal separator to '.', exponent to 'E'.
    let mut norm = String::new();
    let mut rest = body;
    let mut seen_digit = false;
    while let Some(c) = rest.chars().next() {
        if let Some(g) = &n.grouping_separator
            && !g.is_empty()
            && rest.starts_with(g.as_str())
            && seen_digit
            && !norm.contains('.')
        {
            rest = &rest[g.len()..];
            continue;
        }
        if let Some(d) = n.decimal_separators.iter().find(|d| !d.is_empty() && rest.starts_with(d.as_str())) {
            norm.push('.');
            rest = &rest[d.len()..];
            continue;
        }
        if !n.exponent_rep.is_empty() && seen_digit && rest.starts_with(n.exponent_rep.as_str()) {
            norm.push('E');
            rest = &rest[n.exponent_rep.len()..];
            continue;
        }
        if c.is_ascii_digit() {
            seen_digit = true;
        } else if !(c == '-' || c == '+') || !norm.ends_with('E') {
            return Err(fail());
        }
        norm.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if !seen_digit {
        return Err(fail());
    }
    if norm.starts_with('.') {
        norm.insert(0, '0');
    }
    if norm.ends_with('.') {
        norm.push('0');
    }
    let mut d = BigDecimal::from_str(&norm).map_err(|_| fail())?;
    if pp.virtual_decimals > 0 && !norm.contains('.') {
        d = d / BigDecimal::from(10u64.pow(pp.virtual_decimals));
    }
    if neg {
        d = -d;
    }
    if is_float {
        let f = f64::from_str(&format!("{}{}", if neg { "-" } else { "" }, norm)).map_err(|_| fail())?;
        return Ok(finish_float(prim, f));
    }
    if prim.is_integer() {
        if !d.is_integer() {
            return Err(fail());
        }
        let (i, _) = d.with_scale(0).as_bigint_and_exponent();
        check_integer_range(prim, &i)?;
        return Ok(Value::Integer(i));
    }
    Ok(Value::Decimal(d))
}

fn finish_float(prim: PrimType, f: f64) -> Value {
    if prim == PrimType::Float { Value::Float(f as f32) } else { Value::Double(f) }
}

/// Zoned decimal: the sign is overpunched in the last digit (spec 13.6, textZonedSignStyle).
fn parse_zoned(text: &str, prim: PrimType, n: &TextNumber) -> Option<Value> {
    let chars: Vec<char> = text.chars().collect();
    let pp = pattern_parts(&n.pattern);
    let sign_first = n.pattern.trim_start().starts_with('+');
    let idx = if sign_first { 0 } else { chars.len().checked_sub(1)? };
    let mut digits = String::new();
    let mut neg = false;
    for (i, c) in chars.iter().enumerate() {
        if i == idx {
            let (d, ng) = unpunch(*c, n.zoned_sign_style)?;
            neg = ng;
            digits.push(d);
        } else if c.is_ascii_digit() {
            digits.push(*c);
        } else {
            return None;
        }
    }
    let mut d = BigDecimal::from_str(&digits).ok()?;
    if pp.virtual_decimals > 0 {
        d = d / BigDecimal::from(10u64.pow(pp.virtual_decimals));
    }
    if neg {
        if prim.is_unsigned() {
            return None;
        }
        d = -d;
    }
    Value::Decimal(d).cast_to(prim).ok().filter(|_| !prim.is_integer() || pp.virtual_decimals == 0 || true)
}

fn unpunch(c: char, style: ZonedSignStyle) -> Option<(char, bool)> {
    let cp = c as u32;
    if c.is_ascii_digit() {
        return Some((c, false));
    }
    match style {
        ZonedSignStyle::AsciiStandard => {
            (0x70..=0x79).contains(&cp).then(|| ((b'0' + (cp - 0x70) as u8) as char, true))
        }
        ZonedSignStyle::AsciiTranslatedEbcdic => match c {
            '{' => Some(('0', false)),
            'A'..='I' => Some(((b'1' + (cp - 'A' as u32) as u8) as char, false)),
            '}' => Some(('0', true)),
            'J'..='R' => Some(((b'1' + (cp - 'J' as u32) as u8) as char, true)),
            _ => None,
        },
        ZonedSignStyle::AsciiCarealia => {
            (0x20..=0x29).contains(&cp).then(|| ((b'0' + (cp - 0x20) as u8) as char, true))
        }
        ZonedSignStyle::AsciiTandem => (0x80..=0x89).contains(&cp).then(|| ((b'0' + (cp - 0x80) as u8) as char, true)),
    }
}

/// Parses a calendar in text representation. Implicit patterns use the XML Schema
/// lexical forms; explicit patterns support a subset of ICU symbols.
pub fn parse_calendar(text: &str, prim: PrimType, c: &TextCalendar) -> Result<Value, String> {
    let t = text.trim();
    if c.pattern_kind == CalendarPatternKind::Implicit || c.pattern.is_empty() {
        return Value::parse_lexical(prim, t);
    }
    let cal = parse_with_pattern(t, &c.pattern)
        .ok_or_else(|| format!("Unable to parse {prim} from text '{text}' using pattern '{}'", c.pattern))?;
    Ok(match prim {
        PrimType::Date => Value::Date(cal),
        PrimType::Time => Value::Time(cal),
        _ => Value::DateTime(cal),
    })
}

fn parse_with_pattern(t: &str, pattern: &str) -> Option<Calendar> {
    let mut cal = Calendar { year: 1970, month: 1, day: 1, ..Default::default() };
    let pc: Vec<char> = pattern.chars().collect();
    let tc: Vec<char> = t.chars().collect();
    let (mut i, mut j) = (0, 0);
    let mut pm = None;
    while i < pc.len() {
        let c = pc[i];
        if c == '\'' {
            i += 1;
            while i < pc.len() && pc[i] != '\'' {
                if tc.get(j) != Some(&pc[i]) {
                    return None;
                }
                i += 1;
                j += 1;
            }
            i += 1;
            continue;
        }
        if !c.is_ascii_alphabetic() {
            if tc.get(j) != Some(&c) {
                return None;
            }
            i += 1;
            j += 1;
            continue;
        }
        let mut run = 1;
        while i + run < pc.len() && pc[i + run] == c {
            run += 1;
        }
        i += run;
        let take_num = |j: &mut usize, max: usize| -> Option<i64> {
            let start = *j;
            let neg = tc.get(*j) == Some(&'-');
            if neg {
                *j += 1;
            }
            while *j < tc.len() && tc[*j].is_ascii_digit() && *j - start < max {
                *j += 1;
            }
            let s: String = tc[start..*j].iter().collect();
            s.parse().ok()
        };
        let width = if run >= 2 { run } else { 4 };
        match c {
            'y' | 'Y' | 'u' => {
                let v = take_num(&mut j, if run == 2 { 2 } else { 9 })?;
                cal.year = if run == 2 { if v < 50 { 2000 + v } else { 1900 + v } } else { v };
            }
            'M' => cal.month = take_num(&mut j, 2)? as u8,
            'd' => cal.day = take_num(&mut j, 2)? as u8,
            'H' | 'k' => cal.hour = take_num(&mut j, 2)? as u8,
            'h' | 'K' => cal.hour = take_num(&mut j, 2)? as u8 % 12,
            'm' => cal.minute = take_num(&mut j, 2)? as u8,
            's' => cal.second = take_num(&mut j, 2)? as u8,
            'S' => {
                let start = j;
                while j < tc.len() && tc[j].is_ascii_digit() && j - start < run {
                    j += 1;
                }
                let s: String = tc[start..j].iter().collect();
                let f9: String = s.chars().chain(std::iter::repeat('0')).take(9).collect();
                cal.nanos = f9.parse().ok()?;
            }
            'a' => {
                let s: String = tc[j..].iter().take(2).collect();
                pm = Some(s.eq_ignore_ascii_case("PM"));
                j += 2;
            }
            'Z' | 'X' | 'x' | 'z' => {
                if tc.get(j) == Some(&'Z') {
                    cal.tz_minutes = Some(0);
                    j += 1;
                } else {
                    let sign = match tc.get(j) {
                        Some('+') => 1,
                        Some('-') => -1,
                        _ => return None,
                    };
                    j += 1;
                    let h = take_num(&mut j, 2)?;
                    if tc.get(j) == Some(&':') {
                        j += 1;
                    }
                    let m = take_num(&mut j, 2).unwrap_or(0);
                    cal.tz_minutes = Some(sign * (h * 60 + m) as i32);
                }
            }
            _ => {
                let _ = width;
                return None;
            }
        }
    }
    if j != tc.len() {
        return None;
    }
    if pm == Some(true) {
        cal.hour += 12;
    }
    if cal.month == 0
        || cal.month > 12
        || cal.day == 0
        || cal.day > dfdl_core::value::days_in_month(cal.year, cal.month)
    {
        return None;
    }
    Some(cal)
}
