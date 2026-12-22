//! dfdlx:repType (a Daffodil extension): the data holds a value of the representation
//! type, and that value selects one of the enumerations of the element's type.

use crate::features::element;
use crate::state::{PResult, PState};
use dfdl_core::PrimType;
use dfdl_core::infoset::NodeId;
use dfdl_ir::{Element, RepType};

/// Parses the representation value and gives `node` the value of the enumeration that it
/// selects.
pub fn parse(st: &mut PState<'_>, e: &Element, rep: &RepType, node: NodeId) -> PResult<()> {
    let what = e.common.description.as_str();
    let saved = st.parent;
    st.parent = Some(node);
    let r = element::parse_element(st, rep.element, false);
    st.parent = saved;
    let rn = r?;
    let n = st.infoset.node(rn);
    let (value, data, content, value_range) = (n.value.clone(), n.data_range, n.content_range, n.value_range);
    st.infoset.remove_last(rn);
    let value = value.ok_or_else(|| st.pe_for(what, "The representation of the element has no value"))?;
    let logical = rep.logical(&value).cloned().ok_or_else(|| {
        st.pe_for(
            what,
            format!(
                "Value {} is not found in the dfdlx:repValues or dfdlx:repValueRanges of any enumeration",
                value.to_canonical_string()
            ),
        )
    })?;
    let n = st.infoset.node_mut(node);
    n.value = Some(logical);
    n.data_range = data;
    n.content_range = content;
    n.value_range = value_range;
    Ok(())
}

/// Writes the representation value of the enumeration that is the value of `node`.
pub fn unparse(st: &mut PState<'_>, e: &Element, rep: &RepType, node: NodeId) -> PResult<()> {
    let what = e.common.description.as_str();
    let value = st.infoset.node(node).value.clone().ok_or_else(|| st.ue_for(what, "The element has no value"))?;
    let text = value.to_canonical_string();
    let found = rep.enumeration(&value).ok_or_else(|| {
        st.ue_for(what, format!("Value '{text}' is not found in the enumerations of the type of the element"))
    })?;
    let rep_value = found.canonical().cloned().ok_or_else(|| {
        st.ue_for(what, format!("The enumeration '{text}' has no dfdlx:repValues or dfdlx:repValueRanges"))
    })?;
    let re = st.schema.element(rep.element);
    let prim = re.simple().map(|s| s.prim).unwrap_or(PrimType::Long);
    let rn = st.infoset.add(Some(node), re.name.clone(), Some(prim), rep.element.0);
    st.infoset.node_mut(rn).value = Some(rep_value);
    let start = st.pos;
    let r = element::unparse_element(st, rep.element, rn);
    st.infoset.remove_last(rn);
    r?;
    st.infoset.node_mut(node).data_range = Some((start, st.pos));
    Ok(())
}
