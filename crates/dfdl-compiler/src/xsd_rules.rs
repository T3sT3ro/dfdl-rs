//! Rules of XML Schema and of the DFDL subset of it (spec 5.1) that a schema document must
//! follow before its components are read: the attributes that XSD elements can have, the
//! occurrences of model groups and the content of DFDL annotations.

use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Diagnostic, QName};

/// Checks a schema document, with `schema` its xs:schema element.
pub fn check(schema: &XmlElement) -> Result<(), Diagnostic> {
    walk(schema, None)
}

fn walk(e: &XmlElement, parent: Option<&XmlElement>) -> Result<(), Diagnostic> {
    let err = |m: String| Err(Diagnostic::sde(m).with_loc(Some(e.loc.clone())));
    let kind = e.name.local.as_str();
    for a in &e.attrs {
        let allowed = match a.name.ns.as_str() {
            "" => allowed_attributes(kind).is_none_or(|names| names.contains(&a.name.local.as_str())),
            ns::XSD => false,
            _ => true,
        };
        if !allowed {
            return err(format!("The attribute '{}' is not allowed on xs:{kind}", display(&a.name)));
        }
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
        "appinfo" => {
            if is_dfdl_source(e.attr("source")) {
                for c in e.elements() {
                    // Daffodil extensions are reported later, where they are used.
                    if ![ns::DFDL, ns::DFDLX, ns::DAF].contains(&c.name.ns.as_str()) {
                        return Err(Diagnostic::sde(format!(
                            "Invalid DFDL annotation {}: an xs:appinfo with the DFDL source can only contain DFDL \
                             annotation elements",
                            display(&c.name)
                        ))
                        .with_loc(Some(c.loc.clone())));
                    }
                }
            }
            return Ok(());
        }
        "documentation" => return Ok(()),
        _ => {}
    }
    for c in e.elements() {
        if c.name.ns == ns::XSD {
            walk(c, Some(e))?;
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
