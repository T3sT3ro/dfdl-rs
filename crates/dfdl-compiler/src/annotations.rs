//! Reading DFDL annotations: properties in short, attribute and element form (spec 7.1),
//! dfdl:defineFormat references (7.2) and the location of statements.

use crate::schema_set::{DocId, SchemaSet};
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Diagnostic, NamespaceScope, SchemaLoc};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A property value with the place where it was written.
#[derive(Clone, Debug)]
pub struct PropVal {
    pub value: String,
    pub loc: SchemaLoc,
    /// Namespace bindings in scope where the value was written, for QNames and expressions.
    pub scope: Arc<NamespaceScope>,
    /// The document that holds the value, for chameleon QName resolution.
    pub doc: DocId,
}

/// Properties by name. Daffodil extension properties are keyed as `dfdlx:name`.
pub type PropMap = BTreeMap<String, PropVal>;

/// The source of the xs:appinfo elements that hold DFDL annotations (spec 7).
pub const DFDL_SOURCE: &str = "http://www.ogf.org/dfdl/";

/// Like Daffodil, this also accepts longer sources, such as the DFDL namespace.
pub fn is_dfdl_source(src: Option<&str>) -> bool {
    src.is_some_and(|s| s.trim().starts_with(DFDL_SOURCE))
}

/// The `xs:appinfo` elements with a DFDL source under the `xs:annotation` children of `e`.
pub fn dfdl_appinfos(e: &XmlElement) -> Vec<&XmlElement> {
    let annotations: Vec<&XmlElement> =
        if e.is(ns::XSD, "annotation") { vec![e] } else { e.elements_named(ns::XSD, "annotation").collect() };
    annotations
        .into_iter()
        .flat_map(|a| a.elements_named(ns::XSD, "appinfo"))
        .filter(|ai| is_dfdl_source(ai.attr("source")))
        .collect()
}

/// The DFDL annotation elements (dfdl:element, dfdl:assert, ...) of a component.
pub fn dfdl_annotation_elements(e: &XmlElement) -> Vec<&XmlElement> {
    dfdl_appinfos(e).into_iter().flat_map(|ai| ai.elements().filter(|c| c.name.ns == ns::DFDL)).collect()
}

fn insert(map: &mut PropMap, name: String, v: PropVal) -> Result<(), Diagnostic> {
    // An expression gives the value of some of these properties when the data is processed.
    let value = v.value.trim();
    if let Some(values) = dfdl_core::props::property_values(&name)
        && !value.starts_with('{')
        && !values.contains(&value)
    {
        let prefix = if name.starts_with("dfdlx:") { "" } else { "dfdl:" };
        let quoted: Vec<String> = values.iter().map(|v| format!("'{v}'")).collect();
        return Err(Diagnostic::sde(format!(
            "The value '{value}' is not valid for {prefix}{name}: it must be a value from the enumeration {}",
            quoted.join(", ")
        ))
        .with_loc(Some(v.loc)));
    }
    if map.contains_key(&name) {
        return Err(Diagnostic::sde(format!(
            "Property {name} is specified more than once on the same component. Use only one of the short form, \
             the long form and the element form"
        ))
        .with_loc(Some(v.loc)));
    }
    map.insert(name, v);
    Ok(())
}

fn attr_key(a: &dfdl_core::xml::XmlAttr, attr_form: bool) -> Option<String> {
    match a.name.ns.as_str() {
        "" if attr_form => Some(a.name.local.clone()),
        ns::DFDL if !attr_form => Some(a.name.local.clone()),
        ns::DFDLX | ns::DAF => Some(format!("dfdlx:{}", a.name.local)),
        _ => None,
    }
}

/// Reads the properties of a format annotation element such as `<dfdl:element ...>` or
/// `<dfdl:format ...>`: attribute form plus element form (`<dfdl:property name="..">`).
fn read_format_element(e: &XmlElement, doc: DocId, map: &mut PropMap) -> Result<(), Diagnostic> {
    for a in &e.attrs {
        if let Some(k) = attr_key(a, true) {
            insert(map, k, PropVal { value: a.value.clone(), loc: e.loc.clone(), scope: e.scope.clone(), doc })?;
        }
    }
    for p in e.elements() {
        if p.is(ns::DFDL, "property") || p.is(ns::DFDLX, "property") || p.is(ns::DAF, "property") {
            let name = p.attr("name").ok_or_else(|| {
                Diagnostic::sde("dfdl:property requires a name attribute").with_loc(Some(p.loc.clone()))
            })?;
            let key = if p.name.ns == ns::DFDL { name.to_string() } else { format!("dfdlx:{name}") };
            if NOT_IN_ELEMENT_FORM.contains(&key.as_str()) {
                return Err(Diagnostic::sde(format!(
                    "The value '{name}' is not allowed for the name of dfdl:property: dfdl:{name} can only be \
                     specified in attribute form or short form"
                ))
                .with_loc(Some(p.loc.clone())));
            }
            insert(map, key, PropVal { value: p.text(), loc: p.loc.clone(), scope: p.scope.clone(), doc })?;
        }
    }
    if e.is(ns::DFDL, "format") {
        for name in NOT_IN_FORMAT {
            if let Some(v) = map.get(*name) {
                return Err(Diagnostic::sde(format!(
                    "dfdl:{name} is not allowed on dfdl:format, because it cannot be placed in scope. \
                     Put it on the component itself"
                ))
                .with_loc(Some(v.loc.clone())));
            }
        }
    }
    Ok(())
}

/// The properties that the spec does not allow in element form (spec 7.1.1).
const NOT_IN_ELEMENT_FORM: &[&str] = &["ref", "escapeSchemeRef", "hiddenGroupRef", "prefixLengthType"];

/// The properties that the spec does not allow in scope on a dfdl:format annotation.
const NOT_IN_FORMAT: &[&str] =
    &["inputValueCalc", "outputValueCalc", "hiddenGroupRef", "choiceDispatchKey", "choiceBranchKey"];

/// The properties of the dfdl:format annotation of an xs:schema.
pub fn schema_format(schema: &XmlElement, doc: DocId) -> Result<PropMap, Diagnostic> {
    let mut map = PropMap::new();
    for e in dfdl_annotation_elements(schema) {
        if e.name.local == "format" {
            read_format_element(e, doc, &mut map)?;
        }
    }
    Ok(map)
}

/// The local properties of a component: short form attributes on the XSD element plus the
/// long form annotation, whose name must match `kind` (element, simpleType, sequence,
/// choice or group).
pub fn component_props(e: &XmlElement, kind: &str, doc: DocId) -> Result<PropMap, Diagnostic> {
    let mut map = PropMap::new();
    for a in &e.attrs {
        if let Some(k) = attr_key(a, false) {
            insert(&mut map, k, PropVal { value: a.value.clone(), loc: e.loc.clone(), scope: e.scope.clone(), doc })?;
        }
    }
    for a in dfdl_annotation_elements(e) {
        let local = a.name.local.as_str();
        match local {
            "element" | "simpleType" | "sequence" | "choice" | "group" | "format" => {
                if local != kind {
                    return Err(Diagnostic::sde(format!(
                        "Annotation dfdl:{local} is not allowed on {}; use dfdl:{kind}",
                        describe_xsd(e)
                    ))
                    .with_loc(Some(a.loc.clone())));
                }
                read_format_element(a, doc, &mut map)?;
            }
            "assert" | "discriminator" | "setVariable" | "newVariableInstance" | "escapeScheme" => {}
            "defineFormat" | "defineVariable" | "defineEscapeScheme" => {
                return Err(Diagnostic::sde(format!("dfdl:{local} is only allowed at the top level of a schema"))
                    .with_loc(Some(a.loc.clone())));
            }
            other => {
                return Err(
                    Diagnostic::sde(format!("Unknown DFDL annotation dfdl:{other}")).with_loc(Some(a.loc.clone()))
                );
            }
        }
    }
    for p in map.values_mut() {
        p.doc = doc;
    }
    Ok(map)
}

pub fn describe_xsd(e: &XmlElement) -> String {
    match e.attr("name").or_else(|| e.attr("ref")) {
        Some(n) => format!("xs:{} {n}", e.name.local),
        None => format!("xs:{}", e.name.local),
    }
}

/// Replaces a `ref` property by the properties of the referenced dfdl:defineFormat
/// (recursively). Local properties win over referenced ones.
pub fn resolve_refs(set: &SchemaSet, mut local: PropMap, stack: &mut Vec<String>) -> Result<PropMap, Diagnostic> {
    let Some(r) = local.remove("ref") else { return Ok(local) };
    let q =
        set.resolve_qname(r.doc, &r.scope, &r.value).map_err(|e| Diagnostic::sde(e).with_loc(Some(r.loc.clone())))?;
    let key = q.to_string();
    if stack.contains(&key) {
        return Err(Diagnostic::sde(format!("The dfdl:ref references form a cycle through the format {q}"))
            .with_loc(Some(r.loc.clone())));
    }
    let g = set.formats.get(&q).ok_or_else(|| {
        Diagnostic::sde(format!("dfdl:defineFormat {q} referenced by dfdl:ref was not found"))
            .with_loc(Some(r.loc.clone()))
    })?;
    let mut inner = PropMap::new();
    let formats: Vec<&XmlElement> = g.xml.elements_named(ns::DFDL, "format").collect();
    if formats.len() != 1 {
        // A common mistake is to put the properties on dfdl:defineFormat itself.
        let misplaced: Vec<&str> = g
            .xml
            .attrs
            .iter()
            .filter(|a| a.name.ns.is_empty() && a.name.local != "name")
            .map(|a| a.name.local.as_str())
            .collect();
        let hint = if misplaced.is_empty() {
            String::new()
        } else {
            format!(
                ". The properties {} must be on the dfdl:format inside it, not on dfdl:defineFormat",
                misplaced.join(", ")
            )
        };
        return Err(Diagnostic::sde(format!("dfdl:defineFormat {q} must contain exactly one dfdl:format{hint}"))
            .with_loc(Some(g.xml.loc.clone())));
    }
    read_format_element(formats[0], g.doc, &mut inner)?;
    stack.push(key);
    let mut resolved = resolve_refs(set, inner, stack)?;
    stack.pop();
    for (k, v) in local {
        resolved.insert(k, v);
    }
    Ok(resolved)
}
