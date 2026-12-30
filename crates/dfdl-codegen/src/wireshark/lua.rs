//! Lua source text.

use dfdl_core::Value;
use dfdl_core::num_bigint::BigInt;
use std::fmt::Write;

/// A string literal for bytes.
pub fn bytes(b: &[u8]) -> String {
    let mut out = String::from("\"");
    for (i, c) in b.iter().enumerate() {
        match c {
            b'"' | b'\\' => out.extend(['\\', *c as char]),
            b'\n' => out.push_str("\\n"),
            b' '..=b'~' => out.push(*c as char),
            // A digit after the escape would be part of it, unless it has three digits.
            _ if b.get(i + 1).is_some_and(u8::is_ascii_digit) => write!(out, "\\{c:03}").unwrap(),
            _ => write!(out, "\\{c}").unwrap(),
        }
    }
    out.push('"');
    out
}

/// A string literal.
pub fn string(s: &str) -> String {
    bytes(s.as_bytes())
}

/// The text of a comment that must stay on one line.
pub fn comment(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A table. The parts are on one line if they are short.
pub fn table(parts: &[String]) -> String {
    let len: usize = parts.iter().map(|p| p.len() + 2).sum();
    if parts.is_empty() {
        "{}".to_string()
    } else if len < 100 && !parts.iter().any(|p| p.contains('\n')) {
        format!("{{ {} }}", parts.join(", "))
    } else {
        let lines: Vec<String> = parts.iter().map(|p| format!("  {},\n", p.replace('\n', "\n  "))).collect();
        format!("{{\n{}}}", lines.concat())
    }
}

/// The integers that Lua numbers hold exactly are smaller than this.
const EXACT: u64 = 1 << 53;

/// An integer for `int`: a number, or a string of digits if a number is not exact.
pub fn integer(i: &BigInt) -> String {
    if i.magnitude() < &EXACT.into() { i.to_string() } else { format!("\"{i}\"") }
}

fn float(f: f64) -> String {
    if f.is_nan() {
        "huge - huge".to_string()
    } else if f.is_infinite() {
        if f > 0.0 { "huge" } else { "-huge" }.to_string()
    } else {
        format!("{f:?}")
    }
}

/// An expression for a value, or `None` for a calendar, which the generated code does not have.
pub fn value(v: &Value) -> Option<String> {
    Some(match v {
        Value::Integer(i) => format!("int({})", integer(i)),
        Value::String(s) | Value::AnyUri(s) => format!("str({})", string(s)),
        Value::Boolean(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        Value::HexBinary(b) => format!("hex({})", bytes(b)),
        Value::Float(f) => format!("{{ k = \"flt\", v = {} }}", float(*f as f64)),
        Value::Double(d) => format!("dbl({})", float(*d)),
        Value::Decimal(_) => {
            let digits = v.to_canonical_string();
            let number: f64 = digits.parse().ok()?;
            // The number is exact if it is a small multiple of 2^-20.
            let scaled = number * f64::from(1 << 20);
            if scaled.fract() == 0.0 && scaled.abs() < EXACT as f64 && digits.len() < 17 {
                format!("dec({digits})")
            } else {
                format!("{{ k = \"dec\", v = {digits}, s = \"{digits}\" }}")
            }
        }
        Value::Date(_) | Value::Time(_) | Value::DateTime(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals() {
        assert_eq!(string("a\"b\\\n"), r#""a\"b\\\n""#);
        assert_eq!(bytes(&[0, b'1', 0xFF, b'x']), r#""\0001\255x""#);
        assert_eq!(value(&Value::Integer((1u64 << 53).into())).unwrap(), "int(\"9007199254740992\")");
        assert_eq!(value(&Value::int(-5)).unwrap(), "int(-5)");
        assert_eq!(value(&Value::Double(f64::INFINITY)).unwrap(), "dbl(huge)");
    }
}
