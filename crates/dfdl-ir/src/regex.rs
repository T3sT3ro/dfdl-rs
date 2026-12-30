//! DFDL regular expressions (spec 19), for dfdl:lengthPattern and dfdl:testPattern.

use regex_automata::hybrid::dfa::{Cache, DFA};
use regex_automata::util::{pool::Pool, start};
use std::fmt;
use std::sync::Arc;

/// A DFDL regular expression, compiled to match at the start of a text.
#[derive(Clone)]
pub struct DfdlRegex {
    source: String,
    anchored: fancy_regex::Regex,
    /// The pattern as an automaton, if it has no look-around, or only look-ahead at its end.
    automaton: Option<Arc<Automaton>>,
}

struct Automaton {
    dfa: DFA,
    caches: Pool<Cache, Box<dyn Fn() -> Cache + Send + Sync>>,
}

impl Automaton {
    fn new(pattern: &str) -> Option<Automaton> {
        let dfa = DFA::new(&without_last_look_ahead(pattern)).ok()?;
        let for_caches = dfa.clone();
        Some(Automaton { dfa, caches: Pool::new(Box::new(move || for_caches.create_cache())) })
    }

    /// True if the automaton stops before the end of `text`.
    fn stops_in(&self, text: &str) -> bool {
        let mut cache = self.caches.get();
        let config = start::Config::new().anchored(regex_automata::Anchored::Yes);
        let Ok(mut state) = self.dfa.start_state(&mut cache, &config) else { return false };
        for b in text.bytes() {
            match self.dfa.next_state(&mut cache, state, b) {
                Ok(next) if next.is_dead() => return true,
                Ok(next) if !next.is_quit() => state = next,
                _ => return false,
            }
        }
        false
    }
}

impl DfdlRegex {
    /// Compiles a pattern. DFDL allows the constructs that ICU and Java 7 share, which
    /// include look-around; the ones that only one of them has are errors (spec 19, Table 68).
    pub fn new(pattern: &str) -> Result<DfdlRegex, String> {
        let invalid = |m: String| format!("The pattern contained invalid syntax: {m}");
        check_portable(pattern).map_err(invalid)?;
        let anchored = fancy_regex::RegexBuilder::new(&format!("{ANCHOR}{pattern})"))
            .backtrack_limit(BACKTRACK_LIMIT)
            .build()
            .map_err(|e| invalid(describe(&e, pattern)))?;
        Ok(DfdlRegex { source: pattern.to_string(), anchored, automaton: Automaton::new(pattern).map(Arc::new) })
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

    /// True if [`is_decided`](Self::is_decided) can be true for some text.
    pub fn can_be_decided(&self) -> bool {
        self.automaton.is_some()
    }

    /// True if text after `text` cannot change the result of [`match_len`](Self::match_len).
    /// False means that it is not known.
    pub fn is_decided(&self, text: &str) -> bool {
        self.automaton.as_ref().is_some_and(|a| a.stops_in(text))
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

/// Replaces the `(?=...)` that ends a pattern with a group. The match is then longer, but both
/// patterns prefer the same way to match, and so depend on the same text.
fn without_last_look_ahead(pattern: &str) -> String {
    match pattern.split_once("(?=") {
        // The group must close at the end and not before. Of the escapes, only `\x` and `\z`
        // are recognized, because others could stand for a parenthesis.
        Some((start, end))
            if end
                .strip_suffix(')')
                .is_some_and(|e| !e.replace("\\x", "").replace("\\z", "").contains(['(', ')', '\\'])) =>
        {
            format!("{start}(?:{end}")
        }
        _ => pattern.to_string(),
    }
}

/// The text before the pattern in the compiled expression, which matches only at the start.
const ANCHOR: &str = "^(?:";

/// The most backtracking steps of one match. A lazy pattern with look-ahead, such as the ones
/// that find the end of the image data in a JPEG file, needs one step for each byte.
const BACKTRACK_LIMIT: usize = 100_000_000;

/// Describes a syntax error. Where Java names the error, the description starts with that
/// name, because DFDL patterns follow Java and ICU.
fn describe(e: &fancy_regex::Error, pattern: &str) -> String {
    use fancy_regex::{Error, ParseError};
    // The position counts from the start of the anchor.
    let at = |pos: usize| pos.saturating_sub(ANCHOR.len());
    match e {
        Error::ParseError(_, ParseError::UnclosedOpenParen) => {
            "Unclosed group: an opening parenthesis has no closing parenthesis".into()
        }
        Error::ParseError(pos, ParseError::TargetNotRepeatable) => {
            let index = at(*pos);
            let c = pattern.get(index..).and_then(|r| r.chars().next()).unwrap_or('?');
            format!("Dangling meta character '{c}' near index {index}: there is nothing before it to repeat")
        }
        _ => e.to_string(),
    }
}

/// Checks a `{` outside a character class: Java requires a quantifier `{n}`, `{n,}` or
/// `{n,m}`, while the regex crate reads other braces as literal text. Returns the index after
/// the quantifier.
fn check_quantifier(chars: &[char], start: usize) -> Result<usize, String> {
    let digits = |i: usize| chars[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    let mut i = start + 1;
    let n = digits(i);
    if n == 0 {
        return Err(format!("Illegal repetition near index {start}: '{{' must start a quantifier such as '{{2}}'"));
    }
    i += n;
    if chars.get(i) == Some(&',') {
        i += 1;
        i += digits(i);
    }
    if chars.get(i) != Some(&'}') {
        return Err(format!(
            "Unclosed counted closure near index {start}: a quantifier must have the form '{{n}}', '{{n,}}' or '{{n,m}}'"
        ));
    }
    Ok(i + 1)
}

/// Rejects the constructs of Table 68, which only ICU or only Java 7 has.
fn check_portable(pattern: &str) -> Result<(), String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    // The nesting depth of character classes.
    let mut class = 0;
    while i < chars.len() {
        match chars[i] {
            '[' => {
                class += 1;
                i += 1;
            }
            ']' if class > 0 => {
                class -= 1;
                i += 1;
            }
            '{' if class == 0 => i = check_quantifier(&chars, i)?,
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
                // Skip the braces of `\p{...}`, `\P{...}` and `\x{...}`.
                if matches!(chars.get(i - 1), Some('p' | 'P' | 'x')) && chars.get(i) == Some(&'{') {
                    i += chars[i..].iter().position(|c| *c == '}').map_or(chars.len() - i, |n| n + 1);
                }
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
    fn long_lazy_match() {
        let text = "a".repeat(3_000_000) + "b";
        assert_eq!(DfdlRegex::new("[a-z]*?(?=b)").unwrap().match_len(&text).unwrap(), Some(3_000_000));
    }

    #[test]
    fn decided_if_more_text_cannot_change_the_match() {
        let decided = |p: &str, text: &str| DfdlRegex::new(p).unwrap().is_decided(text);
        // The automaton stops one byte after the byte that ends the match.
        assert!(decided("a+", "aabb"));
        assert!(!decided("a+", "aa"));
        assert!(decided("a+", "bb"));
        assert!(decided("a{2}", "aaaa"));
        assert!(!decided("a*;|a", "aa"));
        assert!(!decided(r"a*\z", "aa"));
        // Look-ahead at the end.
        assert!(decided("a*?(?=b+[c-e])", "aabbccc"));
        assert!(!decided("a*?(?=b+[c-e])", "aabb"));
        assert!(!decided(r"a*(?=[\x00-\xFF]{2}\z)", "aaaaaa"));
        // It is not known for other look-around.
        assert!(!decided("a(?=b)b", "abc"));
        assert!(!decided("a(?!b)", "acc"));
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

    #[test]
    fn braces_must_be_quantifiers() {
        for p in ["a{2}", "a{2,}", "a{2,3}", r"a\{b", "[{}]x", r"\p{L}+", r"\x{41}"] {
            assert!(DfdlRegex::new(p).is_ok(), "{p}");
        }
        let e = |p: &str| DfdlRegex::new(p).unwrap_err();
        assert!(e("[a-z]{B}").contains("Illegal repetition near index 5"));
        assert!(e("[a-z]{1, 2}").contains("Unclosed counted closure near index 5"));
        assert!(e("*").contains("Dangling meta character '*' near index 0"));
        assert!(e("(ab").contains("Unclosed group"));
    }
}
