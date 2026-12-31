//! Numbers in text representation (spec 13.6): base 10 numbers that follow a
//! dfdl:textNumberPattern, numbers in other bases, and zoned decimals.

use crate::expr_ctx::{self, NodeRef};
use crate::state::{PResult, PState};
use bigdecimal::BigDecimal;
use dfdl_core::infoset::NodeId;
use dfdl_core::props::{CheckPolicy, TextNumberRep, ZonedSignStyle};
use dfdl_core::value::check_integer_range;
use dfdl_core::{PrimType, Value};
use dfdl_io::{CharTable, Charset};
use dfdl_ir::number_pattern::{Affix, NumberPattern, PadPosition};
use dfdl_ir::text::{self, TextNumber};
use num_bigint::BigInt;
use std::str::FromStr;

/// The separators and the exponent symbol, with expressions evaluated.
#[derive(Debug, Default)]
pub struct Symbols {
    /// The decimal separators. Unparsing writes the first one.
    pub decimal: Vec<char>,
    pub grouping: Option<char>,
    pub exponent: Option<String>,
    /// The encoding, if it is based on EBCDIC. The zone nibble of the byte with the sign then
    /// gives the sign, and dfdl:textZonedSignStyle does not apply (spec 13.6).
    pub ebcdic: Option<&'static CharTable>,
}

/// Evaluates the separator properties of `n` for the element `node`.
pub fn symbols(st: &PState<'_>, n: &TextNumber, charset: Charset, node: NodeId, what: &str) -> PResult<Symbols> {
    let cur = Some(NodeRef::Real(node));
    let decimal = match &n.decimal_separator {
        Some(p) => expr_ctx::prop(st, p, cur, what, |v| text::decimal_separators(&v.to_canonical_string()))?,
        None => Vec::new(),
    };
    let grouping = n
        .grouping_separator
        .as_ref()
        .map(|p| {
            let name = "textStandardGroupingSeparator";
            expr_ctx::prop(st, p, cur, what, |v| text::separator_char(name, &v.to_canonical_string()))
        })
        .transpose()?;
    let exponent = n
        .exponent_rep
        .as_ref()
        .map(|p| {
            expr_ctx::prop(st, p, cur, what, |v| {
                text::plain_text("textStandardExponentRep", &v.to_canonical_string(), true)
            })
        })
        .transpose()?;
    let is_expr = |p: Option<bool>| p.unwrap_or(false);
    let dynamic = is_expr(n.decimal_separator.as_ref().map(|p| p.as_const().is_none()))
        || is_expr(n.grouping_separator.as_ref().map(|p| p.as_const().is_none()))
        || is_expr(n.exponent_rep.as_ref().map(|p| p.as_const().is_none()));
    if dynamic {
        text::check_distinct(n, Some(&decimal), grouping.map(String::from), exponent.clone())
            .map_err(|m| st.sde(what, m))?;
    }
    Ok(Symbols { decimal, grouping, exponent, ebcdic: charset.ebcdic() })
}

/// Converts the text of a number to its value.
pub fn parse(text: &str, prim: PrimType, n: &TextNumber, sym: &Symbols) -> Result<Value, String> {
    let fail = || format!("Unable to parse {prim} from text '{text}'");
    if n.rep == TextNumberRep::Zoned {
        return parse_zoned(text, prim, n, sym.ebcdic).map_err(|m| format!("{}: {m}", fail()));
    }
    if n.base != 10 {
        return parse_base(text, prim, n.base);
    }
    let lax = n.check == CheckPolicy::Lax;
    if n.zero_reps
        .iter()
        .any(|z| z.matches_text(text, n.ignore_case) || lax && z.matches_text(text.trim(), n.ignore_case))
    {
        return Value::Integer(BigInt::from(0)).cast_to(prim).map_err(|_| fail());
    }
    // Infinity and NaN match without regard to case, as in ICU.
    let ci = true;
    let mut s = text;
    if lax {
        s = s.trim();
    }
    if eq(&n.nan_rep, s, ci) {
        return special(prim, f64::NAN, text);
    }
    let p = &n.pattern;
    s = strip_pad(s, p, true);
    let (neg, body, divisor) = match_affixes(s, p, lax).ok_or_else(fail)?;
    let mut body = strip_pad(body, p, false);
    let mut neg = neg;
    if lax {
        body = body.trim();
        if let Some(b) = body.strip_prefix('-') {
            neg = true;
            body = b;
        }
    }
    let body = body.strip_prefix('+').unwrap_or(body);
    if eq(&n.infinity_rep, body, ci) {
        return special(prim, if neg { f64::NEG_INFINITY } else { f64::INFINITY }, text);
    }
    let norm = normalize(body, p, sym, lax, n.ignore_case).ok_or_else(fail)?;
    // With a virtual decimal point (V), the data has no decimal separator.
    if p.virtual_decimals > 0 && norm.has_point {
        return Err(fail());
    }
    let mut d = BigDecimal::from_str(&norm.text).map_err(|_| fail())?;
    if p.virtual_decimals > 0 {
        d = d / pow10(p.virtual_decimals);
    }
    if p.leading_p > 0 {
        d = d / pow10(p.leading_p + norm.int_digits);
    }
    if p.trailing_p > 0 {
        d *= pow10(p.trailing_p);
    }
    if divisor > 1 {
        d = d / BigDecimal::from(divisor);
    }
    if neg {
        d = -d;
    }
    match prim {
        PrimType::Float | PrimType::Double => {
            let f = f64::from_str(&d.to_string()).map_err(|_| fail())?;
            let f = if neg && f == 0.0 { -0.0 } else { f };
            Ok(float(prim, f))
        }
        p if p.is_integer() => {
            if !d.is_integer() {
                return Err(fail());
            }
            let (i, _) = d.with_scale(0).as_bigint_and_exponent();
            check_integer_range(prim, &i)?;
            Ok(Value::Integer(i))
        }
        _ => Ok(Value::Decimal(d)),
    }
}

fn pow10(n: u32) -> BigDecimal {
    BigDecimal::from(BigInt::from(10).pow(n))
}

fn float(prim: PrimType, f: f64) -> Value {
    if prim == PrimType::Float { Value::Float(f as f32) } else { Value::Double(f) }
}

/// Infinity and NaN: allowed only for xs:float and xs:double.
fn special(prim: PrimType, f: f64, text: &str) -> Result<Value, String> {
    if matches!(prim, PrimType::Float | PrimType::Double) {
        Ok(float(prim, f))
    } else {
        Err(format!("Value '{text}' ({f}) is out of range for type {prim}"))
    }
}

fn eq(a: &str, b: &str, ci: bool) -> bool {
    if ci { a.to_lowercase() == b.to_lowercase() } else { a == b }
}

/// The byte length of `pat` at the start of `s`, if `s` starts with it.
fn starts_with(s: &str, pat: &str, ci: bool) -> Option<usize> {
    if !ci {
        return s.starts_with(pat).then_some(pat.len());
    }
    let mut it = s.char_indices();
    let mut end = 0;
    for pc in pat.chars() {
        let (i, c) = it.next()?;
        if !c.to_lowercase().eq(pc.to_lowercase()) {
            return None;
        }
        end = i + c.len_utf8();
    }
    Some(end)
}

/// Removes pad characters of the pattern from both ends. ICU accepts them on either side
/// of the prefix and the suffix, whatever the position of the pad specifier. `outer` is true
/// if `s` still has the prefix and the suffix.
fn strip_pad<'s>(s: &'s str, p: &NumberPattern, outer: bool) -> &'s str {
    let Some(pad) = p.pad else { return s };
    let c = pad.char;
    if !c.is_ascii_digit() {
        return s.trim_matches(c);
    }
    // A digit at the end belongs to the number, unless it comes after a suffix.
    let after_suffix = outer && pad.position == PadPosition::AfterSuffix && !p.pos_suffix.text.is_empty();
    let s = if after_suffix { s.trim_end_matches(c) } else { s };
    match s.trim_start_matches(c) {
        // The number is 0.
        "" if c == '0' => &s[s.len().saturating_sub(1)..],
        rest => rest,
    }
}

/// Matches the prefix and suffix of the positive and the negative subpattern. The match
/// that consumes the most text wins. Returns whether the number is negative, the text
/// between the affixes and the divisor of a percent or per mille sign.
fn match_affixes<'s>(s: &'s str, p: &NumberPattern, lax: bool) -> Option<(bool, &'s str, u32)> {
    let pos = strip_affixes(s, &p.pos_prefix, &p.pos_suffix, lax);
    let neg = strip_affixes(s, &p.neg_prefix, &p.neg_suffix, lax);
    let divisor = |a: &Affix, b: &Affix| a.divisor.max(b.divisor);
    let pos_neg = p.pos_prefix.minus || p.pos_suffix.minus;
    match (pos, neg) {
        (Some((_, pl)), Some((nb, nl))) if nl > pl => Some((true, nb, divisor(&p.neg_prefix, &p.neg_suffix))),
        (Some((pb, _)), _) => Some((pos_neg, pb, divisor(&p.pos_prefix, &p.pos_suffix))),
        (None, Some((nb, _))) => Some((true, nb, divisor(&p.neg_prefix, &p.neg_suffix))),
        (None, None) => None,
    }
}

/// Removes a prefix and a suffix. In lax mode the affixes are optional and whitespace
/// around them is ignored. Returns the rest and the number of affix bytes matched.
fn strip_affixes<'s>(s: &'s str, prefix: &Affix, suffix: &Affix, lax: bool) -> Option<(&'s str, usize)> {
    if !lax {
        let body = s.strip_prefix(prefix.text.as_str())?.strip_suffix(suffix.text.as_str())?;
        return Some((body, prefix.text.len() + suffix.text.len()));
    }
    let (pre, suf) = (prefix.text.trim(), suffix.text.trim());
    let mut body = s;
    let mut matched = 0;
    if !pre.is_empty()
        && let Some(r) = body.strip_prefix(pre)
    {
        body = r.trim_start();
        matched += pre.len();
    }
    if !suf.is_empty()
        && let Some(r) = body.strip_suffix(suf)
    {
        body = r.trim_end();
        matched += suf.len();
    }
    Some((body, matched))
}

/// The digits of a number in the form that `BigDecimal` parses.
struct Normalized {
    text: String,
    has_point: bool,
    int_digits: u32,
}

/// Replaces the separators and the exponent symbol by '.' and 'E' and removes grouping.
/// In strict mode grouping separators must be where the pattern puts them.
fn normalize(body: &str, p: &NumberPattern, sym: &Symbols, lax: bool, ci: bool) -> Option<Normalized> {
    let mut out = String::new();
    let mut groups: Vec<u32> = Vec::new();
    let mut digits_in_group = 0u32;
    let mut spaces = false;
    let mut int_digits = 0u32;
    let (mut in_frac, mut in_exp, mut exp_digits) = (false, false, 0);
    let mut rest = body;
    while let Some(c) = rest.chars().next() {
        let mantissa = !in_exp;
        let int_part = mantissa && !in_frac;
        // Many locales group digits with spaces, so lax parsing accepts a space where the
        // pattern has grouping.
        let space = lax && p.grouping > 0 && int_digits > 0 && c.is_whitespace() && !sym.decimal.contains(&c);
        if int_part && (sym.grouping == Some(c) || space) {
            spaces |= sym.grouping != Some(c);
            if int_digits == 0 && !lax {
                return None;
            }
            groups.push(digits_in_group);
            digits_in_group = 0;
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if int_part && sym.decimal.contains(&c) {
            out.push('.');
            in_frac = true;
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if mantissa && !out.is_empty() {
            match sym.exponent.as_deref() {
                Some(e) if !e.is_empty() => {
                    if let Some(n) = starts_with(rest, e, ci) {
                        out.push('E');
                        in_exp = true;
                        rest = &rest[n..];
                        if let Some(sign @ ('+' | '-')) = rest.chars().next() {
                            out.push(sign);
                            rest = &rest[1..];
                        }
                        continue;
                    }
                }
                // With an empty exponent symbol, a sign followed by a digit starts the exponent.
                Some(_) if matches!(c, '+' | '-') && rest[1..].starts_with(|d: char| d.is_ascii_digit()) => {
                    out.push('E');
                    out.push(c);
                    in_exp = true;
                    rest = &rest[1..];
                    continue;
                }
                _ => {}
            }
        }
        if !c.is_ascii_digit() {
            return None;
        }
        if in_exp {
            exp_digits += 1;
        } else if !in_frac {
            int_digits += 1;
            digits_in_group += 1;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if out.is_empty() || out == "." || (in_exp && exp_digits == 0) {
        return None;
    }
    // A single digit after a space, as in '99 9', is not a group.
    if spaces && digits_in_group == 1 {
        return None;
    }
    if !groups.is_empty() && !lax {
        groups.push(digits_in_group);
        // The last group has the primary size, the ones before it the secondary size, and
        // the first group is at most as long as the group after it.
        let primary = p.grouping;
        let secondary = if p.secondary_grouping > 0 { p.secondary_grouping } else { primary };
        let k = groups.len() - 1;
        let size = |i: usize| if i == k { primary } else { secondary };
        let ok = groups.iter().enumerate().all(|(i, g)| match i {
            0 => *g >= 1 && *g <= size(1),
            _ => *g == size(i),
        });
        if primary == 0 || !ok {
            return None;
        }
    }
    if out.starts_with('.') {
        out.insert(0, '0');
    }
    if out.ends_with('.') || out.contains(".E") {
        out = out.replacen('.', ".0", 1);
    }
    Some(Normalized { has_point: in_frac, text: out, int_digits })
}

/// A number in base 2, 8 or 16 (textStandardBase): digits only, no sign.
fn parse_base(text: &str, prim: PrimType, base: u32) -> Result<Value, String> {
    if text.starts_with(['-', '+']) {
        return Err(format!(
            "Unable to parse {prim} from text '{text}': a leading sign is not allowed with textStandardBase {base}"
        ));
    }
    let i = BigInt::parse_bytes(text.as_bytes(), base).filter(|_| !text.is_empty()).ok_or_else(|| {
        format!("Unable to parse {prim} from text '{text}': invalid characters for a base-{base} number")
    })?;
    check_integer_range(prim, &i)?;
    Ok(Value::Integer(i))
}

/// Zoned decimal: the sign is overpunched in the first or last digit (textZonedSignStyle).
/// Returns why the text is not a zoned number.
fn parse_zoned(text: &str, prim: PrimType, n: &TextNumber, ebcdic: Option<&CharTable>) -> Result<Value, String> {
    let chars: Vec<char> = text.chars().collect();
    let sign_first = n.pattern_text.trim_start().starts_with('+');
    let idx = if sign_first { 0 } else { chars.len().checked_sub(1).ok_or("there are no digits")? };
    let mut digits = String::new();
    let mut neg = false;
    for (i, c) in chars.iter().enumerate() {
        if i == idx {
            let unpunched = match ebcdic {
                Some(page) => unpunch_ebcdic(*c, page),
                None => unpunch(*c, n.zoned_sign_style),
            };
            let (d, ng) = unpunched
                .ok_or_else(|| format!("Invalid zoned digit '{c}': it is not a digit with an overpunched sign"))?;
            neg = ng;
            digits.push(d);
        } else if c.is_ascii_digit() {
            digits.push(*c);
        } else {
            return Err(format!("Invalid zoned digit '{c}'"));
        }
    }
    let mut d = BigDecimal::from_str(&digits).map_err(|e| e.to_string())?;
    if n.pattern.virtual_decimals > 0 {
        d = d / pow10(n.pattern.virtual_decimals);
    }
    if neg {
        if prim.is_unsigned() {
            return Err(format!("the sign is negative, but the type {prim} is unsigned"));
        }
        d = -d;
    }
    Value::Decimal(d).cast_to(prim)
}

/// Formats a zoned decimal (unparsing), the inverse of [`parse_zoned`].
fn format_zoned(d: &BigDecimal, n: &TextNumber, ebcdic: Option<&CharTable>) -> Result<String, String> {
    let scaled = d * pow10(n.pattern.virtual_decimals);
    let (int, exp) = scaled.with_scale(0).as_bigint_and_exponent();
    if BigDecimal::new(int.clone(), exp) != scaled {
        return Err(format!("The value {d} has more fraction digits than the textNumberPattern allows"));
    }
    let neg = int.sign() == num_bigint::Sign::Minus;
    // Like Daffodil, writes only the digits of the value. A '+' at the start or end of the
    // positive pattern gives the digit that holds the sign.
    let positive = n.pattern_text.split(';').next().unwrap_or("").trim();
    let mut chars: Vec<char> = int.magnitude().to_string().chars().collect();
    let sign_at = if positive.starts_with('+') {
        Some(0)
    } else if positive.ends_with('+') {
        Some(chars.len() - 1)
    } else {
        None
    };
    match sign_at {
        Some(i) => {
            chars[i] = match ebcdic {
                Some(page) => punch_ebcdic(chars[i], neg, page),
                None => punch(chars[i], neg, n.zoned_sign_style),
            }
        }
        None if neg => return Err(format!("The negative value {d} needs a '+' in the textNumberPattern")),
        None => {}
    }
    Ok(chars.into_iter().collect())
}

/// Overpunches the sign into a digit (textZonedSignStyle), the inverse of [`unpunch`].
fn punch(digit: char, neg: bool, style: ZonedSignStyle) -> char {
    let d = digit as u32 - '0' as u32;
    let at = |base: u32| char::from_u32(base + d).unwrap_or(digit);
    match (style, neg) {
        (ZonedSignStyle::AsciiTranslatedEbcdic, false) if d == 0 => '{',
        (ZonedSignStyle::AsciiTranslatedEbcdic, false) => at('A' as u32 - 1),
        (ZonedSignStyle::AsciiTranslatedEbcdic, true) if d == 0 => '}',
        (ZonedSignStyle::AsciiTranslatedEbcdic, true) => at('J' as u32 - 1),
        (_, false) => digit,
        (ZonedSignStyle::AsciiStandard, true) => at(0x70),
        (ZonedSignStyle::AsciiCarealia, true) => at(0x20),
        (ZonedSignStyle::AsciiTandem, true) => at(0x80),
    }
}

/// The character of a digit with its sign in EBCDIC: the zone nibble is C (positive) or D
/// (negative).
fn punch_ebcdic(digit: char, neg: bool, page: &CharTable) -> char {
    let zone = if neg { 0xD0 } else { 0xC0 };
    page.chars[zone | (digit as usize & 0xF)]
}

/// The digit and sign of a character in EBCDIC: the zone nibbles B and D are negative, and
/// A, C, E and F are positive.
fn unpunch_ebcdic(c: char, page: &CharTable) -> Option<(char, bool)> {
    let b = page.chars.iter().position(|x| *x == c)?;
    let (zone, digit) = (b >> 4, b & 0xF);
    // The zone of the sign digit is C (positive), B or D (negative), or F (no sign).
    if digit > 9 || !matches!(zone, 0xB | 0xC | 0xD | 0xF) {
        return None;
    }
    Some(((b'0' + digit as u8) as char, matches!(zone, 0xB | 0xD)))
}

fn unpunch(c: char, style: ZonedSignStyle) -> Option<(char, bool)> {
    let cp = c as u32;
    if c.is_ascii_digit() {
        return Some((c, false));
    }
    let digit = |base: u32| (b'0' + (cp - base) as u8) as char;
    match style {
        ZonedSignStyle::AsciiStandard => (0x70..=0x79).contains(&cp).then(|| (digit(0x70), true)),
        ZonedSignStyle::AsciiTranslatedEbcdic => match c {
            '{' => Some(('0', false)),
            'A'..='I' => Some(((b'1' + (cp - 'A' as u32) as u8) as char, false)),
            '}' => Some(('0', true)),
            'J'..='R' => Some(((b'1' + (cp - 'J' as u32) as u8) as char, true)),
            _ => None,
        },
        ZonedSignStyle::AsciiCarealia => (0x20..=0x29).contains(&cp).then(|| (digit(0x20), true)),
        ZonedSignStyle::AsciiTandem => (0x80..=0x89).contains(&cp).then(|| (digit(0x80), true)),
    }
}

/// Formats a number as text (unparsing), the inverse of [`parse`].
pub fn format(v: &Value, prim: PrimType, n: &TextNumber, sym: &Symbols) -> Result<String, String> {
    if let Value::Float(_) | Value::Double(_) = v {
        let f = match v {
            Value::Float(f) => *f as f64,
            Value::Double(d) => *d,
            _ => unreachable!(),
        };
        if f.is_nan() {
            return Ok(n.nan_rep.clone());
        }
        if f.is_infinite() {
            let p = &n.pattern;
            return Ok(if f < 0.0 {
                format!("{}{}{}", p.neg_prefix.text, n.infinity_rep, p.neg_suffix.text)
            } else {
                format!("{}{}{}", p.pos_prefix.text, n.infinity_rep, p.pos_suffix.text)
            });
        }
    }
    let d = to_decimal(v).ok_or_else(|| format!("Cannot format {} as {prim}", v.prim_type()))?;
    if n.rep == TextNumberRep::Zoned {
        return format_zoned(&d, n, sym.ebcdic);
    }
    if n.base != 10 {
        let i = d.as_bigint_and_exponent();
        if d.sign() == num_bigint::Sign::Minus {
            return Err(format!("Unable to unparse the negative value {d} with textStandardBase=\"{}\"", n.base));
        }
        if i.1 != 0 {
            return Err(format!("Only integers can be written with textStandardBase=\"{}\"", n.base));
        }
        return Ok(i.0.to_str_radix(n.base));
    }
    if let Some(z) = n.zero_reps.first()
        && d.sign() == num_bigint::Sign::NoSign
    {
        return Ok(z.unparse_text("\n"));
    }
    if n.pattern.leading_p > 0 {
        return format_leading_p(&d, &n.pattern);
    }
    format_decimal(&d, &n.pattern, n.rounding, sym)
}

/// The value of a number as a decimal.
fn to_decimal(v: &Value) -> Option<BigDecimal> {
    match v {
        Value::Integer(i) => Some(BigDecimal::from(i.clone())),
        Value::Decimal(d) => Some(d.clone()),
        Value::Float(f) => BigDecimal::from_str(&f.to_string()).ok(),
        Value::Double(d) => BigDecimal::from_str(&d.to_string()).ok(),
        _ => None,
    }
}

/// Formats a decimal with an ICU number pattern.
fn format_decimal(
    d: &BigDecimal,
    p: &NumberPattern,
    rounding: Option<(dfdl_core::props::RoundingMode, f64)>,
    sym: &Symbols,
) -> Result<String, String> {
    let negative = d.sign() == num_bigint::Sign::Minus;
    let mut x = d.abs();
    let divisor = [&p.pos_prefix, &p.pos_suffix].iter().map(|a| a.divisor).max().unwrap_or(1);
    if divisor > 1 {
        x *= BigDecimal::from(divisor);
    }
    // 'V' moves the decimal point out of the data; 'P' scales the number.
    let scale = p.virtual_decimals as i64 + p.leading_p as i64 - p.trailing_p as i64;
    if scale != 0 {
        x = shift(&x, scale);
    }
    let (mut mantissa, mut exponent) = (x, 0i64);
    // As in ICU: if an exponent pattern allows more integer digits than it requires, and
    // more than one, the exponent is a multiple of that number (engineering notation), at
    // least one integer digit is shown, and the mantissa has as many significant digits
    // as the minimum integer digits and the maximum fraction digits together.
    let grouped = p.has_exponent && p.max_int > p.min_int && p.max_int > 1;
    if p.has_exponent && mantissa.sign() != num_bigint::Sign::NoSign {
        let digits = mantissa.with_scale(0).to_string().trim_start_matches('0').len() as i64;
        let int_digits = if grouped { 1 } else { p.min_int.max(1) as i64 };
        exponent = if digits > 0 {
            digits - int_digits
        } else {
            let s = mantissa.to_string();
            let frac = s.split('.').nth(1).unwrap_or("");
            -((frac.len() - frac.trim_start_matches('0').len()) as i64 + 1) - (int_digits - 1)
        };
        if grouped {
            exponent = exponent.div_euclid(p.max_int as i64) * p.max_int as i64;
        }
        mantissa = shift(&mantissa, -exponent);
    }
    let max_frac = if p.virtual_decimals > 0 || p.leading_p > 0 || p.trailing_p > 0 {
        0
    } else if grouped {
        let int_len = mantissa.with_scale(0).to_string().trim_start_matches('0').len().max(1) as u32;
        (p.min_int.max(1) + p.max_frac).saturating_sub(int_len)
    } else {
        p.max_frac
    };
    let mode = match rounding {
        Some((m, _)) => rounding_mode(m),
        None => bigdecimal::RoundingMode::HalfEven,
    };
    // textNumberRoundingIncrement rounds to a multiple of the increment.
    if let Some((_, inc)) = rounding
        && inc > 0.0
        && let Ok(inc) = BigDecimal::from_str(&inc.to_string())
    {
        mantissa = (&mantissa / &inc).with_scale_round(0, mode) * inc;
    }
    let rounded = mantissa.with_scale_round(max_frac as i64, mode);
    if matches!(rounding, Some((dfdl_core::props::RoundingMode::Unnecessary, _))) && rounded != mantissa {
        return Err(format!("The value {d} needs rounding, but textNumberRoundingMode is 'roundUnnecessary'"));
    }
    let text = rounded.to_string();
    let (int_part, frac_part) = match text.split_once('.') {
        Some((i, f)) => (i.to_string(), f.to_string()),
        None => (text, String::new()),
    };
    let mut frac = frac_part.trim_end_matches('0').to_string();
    while frac.len() < p.min_frac as usize {
        frac.push('0');
    }
    let mut int_digits = int_part.trim_start_matches('0').to_string();
    let min_int = if grouped { 1 } else { p.min_int.max(1) };
    while int_digits.len() < min_int as usize {
        int_digits.insert(0, '0');
    }
    let mut body = group(&int_digits, p, sym.grouping);
    // A pattern that ends with the decimal point always shows it.
    if !frac.is_empty() || (p.has_decimal_point && p.max_frac == 0) {
        body.push(sym.decimal.first().copied().unwrap_or('.'));
        body.push_str(&frac);
    }
    if p.has_exponent {
        let e = sym.exponent.clone().unwrap_or_else(|| "E".to_string());
        body.push_str(&e);
        if exponent < 0 {
            body.push('-');
        } else if p.exponent_plus {
            body.push('+');
        }
        body.push_str(&format!("{:0>w$}", exponent.abs(), w = p.min_exp_digits as usize));
    }
    let zero = rounded.sign() == num_bigint::Sign::NoSign;
    let neg = negative && !zero;
    let (pre, suf) = if neg { (&p.neg_prefix, &p.neg_suffix) } else { (&p.pos_prefix, &p.pos_suffix) };
    Ok(pad(&pre.text, &body, &suf.text, p, neg))
}

/// Joins prefix, number and suffix, and fills them up to the width of the pattern with its
/// pad character (ICU "*x").
fn pad(pre: &str, body: &str, suf: &str, p: &NumberPattern, neg: bool) -> String {
    let Some(pad) = (if neg { p.neg_pad.or(p.pad) } else { p.pad }) else { return format!("{pre}{body}{suf}") };
    let len = pre.chars().count() + body.chars().count() + suf.chars().count();
    let fill: String = std::iter::repeat_n(pad.char, (p.pad_width as usize).saturating_sub(len)).collect();
    match pad.position {
        PadPosition::BeforePrefix => format!("{fill}{pre}{body}{suf}"),
        PadPosition::AfterPrefix => format!("{pre}{fill}{body}{suf}"),
        PadPosition::BeforeSuffix => format!("{pre}{body}{fill}{suf}"),
        PadPosition::AfterSuffix => format!("{pre}{body}{suf}{fill}"),
    }
}

/// Formats a number for a pattern with 'P' before its digits ("PP000"), the inverse of
/// the parse: the digits are the fraction of the value times 10 to the number of 'P's.
fn format_leading_p(d: &BigDecimal, p: &NumberPattern) -> Result<String, String> {
    let x = shift(&d.abs(), p.leading_p as i64);
    let plain = dfdl_core::value::format_decimal(&x);
    let (int, frac) = plain.split_once('.').unwrap_or((&plain, ""));
    if int != "0" {
        return Err(format!("The value {d} is too large for the 'P' digits of the textNumberPattern"));
    }
    let digits = format!("{frac:0<w$}", w = p.min_int.max(1) as usize);
    Ok(if d.sign() == num_bigint::Sign::Minus {
        format!("{}{digits}{}", p.neg_prefix.text, p.neg_suffix.text)
    } else {
        format!("{}{digits}{}", p.pos_prefix.text, p.pos_suffix.text)
    })
}

/// Multiplies by 10 to the power `n`.
fn shift(x: &BigDecimal, n: i64) -> BigDecimal {
    let (digits, scale) = x.as_bigint_and_exponent();
    BigDecimal::new(digits, scale - n)
}

/// Inserts grouping separators into the integer digits.
fn group(digits: &str, p: &NumberPattern, sep: Option<char>) -> String {
    let (Some(sep), g) = (sep, p.grouping as usize) else { return digits.to_string() };
    if g == 0 || digits.len() <= g {
        return digits.to_string();
    }
    let g2 = if p.secondary_grouping > 0 { p.secondary_grouping as usize } else { g };
    let mut parts = vec![&digits[digits.len() - g..]];
    let mut end = digits.len() - g;
    while end > 0 {
        let start = end.saturating_sub(g2);
        parts.push(&digits[start..end]);
        end = start;
    }
    parts.reverse();
    parts.join(&sep.to_string())
}

fn rounding_mode(m: dfdl_core::props::RoundingMode) -> bigdecimal::RoundingMode {
    use dfdl_core::props::RoundingMode as R;
    match m {
        R::Ceiling => bigdecimal::RoundingMode::Ceiling,
        R::Floor => bigdecimal::RoundingMode::Floor,
        R::Down => bigdecimal::RoundingMode::Down,
        R::Up => bigdecimal::RoundingMode::Up,
        R::HalfEven => bigdecimal::RoundingMode::HalfEven,
        R::HalfDown => bigdecimal::RoundingMode::HalfDown,
        R::HalfUp => bigdecimal::RoundingMode::HalfUp,
        R::Unnecessary => bigdecimal::RoundingMode::HalfEven,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dfdl_ir::number_pattern;

    fn tn(pattern: &str, check: CheckPolicy) -> TextNumber {
        TextNumber {
            rep: TextNumberRep::Standard,
            pattern_text: pattern.into(),
            pattern: number_pattern::parse(pattern).unwrap(),
            check,
            base: 10,
            decimal_separator: None,
            grouping_separator: None,
            exponent_rep: None,
            infinity_rep: "Inf".into(),
            nan_rep: "NaN".into(),
            zero_reps: vec![],
            ignore_case: false,
            rounding: None,
            zoned_sign_style: ZonedSignStyle::AsciiStandard,
        }
    }

    fn int(pattern: &str, check: CheckPolicy, text: &str) -> Option<String> {
        let sym = Symbols { decimal: vec!['.'], grouping: Some(','), exponent: Some("E".into()), ebcdic: None };
        parse(text, PrimType::Int, &tn(pattern, check), &sym).ok().map(|v| v.to_canonical_string())
    }

    #[test]
    fn affixes_and_padding() {
        use CheckPolicy::*;
        assert_eq!(int("0000;", Strict, "-6000").as_deref(), Some("-6000"));
        assert_eq!(int("## o''clock", Strict, "12 o'clock").as_deref(), Some("12"));
        assert_eq!(int("**######;*/$###### 'is negative!'", Strict, "**$123 is negative!").as_deref(), Some("-123"));
        assert_eq!(int("data:* #,###;(data:* #,###)", Strict, "(data:   4,999)").as_deref(), Some("-4999"));
        assert_eq!(int("    0000    ", Strict, "    52    ").as_deref(), Some("52"));
        assert_eq!(int("##", Strict, "  52  "), None);
        assert_eq!(int("'$'0000", Lax, "1234").as_deref(), Some("1234"));
        assert_eq!(int("####    ", Lax, "    3352    ").as_deref(), Some("3352"));
        assert_eq!(int("-###;^###^", Strict, "-123").as_deref(), Some("-123"));
    }

    #[test]
    fn digits_as_padding() {
        use CheckPolicy::*;
        assert_eq!(int("*0#0000", Strict, "00100").as_deref(), Some("100"));
        assert_eq!(int("*0#0000", Strict, "-0100").as_deref(), Some("-100"));
        assert_eq!(int("*0#0000", Strict, "00000").as_deref(), Some("0"));
        assert_eq!(int("#0 'm'*0", Strict, "20 m000").as_deref(), Some("20"));
    }

    #[test]
    fn grouping_in_strict_mode() {
        use CheckPolicy::*;
        assert_eq!(int("#,##0", Strict, "1,234,567").as_deref(), Some("1234567"));
        assert_eq!(int("#,##0", Strict, "4,3,0"), None);
        assert_eq!(int("#,##0", Lax, "4,3,0").as_deref(), Some("430"));
    }

    #[test]
    fn spaces_group_digits_in_lax_mode() {
        use CheckPolicy::*;
        assert_eq!(int("#,##0", Lax, "9 999").as_deref(), Some("9999"));
        assert_eq!(int("#,##0", Lax, "99 9"), None);
        assert_eq!(int("#,##0", Strict, "9 999"), None);
        // The pattern has no grouping.
        assert_eq!(int("#0", Lax, "9 999"), None);
    }

    #[test]
    fn zoned_signs_in_ebcdic() {
        let page = |name| Charset::from_name(name).unwrap().ebcdic().unwrap();
        // The characters of the bytes D9, C0, B5 and 81.
        let us = page("IBM037");
        assert_eq!(unpunch_ebcdic('R', us), Some(('9', true)));
        assert_eq!(unpunch_ebcdic('{', us), Some(('0', false)));
        assert_eq!(unpunch_ebcdic('§', us), Some(('5', true)));
        assert_eq!(unpunch_ebcdic('a', us), None);
        // C0 and D0 are letters in German.
        let german = page("IBM273");
        assert_eq!((punch_ebcdic('0', false, german), punch_ebcdic('0', true, german)), ('ä', 'ü'));
        assert_eq!(unpunch_ebcdic('ä', german), Some(('0', false)));
        assert_eq!(unpunch_ebcdic('ü', german), Some(('0', true)));
        assert_eq!(unpunch_ebcdic('{', german), None);
    }

    #[test]
    fn engineering_notation() {
        let sym = Symbols { decimal: vec!['.'], grouping: Some(','), exponent: Some("E".into()), ebcdic: None };
        let f = |pattern: &str, v: &str| {
            let v = Value::Decimal(BigDecimal::from_str(v).unwrap());
            format(&v, PrimType::Decimal, &tn(pattern, CheckPolicy::Strict), &sym).unwrap()
        };
        // The examples of the ICU DecimalFormat documentation.
        assert_eq!(f("##0.#####E0", "12345"), "12.345E3");
        assert_eq!(f("##0.#####E0", "123456"), "123.456E3");
        assert_eq!(f("##0.##E0", "12345"), "12.3E3");
        // At least one integer digit is shown, even with "00".
        assert_eq!(f("#00.##E00", "5000"), "5E03");
        assert_eq!(f("0.0E0", "80000"), "8.0E4");
    }
}
