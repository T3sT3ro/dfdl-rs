//! DFDL regular expressions (spec 19), for dfdl:lengthPattern and dfdl:testPattern.

use std::fmt;

/// A DFDL regular expression, compiled to match at the start of a text.
#[derive(Clone)]
pub struct DfdlRegex {
    source: String,
    anchored: fancy_regex::Regex,
}

impl DfdlRegex {
    /// Compiles a pattern. DFDL allows the constructs that ICU and Java 7 share, which
    /// include look-around; the ones that only one of them has are errors (spec 19, Table 68).
    pub fn new(pattern: &str) -> Result<DfdlRegex, String> {
        let invalid = |m: String| format!("The pattern contained invalid syntax: {m}");
        check_portable(pattern).map_err(invalid)?;
        let anchored = fancy_regex::Regex::new(&format!("^(?:{pattern})")).map_err(|e| invalid(e.to_string()))?;
        Ok(DfdlRegex { source: pattern.to_string(), anchored })
    }

    /// The pattern as written in the schema.
    pub fn as_str(&self) -> &str {
        &self.source
    }

    /// The length in bytes of the match at the start of `text`, if the pattern matches there.
    pub fn match_len(&self, text: &str) -> Result<Option<usize>, String> {
        match self.anchored.find(text) {
            Ok(m) => Ok(m.map(|m| m.end())),
            Err(e) => Err(format!("Matching the pattern '{}' failed: {e}", self.source)),
        }
    }
}

impl fmt::Display for DfdlRegex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

impl fmt::Debug for DfdlRegex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DfdlRegex({:?})", self.source)
    }
}

/// Rejects the constructs of Table 68, which only ICU or only Java 7 has.
fn check_portable(pattern: &str) -> Result<(), String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                let construct = match (chars.get(i + 1), chars.get(i + 2)) {
                    (Some('N'), Some('{')) => Some("\\N{...}"),
                    (Some('X'), _) => Some("\\X"),
                    (Some('U'), _) => Some("\\Uhhhhhhhh"),
                    _ => None,
                };
                if let Some(c) = construct {
                    return Err(format!("'{c}' is not allowed in DFDL regular expressions"));
                }
                i += 2;
            }
            '(' if chars.get(i + 1) == Some(&'?') => {
                if chars.get(i + 2) == Some(&'#') {
                    return Err("comments '(?# ... )' are not allowed in DFDL regular expressions".into());
                }
                let flags: String =
                    chars[i + 2..].iter().take_while(|c| c.is_ascii_alphabetic() || **c == '-').collect();
                if let Some(f) = flags.chars().find(|f| matches!(f, 'w' | 'd' | 'u' | 'U')) {
                    return Err(format!("the flag '{f}' in '(?{flags}' is not allowed in DFDL regular expressions"));
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::DfdlRegex;

    #[test]
    fn look_around() {
        let re = DfdlRegex::new(r"\d\d(?=\D+)").unwrap();
        assert_eq!(re.match_len("12ab").unwrap(), Some(2));
        assert_eq!(re.match_len("123").unwrap(), None);
    }

    #[test]
    fn matches_at_the_start_only() {
        let re = DfdlRegex::new("b+").unwrap();
        assert_eq!(re.match_len("abb").unwrap(), None);
        assert_eq!(re.match_len("bba").unwrap(), Some(2));
    }

    #[test]
    fn constructs_of_one_dialect_are_errors() {
        for p in [r"\X", r"\Ubaadf00d", r"\N{ampersand}", "(?# note )a", "(?w-w)a", "(?d)a", "(?u-u)a", "(?U)a"] {
            let e = DfdlRegex::new(p).unwrap_err();
            assert!(e.starts_with("The pattern contained invalid syntax"), "{p}: {e}");
        }
        assert!(DfdlRegex::new(r"\\X(?i)a").is_ok());
    }
}
