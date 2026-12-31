//! Sequences and separators (spec 14).

use crate::expr_ctx::NodeRef;
use crate::features::markup::{self, TextCtx, text_ctx};
use crate::features::occurs::parse_occurrence;
use crate::features::{layer, occurs, parse_term, statements, unparse_term};
use crate::state::{DelimKind, PErr, PResult, PState, Pou};
use dfdl_core::Behavior;
use dfdl_core::infoset::NodeId;
use dfdl_core::props::{OccursCountKind, SeparatorPosition, SeparatorSuppressionPolicy, SequenceKind};
use dfdl_ir::literals::Literal;
use dfdl_ir::markup::zero_length_initiator;
use dfdl_ir::{ElementId, Schema, Sequence, Term, TermCommon};

/// The separator of the sequence that is being parsed.
pub struct SepState {
    pub lits: Vec<Literal>,
    pub tc: TextCtx,
    pub position: SeparatorPosition,
    pub policy: SeparatorSuppressionPolicy,
    /// The number of items found so far.
    pub items: usize,
    /// An optional element that was absent without its separator.
    pub omitted: Option<String>,
    /// The last item that was found is empty: it kept only its separator.
    pub trailing_empty: bool,
    pub what: String,
}

impl SepState {
    fn parse_sep(&self, st: &mut PState<'_>) -> PResult<bool> {
        st.align(self.tc.charset.alignment_bits() as u64)?;
        let Some((_, end)) = markup::match_longest(st, &self.tc, &self.lits, st.pos) else { return Ok(false) };
        // Spec 12.2: across all delimiter candidates, the longest match is found. A longer
        // delimiter of an enclosing component at the same position is not this separator.
        if markup::longest_delimiter(st, &self.tc, st.pos).is_some_and(|(e, _)| e > end) {
            return Ok(false);
        }
        st.pos = end;
        Ok(true)
    }

    fn before(&self, st: &mut PState<'_>) -> PResult<bool> {
        match self.position {
            SeparatorPosition::Prefix => self.parse_sep(st),
            SeparatorPosition::Infix if self.items > 0 => self.parse_sep(st),
            _ => Ok(true),
        }
    }

    fn after(&self, st: &mut PState<'_>) -> PResult<bool> {
        match self.position {
            SeparatorPosition::Postfix => self.parse_sep(st),
            _ => Ok(true),
        }
    }

    /// True if a separator is next in the data. Nothing is consumed.
    pub fn follows(&self, st: &mut PState<'_>) -> bool {
        let m = st.mark();
        let found = self.parse_sep(st).unwrap_or(false);
        st.reset(&m);
        found
    }

    fn missing(&self, st: &PState<'_>) -> PErr {
        let position = match self.position {
            SeparatorPosition::Prefix => "prefix",
            SeparatorPosition::Infix => "infix",
            SeparatorPosition::Postfix => "postfix",
        };
        let kind = format!("{position} separator");
        // A longer delimiter of an enclosing component can hide the separator (spec 12.2).
        if let Some((_, lit)) = markup::longest_delimiter(st, &self.tc, st.pos)
            && !self.lits.contains(lit)
        {
            let m = format!(
                "Delimiter not found: was looking for the {kind} {} but found the enclosing delimiter '{lit}' instead",
                markup::describe(&self.lits)
            );
            return st.pe_for(&self.what, m);
        }
        st.pe_for(&self.what, markup::not_found(st, &self.tc, &kind, &self.lits))
    }
}

/// What the separator rules need to know about an item of a sequence.
pub struct Item<'s> {
    /// The item can be absent with zero-length content between its separators. The absent
    /// representation is always zero-length (spec 9.2.4), even for fixed-length elements.
    pub can_be_empty: bool,
    /// The item is an occurrence of an array.
    pub array: bool,
    /// dfdl:emptyElementParsePolicy is treatAsAbsent.
    pub empty_is_absent: bool,
    /// An optional occurrence with zero length is added to the infoset if it contains a simple
    /// element.
    pub keeps_empty: bool,
    /// The name of an optional element that occurs at most once. In a positional
    /// sequence it must keep its separator unless it is trailing.
    pub single_optional: Option<&'s str>,
    /// The item is a group, not an element.
    pub group: bool,
}

impl<'s> Item<'s> {
    pub fn of(schema: &'s Schema, t: &Term) -> Item<'s> {
        match t {
            Term::Element(id) => {
                let e = schema.element(*id);
                Item {
                    can_be_empty: true,
                    array: e.occurs.max != Some(1),
                    empty_is_absent: e.empty_is_absent,
                    keeps_empty: matches!(e.content, dfdl_ir::Content::Complex(_))
                        && e.common.markup.initiator.is_none()
                        && e.common.markup.terminator.is_none()
                        && schema.rules.like_daffodil(Behavior::EmptyOptionalComplex),
                    single_optional: (e.occurs.min == 0 && e.occurs.max == Some(1)).then_some(e.name.local.as_str()),
                    group: false,
                }
            }
            _ => Item {
                can_be_empty: true,
                array: false,
                empty_is_absent: false,
                keeps_empty: false,
                single_optional: None,
                group: true,
            },
        }
    }
}

impl SepState {
    fn positional(&self) -> bool {
        self.policy != SeparatorSuppressionPolicy::AnyEmpty
    }

    /// Checks that no optional item before this one was left out with its separator.
    fn check_not_omitted(&self, st: &PState<'_>) -> PResult<()> {
        match &self.omitted {
            Some(name) if self.positional() => Err(st.pe_for(
                &self.what,
                format!(
                    "Non-trailing zero length occurrences may not be omitted when \
                     separatorSuppressionPolicy='{}': the absent element {name} must keep its separator",
                    self.policy
                ),
            )),
            _ => Ok(()),
        }
    }

    /// After a failed optional item: true if there is nothing between its separators. The
    /// separator is consumed, so the item keeps its position. A postfix separator after
    /// an array is left to the enclosing sequence, which can use the same separator.
    fn empty_item(&self, st: &mut PState<'_>, item: &Item<'_>) -> PResult<bool> {
        let m = st.mark();
        let found = match self.position {
            SeparatorPosition::Postfix => !item.array && self.parse_sep(st)?,
            _ => self.before(st)? && (st.remaining() == 0 || markup::delimiter_at(st, &self.tc, st.pos)),
        };
        if !found {
            st.reset(&m);
        }
        Ok(found)
    }

    /// Checks the end of a sequence: trailingEmptyStrict does not allow empty items at the end.
    pub fn end(&self, st: &PState<'_>) -> PResult<()> {
        if self.trailing_empty && self.policy == SeparatorSuppressionPolicy::TrailingEmptyStrict {
            return Err(st.pe_for(
                &self.what,
                "Empty trailing optional elements are not allowed when \
                 separatorSuppressionPolicy='trailingEmptyStrict'",
            ));
        }
        Ok(())
    }
}

/// Parses a required item of a sequence with its separators.
pub fn required_item(
    st: &mut PState<'_>,
    sep: &mut Option<SepState>,
    item: &Item<'_>,
    f: impl FnOnce(&mut PState<'_>) -> PResult<()>,
) -> PResult<()> {
    if let Some(s) = sep.as_ref()
        && !s.before(st)?
    {
        return Err(s.missing(st));
    }
    let start = st.pos;
    f(st)?;
    if st.pos == start && item.empty_is_absent && sep.is_some() {
        return Err(
            st.pe("Empty element not allowed for required element when emptyElementParsePolicy='treatAsAbsent'")
        );
    }
    if let Some(s) = sep.as_mut() {
        if !s.after(st)? {
            return Err(s.missing(st));
        }
        s.check_not_omitted(st)?;
        s.items += 1;
        s.trailing_empty = false;
    }
    Ok(())
}

/// The outcome of parsing an optional item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Optional {
    Present,
    /// Only separators were found; the item is absent but its separators were consumed.
    Empty,
    Absent,
}

/// Parses an optional item in its own point of uncertainty (spec 9.3.3).
pub fn optional_item(
    st: &mut PState<'_>,
    sep: &mut Option<SepState>,
    item: &Item<'_>,
    f: impl FnOnce(&mut PState<'_>) -> PResult<()>,
) -> PResult<Optional> {
    let m = st.mark();
    st.pous.push(Pou { resolved: false, group: item.group });
    if !item.group {
        st.pous_for_next_term += 1;
    }
    let r = (|| -> PResult<(u64, u64)> {
        if let Some(s) = sep.as_ref()
            && !s.before(st)?
        {
            return Err(s.missing(st));
        }
        let start = st.pos;
        f(st)?;
        let end = st.pos;
        if let Some(s) = sep.as_ref()
            && !s.after(st)?
        {
            return Err(s.missing(st));
        }
        Ok((start, end))
    })();
    let pou = st.pous.pop().expect("pushed above");
    st.pous_for_next_term = 0;
    let outcome = match r {
        Ok((start, end)) => {
            // An optional occurrence with the empty representation adds nothing to the
            // infoset (spec 9.4.2), unless a discriminator said that it is there. A
            // zero-length nil representation is not empty (spec 9.2.5).
            if start == end && !pou.resolved && !(item.keeps_empty && st.added_simple(&m)) && !st.nil_since(&m) {
                st.drop_nodes(&m);
                Optional::Empty
            } else {
                Optional::Present
            }
        }
        Err(PErr::Parse(_)) if !pou.resolved => {
            st.reset(&m);
            match sep.as_ref() {
                Some(s) if item.can_be_empty && (s.positional() || !item.array) && s.empty_item(st, item)? => {
                    Optional::Empty
                }
                _ => Optional::Absent,
            }
        }
        Err(e) => return Err(e),
    };
    let Some(s) = sep.as_mut() else { return Ok(outcome) };
    match outcome {
        Optional::Absent => {
            if s.omitted.is_none() {
                s.omitted = item.single_optional.map(str::to_string);
            }
        }
        Optional::Empty => {
            s.check_not_omitted(st)?;
            s.items += 1;
            s.trailing_empty = st.pos != m.pos;
        }
        Optional::Present => {
            s.check_not_omitted(st)?;
            s.items += 1;
            s.trailing_empty = false;
        }
    }
    Ok(outcome)
}

/// True if the term can have a representation in the data. Terms without one (such as
/// elements with dfdl:inputValueCalc) do not have separators.
pub fn has_rep(schema: &Schema, t: &Term) -> bool {
    let markup = |c: &TermCommon| c.markup.initiator.is_some() || c.markup.terminator.is_some();
    match t {
        Term::Element(id) => schema.element(*id).input_value_calc.is_none(),
        Term::Sequence(s) => {
            markup(&s.common) || s.separator.is_some() || s.children.iter().any(|c| has_rep(schema, c))
        }
        Term::Choice(c) => markup(&c.common) || c.branches.iter().any(|b| has_rep(schema, b)),
    }
}

/// The members of a sequence whose elements can be out of order: an unordered sequence, or a
/// sequence with floating elements.
struct Members<'s> {
    what: &'s str,
    ids: Vec<ElementId>,
    /// The number of occurrences found so far, by member.
    counts: Vec<u64>,
    initiated: bool,
    parent: NodeId,
    /// The number of children that the parent had before the sequence.
    first: usize,
}

impl<'s> Members<'s> {
    fn new(st: &PState<'_>, s: &'s Sequence) -> PResult<Members<'s>> {
        let what = s.common.description.as_str();
        let id = |t: &Term| match t {
            Term::Element(id) => Some(*id),
            _ => None,
        };
        let ids: Vec<ElementId> = s.children.iter().filter_map(id).collect();
        let parent = st.parent.ok_or_else(|| st.sde(what, "The sequence must be inside an element"))?;
        let first = st.infoset.node(parent).children.len();
        Ok(Members { what, counts: vec![0; ids.len()], ids, initiated: s.initiated_content, parent, first })
    }

    /// Parses one occurrence of the first of the members `candidates` that matches the data.
    /// Returns false if none of them does, or if the occurrence has no data.
    fn parse_one_of(&mut self, st: &mut PState<'_>, sep: &mut Option<SepState>, candidates: &[usize]) -> PResult<bool> {
        let item = Item {
            can_be_empty: false,
            array: true,
            empty_is_absent: false,
            keeps_empty: false,
            single_optional: None,
            group: false,
        };
        let before = st.pos;
        let mut chosen = None;
        let outcome = optional_item(st, sep, &item, |st| {
            let mut failures = Vec::new();
            for &i in candidates {
                let m = st.mark();
                st.pous.push(Pou::default());
                st.pous_for_next_term = 1;
                st.occurs_index.push(self.counts[i] + 1);
                let r = parse_occurrence(st, self.ids[i], self.initiated);
                st.occurs_index.pop();
                let pou = st.pous.pop().expect("pushed above");
                st.pous_for_next_term = 0;
                match r {
                    Ok(in_infoset) => {
                        chosen = Some((i, in_infoset));
                        return Ok(());
                    }
                    Err(PErr::Parse(d)) if !pou.resolved => {
                        st.reset(&m);
                        failures.push(d.message);
                    }
                    Err(e) => {
                        // The member is known to exist, so the sequence does not end here
                        // either: its error also resolves the point of uncertainty of the
                        // occurrence (spec 9.3.3, 14.2).
                        if pou.resolved
                            && let Some(occurrence) = st.pous.last_mut()
                        {
                            occurrence.resolved = true;
                        }
                        return Err(e);
                    }
                }
            }
            Err(st.pe_for(self.what, format!("No member of the sequence matched: {}", failures.join("; "))))
        })?;
        match (outcome, chosen) {
            (Optional::Present, Some((i, in_infoset))) => self.counts[i] += u64::from(in_infoset),
            _ => return Ok(false),
        }
        Ok(st.pos != before)
    }

    /// Sorts the new children of the parent into schema order, and checks that each member
    /// that is neither optional nor an array occurs once (spec 14.3.3).
    fn finish(&self, st: &mut PState<'_>) -> PResult<()> {
        let position = |decl: u32| self.ids.iter().position(|m| m.0 == decl).unwrap_or(self.ids.len());
        let mut children = st.infoset.node(self.parent).children[self.first..].to_vec();
        children.sort_by_key(|c| position(st.infoset.node(*c).decl));
        st.infoset.node_mut(self.parent).children.truncate(self.first);
        st.infoset.node_mut(self.parent).children.extend(children);
        for (id, n) in self.ids.iter().zip(&self.counts) {
            let e = st.schema.element(*id);
            if e.is_array_or_optional() {
                continue;
            }
            let name = e.common.description.strip_prefix("element ").unwrap_or(&e.common.description);
            if *n == 0 {
                return Err(
                    st.pe_for(self.what, format!("Scalar Element Error: Required element {name} was not found"))
                );
            }
            if *n > 1 {
                return Err(st.pe_for(
                    self.what,
                    format!("Scalar Element Error: Multiple instances detected for scalar element {name}"),
                ));
            }
        }
        Ok(())
    }
}

/// An unordered sequence (spec 14.3). Its members are parsed like a repeating choice, and
/// then the new children are sorted into schema order.
fn unordered(st: &mut PState<'_>, s: &Sequence, sep: &mut Option<SepState>) -> PResult<()> {
    let mut members = Members::new(st, s)?;
    let all: Vec<usize> = (0..members.ids.len()).collect();
    while members.parse_one_of(st, sep, &all)? {}
    members.finish(st)
}

/// An ordered sequence with floating elements (spec 14.4). Where the data does not match the
/// element that comes next in the schema, it can have an occurrence of a floating element.
fn with_floating(st: &mut PState<'_>, s: &Sequence, sep: &mut Option<SepState>) -> PResult<()> {
    let schema = st.schema;
    let mut members = Members::new(st, s)?;
    let floating: Vec<usize> = (0..members.ids.len()).filter(|i| schema.element(members.ids[*i]).floating).collect();
    for (i, &id) in members.ids.clone().iter().enumerate() {
        let e = schema.element(id);
        if e.input_value_calc.is_some() {
            occurs::parse(st, id, sep, s.initiated_content, &mut 0)?;
            members.counts[i] = 1;
        } else if e.floating {
            let mut candidates = vec![i];
            candidates.extend(floating.iter().filter(|f| **f != i));
            // A floating element can also come later, so it is no error that it is not here.
            while (e.is_array_or_optional() || members.counts[i] == 0) && members.parse_one_of(st, sep, &candidates)? {}
        } else {
            loop {
                match expected(st, id, sep, s.initiated_content)? {
                    Expected::Found => members.counts[i] = 1,
                    Expected::NotHere(e) => {
                        if members.parse_one_of(st, sep, &floating)? {
                            continue;
                        }
                        if let Some(e) = e {
                            return Err(e);
                        }
                    }
                }
                break;
            }
        }
    }
    while members.parse_one_of(st, sep, &floating)? {}
    members.finish(st)
}

/// The outcome of parsing the element that comes next in the schema.
enum Expected {
    Found,
    /// The data has no occurrence at this position, which is an error if one is required.
    NotHere(Option<PErr>),
}

/// Parses all occurrences of the element that comes next in a sequence with floating elements.
/// The element is a point of uncertainty (spec 9.3.3), up to its first occurrence: no floating
/// element can come between the occurrences of an array.
fn expected(st: &mut PState<'_>, id: ElementId, sep: &mut Option<SepState>, initiated: bool) -> PResult<Expected> {
    let m = st.mark();
    let items = sep.as_ref().map(|s| s.items);
    st.pous.push(Pou::default());
    st.pous_for_next_term += 1;
    let mut found = 0;
    let r = occurs::parse(st, id, sep, initiated, &mut found);
    let pou = st.pous.pop().expect("pushed above");
    st.pous_for_next_term = 0;
    let error = match r {
        Ok(()) if found > 0 => return Ok(Expected::Found),
        Ok(()) => None,
        Err(e @ PErr::Parse(_)) if !pou.resolved && found == 0 => Some(e),
        Err(e) => return Err(e),
    };
    st.reset(&m);
    if let (Some(s), Some(items)) = (sep.as_mut(), items) {
        s.items = items;
    }
    Ok(Expected::NotHere(error))
}

/// True if a model group can be absent from the data: its initiator and terminator are not
/// known to occupy bits, and all of its content is optional. In a sequence whose separators
/// can be suppressed, such a group is optional like an element with minOccurs 0.
pub fn potentially_empty(schema: &Schema, t: &Term) -> bool {
    let zero_length = |d: &Option<dfdl_ir::Prop<Vec<Literal>>>| match d {
        None | Some(dfdl_ir::Prop::Expr(_)) => true,
        Some(dfdl_ir::Prop::Const(l)) => l.iter().any(|l| l.can_match_empty()),
    };
    let framing = |c: &TermCommon| !zero_length(&c.markup.initiator) || !zero_length(&c.markup.terminator);
    match t {
        Term::Element(id) => {
            let e = schema.element(*id);
            e.input_value_calc.is_some() || e.occurs.min == 0
        }
        Term::Sequence(s) => !framing(&s.common) && s.children.iter().all(|c| potentially_empty(schema, c)),
        Term::Choice(c) => !framing(&c.common) && c.branches.iter().any(|b| potentially_empty(schema, b)),
    }
}

/// Alignment, leading skip, text context and the statements that run before a group's content.
pub fn group_start(st: &mut PState<'_>, c: &TermCommon, cur: Option<NodeRef>) -> PResult<Option<TextCtx>> {
    let what = c.description.as_str();
    st.with_bit_order(c.bit_order, what, |st| {
        st.skip(c.leading_skip_bits)?;
        st.align(c.alignment_bits)
    })?;
    let tc = match &c.encoding {
        Some(_) => Some(text_ctx(st, c, cur)?),
        None => None,
    };
    statements::before_group(st, &c.statements, tc.as_ref(), cur, what)?;
    Ok(tc)
}

/// Parses the initiator of a group and pushes its terminator. Returns the terminator.
pub fn group_markup(
    st: &mut PState<'_>,
    c: &TermCommon,
    tc: Option<&TextCtx>,
    cur: Option<NodeRef>,
    initiated: bool,
    owns_pous: usize,
) -> PResult<Option<Vec<Literal>>> {
    let what = c.description.as_str();
    if let Some(p) = &c.markup.initiator {
        let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
        let list = markup::delims(st, p, cur, what)?;
        if initiated && let Some(m) = zero_length_initiator(&list) {
            return Err(st.sde(what, m));
        }
        if !markup::parse_markup(st, tc, &list)? {
            return Err(st.pe_for(what, markup::not_found(st, tc, "initiator", &list)));
        }
        if initiated {
            Pou::initiator_found(&mut st.pous, owns_pous);
        }
    }
    match &c.markup.terminator {
        Some(p) => {
            let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
            let list = markup::delims(st, p, cur, what)?;
            markup::push_frame(st, DelimKind::Terminator, list.clone(), tc);
            Ok(Some(list))
        }
        None => Ok(None),
    }
}

/// Parses the terminator of a group and the trailing skip.
pub fn group_end(
    st: &mut PState<'_>,
    c: &TermCommon,
    tc: Option<&TextCtx>,
    terminator: Option<&[Literal]>,
) -> PResult<()> {
    let what = c.description.as_str();
    if let (Some(list), Some(tc)) = (terminator, tc)
        && !markup::parse_markup(st, tc, list)?
        && !(c.markup.document_final_terminator_can_be_missing && st.pos >= st.input.bit_len())
    {
        return Err(st.pe_for(what, markup::not_found(st, tc, "terminator", list)));
    }
    st.skip(c.trailing_skip_bits)
}

/// Runs the expression asserts and discriminators of a group after its content, also when
/// the content ended in an error.
pub fn group_statements(st: &mut PState<'_>, c: &TermCommon, cur: Option<NodeRef>, r: PResult<()>) -> PResult<()> {
    let what = c.description.as_str();
    match r {
        Ok(()) => statements::expression_asserts(st, &c.statements, cur, what),
        Err(err) => Err(statements::after_error(st, &c.statements, cur, what, err)),
    }
}

pub fn parse(st: &mut PState<'_>, s: &Sequence, initiated: bool) -> PResult<()> {
    let owns_pous = std::mem::take(&mut st.pous_for_next_term);
    let cur = st.parent.map(NodeRef::Real);
    let tc = match group_start(st, &s.common, cur) {
        Ok(tc) => tc,
        Err(e) => {
            let e = statements::after_error(st, &s.common.statements, cur, &s.common.description, e);
            return Err(e.with_loc(&s.common.loc));
        }
    };
    let r = match &s.layer {
        Some(l) => layer::parse(st, l, &s.common.description, |st| body(st, s, tc.as_ref(), cur, initiated, owns_pous)),
        None => body(st, s, tc.as_ref(), cur, initiated, owns_pous),
    };
    let r = group_statements(st, &s.common, cur, r);
    statements::after_group(st, &s.common.statements);
    r.map_err(|e| e.with_loc(&s.common.loc))
}

fn body(
    st: &mut PState<'_>,
    s: &Sequence,
    tc: Option<&TextCtx>,
    cur: Option<NodeRef>,
    initiated: bool,
    owns_pous: usize,
) -> PResult<()> {
    let what = s.common.description.as_str();
    let terminator = group_markup(st, &s.common, tc, cur, initiated, owns_pous)?;
    let mut frames = terminator.is_some() as usize;
    let mut sep = None;
    let r = (|| {
        if let Some(p) = &s.separator {
            let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
            let lits = markup::delims(st, &p.delims, cur, what)?;
            markup::push_frame(st, DelimKind::Separator, lits.clone(), tc);
            frames += 1;
            sep = Some(SepState {
                lits,
                tc: *tc,
                position: p.position,
                policy: p.suppression,
                items: 0,
                omitted: None,
                trailing_empty: false,
                what: what.to_string(),
            });
        }
        children(st, s, &mut sep)
    })();
    for _ in 0..frames {
        st.delims.pop();
    }
    r?;
    group_end(st, &s.common, tc, terminator.as_deref())
}

fn children(st: &mut PState<'_>, s: &Sequence, sep: &mut Option<SepState>) -> PResult<()> {
    if s.kind == SequenceKind::Unordered {
        return unordered(st, s, sep);
    }
    if s.floating {
        return with_floating(st, s, sep);
    }
    let schema = st.schema;
    for c in &s.children {
        match c {
            Term::Element(id) => occurs::parse(st, *id, sep, s.initiated_content, &mut 0)?,
            _ if !has_rep(schema, c) => parse_term(st, c, s.initiated_content)?,
            _ if sep.as_ref().is_some_and(|s| s.policy != SeparatorSuppressionPolicy::Never)
                && potentially_empty(schema, c) =>
            {
                optional_item(st, sep, &Item::of(schema, c), |st| parse_term(st, c, s.initiated_content))?;
            }
            _ => required_item(st, sep, &Item::of(schema, c), |st| parse_term(st, c, s.initiated_content))?,
        }
    }
    match sep {
        Some(s) => s.end(st),
        None => Ok(()),
    }
}

/// Separators while writing a sequence (unparsing).
struct SepOut {
    lits: Vec<Literal>,
    tc: TextCtx,
    position: SeparatorPosition,
    policy: SeparatorSuppressionPolicy,
    new_line: String,
    /// Items written so far.
    items: u64,
    /// Empty items whose separators are written only if a present item follows.
    pending: u64,
}

impl SepOut {
    fn write(&self, st: &mut PState<'_>, what: &str) -> PResult<()> {
        markup::write_delim(st, &self.tc, &self.lits, &self.new_line, what)
    }

    fn before(&mut self, st: &mut PState<'_>, what: &str) -> PResult<()> {
        while self.pending > 0 {
            self.pending -= 1;
            self.before_one(st, what)?;
            self.after(st, what)?;
        }
        self.before_one(st, what)
    }

    fn before_one(&mut self, st: &mut PState<'_>, what: &str) -> PResult<()> {
        if self.position == SeparatorPosition::Prefix || (self.position == SeparatorPosition::Infix && self.items > 0) {
            self.write(st, what)?;
        }
        Ok(())
    }

    fn after(&mut self, st: &mut PState<'_>, what: &str) -> PResult<()> {
        if self.position == SeparatorPosition::Postfix {
            self.write(st, what)?;
        }
        self.items += 1;
        Ok(())
    }
}

/// Writes a sequence and its members with their separators (unparsing).
pub fn unparse(st: &mut PState<'_>, s: &Sequence, cursor: &mut usize) -> PResult<()> {
    let cur = st.parent.map(NodeRef::Real);
    let r = unparse_body(st, s, cursor, cur);
    statements::after_group(st, &s.common.statements);
    r.map_err(|e| e.with_loc(&s.common.loc))
}

fn unparse_body(st: &mut PState<'_>, s: &Sequence, cursor: &mut usize, cur: Option<NodeRef>) -> PResult<()> {
    let Some(l) = &s.layer else {
        let tc = unparse_group_start(st, &s.common, cur)?;
        return unparse_content(st, s, cursor, cur, tc);
    };
    // The markup of a layered sequence is part of the data of the layer, as when parsing.
    let tc = unparse_group_prefix(st, &s.common, cur)?;
    layer::unparse(st, l, &s.common.description, |st| {
        unparse_initiator(st, &s.common, tc.as_ref(), cur)?;
        unparse_content(st, s, cursor, cur, tc)
    })
}

/// Writes the terminator frame, the members and the end of a sequence (unparsing).
fn unparse_content(
    st: &mut PState<'_>,
    s: &Sequence,
    cursor: &mut usize,
    cur: Option<NodeRef>,
    tc: Option<TextCtx>,
) -> PResult<()> {
    let terminator = unparse_terminator_frame(st, &s.common, tc.as_ref(), cur)?;
    let r = unparse_members(st, s, cursor, cur, tc);
    if terminator.is_some() {
        st.delims.pop();
    }
    r?;
    unparse_group_end(st, &s.common, tc.as_ref(), terminator.as_deref(), cur)
}

fn unparse_members(
    st: &mut PState<'_>,
    s: &Sequence,
    cursor: &mut usize,
    cur: Option<NodeRef>,
    tc: Option<TextCtx>,
) -> PResult<()> {
    let what = s.common.description.as_str();
    let mut sep = match &s.separator {
        Some(p) => {
            let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
            Some(SepOut {
                lits: markup::delims(st, &p.delims, cur, what)?,
                tc,
                position: p.position,
                policy: p.suppression,
                new_line: markup::new_line(st, &s.common.markup.output_new_line, cur, what)?,
                items: 0,
                pending: 0,
            })
        }
        None => None,
    };
    if let Some(sep) = &sep {
        markup::push_frame(st, DelimKind::Separator, sep.lits.clone(), &sep.tc);
    }
    let r = unparse_items(st, s, cursor, &mut sep);
    if sep.is_some() {
        st.delims.pop();
    }
    r
}

fn unparse_items(st: &mut PState<'_>, s: &Sequence, cursor: &mut usize, sep: &mut Option<SepOut>) -> PResult<()> {
    let schema = st.schema;
    let what = s.common.description.as_str();
    for c in &s.children {
        match c {
            Term::Element(id) => {
                let e = schema.element(*id);
                let nodes = occurs::nodes_of(st, *id, cursor);
                if e.input_value_calc.is_some() {
                    continue;
                }
                if schema.rules.like_daffodil(Behavior::MissingOccurrences) {
                    occurs::check_min_occurs(st, *id, nodes.len() as u64)?;
                }
                let stop = occurs::needs_stop_value(st, *id, &nodes)?;
                for (i, n) in nodes.iter().enumerate() {
                    let Some(sep) = sep.as_mut() else {
                        occurs::unparse_occurrence(st, *id, *n, i)?;
                        continue;
                    };
                    let (pos, items, pending) = (st.pos, sep.items, sep.pending);
                    sep.before(st, what)?;
                    let content = st.pos;
                    occurs::unparse_occurrence(st, *id, *n, i)?;
                    // An optional occurrence with no data is suppressed like an absent one
                    // (spec 14.2.3).
                    let optional = e.is_array_or_optional() && i as u64 >= e.occurs.min
                        || sep.policy == SeparatorSuppressionPolicy::AnyEmpty
                            && e.is_array()
                            && matches!(e.content, dfdl_ir::Content::Complex(_))
                            && schema.rules.like_daffodil(Behavior::EmptyRequiredSeparator);
                    if optional && st.pos == content && sep.policy != SeparatorSuppressionPolicy::Never {
                        st.truncate_output(pos);
                        sep.items = items;
                        sep.pending = pending + (sep.policy != SeparatorSuppressionPolicy::AnyEmpty) as u64;
                    } else {
                        sep.after(st, what)?;
                    }
                }
                if stop {
                    if let Some(sep) = sep.as_mut() {
                        sep.before(st, what)?;
                    }
                    occurs::unparse_stop_value(st, *id, nodes.len())?;
                    if let Some(sep) = sep.as_mut() {
                        sep.after(st, what)?;
                    }
                }
                // Positional sequences keep the separators of absent occurrences (spec 14.2.2).
                // Where the data says how many occurrences there are, none are absent.
                if let Some(sep) = sep.as_mut()
                    && !matches!(e.occurs.kind, OccursCountKind::Expression | OccursCountKind::StopValue)
                    && sep.policy != SeparatorSuppressionPolicy::AnyEmpty
                    && let Some(max) = e.occurs.max
                {
                    sep.pending += max.saturating_sub(nodes.len() as u64);
                }
            }
            _ if !has_rep(schema, c) => unparse_term(st, c, cursor)?,
            _ => {
                let Some(sep) = sep.as_mut() else {
                    unparse_term(st, c, cursor)?;
                    continue;
                };
                let (pos, items, pending, first) = (st.pos, sep.items, sep.pending, *cursor);
                sep.before(st, what)?;
                let content = st.pos;
                unparse_term(st, c, cursor)?;
                let empty = st.pos == content && *cursor == first;
                if empty && sep.policy != SeparatorSuppressionPolicy::Never {
                    st.truncate_output(pos);
                    sep.items = items;
                    sep.pending = pending + (sep.policy != SeparatorSuppressionPolicy::AnyEmpty) as u64;
                } else {
                    sep.after(st, what)?;
                }
            }
        }
    }
    if let Some(sep) = sep.as_mut()
        && sep.policy == SeparatorSuppressionPolicy::Never
        && sep.pending > 0
    {
        let n = sep.pending;
        sep.pending = 0;
        for _ in 0..n {
            sep.before(st, what)?;
            sep.after(st, what)?;
        }
    }
    Ok(())
}

/// Writes the alignment, leading skip and initiator of a group, and runs its variable
/// statements (unparsing). Returns the text context of the group.
pub fn unparse_group_start(st: &mut PState<'_>, c: &TermCommon, cur: Option<NodeRef>) -> PResult<Option<TextCtx>> {
    let tc = unparse_group_prefix(st, c, cur)?;
    unparse_initiator(st, c, tc.as_ref(), cur)?;
    Ok(tc)
}

/// Writes the alignment and leading skip of a group, and runs its variable statements
/// (unparsing). Returns the text context of the group.
fn unparse_group_prefix(st: &mut PState<'_>, c: &TermCommon, cur: Option<NodeRef>) -> PResult<Option<TextCtx>> {
    let what = c.description.as_str();
    let fill = markup::fill_byte(st, c, cur)?;
    st.with_bit_order(c.bit_order, what, |st| {
        st.write_fill(c.leading_skip_bits, fill, what)?;
        st.write_align(c.alignment_bits, fill, what)
    })?;
    let tc = match &c.encoding {
        Some(_) => Some(text_ctx(st, c, cur)?),
        None => None,
    };
    statements::enter_group(st, &c.statements, cur)?;
    Ok(tc)
}

/// Writes the initiator of a group (unparsing).
fn unparse_initiator(st: &mut PState<'_>, c: &TermCommon, tc: Option<&TextCtx>, cur: Option<NodeRef>) -> PResult<()> {
    let what = c.description.as_str();
    if let Some(p) = &c.markup.initiator {
        let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
        let list = markup::delims(st, p, cur, what)?;
        let nl = markup::new_line(st, &c.markup.output_new_line, cur, what)?;
        markup::write_delim(st, tc, &list, &nl, what)?;
    }
    Ok(())
}

/// Evaluates the terminator of a group and makes it an in-scope delimiter (unparsing).
pub fn unparse_terminator_frame(
    st: &mut PState<'_>,
    c: &TermCommon,
    tc: Option<&TextCtx>,
    cur: Option<NodeRef>,
) -> PResult<Option<Vec<Literal>>> {
    let what = c.description.as_str();
    let Some(p) = &c.markup.terminator else { return Ok(None) };
    let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
    let list = markup::delims(st, p, cur, what)?;
    markup::push_frame(st, DelimKind::Terminator, list.clone(), tc);
    Ok(Some(list))
}

/// Writes the terminator and trailing skip of a group (unparsing).
pub fn unparse_group_end(
    st: &mut PState<'_>,
    c: &TermCommon,
    tc: Option<&TextCtx>,
    terminator: Option<&[Literal]>,
    cur: Option<NodeRef>,
) -> PResult<()> {
    let what = c.description.as_str();
    if let Some(list) = terminator {
        let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
        let nl = markup::new_line(st, &c.markup.output_new_line, cur, what)?;
        markup::write_delim(st, tc, list, &nl, what)?;
    }
    let fill = markup::fill_byte(st, c, cur)?;
    st.write_fill(c.trailing_skip_bits, fill, what)?;
    Ok(())
}
