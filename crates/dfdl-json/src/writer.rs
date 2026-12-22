use dfdl_core::infoset::{Infoset, NodeId};
use dfdl_core::{PrimType, Value};

/// Writes the visible part of an infoset as indented JSON. `is_array` tells whether the
/// element declaration with an index (`Node::decl`) is an array; the consecutive occurrences
/// of an array become one JSON array.
pub fn infoset_to_json(infoset: &Infoset, is_array: &dyn Fn(u32) -> bool) -> String {
    let mut w = Writer { infoset, is_array, out: String::from("{") };
    if let Some(root) = infoset.root() {
        w.members(&[root], 1);
        w.newline(0);
    }
    w.out.push('}');
    w.out
}

struct Writer<'a> {
    infoset: &'a Infoset,
    is_array: &'a dyn Fn(u32) -> bool,
    out: String,
}

impl Writer<'_> {
    fn newline(&mut self, depth: usize) {
        self.out.push('\n');
        self.out.extend(std::iter::repeat_n("  ", depth));
    }

    /// Writes the visible elements of `kids` as the members of an object.
    fn members(&mut self, kids: &[NodeId], depth: usize) {
        let kids: Vec<NodeId> = kids.iter().copied().filter(|k| !self.infoset.node(*k).hidden).collect();
        let mut i = 0;
        while i < kids.len() {
            let n = self.infoset.node(kids[i]);
            if i > 0 {
                self.out.push(',');
            }
            self.newline(depth);
            quote(&n.name.local, &mut self.out);
            self.out.push_str(": ");
            if !(self.is_array)(n.decl) {
                self.value(kids[i], depth);
                i += 1;
                continue;
            }
            let end = (i..kids.len()).find(|j| self.infoset.node(kids[*j]).decl != n.decl).unwrap_or(kids.len());
            self.out.push('[');
            for (m, k) in kids[i..end].iter().enumerate() {
                if m > 0 {
                    self.out.push(',');
                }
                self.newline(depth + 1);
                self.value(*k, depth + 1);
            }
            self.newline(depth);
            self.out.push(']');
            i = end;
        }
    }

    fn value(&mut self, id: NodeId, depth: usize) {
        let n = self.infoset.node(id);
        if n.nilled {
            self.out.push_str("null");
        } else if n.prim.is_none() {
            if n.children.iter().all(|c| self.infoset.node(*c).hidden) {
                self.out.push_str("{}");
            } else {
                self.out.push('{');
                self.members(&n.children, depth + 1);
                self.newline(depth);
                self.out.push('}');
            }
        } else {
            scalar(n.prim, n.value.as_ref(), &mut self.out);
        }
    }
}

/// Writes a simple value. As in Daffodil, strings, binary data, URIs and calendars are JSON
/// strings, and other values are bare JSON numbers and booleans; values that are not valid
/// as such, like INF and NaN, are strings.
fn scalar(prim: Option<PrimType>, value: Option<&Value>, out: &mut String) {
    let text = value.map(Value::to_canonical_string).unwrap_or_default();
    let bare = match prim {
        Some(PrimType::String | PrimType::HexBinary | PrimType::AnyUri)
        | Some(PrimType::Date | PrimType::Time | PrimType::DateTime)
        | None => false,
        Some(PrimType::Boolean) => text == "true" || text == "false",
        Some(_) => is_number(&text),
    };
    if bare {
        out.push_str(&text);
    } else {
        quote(&text, out);
    }
}

/// True if `s` is a number in JSON syntax.
pub(crate) fn is_number(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (mantissa, exponent) = match s.find(['e', 'E']) {
        Some(i) => (&s[..i], Some(&s[i + 1..])),
        None => (s, None),
    };
    let (int, frac) = match mantissa.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (mantissa, None),
    };
    let digits = |d: &str| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit());
    digits(int)
        && (int == "0" || !int.starts_with('0'))
        && frac.is_none_or(digits)
        && exponent.is_none_or(|e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)))
}

/// Writes a JSON string.
fn quote(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use dfdl_core::QName;

    #[test]
    fn numbers() {
        for s in ["0", "-1", "12.50", "1.0E3", "2e-7"] {
            assert!(is_number(s), "{s}");
        }
        for s in ["", "01", "1.", ".5", "INF", "NaN", "-", "1e"] {
            assert!(!is_number(s), "{s}");
        }
    }

    #[test]
    fn arrays_nils_and_values() {
        let mut i = Infoset::new();
        let r = i.add(None, QName::new("urn:x", "r"), None, 0);
        for v in [1, 2] {
            let a = i.add(Some(r), QName::new("", "a"), Some(PrimType::Int), 1);
            i.node_mut(a).value = Some(Value::int(v));
        }
        let s = i.add(Some(r), QName::new("", "s"), Some(PrimType::String), 2);
        i.node_mut(s).value = Some(Value::String("say \"hi\"\n".into()));
        let n = i.add(Some(r), QName::new("", "n"), None, 3);
        i.node_mut(n).nilled = true;
        i.add(Some(r), QName::new("", "e"), None, 4);
        let json = infoset_to_json(&i, &|decl| decl == 1);
        let expected = r#"{
  "r": {
    "a": [
      1,
      2
    ],
    "s": "say \"hi\"\n",
    "n": null,
    "e": {}
  }
}"#;
        assert_eq!(json, expected);
    }
}
