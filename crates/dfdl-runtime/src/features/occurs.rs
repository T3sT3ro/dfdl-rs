//! Arrays and optional elements (spec 16).

use crate::expr_ctx::{self, NodeRef};
use crate::features::element::parse_element;
use crate::features::nil::is_one_of;
use crate::features::sequence::{Item, Optional, SepState, optional_item, required_item};
use crate::state::{PErr, PResult, PState};
use dfdl_core::Value;
use dfdl_core::infoset::NodeId;
use dfdl_core::props::OccursCountKind;
use dfdl_core::props::SeparatorSuppressionPolicy;
use dfdl_ir::ElementId;
use dfdl_ir::Term;

/// Parses all occurrences of an element in a sequence (or a choice branch). `found` becomes
/// the number of occurrences that are known to exist in the data, also if there is an error.
pub fn parse(
    st: &mut PState<'_>,
    id: ElementId,
    sep: &mut Option<SepState>,
    initiated: bool,
    found: &mut u64,
) -> PResult<()> {
    let schema = st.schema;
    let e = schema.element(id);
    if e.input_value_calc.is_some() {
        return parse_element(st, id, initiated).map(drop);
    }
    if !e.is_array_or_optional() {
        required_item(st, sep, &Item::of(schema, &Term::Element(id)), |st| parse_element(st, id, initiated).map(drop))?;
        *found = 1;
        return Ok(());
    }
    let what = e.common.description.as_str();
    let o = &e.occurs;
    let (required, max) = match o.kind {
        OccursCountKind::Fixed => {
            let n = o.max.unwrap_or(o.min);
            (n, Some(n))
        }
        OccursCountKind::Expression => {
            let p = o.count.as_ref().ok_or_else(|| st.sde(what, "Property occursCount is not defined."))?;
            let cur = Some(NodeRef::Pending { parent: st.parent, decl: id });
            let n = expr_ctx::prop(st, p, cur, what, expr_ctx::non_negative("dfdl:occursCount"))?;
            (n, Some(n))
        }
        OccursCountKind::Implicit => (o.min, o.max),
        OccursCountKind::Parsed => (0, None),
        OccursCountKind::StopValue => return stop_value(st, id, sep, initiated, found),
    };
    st.occurs_index.push(0);
    let r = occurrences(st, id, sep, initiated, required, max, found);
    st.occurs_index.pop();
    r
}

/// Parses one occurrence of an array or an optional element. Returns false if it adds nothing
/// to the infoset, because it has the empty representation and no value (spec 9.4.2).
pub fn parse_occurrence(st: &mut PState<'_>, id: ElementId, initiated: bool) -> PResult<bool> {
    let node = parse_element(st, id, initiated)?;
    let n = st.infoset.node(node);
    let no_value = st.schema.element(id).is_simple() && n.value.is_none() && !n.nilled;
    if no_value {
        st.infoset.remove_last(node);
    }
    Ok(!no_value)
}

fn occurrences(
    st: &mut PState<'_>,
    id: ElementId,
    sep: &mut Option<SepState>,
    initiated: bool,
    required: u64,
    max: Option<u64>,
    found: &mut u64,
) -> PResult<()> {
    let item = Item::of(st.schema, &Term::Element(id));
    // The occurrences in the data, and the ones in the infoset, which dfdl:occursIndex()
    // counts. An empty occurrence whose separator is suppressed is only in the data.
    let (mut i, mut index) = (0u64, 0u64);
    while max.is_none_or(|m| i < m) {
        *st.occurs_index.last_mut().expect("pushed by caller") = index + 1;
        let mut in_infoset = true;
        if i < required {
            required_item(st, sep, &item, |st| parse_element(st, id, initiated).map(drop))
                .map_err(|e| failed_to_populate(st, id, i + 1, e))?;
        } else {
            let before = st.pos;
            let mut has_value = true;
            let outcome = optional_item(st, sep, &item, |st| {
                has_value = parse_occurrence(st, id, initiated)?;
                Ok(())
            })
            // An optional occurrence that does not exist is no error.
            .inspect_err(|_| *found = i + 1)?;
            match outcome {
                Optional::Absent
                    if max.is_some() && sep.as_ref().is_some_and(|s| s.policy == SeparatorSuppressionPolicy::Never) =>
                {
                    return Err(st.pe("All maxOccurs instances and their separators are required when separatorSuppressionPolicy='never'"));
                }
                Optional::Absent => break,
                // An empty occurrence that consumed nothing (the first one of an infix
                // sequence) ends the array unless a separator follows it.
                Optional::Empty if st.pos == before && !sep.as_ref().is_some_and(|s| s.follows(st)) => break,
                Optional::Empty => in_infoset = false,
                Optional::Present if st.pos == before && max.is_none() => break,
                Optional::Present => in_infoset = has_value,
            }
        }
        i += 1;
        *found = i;
        index += u64::from(in_infoset);
        let bound = st.schema.tunables.max_occurs_bounds;
        if i > bound {
            let what = &st.schema.element(id).common.description;
            let name = what.strip_prefix("element ").unwrap_or(what);
            return Err(st.limit(
                what,
                format!(
                    "Tunable Limit Exceeded: the array {name} has more than {bound} occurrences, and the tunable \
                     maxOccursBounds allows at most {bound}"
                ),
            ));
        }
    }
    Ok(())
}

/// Daffodil's wording when a required occurrence of an array is missing.
fn failed_to_populate(st: &PState<'_>, id: ElementId, index: u64, e: PErr) -> PErr {
    let PErr::Parse(mut d) = e else { return e };
    let what = &st.schema.element(id).common.description;
    let name = what.strip_prefix("element ").unwrap_or(what);
    d.message = format!("Failed to populate {name}[{index}]. Cause: {}", d.message);
    PErr::Parse(d)
}

/// occursCountKind 'stopValue': occurrences end with an element whose value is one of
/// the stop values. That last element is not part of the infoset.
fn stop_value(
    st: &mut PState<'_>,
    id: ElementId,
    sep: &mut Option<SepState>,
    initiated: bool,
    found: &mut u64,
) -> PResult<()> {
    let e = st.schema.element(id);
    let stops = e.occurs.stop_values.clone();
    st.occurs_index.push(0);
    let r = (|| {
        let mut i = 0;
        loop {
            i += 1;
            *st.occurs_index.last_mut().expect("pushed above") = i;
            let mut node = None;
            required_item(st, sep, &Item::of(st.schema, &Term::Element(id)), |st| {
                node = Some(parse_element(st, id, initiated)?);
                Ok(())
            })?;
            *found = i;
            let node = node.expect("set on success");
            if st.infoset.node(node).value.as_ref().is_some_and(|v| is_one_of(v, &stops)) {
                st.infoset.remove_last(node);
                return Ok(());
            }
        }
    })();
    st.occurs_index.pop();
    r
}

/// Writes occurrence `i` (from 0) of the element `id`. Arrays and optional elements
/// set dfdl:occursIndex() (unparsing).
pub fn unparse_occurrence(st: &mut PState<'_>, id: ElementId, node: NodeId, i: usize) -> PResult<()> {
    if !st.schema.element(id).is_array_or_optional() {
        return super::element::unparse_element(st, id, node);
    }
    st.occurs_index.push(i as u64 + 1);
    let r = super::element::unparse_element(st, id, node);
    st.occurs_index.pop();
    r
}

/// True if the array `id` ends with a stop value, which the infoset does not have (unparsing,
/// spec 16.1). A stop value among the occurrences `nodes` is an error, because the parser
/// would end the array there.
pub fn needs_stop_value(st: &PState<'_>, id: ElementId, nodes: &[NodeId]) -> PResult<bool> {
    let e = st.schema.element(id);
    if e.occurs.kind != OccursCountKind::StopValue {
        return Ok(false);
    }
    for (i, n) in nodes.iter().enumerate() {
        let value = st.infoset.node(*n).value.as_ref().filter(|_| !st.provisional.contains(n));
        if let Some(v) = value.filter(|v| is_one_of(v, &e.occurs.stop_values)) {
            return Err(st.ue_for(
                &e.common.description,
                format!("Occurrence {} of {} has the stop value '{v}', which would end the array", i + 1, e.name.local),
            ));
        }
    }
    Ok(true)
}

/// Writes the stop value after the last of the `found` occurrences of an array (unparsing).
/// The element that holds the value is in the infoset only while it is written.
pub fn unparse_stop_value(st: &mut PState<'_>, id: ElementId, found: usize) -> PResult<()> {
    let e = st.schema.element(id);
    let what = e.common.description.as_str();
    let (Some(s), Some(stop)) = (e.simple(), e.occurs.stop_values.first()) else {
        return Err(st.sde(what, "occursCountKind 'stopValue' needs a simple element and dfdl:occursStopValue"));
    };
    let v = Value::parse_lexical(s.prim, stop).map_err(|m| st.sde(what, m))?;
    let node = st.infoset.add(st.parent, e.name.clone(), Some(s.prim), id.0);
    st.infoset.node_mut(node).value = Some(v);
    let r = unparse_occurrence(st, id, node, found);
    st.infoset.remove_last(node);
    r
}

/// Checks that the infoset has the required occurrences if occursCountKind is 'expression'
/// (unparsing). Daffodil does this, but the spec accepts any number (spec 16.1).
pub fn check_min_occurs(st: &PState<'_>, id: ElementId, found: u64) -> PResult<()> {
    let e = st.schema.element(id);
    if e.occurs.kind != OccursCountKind::Expression || found >= e.occurs.min {
        return Ok(());
    }
    let (missing, name) = (e.occurs.min - found, &e.name.local);
    Err(st.ue_for(
        &e.common.description,
        format!("Expected {missing} additional {name}, because xs:minOccurs is {}, but found {found}", e.occurs.min),
    ))
}

/// The occurrences of `id` among the children of `st.parent` from `cursor` on (unparsing).
pub fn nodes_of(st: &PState<'_>, id: ElementId, cursor: &mut usize) -> Vec<NodeId> {
    let Some(parent) = st.parent else { return Vec::new() };
    let kids = &st.infoset.node(parent).children;
    let mut out = Vec::new();
    while let Some(&k) = kids.get(*cursor) {
        if st.infoset.node(k).decl != id.0 {
            break;
        }
        out.push(k);
        *cursor += 1;
    }
    out
}
