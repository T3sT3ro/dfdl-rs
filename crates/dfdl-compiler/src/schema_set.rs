//! Loading schema documents and indexing their global components.

use crate::annotations::{self, PropMap};
use dfdl_core::ports::SchemaResolver;
use dfdl_core::qname::ns;
use dfdl_core::xml::{XmlDocument, XmlElement};
use dfdl_core::{Diagnostic, QName, SchemaLoc};
use std::collections::HashMap;
use std::sync::Arc;

pub type DocId = usize;

/// One loaded schema document.
pub struct Doc {
    pub uri: Arc<str>,
    pub xml: Arc<XmlDocument>,
    /// The target namespace that components of this document get. For a document
    /// without a targetNamespace that is included (a "chameleon" include), this is the
    /// target namespace of the including document.
    pub tns: String,
    /// True if the document declares no targetNamespace of its own.
    pub chameleon: bool,
    pub element_form_qualified: bool,
    /// Properties of the dfdl:format annotation on xs:schema (with its dfdl:ref resolved
    /// later, see [`SchemaSet::default_format`]).
    pub default_format: PropMap,
}

/// A global component: the document that holds it and its XML.
#[derive(Clone)]
pub struct Global {
    pub doc: DocId,
    pub xml: Arc<XmlElement>,
}

#[derive(Default)]
pub struct SchemaSet {
    pub docs: Vec<Doc>,
    pub elements: HashMap<QName, Global>,
    /// Global elements in the order they appear, first document first.
    pub element_order: Vec<QName>,
    pub simple_types: HashMap<QName, Global>,
    pub complex_types: HashMap<QName, Global>,
    pub groups: HashMap<QName, Global>,
    pub formats: HashMap<QName, Global>,
    pub escape_schemes: HashMap<QName, Global>,
    pub variables: Vec<(QName, Global)>,
    /// The dfdlx:defineCharacterSet annotations.
    pub charset_defs: Vec<Global>,
    /// The character sets that they define, once they are checked.
    pub charsets: dfdl_io::Charsets,
    /// The problems that were found while loading, which does not stop at the first one.
    errors: Vec<Diagnostic>,
    /// Resolved default formats per document (cached).
    default_formats: HashMap<DocId, Arc<PropMap>>,
}

impl SchemaSet {
    /// Loads a document and everything that it includes or imports.
    pub fn load(resolver: &dyn SchemaResolver, main: Arc<XmlDocument>) -> Result<SchemaSet, Vec<Diagnostic>> {
        let mut set = SchemaSet::default();
        let mut seen: HashMap<(String, String), DocId> = HashMap::new();
        if let Err(d) = set.add_doc(resolver, main, None, &mut seen) {
            crate::push_error(&mut set.errors, d);
        }
        if set.errors.is_empty() { Ok(set) } else { Err(set.errors) }
    }

    fn add_doc(
        &mut self,
        resolver: &dyn SchemaResolver,
        xml: Arc<XmlDocument>,
        chameleon_tns: Option<&str>,
        seen: &mut HashMap<(String, String), DocId>,
    ) -> Result<DocId, Diagnostic> {
        let root = &xml.root;
        if !root.is(ns::XSD, "schema") {
            return Err(Diagnostic::sde(format!(
                "{} is not an XML schema: the root element is {}",
                xml.uri, root.name
            ))
            .with_loc(Some(root.loc.clone())));
        }
        crate::xsd_rules::check(root, &mut self.errors);
        let own_tns = root.attr("targetNamespace").map(str::to_string);
        let chameleon = own_tns.is_none();
        let tns = own_tns.or_else(|| chameleon_tns.map(str::to_string)).unwrap_or_default();
        let key = (xml.uri.to_string(), tns.clone());
        if let Some(id) = seen.get(&key) {
            return Ok(*id);
        }
        let id = self.docs.len();
        seen.insert(key, id);
        let default_format = annotations::schema_format(root, id)?;
        self.docs.push(Doc {
            uri: xml.uri.clone(),
            xml: xml.clone(),
            tns: tns.clone(),
            chameleon,
            element_form_qualified: root.attr("elementFormDefault") == Some("qualified"),
            default_format,
        });

        for child in root.elements() {
            if child.name.ns != ns::XSD {
                continue;
            }
            match child.name.local.as_str() {
                "include" | "import" => {
                    let Some(loc) = child.attr("schemaLocation") else {
                        if child.name.local == "import" {
                            continue; // an import without location refers to a known namespace
                        }
                        return Err(
                            Diagnostic::sde("xs:include requires a schemaLocation").with_loc(Some(child.loc.clone()))
                        );
                    };
                    let sub = resolver
                        .resolve(loc, Some(&xml.uri))
                        .map_err(|e| Diagnostic::sde(e).with_loc(Some(child.loc.clone())))?;
                    if child.name.local == "include" {
                        if let Some(t) = sub.root.attr("targetNamespace")
                            && t != tns
                        {
                            return Err(Diagnostic::sde(format!(
                                "Included schema {loc} has targetNamespace '{t}', which differs from '{tns}'"
                            ))
                            .with_loc(Some(child.loc.clone())));
                        }
                        self.add_doc(resolver, sub, Some(&tns), seen)?;
                    } else {
                        if let Some(expected) = child.attr("namespace") {
                            let actual = sub.root.attr("targetNamespace").unwrap_or("");
                            if expected != actual {
                                return Err(Diagnostic::sde(format!(
                                    "Imported schema {loc} has targetNamespace '{actual}', but the import names namespace '{expected}'"
                                ))
                                .with_loc(Some(child.loc.clone())));
                            }
                        }
                        self.add_doc(resolver, sub, None, seen)?;
                    }
                }
                _ => {}
            }
        }
        self.index_globals(id)?;
        Ok(id)
    }

    fn index_globals(&mut self, id: DocId) -> Result<(), Diagnostic> {
        let xml = self.docs[id].xml.clone();
        let tns = self.docs[id].tns.clone();
        let root = &xml.root;
        let named = |e: &XmlElement| -> Result<QName, Diagnostic> {
            let n = e.attr("name").ok_or_else(|| {
                let prefix = if e.name.ns == ns::DFDL { "dfdl" } else { "xs" };
                Diagnostic::sde(format!("The attribute 'name' must appear on {prefix}:{}", e.name.local))
                    .with_loc(Some(e.loc.clone()))
            })?;
            Ok(QName::new(tns.clone(), n.trim()))
        };
        for child in root.elements() {
            let g = Global { doc: id, xml: Arc::new(child.clone()) };
            let (table, kind): (&mut HashMap<QName, Global>, &str) =
                match (child.name.ns.as_str(), child.name.local.as_str()) {
                    (ns::XSD, "element") => {
                        let q = named(child)?;
                        if !self.elements.contains_key(&q) {
                            self.element_order.push(q.clone());
                        }
                        (&mut self.elements, "element")
                    }
                    (ns::XSD, "simpleType") => (&mut self.simple_types, "simple type"),
                    (ns::XSD, "complexType") => (&mut self.complex_types, "complex type"),
                    (ns::XSD, "group") => (&mut self.groups, "group"),
                    (ns::XSD, "annotation") => {
                        for appinfo in annotations::dfdl_appinfos(child) {
                            for a in appinfo.elements() {
                                if a.is(ns::DFDLX, "defineCharacterSet") {
                                    self.charset_defs.push(Global { doc: id, xml: Arc::new(a.clone()) });
                                    continue;
                                }
                                if a.name.ns != ns::DFDL {
                                    continue;
                                }
                                let g = Global { doc: id, xml: Arc::new(a.clone()) };
                                let (table, kind) = match a.name.local.as_str() {
                                    "defineFormat" => (&mut self.formats, "format"),
                                    "defineEscapeScheme" => (&mut self.escape_schemes, "escape scheme"),
                                    "defineVariable" => {
                                        let q = named(a)?;
                                        if self.variables.iter().any(|(n, _)| n == &q) {
                                            return Err(duplicate("variable", &q, &a.loc));
                                        }
                                        self.variables.push((q, g));
                                        continue;
                                    }
                                    _ => continue,
                                };
                                let q = named(a)?;
                                if kind == "escape scheme" && a.elements_named(ns::DFDL, "escapeScheme").count() != 1 {
                                    return Err(Diagnostic::sde(format!(
                                        "The content of dfdl:defineEscapeScheme {q} is not complete: it must \
                                         contain exactly one dfdl:escapeScheme"
                                    ))
                                    .with_loc(Some(a.loc.clone())));
                                }
                                // A document that is loaded twice defines the same names again.
                                if let Some(prev) = table.get(&q)
                                    && (prev.doc == id || !Arc::ptr_eq(&self.docs[prev.doc].xml, &self.docs[id].xml))
                                {
                                    return Err(duplicate(kind, &q, &a.loc));
                                }
                                table.insert(q, g);
                            }
                        }
                        continue;
                    }
                    _ => continue,
                };
            let q = named(child)?;
            if let Some(prev) = table.get(&q) {
                // A document that is loaded twice defines the same names again.
                let loaded_twice = prev.doc != id && Arc::ptr_eq(&self.docs[prev.doc].xml, &self.docs[id].xml);
                if !loaded_twice {
                    return Err(duplicate(kind, &q, &child.loc));
                }
            }
            table.insert(q, g);
        }
        Ok(())
    }

    /// Resolves a QName written in document `doc` at an element with the given scope.
    /// Unprefixed names use the default namespace; in a chameleon document, an unprefixed
    /// name without a default namespace takes the including namespace.
    pub fn resolve_qname(&self, doc: DocId, scope: &dfdl_core::NamespaceScope, lexical: &str) -> Result<QName, String> {
        let mut q = scope.resolve(lexical, true)?;
        let d = &self.docs[doc];
        if q.ns.is_empty() && d.chameleon && !lexical.contains(':') {
            q.ns = d.tns.clone();
        }
        Ok(q)
    }

    /// The default format of a document, with its dfdl:ref chain resolved.
    pub fn default_format(&mut self, doc: DocId) -> Result<Arc<PropMap>, Diagnostic> {
        if let Some(p) = self.default_formats.get(&doc) {
            return Ok(p.clone());
        }
        let local = self.docs[doc].default_format.clone();
        let resolved = Arc::new(annotations::resolve_refs(self, local, &mut Vec::new())?);
        self.default_formats.insert(doc, resolved.clone());
        Ok(resolved)
    }
}

fn duplicate(kind: &str, q: &QName, loc: &SchemaLoc) -> Diagnostic {
    Diagnostic::sde(format!("More than one {kind} definition has the name {q}")).with_loc(Some(loc.clone()))
}
