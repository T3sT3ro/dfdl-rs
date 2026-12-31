//! DFDL string literals (spec 6.3.1 and Appendix C): entities, character classes and
//! byte values.

use std::fmt;

/// One part of a DFDL string literal used as markup (a delimiter or a nil value).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LiteralPart {
    /// A literal character, after entity decoding.
    Char(char),
    /// `%#rHH;`: a raw byte, matched against the data before character decoding.
    Byte(u8),
    /// `%NL;`: CR, LF, CRLF, NEL or LS.
    Nl,
    /// `%WSP;`: exactly one whitespace character.
    Wsp,
    /// `%WSP*;`: zero or more whitespace characters.
    WspStar,
    /// `%WSP+;`: one or more whitespace characters.
    WspPlus,
}

/// A DFDL string literal: a sequence of parts, or the empty string `%ES;`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Literal {
    /// Empty only for `%ES;`.
    pub parts: Vec<LiteralPart>,
}

impl Literal {
    /// Whether `text` is exactly this literal. The whitespace classes match DFDL whitespace,
    /// and %NL; matches a line ending. Raw bytes never match text.
    pub fn matches_text(&self, text: &str, ignore_case: bool) -> bool {
        fn go(parts: &[LiteralPart], t: &[char], ci: bool) -> bool {
            let Some((first, rest)) = parts.split_first() else { return t.is_empty() };
            let ws = |n: usize| t.iter().take(n).all(|c| is_dfdl_whitespace(*c));
            match first {
                LiteralPart::Char(c) => t
                    .first()
                    .is_some_and(|d| (d == c || ci && d.to_lowercase().eq(c.to_lowercase())) && go(rest, &t[1..], ci)),
                LiteralPart::Byte(_) => false,
                LiteralPart::Nl => {
                    (t.starts_with(&['\r', '\n']) && go(rest, &t[2..], ci))
                        || t.first().is_some_and(|d| matches!(d, '\r' | '\n' | '\u{85}' | '\u{2028}'))
                            && go(rest, &t[1..], ci)
                }
                LiteralPart::Wsp => !t.is_empty() && ws(1) && go(rest, &t[1..], ci),
                LiteralPart::WspStar | LiteralPart::WspPlus => {
                    let min = usize::from(*first == LiteralPart::WspPlus);
                    let max = t.iter().take_while(|c| is_dfdl_whitespace(**c)).count();
                    (min..=max).rev().any(|n| go(rest, &t[n..], ci))
                }
            }
        }
        let t: Vec<char> = text.chars().collect();
        go(&self.parts, &t, ignore_case)
    }

    /// True for `%ES;`.
    pub fn is_es(&self) -> bool {
        self.parts.is_empty()
    }

    /// The entity of a literal that can match zero characters: `%ES;` or `%WSP*;` on its own.
    pub fn zero_length_entity(&self) -> Option<&'static str> {
        match self.parts.as_slice() {
            [] => Some("ES"),
            [LiteralPart::WspStar] => Some("WSP*"),
            _ => None,
        }
    }

    /// The character class entities in the literal, for properties that do not allow them.
    pub fn class_names(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> = self
            .parts
            .iter()
            .filter_map(|p| match p {
                LiteralPart::Nl => Some("%NL;"),
                LiteralPart::Wsp => Some("%WSP;"),
                LiteralPart::WspStar => Some("%WSP*;"),
                LiteralPart::WspPlus => Some("%WSP+;"),
                _ => None,
            })
            .collect();
        if self.is_es() {
            names.push("%ES;");
        }
        names
    }

    /// True if the literal can match zero characters (`%ES;` or only `%WSP*;`).
    pub fn can_match_empty(&self) -> bool {
        self.parts.iter().all(|p| *p == LiteralPart::WspStar)
    }

    /// The text that unparsing writes for this literal (spec 6.3.1, Table 5).
    pub fn unparse_text(&self, output_new_line: &str) -> String {
        let mut s = String::new();
        for p in &self.parts {
            match p {
                LiteralPart::Char(c) => s.push(*c),
                LiteralPart::Byte(b) => s.push(*b as char),
                LiteralPart::Nl => s.push_str(output_new_line),
                LiteralPart::Wsp | LiteralPart::WspPlus => s.push(' '),
                LiteralPart::WspStar => {}
            }
        }
        s
    }
}

impl fmt::Display for Literal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.parts.is_empty() {
            return f.write_str("%ES;");
        }
        for p in &self.parts {
            match p {
                LiteralPart::Char('%') => f.write_str("%%")?,
                LiteralPart::Char(c) if c.is_whitespace() || c.is_control() => write!(f, "%#x{:02X};", *c as u32)?,
                LiteralPart::Char(c) => write!(f, "{c}")?,
                LiteralPart::Byte(b) => write!(f, "%#r{b:02X};")?,
                LiteralPart::Nl => f.write_str("%NL;")?,
                LiteralPart::Wsp => f.write_str("%WSP;")?,
                LiteralPart::WspStar => f.write_str("%WSP*;")?,
                LiteralPart::WspPlus => f.write_str("%WSP+;")?,
            }
        }
        Ok(())
    }
}

/// Which kinds of entity a property allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntityRules {
    pub allow_char_classes: bool,
    pub allow_es: bool,
    pub allow_bytes: bool,
}

impl EntityRules {
    /// Rules for delimiters: character classes and %ES; are allowed.
    pub const DELIMITER: EntityRules = EntityRules { allow_char_classes: true, allow_es: true, allow_bytes: true };
    /// Rules for plain text values such as pad characters.
    pub const PLAIN: EntityRules = EntityRules { allow_char_classes: false, allow_es: false, allow_bytes: true };
    /// Rules for the strings of an escape scheme (spec 13.2.1): only characters.
    pub const ESCAPE: EntityRules = EntityRules { allow_char_classes: false, allow_es: false, allow_bytes: false };
}

/// Maps a DFDL entity mnemonic to its character (spec Table 4).
pub fn named_entity(name: &str) -> Option<char> {
    const NAMES: [&str; 32] = [
        "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "HT", "LF", "VT", "FF", "CR", "SO", "SI", "DLE",
        "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB", "ESC", "FS", "GS", "RS", "US",
    ];
    if let Some(i) = NAMES.iter().position(|n| *n == name) {
        return char::from_u32(i as u32);
    }
    Some(match name {
        "SP" => ' ',
        "DEL" => '\u{7F}',
        "NBSP" => '\u{A0}',
        "NEL" => '\u{85}',
        "LS" => '\u{2028}',
        _ => return None,
    })
}

/// Checks the dfdl:terminator of an element whose length is found by scanning for
/// delimiters. `%ES;` or `%WSP*;` on its own matches zero characters, so it could not end the
/// content (spec 12.2).
pub fn check_delimited_terminator(list: &[Literal]) -> Result<(), String> {
    match list.iter().find_map(Literal::zero_length_entity) {
        Some(entity) => Err(format!(
            "In dfdl:terminator, the {entity} entity cannot appear on its own when dfdl:lengthKind=\"delimited\""
        )),
        None => Ok(()),
    }
}

/// True for the characters that `%WSP;` matches (spec Table 5).
pub fn is_dfdl_whitespace(c: char) -> bool {
    matches!(c,
        '\u{09}'..='\u{0D}' | '\u{20}' | '\u{85}' | '\u{A0}' | '\u{1680}' | '\u{180E}'
        | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

/// Parses one DFDL string literal (no surrounding whitespace splitting).
pub fn parse_literal(s: &str, rules: EntityRules) -> Result<Literal, String> {
    let mut parts = Vec::new();
    let mut rest = s;
    while let Some(pos) = rest.find('%') {
        parts.extend(rest[..pos].chars().map(LiteralPart::Char));
        let after = &rest[pos + 1..];
        if let Some(r) = after.strip_prefix('%') {
            parts.push(LiteralPart::Char('%'));
            rest = r;
            continue;
        }
        let end = after.find(';').ok_or_else(|| format!("Invalid DFDL Entity (%{after}) found in \"{s}\""))?;
        let name = &after[..end];
        rest = &after[end + 1..];
        let invalid = || format!("Invalid DFDL Entity (%{name};) found in \"{s}\"");
        let part = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
            let cp = u32::from_str_radix(hex, 16).map_err(|_| invalid())?;
            LiteralPart::Char(char::from_u32(cp).ok_or_else(invalid)?)
        } else if let Some(hex) = name.strip_prefix("#r") {
            if hex.len() != 2 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(invalid());
            }
            if !rules.allow_bytes {
                return Err(format!("DFDL Byte Entity (%{name};) is not allowed here"));
            }
            LiteralPart::Byte(u8::from_str_radix(hex, 16).map_err(|_| invalid())?)
        } else if let Some(dec) = name.strip_prefix('#') {
            let cp: u32 = dec.parse().map_err(|_| invalid())?;
            LiteralPart::Char(char::from_u32(cp).ok_or_else(invalid)?)
        } else {
            match name {
                "NL" | "WSP" | "WSP*" | "WSP+" if !rules.allow_char_classes => {
                    return Err(format!("Character class entity '%{name};' is not allowed here"));
                }
                "NL" => LiteralPart::Nl,
                "WSP" => LiteralPart::Wsp,
                "WSP*" => LiteralPart::WspStar,
                "WSP+" => LiteralPart::WspPlus,
                "ES" => {
                    if !rules.allow_es {
                        return Err("The entity '%ES;' is not allowed here".into());
                    }
                    // Next to other characters, %ES; adds nothing.
                    continue;
                }
                _ => LiteralPart::Char(named_entity(name).ok_or_else(invalid)?),
            }
        };
        parts.push(part);
    }
    parts.extend(rest.chars().map(LiteralPart::Char));
    if parts.is_empty() {
        if s.contains("%ES;") {
            return Ok(Literal { parts });
        }
        let entity = if rules.allow_es { "; use %ES;" } else { "" };
        return Err(format!("A DFDL string literal must not be empty{entity}"));
    }
    if parts.len() == 1 && parts[0] == LiteralPart::WspStar && !rules.allow_es {
        return Err("'%WSP*;' cannot be used alone here".into());
    }
    Ok(Literal { parts })
}

/// Parses a whitespace-separated list of DFDL string literals, such as a separator list.
/// An empty or all-whitespace value gives an empty list.
pub fn parse_literal_list(s: &str, rules: EntityRules) -> Result<Vec<Literal>, String> {
    s.split_whitespace().map(|t| parse_literal(t, rules)).collect()
}

/// Decodes a DFDL string literal into plain text, as for dfdl:textStringPadCharacter or
/// dfdl:decodeDFDLEntities. Character classes are not allowed.
pub fn decode_text(s: &str) -> Result<String, String> {
    decode_text_with(s, EntityRules::PLAIN)
}

/// Decodes a DFDL string literal into plain text with the given rules, which must not allow
/// character classes.
pub fn decode_text_with(s: &str, rules: EntityRules) -> Result<String, String> {
    let lit = parse_literal(s, rules)?;
    Ok(lit
        .parts
        .iter()
        .map(|p| match p {
            LiteralPart::Char(c) => *c,
            LiteralPart::Byte(b) => *b as char,
            _ => unreachable!(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities() {
        let l = parse_literal("%WSP*;//%#x2C;%%%CR;%LF;", EntityRules::DELIMITER).unwrap();
        use LiteralPart::*;
        assert_eq!(l.parts, vec![WspStar, Char('/'), Char('/'), Char(','), Char('%'), Char('\r'), Char('\n')]);
        assert!(parse_literal("%ES;", EntityRules::DELIMITER).unwrap().is_es());
        assert!(parse_literal("%BOGUS;", EntityRules::DELIMITER).is_err());
        assert_eq!(parse_literal_list(", %HT;", EntityRules::DELIMITER).unwrap().len(), 2);
        assert_eq!(decode_text("%SP;").unwrap(), " ");
    }

    #[test]
    fn matches_text() {
        let l = parse_literal("Z%WSP*;Z%WSP+;z", EntityRules::DELIMITER).unwrap();
        assert!(l.matches_text("ZZ z", false));
        assert!(l.matches_text("Z  Z\tz", false));
        assert!(!l.matches_text("Z Zz", false));
        assert!(!l.matches_text("ZZ Z", false));
        assert!(l.matches_text("zz Z", true));
        let nl = parse_literal("a%NL;", EntityRules::DELIMITER).unwrap();
        assert!(nl.matches_text("a\r\n", false) && nl.matches_text("a\n", false));
    }
}
