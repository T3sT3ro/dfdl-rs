//! dfdl:calendarPattern (spec 13.11.1): ICU date and time patterns, and the related
//! calendar properties.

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

/// Parses dfdl:calendarTimeZone: an offset from UTC in minutes, or `None` for the empty
/// string. IANA names are not supported yet and also give `None`.
pub fn parse_time_zone(v: &str) -> Result<Option<i32>, String> {
    let v = v.trim();
    if v.is_empty() || v.contains('/') {
        return Ok(None);
    }
    let bad = || format!("Invalid dfdl:calendarTimeZone '{v}': expected UTC, UTC+hh:mm or an IANA time zone name");
    let rest = v.strip_prefix("UTC").ok_or_else(bad)?;
    if rest.is_empty() {
        return Ok(Some(0));
    }
    let sign = match rest.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return Err(bad()),
    };
    let mut parts = rest[1..].split(':');
    let h: i32 = parts.next().filter(|h| (1..=2).contains(&h.len())).and_then(|h| h.parse().ok()).ok_or_else(bad)?;
    let m: i32 = match parts.next() {
        Some(m) if m.len() == 2 => m.parse().ok().filter(|m| *m < 60).ok_or_else(bad)?,
        None => 0,
        _ => return Err(bad()),
    };
    if h > 23 || parts.next().is_some_and(|s| s.len() != 2) {
        return Err(bad());
    }
    Ok(Some(sign * (h * 60 + m)))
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
        assert_eq!(parse_time_zone(""), Ok(None));
        assert_eq!(parse_time_zone("UTC"), Ok(Some(0)));
        assert_eq!(parse_time_zone("UTC-8"), Ok(Some(-480)));
        assert_eq!(parse_time_zone("UTC+05:30"), Ok(Some(330)));
        assert!(parse_time_zone("EST").is_err());
    }
}
