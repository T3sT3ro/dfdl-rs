//! Splits the text of an expression into tokens.
//!
//! Keywords such as `and`, `div` or `if` are returned as names; the parser decides from
//! their position whether they are operators or element names, as XPath requires.

use crate::ExprError;

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    /// An integer literal such as `42`.
    Integer(String),
    /// A decimal literal such as `4.2` or `.5`.
    Decimal(String),
    /// A double literal with an exponent, such as `1e3` or `0E0`.
    Double(String),
    /// A string literal, with its doubled quotes already replaced by single ones.
    Str(String),
    /// A name, possibly prefixed: `ex:a` gives `Name(Some("ex"), "a")`.
    Name(Option<String>, String),
    Dollar,
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Slash,
    DoubleSlash,
    Dot,
    DotDot,
    ColonColon,
    At,
    Star,
    Plus,
    Minus,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    /// `|`, the union operator, which DFDL does not support.
    Pipe,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    /// The byte offset of the token in the expression text.
    pub pos: usize,
}

impl TokenKind {
    /// The token as it would appear in the source, for error messages.
    pub fn describe(&self) -> String {
        use TokenKind::*;
        match self {
            Integer(s) | Decimal(s) | Double(s) => s.clone(),
            Str(s) => format!("'{s}'"),
            Name(Some(p), l) => format!("{p}:{l}"),
            Name(None, l) => l.clone(),
            Dollar => "$".into(),
            LParen => "(".into(),
            RParen => ")".into(),
            LBracket => "[".into(),
            RBracket => "]".into(),
            Comma => ",".into(),
            Slash => "/".into(),
            DoubleSlash => "//".into(),
            Dot => ".".into(),
            DotDot => "..".into(),
            ColonColon => "::".into(),
            At => "@".into(),
            Star => "*".into(),
            Plus => "+".into(),
            Minus => "-".into(),
            Eq => "=".into(),
            Ne => "!=".into(),
            Lt => "<".into(),
            Le => "<=".into(),
            Gt => ">".into(),
            Ge => ">=".into(),
            Pipe => "|".into(),
        }
    }
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '\u{B7}')
}

fn syntax_error(text: &str, pos: usize, what: &str) -> ExprError {
    ExprError::static_err(format!("Syntax error in expression '{}' at offset {pos}: {what}", text.trim()))
}

/// Splits an expression into tokens. Whitespace and XPath comments `(: ... :)` are skipped.
pub fn tokenize(text: &str) -> Result<Vec<Token>, ExprError> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let at = |i: usize| chars.get(i).map(|&(_, c)| c);
    let offset = |i: usize| chars.get(i).map_or(text.len(), |&(p, _)| p);
    let mut tokens = Vec::new();
    let mut i = 0;
    while let Some(c) = at(i) {
        let pos = offset(i);
        let mut push = |kind: TokenKind, len: usize, i: &mut usize| {
            tokens.push(Token { kind, pos });
            *i += len;
        };
        match c {
            c if c.is_whitespace() => i += 1,
            '(' if at(i + 1) == Some(':') => {
                // A comment, which may be nested.
                let mut depth = 0usize;
                loop {
                    match (at(i), at(i + 1)) {
                        (Some('('), Some(':')) => {
                            depth += 1;
                            i += 2;
                        }
                        (Some(':'), Some(')')) => {
                            depth -= 1;
                            i += 2;
                            if depth == 0 {
                                break;
                            }
                        }
                        (Some(_), _) => i += 1,
                        (None, _) => return Err(syntax_error(text, pos, "unterminated comment")),
                    }
                }
            }
            '(' => push(TokenKind::LParen, 1, &mut i),
            ')' => push(TokenKind::RParen, 1, &mut i),
            '[' => push(TokenKind::LBracket, 1, &mut i),
            ']' => push(TokenKind::RBracket, 1, &mut i),
            ',' => push(TokenKind::Comma, 1, &mut i),
            '$' => push(TokenKind::Dollar, 1, &mut i),
            '@' => push(TokenKind::At, 1, &mut i),
            '*' => push(TokenKind::Star, 1, &mut i),
            '+' => push(TokenKind::Plus, 1, &mut i),
            '-' => push(TokenKind::Minus, 1, &mut i),
            '|' => push(TokenKind::Pipe, 1, &mut i),
            '=' => push(TokenKind::Eq, 1, &mut i),
            '!' if at(i + 1) == Some('=') => push(TokenKind::Ne, 2, &mut i),
            '<' if at(i + 1) == Some('=') => push(TokenKind::Le, 2, &mut i),
            '>' if at(i + 1) == Some('=') => push(TokenKind::Ge, 2, &mut i),
            '<' if at(i + 1) == Some('<') => return Err(syntax_error(text, pos, "the '<<' operator is not supported")),
            '>' if at(i + 1) == Some('>') => return Err(syntax_error(text, pos, "the '>>' operator is not supported")),
            '<' => push(TokenKind::Lt, 1, &mut i),
            '>' => push(TokenKind::Gt, 1, &mut i),
            '/' if at(i + 1) == Some('/') => push(TokenKind::DoubleSlash, 2, &mut i),
            '/' => push(TokenKind::Slash, 1, &mut i),
            ':' if at(i + 1) == Some(':') => push(TokenKind::ColonColon, 2, &mut i),
            '.' if at(i + 1) == Some('.') => push(TokenKind::DotDot, 2, &mut i),
            '.' if at(i + 1).is_some_and(|c| c.is_ascii_digit()) => {
                let (kind, len) = lex_number(&chars[i..]);
                push(kind, len, &mut i);
            }
            '.' => push(TokenKind::Dot, 1, &mut i),
            '\'' | '"' => {
                let quote = c;
                let mut s = String::new();
                let mut j = i + 1;
                loop {
                    match at(j) {
                        None => return Err(syntax_error(text, pos, "unterminated string literal")),
                        Some(q) if q == quote => {
                            if at(j + 1) == Some(quote) {
                                s.push(quote);
                                j += 2;
                            } else {
                                j += 1;
                                break;
                            }
                        }
                        Some(other) => {
                            s.push(other);
                            j += 1;
                        }
                    }
                }
                push(TokenKind::Str(s), j - i, &mut i);
            }
            c if c.is_ascii_digit() => {
                let (kind, len) = lex_number(&chars[i..]);
                push(kind, len, &mut i);
            }
            c if is_name_start(c) => {
                let mut j = i + 1;
                while at(j).is_some_and(is_name_char) {
                    j += 1;
                }
                let first: String = chars[i..j].iter().map(|&(_, c)| c).collect();
                // A QName is `prefix:local` with no whitespace around the colon.
                if at(j) == Some(':') && at(j + 1).is_some_and(is_name_start) {
                    let mut k = j + 2;
                    while at(k).is_some_and(is_name_char) {
                        k += 1;
                    }
                    let local: String = chars[j + 1..k].iter().map(|&(_, c)| c).collect();
                    push(TokenKind::Name(Some(first), local), k - i, &mut i);
                } else if at(j) == Some(':') && at(j + 1) == Some('*') {
                    return Err(syntax_error(text, pos, "wildcards ('prefix:*') are not supported"));
                } else {
                    push(TokenKind::Name(None, first), j - i, &mut i);
                }
            }
            other => return Err(syntax_error(text, pos, &format!("unexpected character '{other}'"))),
        }
    }
    Ok(tokens)
}

/// Lexes a numeric literal at the start of `chars`. Returns the token and its length in chars.
fn lex_number(chars: &[(usize, char)]) -> (TokenKind, usize) {
    let at = |i: usize| chars.get(i).map(|&(_, c)| c);
    let mut i = 0;
    let mut has_dot = false;
    while at(i).is_some_and(|c| c.is_ascii_digit()) {
        i += 1;
    }
    if at(i) == Some('.') && at(i + 1) != Some('.') {
        has_dot = true;
        i += 1;
        while at(i).is_some_and(|c| c.is_ascii_digit()) {
            i += 1;
        }
    }
    let mut has_exp = false;
    if matches!(at(i), Some('e' | 'E')) {
        let mut j = i + 1;
        if matches!(at(j), Some('+' | '-')) {
            j += 1;
        }
        if at(j).is_some_and(|c| c.is_ascii_digit()) {
            while at(j).is_some_and(|c| c.is_ascii_digit()) {
                j += 1;
            }
            has_exp = true;
            i = j;
        }
    }
    let text: String = chars[..i].iter().map(|&(_, c)| c).collect();
    let kind = if has_exp {
        TokenKind::Double(text)
    } else if has_dot {
        TokenKind::Decimal(text)
    } else {
        TokenKind::Integer(text)
    };
    (kind, i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenKind::*;

    fn kinds(s: &str) -> Vec<TokenKind> {
        tokenize(s).unwrap().into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn numbers() {
        assert_eq!(
            kinds("42 4.2 .5 5. 1e3 2.5E-2"),
            vec![
                Integer("42".into()),
                Decimal("4.2".into()),
                Decimal(".5".into()),
                Decimal("5.".into()),
                Double("1e3".into()),
                Double("2.5E-2".into()),
            ]
        );
    }

    #[test]
    fn strings_with_doubled_quotes() {
        assert_eq!(
            kinds(r#"'it''s' "say ""hi""" '}'"#),
            vec![Str("it's".into()), Str("say \"hi\"".into()), Str("}".into()),]
        );
    }

    #[test]
    fn names_paths_and_axes() {
        assert_eq!(
            kinds("../ex:a[2]/child::b"),
            vec![
                DotDot,
                Slash,
                Name(Some("ex".into()), "a".into()),
                LBracket,
                Integer("2".into()),
                RBracket,
                Slash,
                Name(None, "child".into()),
                ColonColon,
                Name(None, "b".into()),
            ]
        );
        assert_eq!(
            kinds("fn:string-length($ex:v)"),
            vec![
                Name(Some("fn".into()), "string-length".into()),
                LParen,
                Dollar,
                Name(Some("ex".into()), "v".into()),
                RParen,
            ]
        );
    }

    #[test]
    fn operators() {
        assert_eq!(
            kinds("a!=b<=c>=d<e>f=g"),
            vec![
                Name(None, "a".into()),
                Ne,
                Name(None, "b".into()),
                Le,
                Name(None, "c".into()),
                Ge,
                Name(None, "d".into()),
                Lt,
                Name(None, "e".into()),
                Gt,
                Name(None, "f".into()),
                Eq,
                Name(None, "g".into()),
            ]
        );
        assert_eq!(kinds("1 - -2"), vec![Integer("1".into()), Minus, Minus, Integer("2".into())]);
    }

    #[test]
    fn comments_are_skipped() {
        assert_eq!(kinds("1 (: one (: nested :) :) + 2"), vec![Integer("1".into()), Plus, Integer("2".into())]);
    }

    #[test]
    fn bad_input() {
        for bad in ["!", "'abc", "a \\ b", "{ 1 }", "(: open"] {
            let e = tokenize(bad).unwrap_err();
            assert_eq!(e.kind, crate::ExprErrorKind::Static, "{bad}");
        }
    }
}
