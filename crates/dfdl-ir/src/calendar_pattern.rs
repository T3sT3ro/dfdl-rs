//! dfdl:calendarPattern (spec 13.11.1): ICU date and time patterns, and the related
//! calendar properties.

use crate::time_zone::{Daylight, TimeZone};

/// A piece of a calendar pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    /// Text that must appear in the data as written.
    Literal(String),
    /// A pattern letter and the number of times that it is repeated.
    Field(char, usize),
}

/// The pattern letters of Table 40.
const LETTERS: &str = "GyuYMdhHmsSEeDFwWakKzZOvVxXI";

/// The letters that give digits only, as binary packed calendars need.
const DIGIT_LETTERS: &str = "yYuMdDHhkKmsSwWFe";

/// Letters that only apply to dates, and letters that only apply to times.
const DATE_LETTERS: &str = "GyuYMdDEeFwW";
const TIME_LETTERS: &str = "ahHkKmsS";

/// Which calendar type a pattern is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Date,
    Time,
    DateTime,
}

/// Splits a calendar pattern into literals and fields. `context` completes the error
/// message, as in "for xs:date". With `digits_only` (packed and BCD calendars) every
/// field must give digits and there must be no literal text.
pub fn parse(pattern: &str, kind: Kind, context: &str, digits_only: bool) -> Result<Vec<Token>, String> {
    let not_allowed = |c: char| format!("Character '{c}' not allowed in dfdl:calendarPattern {context}");
    let chars: Vec<char> = pattern.chars().collect();
    let mut tokens = Vec::new();
    let mut lit = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            if chars.get(i + 1) == Some(&'\'') {
                lit.push('\'');
                i += 2;
                continue;
            }
            i += 1;
            loop {
                match chars.get(i) {
                    None => return Err(format!("Unterminated quote in dfdl:calendarPattern '{pattern}'")),
                    Some('\'') if chars.get(i + 1) == Some(&'\'') => {
                        lit.push('\'');
                        i += 2;
                    }
                    Some('\'') => {
                        i += 1;
                        break;
                    }
                    Some(q) => {
                        lit.push(*q);
                        i += 1;
                    }
                }
            }
            if digits_only {
                return Err(not_allowed('\''));
            }
            continue;
        }
        if !c.is_ascii_alphabetic() {
            if digits_only {
                return Err(not_allowed(c));
            }
            lit.push(c);
            i += 1;
            continue;
        }
        let wrong_kind = match kind {
            Kind::Date => TIME_LETTERS.contains(c),
            Kind::Time => DATE_LETTERS.contains(c),
            Kind::DateTime => false,
        };
        if !LETTERS.contains(c) || wrong_kind || digits_only && !DIGIT_LETTERS.contains(c) {
            return Err(not_allowed(c));
        }
        let mut n = 1;
        while chars.get(i + n) == Some(&c) {
            n += 1;
        }
        if c == 'S' && n > 9 {
            return Err(format!("More than 9 fractional seconds unsupported in dfdl:calendarPattern {context}"));
        }
        if digits_only && matches!(c, 'M' | 'e') && n >= 3 {
            return Err(format!(
                "dfdl:calendarPattern must only contain characters that result in the presentation of digits {context}"
            ));
        }
        if !lit.is_empty() {
            tokens.push(Token::Literal(std::mem::take(&mut lit)));
        }
        tokens.push(Token::Field(c, n));
        i += n;
    }
    if !lit.is_empty() {
        tokens.push(Token::Literal(lit));
    }
    let fields = tokens.iter().filter(|t| matches!(t, Token::Field(..))).count();
    if fields == 0 {
        // The misspelling is Daffodil's; tests match it.
        return Err("dfdl:calendarPatttern contains no pattern letters".into());
    }
    if fields > 1 && tokens.iter().any(|t| matches!(t, Token::Field('I', _))) {
        return Err(format!("The 'I' symbol cannot be combined with other symbols in dfdl:calendarPattern {context}"));
    }
    Ok(tokens)
}

/// Parses dfdl:calendarTimeZone (spec 13.11): `(UTC)([+\-]([01]\d|\d)((([:][0-5]\d){1,2})?))?`,
/// the ID of an IANA time zone, or the empty string for no time zone.
pub fn parse_time_zone(v: &str, observe_dst: bool) -> Result<Option<TimeZone>, String> {
    let v = v.trim();
    if v.is_empty() {
        return Ok(None);
    }
    let zone = match v.strip_prefix("UTC") {
        Some(offset) => utc_offset(offset).map(TimeZone::Offset),
        None => TimeZone::iana(v, if observe_dst { Daylight::ByDate } else { Daylight::Never }),
    };
    let expected = "expected UTC, UTC+hh:mm or an IANA time zone such as America/New_York";
    zone.map(Some).ok_or_else(|| format!("Invalid dfdl:calendarTimeZone '{v}': {expected}"))
}

/// The minutes of the offset after "UTC". Offsets in XML Schema have no seconds, so they are
/// checked and dropped.
fn utc_offset(v: &str) -> Option<i32> {
    let Some(sign) = v.chars().next() else { return Some(0) };
    let sign = match sign {
        '+' => 1,
        '-' => -1,
        _ => return None,
    };
    let number = |s: &str, max: i32| {
        let digits = s.bytes().all(|b| b.is_ascii_digit());
        s.parse().ok().filter(|n| digits && *n <= max)
    };
    let mut parts = v[1..].split(':');
    let hours = parts.next().filter(|h| h.len() <= 2).and_then(|h| number(h, 19))?;
    let rest: Vec<i32> = parts.map(|p| number(p, 59).filter(|_| p.len() == 2)).collect::<Option<_>>()?;
    (rest.len() <= 2).then(|| sign * (hours * 60 + rest.first().unwrap_or(&0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        let t = parse("'Today is the 'dd'th day of 'MMMM', year 'yyyy", Kind::Date, "for xs:date", false).unwrap();
        assert_eq!(t[0], Token::Literal("Today is the ".into()));
        assert_eq!(t[1], Token::Field('d', 2));
        assert_eq!(t[3], Token::Field('M', 4));
        let t = parse("EEEE, MMM d, ''yy", Kind::Date, "", false).unwrap();
        assert_eq!(t.last(), Some(&Token::Field('y', 2)));
        assert_eq!(t[t.len() - 2], Token::Literal(", '".into()));
    }

    #[test]
    fn errors() {
        let e = parse("Q yyyy", Kind::Date, "for xs:date", false).unwrap_err();
        assert_eq!(e, "Character 'Q' not allowed in dfdl:calendarPattern for xs:date");
        assert!(parse("MM-dd-yy", Kind::Date, "x", true).unwrap_err().contains("Character '-'"));
        assert!(parse("yyyy HH", Kind::Date, "x", false).unwrap_err().contains("Character 'H'"));
        assert!(parse("MMEEyy", Kind::Date, "x", true).unwrap_err().contains("Character 'E'"));
        assert!(parse("MMddyyeee", Kind::Date, "x", true).unwrap_err().contains("presentation of digits"));
        assert!(parse("eMyy", Kind::Date, "x", true).is_ok());
    }

    #[test]
    fn time_zones() {
        let parse = |v| parse_time_zone(v, true);
        assert_eq!(parse(""), Ok(None));
        for (v, minutes) in [("UTC", 0), ("UTC-8", -480), ("UTC+05:30", 330), ("UTC-01:30:15", -90)] {
            assert_eq!(parse(v), Ok(Some(TimeZone::Offset(minutes))), "{v}");
        }
        assert!(matches!(parse("America/New_York"), Ok(Some(TimeZone::Iana(_, Daylight::ByDate)))));
        for v in ["UTC+", "UTC+20", "UTC+1:5", "UTC+1:60", "UTC+1:00:00:00", "UTC++1", "Europe/Atlantis", "5 o'clock"] {
            assert!(parse(v).is_err(), "{v}");
        }
    }
}
