//! Text content: decoding, trimming, and converting text to typed values
//! (spec 13.2 to 13.6, 13.9, 13.11, 13.12).

use crate::features::markup::{TextCtx, char_at};
use crate::features::number;
use crate::state::{PResult, PState};
use dfdl_core::infoset::NodeId;
use dfdl_core::props::{CalendarPatternKind, Justification};
use dfdl_core::{Calendar, PrimType, Value};
use dfdl_ir::TextRep;
use dfdl_ir::text::{Padding, TextCalendar};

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
pub fn convert(st: &PState<'_>, prim: PrimType, rep: &TextRep, text: &str, node: NodeId, what: &str) -> PResult<Value> {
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
            let sym = number::symbols(st, n, node, what)?;
            number::parse(text, p, n, &sym).map_err(fail)
        }
        p if p.is_calendar() => {
            let c = rep.calendar.as_ref().expect("text calendars have calendar properties");
            parse_calendar(text, p, c).map_err(fail)
        }
        other => Err(fail(format!("Text representation of {other} is not supported"))),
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
