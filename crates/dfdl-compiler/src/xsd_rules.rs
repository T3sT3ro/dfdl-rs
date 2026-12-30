//! Rules of XML Schema and of the DFDL subset of it (spec 5.1) that a schema document must
//! follow before its components are read: the attributes that XSD elements can have, the
//! occurrences of model groups and the content of DFDL annotations.

use crate::push_error;
use dfdl_core::qname::{is_ncname, ns};
use dfdl_core::xml::XmlElement;
use dfdl_core::{Diagnostic, QName};

/// Checks a schema document, with `schema` its xs:schema element, and adds all problems to
/// `errors`.
pub fn check(schema: &XmlElement, errors: &mut Vec<Diagnostic>) {
    walk(schema, None, errors)
}

fn walk(e: &XmlElement, parent: Option<&XmlElement>, errors: &mut Vec<Diagnostic>) {
    let kind = e.name.local.as_str();
    for a in &e.attrs {
        let allowed = match a.name.ns.as_str() {
            "" => allowed_attributes(kind).is_none_or(|names| names.contains(&a.name.local.as_str())),
            ns::XSD => false,
            _ => true,
        };
        if !allowed {
            let m = format!("The attribute '{}' is not allowed on xs:{kind}", display(&a.name));
            push_error(errors, Diagnostic::sde(m).with_loc(Some(e.loc.clone())));
        }
    }
    if let Err(d) = check_element(e, parent) {
        push_error(errors, d);
    }
    if !["appinfo", "documentation"].contains(&kind) {
        for c in e.elements().filter(|c| c.name.ns == ns::XSD) {
            walk(c, Some(e), errors);
        }
    }
}

fn check_element(e: &XmlElement, parent: Option<&XmlElement>) -> Result<(), Diagnostic> {
    let err = |m: String| Err(Diagnostic::sde(m).with_loc(Some(e.loc.clone())));
    let kind = e.name.local.as_str();
    if !ELEMENTS.contains(&kind) {
        return err(format!("There is no element xs:{kind} in XML Schema"));
    }
    if let Some(name) = e.attr("name")
        && !is_ncname(name.trim())
    {
        return err(format!("The name '{name}' of xs:{kind} is not an NCName: a name must not have a prefix"));
    }
    let global = parent.is_some_and(|p| p.is(ns::XSD, "schema"));
    match kind {
        "element" if global => {
            if e.attr("name").is_none() {
                return err("A global xs:element needs the attribute 'name'".into());
            }
            for name in ["ref", "minOccurs", "maxOccurs", "form"] {
                if e.attr(name).is_some() {
                    return err(format!("The attribute '{name}' is not allowed on a global xs:element"));
                }
            }
        }
        "element" if e.attr("ref").is_some() => {
            let extra: Vec<String> = ["name", "type", "nillable", "default", "fixed", "form", "block"]
                .into_iter()
                .filter(|n| e.attr(n).is_some())
                .map(|n| format!("'{n}'"))
                .collect();
            if !extra.is_empty() {
                let noun = if extra.len() == 1 { "attribute" } else { "attributes" };
                return err(format!(
                    "The {noun} {} cannot appear on an xs:element that has the attribute 'ref'",
                    extra.join(" and ")
                ));
            }
        }
        "complexType" | "simpleType" | "group" if global && e.attr("name").is_none() => {
            return err(format!("A global xs:{kind} needs the attribute 'name'"));
        }
        // The DFDL subset allows a model group only once (spec 5.1).
        "sequence" | "choice" | "group" if !global => {
            for name in ["minOccurs", "maxOccurs"] {
                if let Some(v) = e.attr(name)
                    && v.trim() != "1"
                {
                    return err(format!(
                        "The attribute '{name}' is not allowed on xs:{kind} with the value '{v}': DFDL allows \
                         minOccurs and maxOccurs on model groups only when they are 1"
                    ));
                }
            }
            check_unique_particles(e)?;
        }
        "totalDigits" | "fractionDigits" | "length" | "minLength" | "maxLength" => {
            let (ty, min) = if kind == "totalDigits" { ("positiveInteger", 1) } else { ("nonNegativeInteger", 0) };
            let v = e.attr("value").unwrap_or("");
            if !is_integer_at_least(v, min) {
                return err(format!(
                    "The value '{v}' of the facet {kind} is not valid for its type xs:{ty}: it must be an integer of \
                     {min} or more"
                ));
            }
        }
        "appinfo" if is_dfdl_source(e.attr("source")) => {
            // Daffodil extensions are reported later, where they are used.
            let known = |c: &&XmlElement| [ns::DFDL, ns::DFDLX, ns::DAF].contains(&c.name.ns.as_str());
            if let Some(c) = e.elements().find(|c| !known(c)) {
                return Err(Diagnostic::sde(format!(
                    "Invalid DFDL annotation {}: an xs:appinfo with the DFDL source can only contain DFDL annotation \
                     elements",
                    display(&c.name)
                ))
                .with_loc(Some(c.loc.clone())));
            }
        }
        _ => {}
    }
    Ok(())
}

/// The name of an element particle: its name or the element that it references.
fn particle_name(e: &XmlElement) -> Option<&str> {
    e.attr("name").or_else(|| e.attr("ref")).map(str::trim)
}

/// The Unique Particle Attribution constraint as the DFDL subset states it (spec 5.1.1): two
/// elements with the same name cannot both be branches of a choice, and cannot be adjacent in
/// a sequence when the first has a minOccurs less than its maxOccurs.
fn check_unique_particles(group: &XmlElement) -> Result<(), Diagnostic> {
    let elements: Vec<&XmlElement> = group.elements().filter(|c| c.name.ns == ns::XSD).collect();
    let err = |e: &XmlElement, m: String| Err(Diagnostic::sde(m).with_loc(Some(e.loc.clone())));
    if group.name.local == "choice" {
        let branches: Vec<&XmlElement> = elements.into_iter().filter(|c| c.name.local == "element").collect();
        for (i, a) in branches.iter().enumerate() {
            if let Some(n) = particle_name(a)
                && let Some(b) = branches[i + 1..].iter().find(|b| particle_name(b) == Some(n))
            {
                return err(
                    b,
                    format!(
                        "Multiple elements with the name '{n}' appear in the choice model group, so a parser \
                         cannot tell which branch the data is for (Unique Particle Attribution)"
                    ),
                );
            }
        }
    } else {
        // Only particles count, so annotations are skipped.
        let particles: Vec<&XmlElement> = elements.into_iter().filter(|c| c.name.local != "annotation").collect();
        for pair in particles.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if a.name.local != "element" || b.name.local != "element" {
                continue;
            }
            let (Some(n), true) = (particle_name(a), particle_name(a) == particle_name(b)) else { continue };
            let min = a.attr("minOccurs").unwrap_or("1").trim();
            let max = a.attr("maxOccurs").unwrap_or("1").trim();
            if min != max {
                return err(
                    b,
                    format!(
                        "Multiple adjacent elements with the name '{n}' appear in the sequence model group, and the \
                         first has minOccurs {min} and maxOccurs {max}, so a parser cannot tell which element the \
                         data is for (Unique Particle Attribution)"
                    ),
                );
            }
        }
    }
    Ok(())
}

/// True if `v` is the lexical form of an integer of at least `min`.
fn is_integer_at_least(v: &str, min: u32) -> bool {
    let v = v.trim();
    let (negative, digits) = match v.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, v.strip_prefix('+').unwrap_or(v)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let zero = digits.bytes().all(|b| b == b'0');
    match digits.trim_start_matches('0').parse::<u32>() {
        _ if zero => min == 0,
        _ if negative => false,
        Ok(n) => n >= min,
        // A number too large for u32.
        Err(_) => true,
    }
}

fn is_dfdl_source(src: Option<&str>) -> bool {
    src.is_some_and(|s| s.trim().starts_with("http://www.ogf.org/dfdl/"))
}

fn display(q: &QName) -> String {
    match q.ns.as_str() {
        "" => q.local.clone(),
        ns::XSD => format!("xs:{}", q.local),
        ns::DFDL => format!("dfdl:{}", q.local),
        _ => q.expanded(),
    }
}

/// The elements of XML Schema 1.1.
const ELEMENTS: &[&str] = &[
    "all",
    "alternative",
    "annotation",
    "any",
    "anyAttribute",
    "appinfo",
    "assert",
    "assertion",
    "attribute",
    "attributeGroup",
    "choice",
    "complexContent",
    "complexType",
    "defaultOpenContent",
    "documentation",
    "element",
    "enumeration",
    "explicitTimezone",
    "extension",
    "field",
    "fractionDigits",
    "group",
    "import",
    "include",
    "key",
    "keyref",
    "length",
    "list",
    "maxExclusive",
    "maxInclusive",
    "maxLength",
    "minExclusive",
    "minInclusive",
    "minLength",
    "notation",
    "openContent",
    "override",
    "pattern",
    "redefine",
    "restriction",
    "schema",
    "selector",
    "sequence",
    "simpleContent",
    "simpleType",
    "totalDigits",
    "union",
    "unique",
    "whiteSpace",
];

/// The attributes in no namespace that an XSD element can have (XSD 1.1 Part 1), or `None`
/// for elements that are not checked.
fn allowed_attributes(kind: &str) -> Option<&'static [&'static str]> {
    const FACET: &[&str] = &["fixed", "id", "value"];
    Some(match kind {
        "schema" => &[
            "attributeFormDefault",
            "blockDefault",
            "defaultAttributes",
            "elementFormDefault",
            "finalDefault",
            "id",
            "targetNamespace",
            "version",
            "xpathDefaultNamespace",
        ],
        "element" => &[
            "abstract",
            "block",
            "default",
            "final",
            "fixed",
            "form",
            "id",
            "maxOccurs",
            "minOccurs",
            "name",
            "nillable",
            "ref",
            "substitutionGroup",
            "targetNamespace",
            "type",
        ],
        "complexType" => &["abstract", "block", "defaultAttributesApply", "final", "id", "mixed", "name"],
        "simpleType" => &["final", "id", "name"],
        "sequence" | "choice" | "all" => &["id", "maxOccurs", "minOccurs"],
        "group" => &["id", "maxOccurs", "minOccurs", "name", "ref"],
        "restriction" | "extension" => &["base", "id"],
        "union" => &["id", "memberTypes"],
        "list" => &["id", "itemType"],
        "minExclusive" | "minInclusive" | "maxExclusive" | "maxInclusive" | "totalDigits" | "fractionDigits"
        | "length" | "minLength" | "maxLength" | "whiteSpace" => FACET,
        "enumeration" | "pattern" => &["id", "value"],
        "annotation" => &["id"],
        "appinfo" | "documentation" => &["source"],
        "include" | "redefine" | "override" => &["id", "schemaLocation"],
        "import" => &["id", "namespace", "schemaLocation"],
        "complexContent" => &["id", "mixed"],
        "simpleContent" => &["id"],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::is_integer_at_least;

    #[test]
    fn integer_facet_values() {
        assert!(is_integer_at_least("0", 0));
        assert!(is_integer_at_least(" +12 ", 1));
        assert!(is_integer_at_least("-0", 0));
        assert!(is_integer_at_least("99999999999999999999", 1));
        assert!(!is_integer_at_least("0", 1));
        assert!(!is_integer_at_least("-3", 0));
        assert!(!is_integer_at_least(".3", 0));
        assert!(!is_integer_at_least("", 0));
    }
}
