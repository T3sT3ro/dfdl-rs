//! The augmented infoset for unparsing (spec 9.7): the input elements matched against the
//! schema, with typed values, default values for missing required elements, and nodes for
//! the elements whose value dfdl:outputValueCalc computes.

use crate::state::{PErr, PResult, PState};
use dfdl_core::infoset::{InputElement, NodeId};
use dfdl_core::props::OccursCountKind;
use dfdl_core::{DiagKind, Diagnostic, PrimType, Value};
use dfdl_ir::{Choice, Content, ElementDefault, ElementId, Schema, Term, TermCommon};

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
    let e = st.schema.element(root);
    if !matches(st, root, input) {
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
fn matches(st: &PState<'_>, id: ElementId, input: &InputElement) -> bool {
    let name = &st.schema.element(id).name;
    name.local == input.name.local && (st.match_local_names || name.ns == input.name.ns)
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
            // An XML infoset holds the value of a string with stringAsXml=true in a child element.
            let xml = input.and_then(|i| i.xml.as_deref()).filter(|_| s.string_as_xml());
            if let Some(i) = input.filter(|i| !i.children.is_empty() && xml.is_none()) {
                let message = if s.string_as_xml() {
                    let names: Vec<&str> = i.children.iter().map(|c| c.name.local.as_str()).collect();
                    let s = if names.len() == 1 { "" } else { "s" };
                    format!(
                        "Element {} has stringAsXml=true, so its value must be in a single stringAsXml element, \
                         but it has the element{s} {}",
                        e.name.expanded(),
                        names.join(", ")
                    )
                } else {
                    format!(
                        "Illegal content for simple element {}: unexpected element {}",
                        e.name.expanded(),
                        i.children[0].name.expanded()
                    )
                };
                return Err(infoset_err(&e.common, message));
            }
            // dfdl:outputValueCalc supersedes the value in the infoset (spec 9.7.1).
            if e.output_value_calc.is_some() {
                return Ok(node);
            }
            let text = match (input, e.default_value()) {
                (Some(i), _) => xml.unwrap_or(&i.text),
                (None, Some(ElementDefault::Nil)) => {
                    st.infoset.node_mut(node).nilled = true;
                    return Ok(node);
                }
                (None, Some(ElementDefault::Value(d))) => d,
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
        while kids.get(*i).is_some_and(|k| matches(st, id, k)) {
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
        while kids.get(*i).is_some_and(|k| matches(st, id, k)) && max.is_none_or(|m| n < m) {
            element(st, Some(parent), id, Some(&kids[*i]))?;
            *i += 1;
            n += 1;
        }
        if max.is_some_and(|m| m > 1 && n == m) && kids.get(*i).is_some_and(|k| matches(st, id, k)) {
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

/// Selects the branch whose first element is the next input element, or else the first
/// branch that defaults can satisfy (spec 9.7.2).
fn choice(st: &mut PState<'_>, c: &Choice, parent: NodeId, kids: &[InputElement], i: &mut usize) -> PResult<()> {
    let schema = st.schema;
    // The writer chooses the same branch, also when the branch adds no nodes.
    let key = (parent, st.infoset.node(parent).children.len(), c as *const Choice);
    let mut expected = Vec::new();
    if let Some(k) = kids.get(*i) {
        // A branch that starts with an element with dfdl:inputValueCalc is identified by that
        // element, as in Daffodil. Only when no branch matches that way, such elements may
        // be missing from the input.
        for may_miss_calculated in [false, true] {
            for (n, b) in c.branches.iter().enumerate() {
                let mut first = Vec::new();
                first_elements(schema, b, may_miss_calculated, &mut first);
                if first.iter().any(|id| matches(st, *id, k)) {
                    st.choice_branches.insert(key, n);
                    return term(st, b, parent, kids, i);
                }
                if may_miss_calculated {
                    expected.extend(first);
                }
            }
        }
    }
    let mut failure = None;
    // Branches that defaults alone can fill come first, so that a branch with only
    // dfdl:inputValueCalc elements, which writes nothing, is not chosen before them.
    let mut order: Vec<usize> = (0..c.branches.len()).collect();
    order.sort_by_key(|&n| !defaultable(schema, &c.branches[n]));
    for n in order {
        let b = &c.branches[n];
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

/// Whether the default values algorithm (spec 9.7) can create a term without input elements.
/// An element with dfdl:inputValueCalc does not count, because it has no default value.
fn defaultable(schema: &Schema, t: &Term) -> bool {
    match t {
        Term::Element(id) => {
            let e = schema.element(*id);
            if e.occurs.min == 0 || e.output_value_calc.is_some() || e.default_value().is_some() {
                return true;
            }
            match &e.content {
                Content::Complex(inner) => e.input_value_calc.is_none() && defaultable(schema, inner),
                Content::Simple(_) => false,
            }
        }
        Term::Sequence(s) => s.children.iter().all(|c| defaultable(schema, c)),
        Term::Choice(c) => c.branches.iter().any(|b| defaultable(schema, b)),
    }
}

/// Collects the element declarations that can come first in a term. Returns true if the
/// term can have no input elements at all. An element with dfdl:inputValueCalc may be in the
/// input, and then selects its branch; with `may_miss_calculated`, it may also be missing.
fn first_elements(schema: &Schema, t: &Term, may_miss_calculated: bool, out: &mut Vec<ElementId>) -> bool {
    match t {
        Term::Element(id) => {
            let e = schema.element(*id);
            if e.hidden {
                return true;
            }
            out.push(*id);
            (may_miss_calculated && e.input_value_calc.is_some())
                || e.occurs.min == 0
                || e.output_value_calc.is_some()
                || e.default_value().is_some()
        }
        Term::Sequence(s) => s.children.iter().all(|c| first_elements(schema, c, may_miss_calculated, out)),
        Term::Choice(c) => {
            let mut empty = false;
            for b in &c.branches {
                empty |= first_elements(schema, b, may_miss_calculated, out);
            }
            empty
        }
    }
}
