use dfdl_core::QName;
use dfdl_core::infoset::InputElement;

/// A JSON value. Objects keep the order of their members and repeated names, because both
/// matter for an infoset.
enum Json {
    Object(Vec<(String, Json)>),
    Array(Vec<Json>),
    /// A string, or the text of a number or a boolean.
    Text(String),
    Null,
}

/// Reads a JSON infoset: an object with the root element as its only member. Objects are
/// complex elements, arrays hold the occurrences of an element, `null` is a nilled element,
/// and strings, numbers and booleans are the text of simple elements. The elements have no
/// namespace.
pub fn read_infoset(text: &str) -> Result<InputElement, String> {
    let mut p = Parser { s: text, i: 0 };
    p.ws();
    if !p.s[p.i..].starts_with('{') {
        return Err(p.error("Expected JSON content that begins with '{'"));
    }
    let doc = p.value()?;
    p.ws();
    if p.i < p.s.len() {
        return Err(p.error("Unexpected content after the JSON infoset"));
    }
    let Json::Object(mut members) = doc else { unreachable!("the document begins with '{{'") };
    match (members.pop(), members.is_empty()) {
        (Some((name, value @ (Json::Object(_) | Json::Text(_) | Json::Null))), true) => element(name, value),
        (None, _) => Err("The JSON infoset has no root element".to_string()),
        (Some((name, Json::Array(_))), true) => Err(format!("The root element '{name}' is an array")),
        _ => Err("The JSON infoset has more than one root element".to_string()),
    }
}

/// The elements that the member `name` of an object stands for.
fn elements(name: String, value: Json) -> Result<Vec<InputElement>, String> {
    match value {
        Json::Array(items) => items
            .into_iter()
            .map(|item| match item {
                Json::Array(_) => Err(format!("Unexpected array in the array '{name}'")),
                item => element(name.clone(), item),
            })
            .collect(),
        value => Ok(vec![element(name, value)?]),
    }
}

fn element(name: String, value: Json) -> Result<InputElement, String> {
    let mut e = InputElement { name: QName::new("", name), nil: None, text: String::new(), children: Vec::new() };
    match value {
        Json::Object(members) => {
            for (n, v) in members {
                e.children.extend(elements(n, v)?);
            }
        }
        Json::Text(t) => e.text = t,
        Json::Null => e.nil = Some("true".to_string()),
        Json::Array(_) => unreachable!("arrays are handled by `elements`"),
    }
    Ok(e)
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl Parser<'_> {
    /// An error at the current position, with its line and column.
    fn error(&self, msg: &str) -> String {
        let before = &self.s[..self.i];
        let line = before.matches('\n').count() + 1;
        let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
        format!("{msg} at line {line}, column {column} of the JSON infoset")
    }

    fn ws(&mut self) {
        let rest = &self.s[self.i..];
        self.i += rest.len() - rest.trim_start_matches([' ', '\t', '\n', '\r']).len();
    }

    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        self.ws();
        if self.peek() != Some(c) {
            return Err(self.unexpected(&format!("'{c}'")));
        }
        self.i += 1;
        Ok(())
    }

    fn unexpected(&self, expected: &str) -> String {
        match self.peek() {
            Some(c) => self.error(&format!("Expected {expected}, but found '{c}'")),
            None => self.error(&format!("Expected {expected}, but the JSON infoset ends")),
        }
    }

    fn value(&mut self) -> Result<Json, String> {
        self.ws();
        match self.peek() {
            Some('{') => {
                self.i += 1;
                let mut members = Vec::new();
                self.ws();
                if self.peek() == Some('}') {
                    self.i += 1;
                    return Ok(Json::Object(members));
                }
                loop {
                    self.ws();
                    if self.peek() != Some('"') {
                        return Err(self.unexpected("a member name"));
                    }
                    let name = self.string()?;
                    self.expect(':')?;
                    members.push((name, self.value()?));
                    self.ws();
                    match self.peek() {
                        Some(',') => self.i += 1,
                        Some('}') => {
                            self.i += 1;
                            return Ok(Json::Object(members));
                        }
                        _ => return Err(self.unexpected("',' or '}'")),
                    }
                }
            }
            Some('[') => {
                self.i += 1;
                let mut items = Vec::new();
                self.ws();
                if self.peek() == Some(']') {
                    self.i += 1;
                    return Ok(Json::Array(items));
                }
                loop {
                    items.push(self.value()?);
                    self.ws();
                    match self.peek() {
                        Some(',') => self.i += 1,
                        Some(']') => {
                            self.i += 1;
                            return Ok(Json::Array(items));
                        }
                        _ => return Err(self.unexpected("',' or ']'")),
                    }
                }
            }
            Some('"') => Ok(Json::Text(self.string()?)),
            Some(_) => {
                let rest = &self.s[self.i..];
                let word = &rest
                    [..rest.find(|c: char| matches!(c, ',' | '}' | ']') || c.is_whitespace()).unwrap_or(rest.len())];
                let v = match word {
                    "null" => Json::Null,
                    "true" | "false" => Json::Text(word.to_string()),
                    w if is_number(w) => Json::Text(w.to_string()),
                    _ => return Err(self.unexpected("a JSON value")),
                };
                self.i += word.len();
                Ok(v)
            }
            None => Err(self.unexpected("a JSON value")),
        }
    }

    /// Reads a string; the current character is its opening quote.
    fn string(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else { return Err(self.error("Unterminated string")) };
            self.i += c.len_utf8();
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let Some(e) = self.peek() else { return Err(self.error("Unterminated string")) };
                    self.i += 1;
                    match e {
                        '"' | '\\' | '/' => out.push(e),
                        'b' => out.push('\u{8}'),
                        'f' => out.push('\u{c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let hi = self.hex4()?;
                            let cp = if (0xD800..0xDC00).contains(&hi) && self.s[self.i..].starts_with("\\u") {
                                self.i += 2;
                                let lo = self.hex4()?;
                                0x10000 + ((hi - 0xD800) << 10) + (lo.wrapping_sub(0xDC00) & 0x3FF)
                            } else {
                                hi
                            };
                            out.push(char::from_u32(cp).ok_or_else(|| self.error("Invalid \\u escape"))?);
                        }
                        _ => return Err(self.error(&format!("Invalid escape '\\{e}'"))),
                    }
                }
                c if (c as u32) < 0x20 => return Err(self.error("Unescaped control character in a string")),
                c => out.push(c),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.i..self.i + 4).and_then(|h| u32::from_str_radix(h, 16).ok());
        let h = h.ok_or_else(|| self.error("Invalid \\u escape"))?;
        self.i += 4;
        Ok(h)
    }
}

/// True if `s` is a number in JSON syntax.
fn is_number(s: &str) -> bool {
    crate::writer::is_number(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_arrays_and_nils() {
        let text = r#" { "r": { "a": [1, -2.5e3], "s": "x\"\u00e9\ud83d\ude00", "n": null, "b": true, "e": {} } } "#;
        let r = read_infoset(text).unwrap();
        assert_eq!(r.name, QName::new("", "r"));
        let names: Vec<&str> = r.children.iter().map(|c| c.name.local.as_str()).collect();
        assert_eq!(names, ["a", "a", "s", "n", "b", "e"]);
        assert_eq!(r.children[1].text, "-2.5e3");
        assert_eq!(r.children[2].text, "x\"é😀");
        assert_eq!(r.children[3].nil.as_deref(), Some("true"));
        assert_eq!(r.children[4].text, "true");
        assert!(r.children[5].children.is_empty());
    }

    #[test]
    fn repeated_names_keep_their_order() {
        let r = read_infoset(r#"{"r": {"a": 1, "b": 2, "a": 3}}"#).unwrap();
        let texts: Vec<&str> = r.children.iter().map(|c| c.text.as_str()).collect();
        assert_eq!(texts, ["1", "2", "3"]);
    }

    #[test]
    fn errors() {
        assert!(read_infoset("[1]").unwrap_err().contains("begins with '{'"));
        assert!(read_infoset("{}").unwrap_err().contains("no root element"));
        assert!(read_infoset(r#"{"a": 1, "b": 2}"#).unwrap_err().contains("more than one root"));
        assert!(read_infoset(r#"{"a": [1]}"#).unwrap_err().contains("is an array"));
        let e = read_infoset("{\"r\": {\n  \"a\": tru }}").unwrap_err();
        assert_eq!(e, "Expected a JSON value, but found 't' at line 2, column 8 of the JSON infoset");
        assert!(read_infoset(r#"{"r": 1} x"#).unwrap_err().contains("after the JSON infoset"));
    }
}
