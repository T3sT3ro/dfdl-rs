//! Layers: dfdlx:layer, a Daffodil extension that transforms the data of a sequence.

use crate::lower::Lowerer;
use crate::props::PropSet;
use dfdl_core::{Diagnostic, PrimType, QName};
use dfdl_ir::VariableId;
use dfdl_ir::group::LayerUse;

/// Reads dfdlx:layer of a sequence, and finds the layer and its variables.
pub fn lower(l: &Lowerer, ps: &PropSet, has_separator: bool) -> Result<Option<LayerUse>, Diagnostic> {
    let Some(v) = ps.get("dfdlx:layer") else { return Ok(None) };
    let name = ps.qname(&l.set, v)?;
    let layer = l
        .opts
        .layers
        .get(&name)
        .ok_or_else(|| ps.sde_at(v, format!("The layer {name} that dfdlx:layer names was not found")))?;
    if has_separator {
        return Err(ps.sde_at(v, format!("The sequence of layer {name} cannot have a separator")));
    }
    let ns = &name.ns;
    let find = |(local, prim): &(&str, PrimType)| -> Result<VariableId, Diagnostic> {
        let q = QName::new(ns, *local);
        let i = l.variable_ids.iter().position(|n| n == &q).ok_or_else(|| {
            ps.sde_at(
                v,
                format!(
                    "The layer {name} uses the variable {local}, but the namespace {ns} has no such variable. Import \
                     the schema that defines the variables of the layer"
                ),
            )
        })?;
        let defined = l.variable_prims[i];
        if defined != *prim {
            return Err(ps.sde_at(
                v,
                format!(
                    "The variable {q} and the layer {name} have differing types: the variable has type xs:{}, but the \
                     layer uses xs:{}",
                    defined.xsd_name(),
                    prim.xsd_name()
                ),
            ));
        }
        Ok(VariableId(i as u32))
    };
    let params = layer.parameters().iter().map(find).collect::<Result<Vec<_>, _>>()?;
    let results = layer.results().iter().map(find).collect::<Result<Vec<_>, _>>()?;
    // Every variable in the namespace of the layer is a parameter or a result of the layer.
    let used = |q: &QName| layer.parameters().iter().chain(layer.results()).any(|(n, _)| *n == q.local);
    if let Some(q) = l.variable_ids.iter().find(|q| &q.ns == ns && !used(q)) {
        return Err(ps.sde_at(
            v,
            format!("The variable {q} is in the namespace of the layer {name}, but the layer does not use it"),
        ));
    }
    Ok(Some(LayerUse { name, layer: layer.clone(), params, results }))
}
