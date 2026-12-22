//! The augmented infoset for unparsing (spec 9.7): the input elements matched against the
//! schema, with typed values, default values for missing required elements, and nodes for
//! the elements whose value dfdl:outputValueCalc computes.

use crate::state::{PErr, PResult, PState};
use dfdl_core::infoset::{InputElement, NodeId};
use dfdl_core::props::OccursCountKind;
use dfdl_core::{DiagKind, Diagnostic, PrimType, Value};
use dfdl_ir::{Choice, Content, ElementId, Schema, Term, TermCommon};

/// An error in the input infoset. It has no data location: the infoset is checked before
/// any data is written.
fn infoset_err(c: &TermCommon, msg: impl Into<String>) -> PErr {
    PErr::Parse(
        Diagnostic::new(DiagKind::UnparseError, msg)
            .with_component(c.description.clone())
            .with_loc(Some(c.loc.clone())),
    )
}

/// Builds the augmented infoset for the root element `root`.
pub fn build(st: &mut PState<'_>, root: ElementId, input: &InputElement) -> PResult<NodeId> {
    check_hidden(st, root)?;
    let e = st.schema.element(root);
    if !matches(st.schema, root, input) {
        return Err(infoset_err(
            &e.common,
            format!(
                "Expected element start event for {}, but received element start event for {}",
                e.name.expanded(),
                input.name.expanded()
            ),
        ));
    }
    element(st, None, root, Some(input))
}

/// True if the input element is an occurrence of the element declaration `id`.
fn matches(schema: &Schema, id: ElementId, input: &InputElement) -> bool {
    schema.element(id).name == input.name
}

/// Adds one occurrence of an element, from the input or, without input, from its default.
fn element(
    st: &mut PState<'_>,
    parent: Option<NodeId>,
    id: ElementId,
    input: Option<&InputElement>,
) -> PResult<NodeId> {
    let schema = st.schema;
    let e = schema.element(id);
    let node = st.infoset.add(parent, e.name.clone(), e.simple().map(|s| s.prim), id.0);
    st.infoset.node_mut(node).hidden = e.hidden;
    if let Some(i) = input
        && let Some(v) = &i.nil
    {
        let nil = match v.trim() {
            "true" | "1" => true,
            "false" | "0" => false,
            _ => return Err(infoset_err(&e.common, format!("The xsi:nil value '{v}' is not a valid boolean"))),
        };
        if !e.nillable {
            return Err(infoset_err(
                &e.common,
                format!("Element {} defines nil property xsi:nil, but it is not nillable", e.name.expanded()),
            ));
        }
        if nil {
            if !i.text.trim().is_empty() || !i.children.is_empty() {
                let kind = if e.simple().is_some() { "simple" } else { "complex" };
                return Err(infoset_err(
                    &e.common,
                    format!("The nilled {kind} element {} has content", e.name.expanded()),
                ));
            }
            st.infoset.node_mut(node).nilled = true;
            return Ok(node);
        }
    }
    match &e.content {
        Content::Simple(s) => {
            if let Some(k) = input.and_then(|i| i.children.first()) {
                return Err(infoset_err(
                    &e.common,
                    format!(
                        "Illegal content for simple element {}: unexpected element {}",
                        e.name.expanded(),
                        k.name.expanded()
                    ),
                ));
            }
            // dfdl:outputValueCalc supersedes the value in the infoset (spec 9.7.1).
            if e.output_value_calc.is_some() {
                return Ok(node);
            }
            let text = match (input, &e.default) {
                (Some(i), _) => i.text.as_str(),
                (None, Some(d)) => d.as_str(),
                (None, None) => {
                    return Err(infoset_err(
                        &e.common,
                        format!("Required element {} is missing from the infoset", e.name),
                    ));
                }
            };
            let v = lexical(s.prim, text).map_err(|m| infoset_err(&e.common, m))?;
            st.infoset.node_mut(node).value = Some(v);
        }
        Content::Complex(t) => {
            let kids = input.map(|i| i.children.as_slice()).unwrap_or(&[]);
            let mut i = 0;
            term(st, t, node, kids, &mut i)?;
            if let Some(k) = kids.get(i) {
                return Err(infoset_err(
                    &e.common,
                    format!(
                        "Expected element end event for {}, but received element start event for {}",
                        e.name.expanded(),
                        k.name.expanded()
                    ),
                ));
            }
        }
    }
    Ok(node)
}

/// Converts the text of an input element to a value of the element's type.
fn lexical(prim: PrimType, text: &str) -> Result<Value, String> {
    match prim {
        PrimType::String => Ok(Value::String(text.to_string())),
        _ => Value::parse_lexical(prim, text.trim()),
    }
}

/// Describes the input event at `i`, for messages: the start of the next element or the
/// end of the parent element.
fn next_event(st: &PState<'_>, parent: NodeId, kids: &[InputElement], i: usize) -> String {
    match kids.get(i) {
        Some(k) => format!("element start event for {}", k.name.expanded()),
        None => format!("element end event for {}", st.infoset.node(parent).name.expanded()),
    }
}

/// Matches the members of a model group against the input elements from `i` on.
fn term(st: &mut PState<'_>, t: &Term, parent: NodeId, kids: &[InputElement], i: &mut usize) -> PResult<()> {
    match t {
        Term::Element(id) => occurrences(st, *id, parent, kids, i),
        Term::Sequence(s) => s.children.iter().try_for_each(|c| term(st, c, parent, kids, i)),
        Term::Choice(c) => choice(st, c, parent, kids, i),
    }
}

fn occurrences(
    st: &mut PState<'_>,
    id: ElementId,
    parent: NodeId,
    kids: &[InputElement],
    i: &mut usize,
) -> PResult<()> {
    let schema = st.schema;
    let e = schema.element(id);
    // Elements with dfdl:inputValueCalc are not written, but expressions can read the value
    // that the input gives them.
    if e.input_value_calc.is_some() {
        while kids.get(*i).is_some_and(|k| matches(schema, id, k)) {
            element(st, Some(parent), id, Some(&kids[*i]))?;
            *i += 1;
        }
        return Ok(());
    }
    // maxOccurs limits only implicit and fixed arrays; for other kinds it is used only for
    // validation (spec 16.1).
    let max = match e.occurs.kind {
        OccursCountKind::Implicit | OccursCountKind::Fixed => e.occurs.max,
        _ => None,
    };
    let mut n = 0u64;
    if !e.hidden {
        while kids.get(*i).is_some_and(|k| matches(schema, id, k)) && max.is_none_or(|m| n < m) {
            element(st, Some(parent), id, Some(&kids[*i]))?;
            *i += 1;
            n += 1;
        }
        if max.is_some_and(|m| m > 1 && n == m) && kids.get(*i).is_some_and(|k| matches(schema, id, k)) {
            return Err(infoset_err(
                &e.common,
                format!(
                    "Expected array end event for {}, but received {}",
                    e.name.expanded(),
                    next_event(st, parent, kids, *i)
                ),
            ));
        }
    }
    // Required occurrences that the input does not have: apply defaults (spec 9.7).
    while n < e.occurs.min {
        let m = st.infoset.mark(Some(parent));
        match element(st, Some(parent), id, None) {
            Ok(_) => n += 1,
            Err(PErr::Parse(_)) => {
                st.infoset.reset(m);
                if matches!(e.occurs.kind, OccursCountKind::Implicit | OccursCountKind::Fixed) {
                    let missing = e.occurs.min - n;
                    let next = if n > 0 {
                        format!("array end event for {}", e.name.expanded())
                    } else {
                        next_event(st, parent, kids, *i)
                    };
                    let msg = if e.is_array_or_optional() {
                        format!("Expected {missing} additional {} elements, but received {next}", e.name.expanded())
                    } else {
                        format!("Expected element start event for {}, but received {next}", e.name.expanded())
                    };
                    return Err(infoset_err(&e.common, msg));
                }
                break;
            }
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// True if a simple element gets a value without the infoset: from a default or from
/// dfdl:outputValueCalc. Complex elements depend on their children.
fn defaultable(e: &dfdl_ir::Element) -> bool {
    e.default.is_some() || e.output_value_calc.is_some() || e.input_value_calc.is_some() || e.simple().is_none()
}

/// Checks that hidden groups can be unparsed: their required elements need a default value
/// or dfdl:outputValueCalc (spec 14.5). Of a hidden choice, only the first branch is
/// unparsed (spec 15.1.4).
pub fn check_hidden(st: &PState<'_>, root: ElementId) -> PResult<()> {
    check_hidden_element(st, root, false)
}

fn check_hidden_element(st: &PState<'_>, id: ElementId, in_choice: bool) -> PResult<()> {
    let e = st.schema.element(id);
    if e.hidden && e.occurs.min > 0 && !defaultable(e) {
        let what = if in_choice { "hidden choice" } else { "hidden group" };
        return Err(PErr::Sde(
            Diagnostic::sde(format!(
                "Element(s) of {what} must define dfdl:outputValueCalc or a default value, or be optional: \
                 the required element {} is not defaultable",
                e.name.expanded()
            ))
            .with_component(e.common.description.clone())
            .with_loc(Some(e.common.loc.clone())),
        ));
    }
    match &e.content {
        Content::Complex(t) => check_hidden_term(st, t, in_choice),
        Content::Simple(_) => Ok(()),
    }
}

fn check_hidden_term(st: &PState<'_>, t: &Term, in_choice: bool) -> PResult<()> {
    match t {
        Term::Element(id) => check_hidden_element(st, *id, in_choice),
        Term::Sequence(s) => s.children.iter().try_for_each(|c| check_hidden_term(st, c, in_choice)),
        Term::Choice(c) if term_is_hidden(st.schema, t) => match c.branches.first() {
            Some(b) => check_hidden_term(st, b, true),
            None => Ok(()),
        },
        Term::Choice(c) => c.branches.iter().try_for_each(|b| check_hidden_term(st, b, in_choice)),
    }
}

/// True if the first element in a term is hidden.
fn term_is_hidden(schema: &Schema, t: &Term) -> bool {
    match t {
        Term::Element(id) => schema.element(*id).hidden,
        Term::Sequence(s) => s.children.first().is_some_and(|c| term_is_hidden(schema, c)),
        Term::Choice(c) => c.branches.first().is_some_and(|b| term_is_hidden(schema, b)),
    }
}

/// Selects the branch whose first element is the next input element, or else the first
/// branch that defaults can satisfy (spec 9.7.2).
fn choice(st: &mut PState<'_>, c: &Choice, parent: NodeId, kids: &[InputElement], i: &mut usize) -> PResult<()> {
    let schema = st.schema;
    // The writer chooses the same branch, also when the branch adds no nodes.
    let key = (parent, st.infoset.node(parent).children.len(), c as *const Choice);
    let mut expected = Vec::new();
    if let Some(k) = kids.get(*i) {
        for (n, b) in c.branches.iter().enumerate() {
            let mut first = Vec::new();
            first_elements(schema, b, &mut first);
            if first.iter().any(|id| matches(schema, *id, k)) {
                st.choice_branches.insert(key, n);
                return term(st, b, parent, kids, i);
            }
            expected.extend(first);
        }
    }
    let mut failure = None;
    for (n, b) in c.branches.iter().enumerate() {
        let m = st.infoset.mark(Some(parent));
        let start = *i;
        match term(st, b, parent, kids, i) {
            Ok(()) => {
                st.choice_branches.insert(key, n);
                return Ok(());
            }
            Err(PErr::Parse(d)) => {
                st.infoset.reset(m);
                *i = start;
                failure.get_or_insert(d);
            }
            Err(e) => return Err(e),
        }
    }
    Err(match (kids.get(*i), failure) {
        (Some(k), _) => {
            let names: Vec<String> = expected.iter().map(|id| schema.element(*id).name.expanded()).collect();
            infoset_err(
                &c.common,
                format!("Found next element {}, but expected one of {}", k.name.expanded(), names.join(", ")),
            )
        }
        (None, Some(d)) => PErr::Parse(d),
        (None, None) => infoset_err(&c.common, "No choice branch could be selected"),
    })
}

/// Collects the element declarations that can come first in a term. Returns true if the
/// term can have no input elements at all.
fn first_elements(schema: &Schema, t: &Term, out: &mut Vec<ElementId>) -> bool {
    match t {
        Term::Element(id) => {
            let e = schema.element(*id);
            if e.hidden {
                return true;
            }
            // An element with dfdl:inputValueCalc may be in the input, and then selects its
            // branch, but it may also be missing.
            out.push(*id);
            e.input_value_calc.is_some() || e.occurs.min == 0 || e.output_value_calc.is_some() || e.default.is_some()
        }
        Term::Sequence(s) => s.children.iter().all(|c| first_elements(schema, c, out)),
        Term::Choice(c) => {
            let mut empty = false;
            for b in &c.branches {
                empty |= first_elements(schema, b, out);
            }
            empty
        }
    }
}
