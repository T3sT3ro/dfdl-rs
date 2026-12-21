use dfdl_core::infoset::Infoset;
use dfdl_core::ports::InfosetOutputter;
use dfdl_core::{QName, Value};
use std::collections::BTreeMap;

/// Maps characters that XML 1.0 cannot represent into the Unicode private use area, as
/// Daffodil does: U+0000-U+001F (except tab, LF, CR) and U+D800-U+DFFF move to U+E000 + c.
pub fn to_xml_char(c: char) -> char {
    let cp = c as u32;
    if (cp < 0x20 && !matches!(cp, 0x9 | 0xA | 0xD)) || cp == 0xFFFE || cp == 0xFFFF {
        char::from_u32(0xE000 + (cp & 0xFFF)).unwrap_or(c)
    } else {
        c
    }
}

/// The inverse of [`to_xml_char`].
pub fn from_xml_char(c: char) -> char {
    let cp = c as u32;
    if (0xE000..0xE020).contains(&cp) && !matches!(cp - 0xE000, 0x9 | 0xA | 0xD) {
        char::from_u32(cp - 0xE000).unwrap_or(c)
    } else {
        c
    }
}

fn escape(s: &str, out: &mut String) {
    for c in s.chars().map(to_xml_char) {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '\r' => out.push_str("&#xD;"),
            c => out.push(c),
        }
    }
}

/// Writes an infoset as indented XML text.
pub struct XmlInfosetWriter {
    out: String,
    depth: usize,
    prefixes: BTreeMap<String, String>,
    declared: bool,
    has_children: Vec<bool>,
    pretty: bool,
}

impl XmlInfosetWriter {
    /// `prefixes` maps namespace URIs to the prefixes to use; other namespaces get
    /// generated prefixes.
    pub fn new(prefixes: BTreeMap<String, String>, pretty: bool) -> Self {
        XmlInfosetWriter { out: String::new(), depth: 0, prefixes, declared: false, has_children: Vec::new(), pretty }
    }

    pub fn finish(self) -> String {
        self.out
    }

    fn qname(&mut self, n: &QName) -> String {
        if n.ns.is_empty() {
            return n.local.clone();
        }
        let len = self.prefixes.len();
        let p = self.prefixes.entry(n.ns.clone()).or_insert_with(|| format!("ns{}", len + 1)).clone();
        format!("{p}:{}", n.local)
    }

    fn indent(&mut self) {
        if self.pretty {
            self.out.push('\n');
            for _ in 0..self.depth {
                self.out.push_str("  ");
            }
        }
    }
}

impl InfosetOutputter for XmlInfosetWriter {
    fn start_element(&mut self, name: &QName, nilled: bool) {
        if let Some(h) = self.has_children.last_mut() {
            *h = true;
        }
        if !self.out.is_empty() {
            self.indent();
        }
        let q = self.qname(name);
        self.out.push('<');
        self.out.push_str(&q);
        if !self.declared {
            self.declared = true;
            let decls: Vec<_> = self.prefixes.iter().map(|(u, p)| format!(" xmlns:{p}=\"{u}\"")).collect();
            for d in decls {
                self.out.push_str(&d);
            }
            if nilled {
                self.out.push_str(" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"");
            }
        }
        if nilled {
            self.out.push_str(" xsi:nil=\"true\"");
        }
        self.out.push('>');
        self.depth += 1;
        self.has_children.push(false);
    }

    fn simple_value(&mut self, value: &Value) {
        let s = value.to_canonical_string();
        escape(&s, &mut self.out);
    }

    fn end_element(&mut self, name: &QName) {
        self.depth -= 1;
        if self.has_children.pop() == Some(true) {
            self.indent();
        }
        let q = self.qname(name);
        self.out.push_str("</");
        self.out.push_str(&q);
        self.out.push('>');
    }
}

/// Writes an infoset as XML. Namespace prefixes are declared on the root element.
/// `preferred` gives prefixes to use by namespace; other namespaces get `ns1`, `ns2`, ...
pub fn infoset_to_xml(infoset: &Infoset, preferred: &BTreeMap<String, String>) -> String {
    // Collect namespaces first, so that all declarations go on the root.
    let mut prefixes = BTreeMap::new();
    let mut n = 0;
    for i in 0..infoset.len() {
        let ns = &infoset.node(dfdl_core::infoset::NodeId(i as u32)).name.ns;
        if ns.is_empty() || prefixes.contains_key(ns) {
            continue;
        }
        let p = match preferred.get(ns).filter(|p| !prefixes.values().any(|q| q == *p)) {
            Some(p) => p.clone(),
            None => loop {
                n += 1;
                let p = format!("ns{n}");
                if !preferred.values().any(|q| *q == p) {
                    break p;
                }
            },
        };
        prefixes.insert(ns.clone(), p);
    }
    let mut w = XmlInfosetWriter::new(prefixes, true);
    infoset.walk(&mut w);
    w.finish()
}
