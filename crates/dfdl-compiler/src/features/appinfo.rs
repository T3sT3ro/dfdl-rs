//! Finds `xs:appinfo` elements whose source is almost the one of DFDL. DFDL processors can
//! ignore their annotations, which is hard to notice.

use crate::annotations::{DFDL_SOURCE, is_dfdl_source};
use crate::lower::Lowerer;
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Check, Diagnostic};

/// Daffodil's name of this warning, which a schema can list in the attribute
/// `suppressSchemaDefinitionWarnings` of the annotated component.
const DAFFODIL_WARNING: &str = "appinfoDFDLSourceWrong";

/// Checks the annotations of the xs:schema elements.
pub fn check_schemas(l: &mut Lowerer) -> Result<(), Diagnostic> {
    let docs: Vec<_> = l.set.docs.iter().map(|d| d.xml.clone()).collect();
    docs.iter().try_for_each(|d| check(l, &d.root))
}

/// Checks the annotations of the component `x`.
pub fn check(l: &mut Lowerer, x: &XmlElement) -> Result<(), Diagnostic> {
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
