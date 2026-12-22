//! Qualified names and namespace scopes.

use std::collections::BTreeMap;
use std::fmt;

/// An expanded XML name: namespace URI (empty string means "no namespace") plus local name.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct QName {
    pub ns: String,
    pub local: String,
}

impl QName {
    pub fn new(ns: impl Into<String>, local: impl Into<String>) -> Self {
        QName { ns: ns.into(), local: local.into() }
    }

    /// A name in no namespace.
    pub fn local(local: impl Into<String>) -> Self {
        QName { ns: String::new(), local: local.into() }
    }

    pub fn has_ns(&self) -> bool {
        !self.ns.is_empty()
    }

    /// The name with its namespace, also when the namespace is empty: `{}local`.
    pub fn expanded(&self) -> String {
        format!("{{{}}}{}", self.ns, self.local)
    }
}

impl fmt::Debug for QName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl fmt::Display for QName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ns.is_empty() { write!(f, "{}", self.local) } else { write!(f, "{{{}}}{}", self.ns, self.local) }
    }
}

/// Well-known namespace URIs.
pub mod ns {
    pub const XSD: &str = "http://www.w3.org/2001/XMLSchema";
    pub const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
    pub const DFDL: &str = "http://www.ogf.org/dfdl/dfdl-1.0/";
    pub const DFDLX: &str = "http://www.ogf.org/dfdl/dfdl-1.0/extensions";
    pub const DAF: &str = "urn:ogf:dfdl:2013:imp:daffodil.apache.org:2018:ext";
    pub const DAF_INT: &str = "urn:ogf:dfdl:2013:imp:daffodil.apache.org:2018:int";
    pub const FN: &str = "http://www.w3.org/2005/xpath-functions";
    pub const MATH: &str = "http://www.w3.org/2005/xpath-functions/math";
    pub const XML: &str = "http://www.w3.org/XML/1998/namespace";
    pub const TDML: &str = "http://www.ibm.com/xmlns/dfdl/testData";
}

/// The namespace bindings in scope at some point of a schema document.
///
/// The empty prefix `""` holds the default namespace, if one is declared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamespaceScope {
    bindings: BTreeMap<String, String>,
}

impl NamespaceScope {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn bind(&mut self, prefix: impl Into<String>, uri: impl Into<String>) {
        self.bindings.insert(prefix.into(), uri.into());
    }

    /// Looks up the namespace URI for a prefix. The prefix `xml` is always bound.
    pub fn lookup(&self, prefix: &str) -> Option<&str> {
        if prefix == "xml" {
            return Some(ns::XML);
        }
        self.bindings.get(prefix).map(String::as_str)
    }

    /// The default namespace (bound to the empty prefix), if any and not empty.
    pub fn default_ns(&self) -> Option<&str> {
        self.bindings.get("").map(String::as_str).filter(|s| !s.is_empty())
    }

    /// Finds a prefix that is bound to the given URI.
    pub fn prefix_for(&self, uri: &str) -> Option<&str> {
        self.bindings.iter().find(|(p, u)| u.as_str() == uri && !p.is_empty()).map(|(p, _)| p.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.bindings.iter().map(|(p, u)| (p.as_str(), u.as_str()))
    }

    /// Resolves a lexical QName such as `ex:foo` into an expanded name.
    /// Unprefixed names take the default namespace when `use_default` is true.
    pub fn resolve(&self, lexical: &str, use_default: bool) -> Result<QName, String> {
        let lexical = lexical.trim();
        let valid = match lexical.split_once(':') {
            Some((prefix, local)) => is_ncname(prefix) && is_ncname(local),
            None => is_ncname(lexical),
        };
        if !valid {
            return Err(format!("The value '{lexical}' is not a valid QName"));
        }
        match lexical.split_once(':') {
            Some((prefix, local)) => match self.lookup(prefix) {
                Some(uri) => Ok(QName::new(uri, local)),
                None => Err(format!("The prefix '{prefix}' of the name '{lexical}' is not bound to a namespace")),
            },
            None => {
                let ns = if use_default { self.default_ns().unwrap_or("") } else { "" };
                Ok(QName::new(ns, lexical))
            }
        }
    }
}

/// Whether a name is an NCName of Namespaces in XML 1.0: an XML name without colons.
/// Characters outside ASCII are accepted without checking their class.
pub fn is_ncname(s: &str) -> bool {
    let mut chars = s.chars();
    let first_ok = chars.next().is_some_and(|c| c == '_' || c.is_alphabetic() || !c.is_ascii());
    first_ok && chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.') || !c.is_ascii())
}
