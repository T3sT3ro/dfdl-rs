//! dfdl:textNumberPattern (spec 13.6.1.1): an ICU DecimalFormat pattern with the DFDL
//! extensions 'V' (implied decimal point) and 'P' (decimal scaling).

/// A prefix or suffix of a subpattern.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Affix {
    /// The literal text, with quotes removed.
    pub text: String,
    /// The affix contains an unquoted '-', so matching it makes the number negative.
    pub minus: bool,
    /// 100 for an unquoted '%', 1000 for '‰', otherwise 1.
    pub divisor: u32,
}

impl Affix {
    fn literal(text: impl Into<String>) -> Affix {
        Affix { text: text.into(), minus: false, divisor: 1 }
    }
}

/// Where the pad character of a pad specifier ('*' followed by the character) goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadPosition {
    BeforePrefix,
    AfterPrefix,
    BeforeSuffix,
    AfterSuffix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pad {
    pub char: char,
    pub position: PadPosition,
}

/// A parsed number pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumberPattern {
    pub pos_prefix: Affix,
    pub pos_suffix: Affix,
    pub neg_prefix: Affix,
    pub neg_suffix: Affix,
    pub pad: Option<Pad>,
    /// The pad specifier of the negative subpattern, which places the padding of negative
    /// numbers.
    pub neg_pad: Option<Pad>,
    /// Digits between the last grouping separator and the end of the integer part
    /// (0 if the pattern has no grouping separator).
    pub grouping: u32,
    /// Digits between the last two grouping separators (0 if there is only one).
    pub secondary_grouping: u32,
    pub min_int: u32,
    /// The digits ('#' and '0') of the integer part.
    pub max_int: u32,
    pub min_frac: u32,
    pub max_frac: u32,
    pub has_decimal_point: bool,
    pub has_exponent: bool,
    /// The exponent always has a sign ("0.0E+0").
    pub exponent_plus: bool,
    /// The least number of exponent digits.
    pub min_exp_digits: u32,
    /// The width that the pad character fills (ICU format width): the characters of the
    /// positive subpattern without the pad specifier. 0 without a pad specifier.
    pub pad_width: u32,
    /// Digits after a 'V' (implied decimal point).
    pub virtual_decimals: u32,
    /// 'P' characters before the digits ("PP000": 123 means 0.00123).
    pub leading_p: u32,
    /// 'P' characters after the digits ("000PP": 123 means 12300).
    pub trailing_p: u32,
    pub significant_digits: bool,
}

/// Parses a textNumberPattern. The error describes what is wrong.
pub fn parse(pattern: &str) -> Result<NumberPattern, String> {
    let malformed = |m: &str| format!("Malformed pattern for ICU DecimalFormat: \"{pattern}\": {m}");
    let chars: Vec<char> = pattern.chars().collect();
    let mut p = Parser { chars: &chars, i: 0 };
    let pos = p.subpattern(true).map_err(|m| malformed(&m))?;
    let Some(number) = pos.number else {
        return Err(format!("The positive part of the textNumberPattern \"{pattern}\" is mandatory"));
    };
    let mut np = NumberPattern {
        neg_prefix: Affix { text: format!("-{}", pos.prefix.text), minus: true, divisor: pos.prefix.divisor },
        neg_suffix: pos.suffix.clone(),
        pos_prefix: pos.prefix,
        pos_suffix: pos.suffix,
        pad: pos.pad,
        pad_width: if pos.pad.is_some() { pos.width } else { 0 },
        ..number
    };
    if p.peek() == Some(';') {
        p.i += 1;
        // ICU ignores an empty negative subpattern.
        if p.peek().is_some() {
            let neg = p.subpattern(false).map_err(|m| malformed(&m))?;
            np.neg_prefix = neg.prefix;
            np.neg_suffix = neg.suffix;
            np.neg_pad = neg.pad;
        }
    }
    if let Some(c) = p.peek() {
        return Err(malformed(&format!("Unquoted special character '{c}' at position {}", p.i)));
    }
    Ok(np)
}

struct Subpattern {
    prefix: Affix,
    suffix: Affix,
    pad: Option<Pad>,
    number: Option<NumberPattern>,
    /// The characters of the affixes and the number part.
    width: u32,
}

struct Parser<'a> {
    chars: &'a [char],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn subpattern(&mut self, positive: bool) -> Result<Subpattern, String> {
        let mut pad = None;
        self.pad_spec(&mut pad, PadPosition::BeforePrefix)?;
        let prefix = self.affix()?;
        self.pad_spec(&mut pad, PadPosition::AfterPrefix)?;
        let start = self.i;
        let number = self.number(positive)?;
        let number_width = (self.i - start) as u32;
        self.pad_spec(&mut pad, PadPosition::BeforeSuffix)?;
        let suffix = self.affix()?;
        self.pad_spec(&mut pad, PadPosition::AfterSuffix)?;
        let width = prefix.text.chars().count() as u32 + number_width + suffix.text.chars().count() as u32;
        Ok(Subpattern { prefix, suffix, pad, number, width })
    }

    fn pad_spec(&mut self, pad: &mut Option<Pad>, position: PadPosition) -> Result<(), String> {
        if self.peek() != Some('*') {
            return Ok(());
        }
        let Some(&c) = self.chars.get(self.i + 1) else {
            return Err("The pad escape '*' must be followed by a pad character".into());
        };
        if pad.is_some() {
            return Err("Multiple pad specifiers".into());
        }
        *pad = Some(Pad { char: c, position });
        self.i += 2;
        Ok(())
    }

    /// True if a run of 'P' or 'V' at the current position belongs to the number.
    fn starts_number_with_pv(&self) -> bool {
        let mut j = self.i;
        while matches!(self.chars.get(j), Some('P' | 'V')) {
            j += 1;
        }
        matches!(self.chars.get(j), Some('0'..='9' | '#' | '@'))
    }

    fn affix(&mut self) -> Result<Affix, String> {
        let mut a = Affix::literal("");
        while let Some(c) = self.peek() {
            match c {
                '#' | '@' | ';' | '*' | '.' | ',' | '0'..='9' => break,
                'P' | 'V' if self.starts_number_with_pv() => break,
                '\'' => {
                    self.i += 1;
                    if self.peek() == Some('\'') {
                        a.text.push('\'');
                        self.i += 1;
                        continue;
                    }
                    loop {
                        match self.peek() {
                            None => return Err("Unterminated quote".into()),
                            Some('\'') if self.chars.get(self.i + 1) == Some(&'\'') => {
                                a.text.push('\'');
                                self.i += 2;
                            }
                            Some('\'') => {
                                self.i += 1;
                                break;
                            }
                            Some(q) => {
                                a.text.push(q);
                                self.i += 1;
                            }
                        }
                    }
                    continue;
                }
                '-' => a.minus = true,
                '%' => a.divisor = 100,
                '\u{2030}' => a.divisor = 1000,
                _ => {}
            }
            a.text.push(c);
            self.i += 1;
        }
        Ok(a)
    }

    /// The numeric part of a subpattern, or `None` if there is none.
    fn number(&mut self, positive: bool) -> Result<Option<NumberPattern>, String> {
        let start = self.i;
        let mut np = NumberPattern {
            pos_prefix: Affix::default(),
            pos_suffix: Affix::default(),
            neg_prefix: Affix::default(),
            neg_suffix: Affix::default(),
            pad: None,
            neg_pad: None,
            grouping: 0,
            secondary_grouping: 0,
            min_int: 0,
            max_int: 0,
            min_frac: 0,
            max_frac: 0,
            has_decimal_point: false,
            has_exponent: false,
            exponent_plus: false,
            min_exp_digits: 0,
            pad_width: 0,
            virtual_decimals: 0,
            leading_p: 0,
            trailing_p: 0,
            significant_digits: false,
        };
        let mut digits = 0u32;
        let mut since_group: Option<u32> = None;
        let mut groups: Vec<u32> = Vec::new();
        let mut after_v = false;
        // The digits and the 'V', to check the form of a pattern with 'V'.
        let mut v_digits = String::new();
        // Integer part (with 'P', 'V' and grouping).
        while let Some(c) = self.peek() {
            if matches!(c, '#' | '0'..='9' | '@' | 'V') {
                v_digits.push(c);
            }
            match c {
                '#' | '0'..='9' | '@' => {
                    if np.trailing_p > 0 {
                        return Err("'P' must be at the start or the end of the digits".into());
                    }
                    if c != '#' && c != '@' {
                        np.min_int += 1;
                    }
                    if c == '@' {
                        np.significant_digits = true;
                    }
                    digits += 1;
                    if after_v {
                        np.virtual_decimals += 1;
                    }
                    if let Some(g) = since_group.as_mut() {
                        *g += 1;
                    }
                }
                ',' => {
                    if let Some(g) = since_group {
                        groups.push(g);
                    }
                    since_group = Some(0);
                }
                'P' => {
                    if digits == 0 {
                        np.leading_p += 1;
                    } else {
                        np.trailing_p += 1;
                    }
                }
                'V' => {
                    if after_v {
                        return Err("Only one 'V' is allowed".into());
                    }
                    after_v = true;
                }
                _ => break,
            }
            self.i += 1;
        }
        np.max_int = digits - np.virtual_decimals;
        if let Some(g) = since_group {
            np.grouping = g;
            np.secondary_grouping = groups.last().copied().unwrap_or(0);
        }
        if self.peek() == Some('.') && !after_v {
            np.has_decimal_point = true;
            self.i += 1;
            while let Some(c @ ('#' | '0'..='9')) = self.peek() {
                np.max_frac += 1;
                if c != '#' {
                    np.min_frac += 1;
                }
                digits += 1;
                self.i += 1;
            }
        }
        if digits == 0 {
            if self.i > start {
                return Err("The number part has no digits".into());
            }
            return Ok(None);
        }
        if self.peek() == Some('E') {
            if np.grouping > 0 {
                return Err("Cannot have grouping separator in scientific notation".into());
            }
            self.i += 1;
            if self.peek() == Some('+') {
                np.exponent_plus = true;
                self.i += 1;
            }
            let mut exp_digits = 0;
            while let Some('0') = self.peek() {
                exp_digits += 1;
                self.i += 1;
            }
            if exp_digits == 0 && positive {
                return Err("The exponent needs at least one '0'".into());
            }
            np.has_exponent = true;
            np.min_exp_digits = exp_digits;
        }
        if np.significant_digits {
            // Spec 13.6.1.3.
            let other = [
                (np.has_decimal_point, "a decimal point"),
                (np.min_int > 0, "'0'"),
                (after_v, "'V'"),
                (np.leading_p > 0 || np.trailing_p > 0, "'P'"),
            ];
            if let Some((_, what)) = other.iter().find(|(has, _)| *has) {
                return Err(format!("A pattern with '@' cannot have {what}"));
            }
        }
        if after_v && !is_v_integer(&v_digits) {
            return Err("With 'V', the digits must be '#', then digits 0-9 then 'V' then digits 0-9; \
                        the digits after 'V' must contain only digits 0-9"
                .into());
        }
        if (np.leading_p > 0 || np.trailing_p > 0) && (after_v || np.has_decimal_point) {
            return Err("'P' cannot be used with 'V' or a decimal point".into());
        }
        Ok(Some(np))
    }
}

/// True for digits of the form '#'* '0'* 'V' '0'* (spec 13.6.1.1, vinteger), where '0'
/// stands for any digit 0-9.
fn is_v_integer(s: &str) -> bool {
    let rest = s.trim_start_matches('#');
    let Some((before, after)) = rest.split_once('V') else { return false };
    before.chars().all(|c| c.is_ascii_digit()) && after.chars().all(|c| c.is_ascii_digit()) && !after.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn affixes_and_negative_default() {
        let p = parse("'$'##0.00").unwrap();
        assert_eq!(p.pos_prefix.text, "$");
        assert_eq!(p.neg_prefix.text, "-$");
        assert!(p.neg_prefix.minus);
        assert_eq!((p.min_int, p.max_frac, p.min_frac), (1, 2, 2));
        let p = parse("## o''clock").unwrap();
        assert_eq!(p.pos_suffix.text, " o'clock");
        let p = parse("0000;").unwrap();
        assert_eq!(p.neg_prefix.text, "-");
        let p = parse("#,##0.00;(#,##0.00)").unwrap();
        assert_eq!((p.neg_prefix.text.as_str(), p.neg_suffix.text.as_str()), ("(", ")"));
        assert_eq!(p.grouping, 3);
    }

    #[test]
    fn padding() {
        let p = parse("**######;*/$###### 'is negative!'").unwrap();
        assert_eq!(p.pad, Some(Pad { char: '*', position: PadPosition::BeforePrefix }));
        assert_eq!(p.neg_prefix.text, "$");
        assert_eq!(p.neg_suffix.text, " is negative!");
        let p = parse("data:* #,###").unwrap();
        assert_eq!(p.pad, Some(Pad { char: ' ', position: PadPosition::AfterPrefix }));
        let p = parse("# Items*$").unwrap();
        assert_eq!(p.pad, Some(Pad { char: '$', position: PadPosition::AfterSuffix }));
        assert!(parse("#*").unwrap_err().contains("Malformed pattern"));
        assert!(parse("*x#*n,###").is_err());
    }

    #[test]
    fn number_part() {
        assert_eq!(parse("000V00").unwrap().virtual_decimals, 2);
        assert_eq!(parse("##0V00").unwrap().virtual_decimals, 2);
        assert!(parse("######0V0#").is_err());
        assert!(parse("##0###0V0#").is_err());
        assert_eq!(parse("PP000").unwrap().leading_p, 2);
        assert_eq!(parse("000PP").unwrap().trailing_p, 2);
        assert!(parse("##0.0#E0").unwrap().has_exponent);
        assert!(parse("##,###.##E0").unwrap_err().contains("scientific notation"));
        assert!(parse(";0000").unwrap_err().contains("positive part"));
        assert!(parse("#,##0_ERROR_###").unwrap_err().contains("Unquoted special character"));
    }
}
