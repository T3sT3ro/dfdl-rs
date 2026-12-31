//! Finds mistakes in annotations that would have no effect, which is hard to notice:
//! `xs:appinfo` elements whose source is almost the one of DFDL, and names that dfdl-rs does
//! not know (spec 8.2.2).

use crate::annotations::{DFDL_SOURCE, dfdl_annotation_elements, is_dfdl_source};
use crate::lower::Lowerer;
use crate::props::not_recognized;
use dfdl_core::props::{annotation_attributes, similar};
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Check, Diagnostic};

/// Daffodil's name of this warning, which a schema can list in the attribute
/// `suppressSchemaDefinitionWarnings` of the annotated component.
const DAFFODIL_WARNING: &str = "appinfoDFDLSourceWrong";

/// Checks the annotations of the xs:schema elements.
pub fn check_schemas(l: &mut Lowerer) -> Result<(), Diagnostic> {
    check_format_cycles(l)?;
    let docs: Vec<_> = l.set.docs.iter().map(|d| d.xml.clone()).collect();
    for d in docs {
        check(l, &d.root)?;
        if let Some(a) = d.root.attrs.iter().find(|a| a.name.ns == ns::DFDL) {
            let m = format!(
                "The property dfdl:{} has no effect on xs:schema. Put it on a dfdl:format annotation",
                a.name.local
            );
            l.report(Check::MisplacedProperty, Diagnostic::sde(m).with_loc(Some(d.root.loc.clone())))?;
        }
        for a in dfdl_annotation_elements(&d.root) {
            let name = a.name.local.as_str();
            if !AT_TOP_LEVEL.contains(&name) {
                let known = annotation_attributes(name).is_some() || FORMATS.contains(&name);
                let m = match similar(name, AT_TOP_LEVEL) {
                    _ if known => format!("The annotation dfdl:{name} is not allowed at the top level of a schema"),
                    Some(s) => format!("Unknown DFDL annotation dfdl:{name}. Did you mean dfdl:{s}?"),
                    None => format!("Unknown DFDL annotation dfdl:{name}"),
                };
                return Err(Diagnostic::sde(m).with_loc(Some(a.loc.clone())));
            }
            // The content of dfdl:defineFormat and dfdl:defineEscapeScheme.
            for c in a.elements().filter(|c| c.name.ns == ns::DFDL) {
                check_attributes(l, c)?;
            }
        }
    }
    Ok(())
}

/// A dfdl:ref must not lead back to the format that has it (spec 7.2.2), whether or not the
/// format is used.
fn check_format_cycles(l: &Lowerer) -> Result<(), Diagnostic> {
    let mut formats: Vec<_> = l.set.formats.iter().collect();
    formats.sort_by_key(|(name, _)| *name);
    for (name, g) in formats {
        let mut path = vec![name.clone()];
        let mut at = g;
        while let Some(f) = at.xml.first(ns::DFDL, "format")
            && let Some(r) = f.attr("ref")
            && let Ok(q) = l.set.resolve_qname(at.doc, &f.scope, r)
            && let Some(next) = l.set.formats.get(&q)
        {
            if path.contains(&q) {
                let m = format!("The dfdl:ref references form a cycle through the format {q}");
                return Err(Diagnostic::sde(m).with_loc(Some(f.loc.clone())));
            }
            path.push(q);
            at = next;
        }
    }
    Ok(())
}

/// The annotations that an xs:schema can have (spec 7).
const AT_TOP_LEVEL: &[&str] = &["format", "defineFormat", "defineEscapeScheme", "defineVariable"];

/// The annotations whose attributes are properties.
const FORMATS: &[&str] = &["format", "element", "simpleType", "sequence", "choice", "group"];

/// Reports the attributes of the DFDL annotation `a` that dfdl-rs does not know. The
/// properties of format annotations are checked where they are used.
fn check_attributes(l: &mut Lowerer, a: &XmlElement) -> Result<(), Diagnostic> {
    let name = a.name.local.as_str();
    let allowed = annotation_attributes(name);
    if allowed.is_none() && !FORMATS.contains(&name) {
        return Ok(());
    }
    for x in &a.attrs {
        let local = x.name.local.as_str();
        let meant = match x.name.ns.as_str() {
            "" => match allowed {
                Some(names) if !names.contains(&local) => similar(local, names),
                _ => continue,
            },
            ns::DFDLX | ns::DAF | ns::XML => continue,
            // The attributes of DFDL annotations have no prefix.
            ns::DFDL => Some(local),
            _ => None,
        };
        let what = format!("attribute {} of dfdl:{name}", x.name);
        let m = not_recognized(&what, meant.map(str::to_string));
        l.report(Check::UnknownProperty, Diagnostic::sde(m).with_loc(Some(a.loc.clone())))?;
    }
    Ok(())
}

/// Checks the annotations of the component `x`.
pub fn check(l: &mut Lowerer, x: &XmlElement) -> Result<(), Diagnostic> {
    for a in dfdl_annotation_elements(x) {
        check_attributes(l, a)?;
        for p in a.elements_named(ns::DFDL, "property") {
            check_attributes(l, p)?;
        }
    }
    let suppressed = x.attrs.iter().any(|a| {
        [ns::DFDLX, ns::DAF].contains(&a.name.ns.as_str())
            && a.name.local == "suppressSchemaDefinitionWarnings"
            && a.value.split_whitespace().any(|w| w == DAFFODIL_WARNING || w == "all")
    });
    if suppressed {
        return Ok(());
    }
    for appinfo in x.elements_named(ns::XSD, "annotation").flat_map(|a| a.elements_named(ns::XSD, "appinfo")) {
        let Some(source) = appinfo.attr("source") else { continue };
        if source.trim() != DFDL_SOURCE && source.contains("ogf") && source.contains("dfdl") {
            let effect =
                if is_dfdl_source(Some(source)) { "other DFDL processors can ignore" } else { "dfdl-rs ignores" };
            let m = format!(
                "The value '{source}' of the xs:appinfo source attribute should be '{DFDL_SOURCE}': {effect} the \
                 annotations in it"
            );
            l.report(Check::AppinfoSource, Diagnostic::sde(m).with_loc(Some(appinfo.loc.clone())))?;
        }
    }
    Ok(())
}
