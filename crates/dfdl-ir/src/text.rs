//! Text representation of simple types (spec 13.2 to 13.6, 13.9, 13.12).

use crate::Prop;
use crate::calendar_pattern;
use crate::literals::{EntityRules, Literal, LiteralPart, decode_text_with, parse_literal, parse_literal_list};
use crate::number_pattern::NumberPattern;
use crate::time_zone::TimeZone;
use dfdl_core::props::{
    CalendarPatternKind, CheckPolicy, EscapeCharacterPolicy, EscapeKind, GenerateEscape, Justification, RoundingMode,
    TextNumberRep, ZonedSignStyle,
};

#[derive(Clone, Debug, Default)]
pub struct TextRep {
    pub padding: Padding,
    /// dfdl:truncateSpecifiedLengthString (unparsing).
    pub truncate: bool,
    pub escape_scheme: Option<EscapeScheme>,
    pub number: Option<TextNumber>,
    pub boolean: Option<TextBoolean>,
    pub calendar: Option<TextCalendar>,
}

/// Padding and trimming (spec 13.2): textPadKind, textTrimKind and the justification and
/// pad character of the type.
#[derive(Clone, Debug, Default)]
pub struct Padding {
    /// The pad character, when trimming or padding applies.
    pub pad_char: Option<char>,
    /// True if the schema gives the pad character as a byte.
    pub pad_is_byte: bool,
    pub justification: Option<Justification>,
    /// textTrimKind 'padChar': remove pad characters when parsing.
    pub trim: bool,
    /// textPadKind 'padChar': add pad characters when unparsing.
    pub pad: bool,
    pub output_min_length: u64,
}

#[derive(Clone, Debug)]
pub struct EscapeScheme {
    pub kind: EscapeKind,
    pub escape_char: Option<Prop<String>>,
    pub escape_escape_char: Option<Prop<String>>,
    pub block_start: String,
    pub block_end: String,
    pub extra_escaped: Vec<char>,
    /// dfdl:escapeCharacterPolicy. With 'delimiters', the escape character only escapes
    /// in-scope terminating delimiters.
    pub policy: EscapeCharacterPolicy,
    pub generate: GenerateEscape,
}

impl EscapeScheme {
    /// True if dfdl:escapeCharacterPolicy is 'delimiters'.
    pub fn only_delimiters(&self) -> bool {
        self.policy == EscapeCharacterPolicy::Delimiters
    }
}

/// Properties of numbers with text representation (spec 13.6).
#[derive(Clone, Debug)]
pub struct TextNumber {
    pub rep: TextNumberRep,
    /// textNumberPattern as written in the schema.
    pub pattern_text: String,
    pub pattern: NumberPattern,
    pub check: CheckPolicy,
    pub base: u32,
    /// textStandardDecimalSeparator, for types that can have a fraction.
    /// Parsing accepts each of the characters, and unparsing writes the first one.
    pub decimal_separator: Option<Prop<Vec<char>>>,
    /// textStandardGroupingSeparator, if the pattern has grouping.
    pub grouping_separator: Option<Prop<char>>,
    /// textStandardExponentRep, for xs:float, xs:double and patterns with an exponent.
    pub exponent_rep: Option<Prop<String>>,
    pub infinity_rep: String,
    pub nan_rep: String,
    /// textStandardZeroRep. The whitespace classes stay, so that parsing can match them.
    pub zero_reps: Vec<Literal>,
    /// dfdl:ignoreCase: the reps and the exponent are matched without regard to case.
    pub ignore_case: bool,
    /// textNumberRounding 'explicit' with this mode and increment.
    pub rounding: Option<(RoundingMode, f64)>,
    pub zoned_sign_style: ZonedSignStyle,
}

/// textBooleanTrueRep and textBooleanFalseRep.
#[derive(Clone, Debug)]
pub struct TextBoolean {
    pub true_reps: Prop<Vec<String>>,
    pub false_reps: Prop<Vec<String>>,
    /// dfdl:ignoreCase: the reps match without regard to case.
    pub ignore_case: bool,
    /// All representations must have the same length (spec 13.9).
    pub same_length: bool,
}

/// Properties of calendars with text representation (spec 13.11, 13.12).
#[derive(Clone, Debug)]
pub struct TextCalendar {
    pub pattern_kind: CalendarPatternKind,
    pub pattern: String,
    /// The pattern split into literals and fields; empty for implicit patterns.
    pub tokens: Vec<calendar_pattern::Token>,
    pub check: CheckPolicy,
    /// dfdl:calendarTimeZone, with dfdl:calendarObserveDST.
    pub time_zone: Option<TimeZone>,
    /// dfdl:calendarFirstDayOfWeek: 1 for Sunday to 7 for Saturday.
    pub first_day_of_week: u8,
    pub days_in_first_week: u8,
    pub century_start: u8,
    /// dfdl:calendarLanguage, for the names of months and days.
    pub language: Prop<String>,
}

/// Checks the syntax of dfdl:calendarLanguage (spec 13.11):
/// `([A-Za-z]{1,8}([\-_][A-Za-z0-9]{1,8})*)`.
pub fn calendar_language(v: &str) -> Result<String, String> {
    let mut parts = v.split(['-', '_']);
    let first_ok =
        parts.next().is_some_and(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphabetic()));
    let rest_ok = parts.all(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()));
    if first_ok && rest_ok {
        Ok(v.to_string())
    } else {
        Err(format!(
            "Syntax error in the dfdl:calendarLanguage property: '{v}' is not a language identifier, which must \
             match ([A-Za-z]{{1,8}}([\\-_][A-Za-z0-9]{{1,8}})*)"
        ))
    }
}

/// Decodes the value of a property that holds plain text, such as textStandardExponentRep.
/// Character classes and byte entities are not allowed. `allow_empty` permits an empty value.
pub fn plain_text(prop: &str, v: &str, allow_empty: bool) -> Result<String, String> {
    if v.is_empty() {
        return if allow_empty { Ok(String::new()) } else { Err(format!("{prop} cannot be empty")) };
    }
    let lit = parse_literal(v, EntityRules::DELIMITER)?;
    let mut out = String::new();
    for p in &lit.parts {
        match p {
            LiteralPart::Char(c) => out.push(*c),
            LiteralPart::Byte(b) => {
                return Err(format!("DFDL Byte Entity (%#r{b:02X};) is not allowed in {prop}"));
            }
            _ => {}
        }
    }
    let classes = lit.class_names();
    if !classes.is_empty() {
        return Err(format!("{prop} contains disallowed character class(es): {}", classes.join(", ")));
    }
    Ok(out)
}

/// The value of dfdl:escapeCharacter or dfdl:escapeEscapeCharacter: exactly one character.
pub fn escape_char(v: &str) -> Result<String, String> {
    let s = decode_text_with(v.trim(), EntityRules::ESCAPE)?;
    if s.chars().count() == 1 { Ok(s) } else { Err(format!("An escape character must be 1 character, not '{s}'")) }
}

/// The value of a property that is a separator in numbers: exactly one character.
pub fn separator_char(prop: &str, v: &str) -> Result<char, String> {
    let t = plain_text(prop, v.trim(), true)?;
    let mut cs = t.chars();
    match (cs.next(), cs.next()) {
        (Some(c), None) => Ok(c),
        (None, _) => Err(format!("{prop} cannot be empty; it must be exactly 1 character")),
        _ => Err(format!("Invalid {prop} '{t}': Length of string must be exactly 1 character")),
    }
}

/// The value of textStandardDecimalSeparator: a list of single characters that are not digits.
pub fn decimal_separators(v: &str) -> Result<Vec<char>, String> {
    let prop = "textStandardDecimalSeparator";
    let one = |v| match separator_char(prop, v)? {
        c @ '0'..='9' => Err(format!("{prop} cannot be the digit '{c}'")),
        c => Ok(c),
    };
    if v.trim().is_empty() { one(v).map(|c| vec![c]) } else { v.split_whitespace().map(one).collect() }
}

/// The value of textStandardZeroRep: a list of literals, decoded to text. The whitespace
/// classes are allowed; %NL; and byte entities are not.
pub fn zero_reps(v: &str) -> Result<Vec<Literal>, String> {
    let lits = parse_literal_list(v, EntityRules::DELIMITER)?;
    if let Some(l) = lits.iter().find(|l| l.can_match_empty()) {
        return Err(format!("textStandardZeroRep contains '{l}', which can match an empty string"));
    }
    for p in lits.iter().flat_map(|l| &l.parts) {
        match p {
            LiteralPart::Byte(b) => {
                return Err(format!("DFDL Byte Entity (%#r{b:02X};) is not allowed in textStandardZeroRep"));
            }
            LiteralPart::Nl => return Err("textStandardZeroRep contains disallowed character class(es): %NL;".into()),
            _ => {}
        }
    }
    Ok(lits)
}

/// Checks that the text number properties that apply have distinct values (Daffodil
/// requires this; the spec leaves it open). Values not known until parse time are `None`.
pub fn check_distinct(
    n: &TextNumber,
    decimal: Option<&[char]>,
    grouping: Option<String>,
    exponent: Option<String>,
) -> Result<(), String> {
    let mut values: Vec<(&str, String)> = Vec::new();
    let mut add = |name, v: Option<String>| {
        if let Some(v) = v.filter(|v| !v.is_empty()) {
            values.push((name, v));
        }
    };
    for c in decimal.unwrap_or_default() {
        add("textStandardDecimalSeparator", Some(c.to_string()));
    }
    add("textStandardGroupingSeparator", grouping);
    add("textStandardExponentRep", exponent);
    let float_reps = n.decimal_separator.is_some();
    if float_reps {
        add("textStandardInfinityRep", Some(n.infinity_rep.clone()));
        add("textStandardNaNRep", Some(n.nan_rep.clone()));
    }
    for z in &n.zero_reps {
        add("textStandardZeroRep", Some(z.unparse_text("\n")));
    }
    let key = |v: &str| if n.ignore_case { v.to_lowercase() } else { v.to_string() };
    let mut clashing: Vec<&str> = Vec::new();
    for (i, (a, va)) in values.iter().enumerate() {
        for (b, vb) in values.iter().skip(i + 1) {
            if a != b && key(va) == key(vb) {
                for name in [*a, *b] {
                    if !clashing.contains(&name) {
                        clashing.push(name);
                    }
                }
            }
        }
    }
    if clashing.is_empty() {
        Ok(())
    } else {
        Err(format!("Non-distinct property values: {} must all be different", clashing.join(", ")))
    }
}

/// The value of textBooleanTrueRep or textBooleanFalseRep: a non-empty list of literals.
/// An error unless all representations of true and false have the same length.
pub fn check_boolean_lengths(true_reps: &[String], false_reps: &[String]) -> Result<(), String> {
    let mut all = true_reps.iter().chain(false_reps);
    let Some(first) = all.next() else { return Ok(()) };
    let len = |r: &String| r.chars().count();
    if let Some(other) = all.find(|r| len(r) != len(first)) {
        return Err(format!(
            "dfdl:textBooleanTrueRep and dfdl:textBooleanFalseRep must have the same length when dfdl:lengthKind \
             is 'explicit' or 'implicit' and dfdl:textPadKind or dfdl:textTrimKind is 'none', but '{first}' has {} \
             characters and '{other}' has {}",
            len(first),
            len(other)
        ));
    }
    Ok(())
}

pub fn boolean_reps(prop: &str, v: &str) -> Result<Vec<String>, String> {
    // Only characters and character entities (spec 13.9).
    let l = parse_literal_list(v, EntityRules::ESCAPE).map_err(|m| format!("Property {prop}: {m}"))?;
    if l.is_empty() {
        return Err(format!("Property {prop} must not be empty"));
    }
    Ok(l.iter().map(|x| x.unparse_text("\n")).collect())
}
