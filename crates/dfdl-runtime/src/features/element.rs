//! Parsing one occurrence of an element: framing, content and statements (spec 9.2, 9.5).

use crate::expr_ctx::{self, NodeRef};
use crate::features::length::{self, Region};
use crate::features::markup::{self, TextCtx, text_ctx};
use crate::features::{binary, nil, parse_term, rep_type, statements, text, unparse_term, validation};
use crate::state::{DelimFrame, DelimKind, PErr, PResult, PState, Pou};
use dfdl_core::infoset::NodeId;
use dfdl_core::props::{DelimiterPolicy, LengthUnits, NilKind, Representation};
use dfdl_core::{Behavior, Check, PrimType, Value};
use dfdl_io::Charset;
use dfdl_ir::literals::{Literal, LiteralPart};
use dfdl_ir::markup::zero_length_initiator;
use dfdl_ir::{Content, Element, ElementDefault, ElementId, Length, NilSpec, Prop, SimpleType, Term};

/// Parses one occurrence of an element and adds it to the infoset under `st.parent`.
///
/// `initiated` is true when the enclosing group has dfdl:initiatedContent 'yes': then a
/// found initiator resolves the innermost point of uncertainty.
pub fn parse_element(st: &mut PState<'_>, id: ElementId, initiated: bool) -> PResult<NodeId> {
    let loc = &st.schema.element(id).common.loc;
    parse_element_inner(st, id, initiated).map_err(|e| e.with_loc(loc))
}

fn parse_element_inner(st: &mut PState<'_>, id: ElementId, initiated: bool) -> PResult<NodeId> {
    let schema = st.schema;
    let e = schema.element(id);
    let what = e.common.description.as_str();
    let owns_pous = std::mem::take(&mut st.pous_for_next_term);
    st.steps += 1;
    if st.steps > crate::state::MAX_STEPS {
        return Err(st.sde(what, "The parse stopped after creating too many elements"));
    }
    let node = st.infoset.add(st.parent, e.name.clone(), e.simple().map(|s| s.prim), id.0);
    st.infoset.node_mut(node).hidden = e.hidden;
    let cur = Some(NodeRef::Real(node));
    if let Err(err) = element_body(st, e, node, initiated, owns_pous) {
        return Err(statements::after_error(st, &e.common.statements, cur, what, err));
    }
    statements::after_element(st, &e.common.statements, cur, what)?;
    Ok(node)
}

/// Parses an element without its expression statements, which run after it.
fn element_body(st: &mut PState<'_>, e: &Element, node: NodeId, initiated: bool, owns_pous: usize) -> PResult<()> {
    let what = e.common.description.as_str();
    let cur = Some(NodeRef::Real(node));
    if let Some(ivc) = &e.input_value_calc {
        let prim = e.simple().map(|s| s.prim).unwrap_or(PrimType::String);
        let v = expr_ctx::eval(st, ivc, cur, what)?;
        let v = v.cast_to(prim).map_err(|m| st.pe_for(what, m))?;
        st.infoset.node_mut(node).value = Some(v);
        return Ok(());
    }
    if let Some(rep) = &e.rep_type {
        return rep_type::parse(st, e, rep, node);
    }

    st.with_bit_order(e.common.bit_order, what, |st| {
        st.skip(e.common.leading_skip_bits)?;
        st.align(e.common.alignment_bits)
    })?;
    let tc = match &e.common.encoding {
        Some(_) => Some(text_ctx(st, &e.common, cur)?),
        None => None,
    };
    statements::pattern_asserts(st, &e.common.statements, tc.as_ref(), what)?;
    let data_start = st.pos;
    let tc = tc.as_ref();
    let nil = nil_framing(e);
    let mut mode = NilMode::Either;
    if let Some((initiator, terminator)) = nil {
        // The nil representation has other delimiters than a value: try it first.
        let m = st.mark();
        let only_nil = Framing { initiator, terminator, nil: NilMode::Only, empty: false };
        match framed(st, e, node, tc, initiated, owns_pous, only_nil) {
            Ok(()) => {
                st.skip(e.common.trailing_skip_bits)?;
                st.infoset.node_mut(node).data_range = Some((data_start, st.pos));
                return Ok(());
            }
            Err(PErr::Parse(_)) => {
                st.reset(&m);
                clear_parsed(st, node);
            }
            Err(err) => return Err(err),
        }
        mode = NilMode::Never;
    }
    let m = st.mark();
    let all = Framing { initiator: true, terminator: true, nil: mode, empty: empty_framing(e).is_none() };
    match framed(st, e, node, tc, initiated, owns_pous, all) {
        Err(PErr::Parse(first)) if let Some((initiator, terminator)) = empty_framing(e) => {
            // The empty representation has other delimiters than a value: try it.
            st.reset(&m);
            clear_parsed(st, node);
            let empty = Framing { initiator, terminator, nil: mode, empty: true };
            match framed(st, e, node, tc, initiated, owns_pous, empty) {
                Ok(()) if st.infoset.node(node).content_range.is_some_and(|(s, e)| s == e) => {}
                Ok(()) | Err(PErr::Parse(_)) => {
                    st.reset(&m);
                    clear_parsed(st, node);
                    return Err(PErr::Parse(first));
                }
                Err(err) => return Err(err),
            }
        }
        r => r?,
    }
    st.skip(e.common.trailing_skip_bits)?;
    st.infoset.node_mut(node).data_range = Some((data_start, st.pos));
    Ok(())
}

/// Forgets what a failed attempt to parse an element set on its node.
fn clear_parsed(st: &mut PState<'_>, node: NodeId) {
    let n = st.infoset.node_mut(node);
    n.nilled = false;
    n.value = None;
    n.content_range = None;
    n.value_range = None;
}

/// The initiator and terminator of the empty representation, if they differ from those of
/// a value (dfdl:emptyValueDelimiterPolicy, spec 9.2.2).
fn empty_framing(e: &Element) -> Option<(bool, bool)> {
    let (i, t) = match e.empty_value_delimiter_policy {
        DelimiterPolicy::None => (false, false),
        DelimiterPolicy::Initiator => (true, false),
        DelimiterPolicy::Terminator => (false, true),
        DelimiterPolicy::Both => return None,
    };
    let has_i = e.common.markup.initiator.is_some();
    let has_t = e.common.markup.terminator.is_some();
    ((has_i && !i) || (has_t && !t)).then_some((i, t))
}

/// Whether a literal nil representation may be recognized in the content of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NilMode {
    /// Nil or a value.
    Either,
    /// Only nil: other content is a parse error.
    Only,
    /// Only a value, because the delimiters that were found are not those of the nil
    /// representation.
    Never,
}

/// Which delimiters of an element to parse, and whether its content may be nil.
#[derive(Clone, Copy, Debug)]
struct Framing {
    initiator: bool,
    terminator: bool,
    nil: NilMode,
    /// These are the delimiters of the empty representation.
    empty: bool,
}

/// The initiator and terminator of a literal nil representation, if they differ from those
/// of a value (dfdl:nilValueDelimiterPolicy, spec 13.16).
fn nil_framing(e: &Element) -> Option<(bool, bool)> {
    let n = e.nil.as_ref().filter(|n| n.kind != NilKind::LogicalValue)?;
    let (i, t) = match n.delimiter_policy {
        DelimiterPolicy::None => (false, false),
        DelimiterPolicy::Initiator => (true, false),
        DelimiterPolicy::Terminator => (false, true),
        DelimiterPolicy::Both => (true, true),
    };
    let has_i = e.common.markup.initiator.is_some();
    let has_t = e.common.markup.terminator.is_some();
    ((has_i && !i) || (has_t && !t)).then_some((i, t))
}

/// Parses the initiator, the content and the terminator of an element.
fn framed(
    st: &mut PState<'_>,
    e: &Element,
    node: NodeId,
    tc: Option<&TextCtx>,
    initiated: bool,
    owns_pous: usize,
    f: Framing,
) -> PResult<()> {
    let what = e.common.description.as_str();
    let cur = Some(NodeRef::Real(node));
    if f.initiator
        && let Some(p) = &e.common.markup.initiator
    {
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
    let terminator = match &e.common.markup.terminator {
        Some(p) if f.terminator => Some(markup::delims(st, p, cur, what)?),
        _ => None,
    };
    if let (Some(dfdl_ir::Prop::Expr(_)), Some(l), Length::Delimited) =
        (&e.common.markup.terminator, &terminator, &e.length)
    {
        dfdl_ir::literals::check_delimited_terminator(l).map_err(|m| st.sde(what, m))?;
    }
    if let (Some(l), Some(tc)) = (&terminator, tc) {
        markup::push_frame(st, DelimKind::Terminator, l.clone(), tc);
    }
    let r = content(st, e, node, tc, f);
    if terminator.is_some() && tc.is_some() {
        st.delims.pop();
    }
    r?;
    if let Some(l) = &terminator {
        parse_terminator(st, e, l, tc)?;
    }
    Ok(())
}

fn parse_terminator(st: &mut PState<'_>, e: &Element, list: &[Literal], tc: Option<&TextCtx>) -> PResult<()> {
    let what = e.common.description.as_str();
    let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
    if markup::parse_markup(st, tc, list)? {
        return Ok(());
    }
    if e.common.markup.document_final_terminator_can_be_missing && st.pos >= st.input.bit_len() {
        return Ok(());
    }
    Err(st.pe_for(what, markup::not_found(st, tc, "terminator", list)))
}

fn content(st: &mut PState<'_>, e: &Element, node: NodeId, tc: Option<&TextCtx>, f: Framing) -> PResult<()> {
    match &e.content {
        Content::Simple(s) => simple(st, e, s, node, tc, f),
        Content::Complex(t) => complex(st, e, t, node, tc, f.nil),
    }
}

fn not_nil(st: &PState<'_>, what: &str) -> PErr {
    st.pe_for(what, "The data is not the nil representation")
}

fn escape_chars(
    st: &mut PState<'_>,
    e: &Element,
    s: &SimpleType,
    node: NodeId,
) -> PResult<(Option<char>, Option<char>)> {
    let what = e.common.description.as_str();
    let Some(es) = s.text.as_ref().and_then(|t| t.escape_scheme.as_ref()) else { return Ok((None, None)) };
    let one = |p: &Option<dfdl_ir::Prop<String>>| -> PResult<Option<char>> {
        match p {
            None => Ok(None),
            // The compiler already decoded the entities of constant values.
            Some(dfdl_ir::Prop::Const(s)) => Ok(s.chars().next()),
            Some(p) => {
                let s = expr_ctx::prop(st, p, Some(NodeRef::Real(node)), what, expr_ctx::to_string)?;
                let s = dfdl_ir::literals::decode_text(&s).map_err(|m| st.sde(what, m))?;
                Ok(s.chars().next())
            }
        }
    };
    let chars = (one(&es.escape_char)?, one(&es.escape_escape_char)?);
    // The frame of the element's own terminator is the last one.
    let own = usize::from(e.common.markup.terminator.is_some()).min(st.delims.len());
    let (enclosing, own) = st.delims.split_at(st.delims.len() - own);
    if let Some(m) = escape_conflict(enclosing, chars) {
        return Err(st.sde(what, m));
    }
    if let Some(m) = escape_conflict(own, chars) {
        st.report(Check::EscapeStartsTerminator, what, m)?;
    }
    Ok(chars)
}

/// The escape characters cannot start an in-scope separator or terminator (spec 13.2.1).
fn escape_conflict(frames: &[DelimFrame], chars: (Option<char>, Option<char>)) -> Option<String> {
    for c in [chars.0, chars.1].into_iter().flatten() {
        for f in frames {
            let starts = |d: &&Literal| match d.parts.first() {
                Some(LiteralPart::Char(first)) => {
                    *first == c || f.ignore_case && first.to_lowercase().eq(c.to_lowercase())
                }
                _ => false,
            };
            if let Some(d) = f.delims.iter().find(starts) {
                let kind = match f.kind {
                    DelimKind::Separator => "separator",
                    DelimKind::Terminator => "terminator",
                };
                return Some(format!(
                    "dfdl:terminator and dfdl:separator may not begin with the dfdl:escapeCharacter or \
                     dfdl:escapeEscapeCharacter, but the {kind} '{d}' begins with '{c}'"
                ));
            }
        }
    }
    None
}

fn simple(
    st: &mut PState<'_>,
    e: &Element,
    s: &SimpleType,
    node: NodeId,
    tc: Option<&TextCtx>,
    f: Framing,
) -> PResult<()> {
    let nil = f.nil;
    let what = e.common.description.as_str();
    if s.representation == Representation::Text {
        let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
        st.align(tc.charset.alignment_bits() as u64)?;
    }
    let region = length::simple_region(st, e, node, tc)?;
    let start = st.pos;
    let value = match s.representation {
        Representation::Text => {
            let tc = tc.expect("checked above");
            let raw = match region {
                Region::Bits(n) => {
                    if n > st.remaining() {
                        return Err(insufficient(st, what, n));
                    }
                    let in_bytes = matches!(
                        e.length,
                        Length::Explicit { units: LengthUnits::Bytes, .. }
                            | Length::Prefixed { units: LengthUnits::Bytes, .. }
                    );
                    let t = text::decode_region(st, tc, start, start + n, in_bytes, what)?;
                    st.pos = start + n;
                    t
                }
                Region::Chars(n) => {
                    let (t, end) = text::decode_chars(st, tc, start, n, what)?;
                    st.pos = end;
                    t
                }
                Region::Delimited => {
                    let (esc, esc_esc) = escape_chars(st, e, s, node)?;
                    let es = s.text.as_ref().and_then(|t| t.escape_scheme.as_ref());
                    let sc = markup::scan(st, tc, es.map(|es| (es, esc, esc_esc))).map_err(|m| st.pe_for(what, m))?;
                    st.pos = sc.end;
                    sc.text
                }
            };
            st.infoset.node_mut(node).content_range = Some((start, st.pos));
            let rep = s.text.as_ref().expect("text representation");
            let trimmed = text::trim(&raw, &rep.padding);
            let bits = |t: &str| -> u64 { t.chars().map(|c| tc.charset.encoded_bits(c).unwrap_or(8) as u64).sum() };
            let lead = trimmed.as_ptr() as usize - raw.as_ptr() as usize;
            let trail = raw.len() - lead - trimmed.len();
            let value_start = start + bits(&raw[..lead]);
            let value_end = st.pos - bits(&raw[raw.len() - trail..]);
            st.infoset.node_mut(node).value_range = Some((value_start, value_end.max(value_start)));
            if nil != NilMode::Never && nil::text_is_nil(e, &raw, trimmed, tc.ignore_case) {
                st.infoset.node_mut(node).nilled = true;
                return Ok(());
            }
            if nil == NilMode::Only {
                return Err(not_nil(st, what));
            }
            if f.empty && st.pos == start && empty_representation(st, e, s, node, f)? {
                return Ok(());
            }
            if trimmed.is_empty() && s.prim != PrimType::String {
                return Err(st.pe_for(what, format!("Unable to parse {} from empty string", s.prim)));
            }
            text::convert(st, s.prim, rep, tc.charset, trimmed, node, what)?
        }
        Representation::Binary => {
            let n = match region {
                Region::Bits(n) => n,
                Region::Chars(_) => {
                    return Err(st.sde(what, "lengthUnits 'characters' is not allowed for binary data"));
                }
                Region::Delimited => delimited_binary(st, s, tc, what)?,
            };
            if nil != NilMode::Never
                && n.is_multiple_of(8)
                && let Some(bytes) = st.input.read_bytes(start, n / 8, st.bit_order)
                && nil::binary_is_nil(e, &bytes, tc.map(|t| t.charset))
            {
                st.pos = start + n;
                st.infoset.node_mut(node).content_range = Some((start, st.pos));
                st.infoset.node_mut(node).nilled = true;
                return Ok(());
            }
            if nil == NilMode::Only {
                return Err(not_nil(st, what));
            }
            if f.empty && n == 0 && empty_representation(st, e, s, node, f)? {
                st.infoset.node_mut(node).content_range = Some((start, start));
                return Ok(());
            }
            binary::parse(st, s, n, NodeRef::Real(node), what)?
        }
    };
    st.infoset.node_mut(node).content_range = Some((start, st.pos));
    if nil::value_is_nil(e, &value) {
        st.infoset.node_mut(node).nilled = true;
        return Ok(());
    }
    st.infoset.node_mut(node).value = Some(value);
    Ok(())
}

/// Applies the rules for the empty representation (spec 9.4.2). A required occurrence takes the
/// default value. An optional number, calendar or boolean gets no value, so it is not added to
/// the infoset (see [`super::occurs::parse_occurrence`]). Returns false if the content is to be
/// converted like other content.
fn empty_representation(st: &mut PState<'_>, e: &Element, s: &SimpleType, node: NodeId, f: Framing) -> PResult<bool> {
    if e.empty_is_absent {
        return Ok(false);
    }
    if !is_required(st, e) {
        // Without framing, the occurrence has length zero, and the sequence handles that.
        let framed = f.initiator && e.common.markup.initiator.is_some()
            || f.terminator && e.common.markup.terminator.is_some()
            || matches!(e.length, Length::Prefixed { .. });
        return Ok(framed && !matches!(s.prim, PrimType::String | PrimType::HexBinary));
    }
    match e.default_value() {
        None => return Ok(false),
        Some(ElementDefault::Nil) => st.infoset.node_mut(node).nilled = true,
        Some(ElementDefault::Value(d)) => {
            let v = Value::parse_lexical(s.prim, d).map_err(|m| st.sde(&e.common.description, m))?;
            st.infoset.node_mut(node).value = Some(v);
        }
    }
    Ok(true)
}

/// Whether the current occurrence is required: its index is not greater than minOccurs
/// (spec 9.4.1).
fn is_required(st: &PState<'_>, e: &Element) -> bool {
    !e.is_array_or_optional() || st.occurs_index.last().is_some_and(|i| *i <= e.occurs.min)
}

/// The number of bits up to the next delimiter. Only xs:hexBinary and packed decimal
/// numbers and calendars can be delimited (spec 12.3.2).
fn delimited_binary(st: &PState<'_>, s: &SimpleType, tc: Option<&TextCtx>, what: &str) -> PResult<u64> {
    if s.prim != PrimType::HexBinary && !s.is_packed() {
        return Err(st.sde(what, format!("lengthKind 'delimited' is not supported for binary {}", s.prim)));
    }
    let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
    let raw = TextCtx { charset: Charset::Iso8859_1, ..*tc };
    let sc = markup::scan(st, &raw, None).map_err(|m| st.pe_for(what, m))?;
    Ok(sc.end - st.pos)
}

fn insufficient(st: &PState<'_>, what: &str, needed: u64) -> crate::state::PErr {
    st.pe_for(
        what,
        format!("Insufficient bits in data. Needed {needed} bit(s) but found only {} available", st.remaining()),
    )
}

fn complex(
    st: &mut PState<'_>,
    e: &Element,
    term: &Term,
    node: NodeId,
    tc: Option<&TextCtx>,
    nil: NilMode,
) -> PResult<()> {
    let end = length::complex_end(st, e, node, tc)?;
    // The content starts after the length prefix, if there is one.
    let start = st.pos;
    if nil != NilMode::Never && nil::complex_can_be_nil(e) {
        let empty = match end {
            Some(end) => end == start,
            None => st.pos >= st.limit || tc.is_some_and(|tc| markup::delimiter_at(st, tc, st.pos)),
        };
        if empty {
            st.infoset.node_mut(node).nilled = true;
            st.infoset.node_mut(node).content_range = Some((start, start));
            return Ok(());
        }
    }
    if nil == NilMode::Only {
        return Err(not_nil(st, &e.common.description));
    }
    let saved_parent = st.parent;
    let saved_limit = st.limit;
    st.parent = Some(node);
    if let Some(end) = end {
        st.limit = end.min(saved_limit);
        // Expressions in the content can use a length that is known (dfdl:contentLength). A
        // length prefix gives the value length too. An explicit length does not, because it
        // can include fill, which the value length excludes (spec 18.5.3).
        let n = st.infoset.node_mut(node);
        n.content_range = Some((start, end));
        if matches!(e.length, Length::Prefixed { .. }) {
            n.value_range = Some((start, end));
        }
    }
    let r = parse_term(st, term, false);
    st.parent = saved_parent;
    st.limit = saved_limit;
    r?;
    st.infoset.node_mut(node).value_range = Some((start, st.pos));
    if let Some(end) = end {
        if end > saved_limit {
            let (bits, found) = (end - start, saved_limit - start);
            return Err(st.pe_for(
                &e.common.description,
                format!("Insufficient bits in data. Needed {bits} bit(s) but found only {found} available"),
            ));
        }
        st.pos = end;
    }
    st.infoset.node_mut(node).content_range = Some((start, st.pos));
    Ok(())
}

/// Writes one occurrence of an element, the node `node` of the augmented infoset (unparsing).
pub fn unparse_element(st: &mut PState<'_>, id: ElementId, node: NodeId) -> PResult<()> {
    let loc = &st.schema.element(id).common.loc;
    unparse_element_inner(st, id, node).map_err(|e| e.with_loc(loc))
}

fn unparse_element_inner(st: &mut PState<'_>, id: ElementId, node: NodeId) -> PResult<()> {
    let schema = st.schema;
    let e = schema.element(id);
    let what = e.common.description.as_str();
    if e.input_value_calc.is_some() {
        return Ok(());
    }
    let cur = Some(NodeRef::Real(node));
    if let Some(rep) = &e.rep_type {
        rep_type::unparse(st, e, rep, node)?;
        return statements::set_variables(st, &e.common.statements, cur);
    }
    if let Some(ovc) = &e.output_value_calc {
        let prim = e.simple().map(|s| s.prim).unwrap_or(PrimType::String);
        let v = match st.pending_failure(|st| expr_ctx::eval(st, ovc, cur, what))? {
            Ok(v) => v.cast_to(prim).map_err(|m| st.ue_for(what, m))?,
            // The value needs data that comes later: write a placeholder in this pass.
            Err(_) => {
                st.provisional.insert(node);
                placeholder(prim)
            }
        };
        st.infoset.node_mut(node).value = Some(v);
    }
    let fill = markup::fill_byte(st, &e.common, cur)?;
    st.with_bit_order(e.common.bit_order, what, |st| {
        st.write_fill(e.common.leading_skip_bits, fill, what)?;
        st.write_align(e.common.alignment_bits, fill, what)
    })?;
    let tc = match &e.common.encoding {
        Some(_) => Some(text_ctx(st, &e.common, cur)?),
        None => None,
    };
    let new_line = &markup::new_line(st, &e.common.markup.output_new_line, cur, what)?;
    let data_start = st.pos;
    if let Some(p) = &e.common.markup.initiator {
        let tc = tc.as_ref().ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
        let list = markup::delims(st, p, cur, what)?;
        markup::write_delim(st, tc, &list, new_line, what)?;
    }
    let terminator = match &e.common.markup.terminator {
        Some(p) => Some(markup::delims(st, p, cur, what)?),
        None => None,
    };
    if let (Some(dfdl_ir::Prop::Expr(_)), Some(l), Length::Delimited) =
        (&e.common.markup.terminator, &terminator, &e.length)
    {
        dfdl_ir::literals::check_delimited_terminator(l).map_err(|m| st.sde(what, m))?;
    }
    if let (Some(l), Some(tc)) = (&terminator, &tc) {
        markup::push_frame(st, DelimKind::Terminator, l.clone(), tc);
    }
    let content_start = st.pos;
    let r = match &e.length {
        Length::Prefixed { prefix, includes_prefix_length, units } => {
            unparse_prefixed(st, e, node, tc.as_ref(), *prefix, *includes_prefix_length, *units)
        }
        _ => unparse_content(st, e, node, tc.as_ref()),
    };
    if terminator.is_some() && tc.is_some() {
        st.delims.pop();
    }
    r?;
    // dfdl:emptyValueDelimiterPolicy and dfdl:nilValueDelimiterPolicy (spec 12.2, 13.16).
    let empty = st.pos == content_start;
    let policy = match &e.nil {
        Some(n) if st.infoset.node(node).nilled => n.delimiter_policy,
        _ if st.schema.rules.like_daffodil(Behavior::EmptyContentDelimiters) => DelimiterPolicy::Both,
        _ => e.empty_value_delimiter_policy,
    };
    if empty && matches!(policy, DelimiterPolicy::None | DelimiterPolicy::Terminator) {
        st.truncate_output(data_start);
    }
    if let Some(list) = &terminator
        && !(empty && matches!(policy, DelimiterPolicy::None | DelimiterPolicy::Initiator))
    {
        let tc = tc.as_ref().ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
        markup::write_delim(st, tc, list, new_line, what)?;
    }
    st.write_fill(e.common.trailing_skip_bits, fill, what)?;
    st.infoset.node_mut(node).data_range = Some((data_start, st.pos));
    statements::set_variables(st, &e.common.statements, cur)
}

fn unparse_content(st: &mut PState<'_>, e: &Element, node: NodeId, tc: Option<&TextCtx>) -> PResult<()> {
    match &e.content {
        Content::Simple(s) => unparse_simple(st, e, s, node, tc),
        Content::Complex(t) => unparse_complex(st, e, t, node, tc),
    }
}

/// The most times a length prefix and its content are written until the length is right.
const MAX_PREFIX_TRIES: usize = 4;

/// Writes a length prefix and the content after it (spec 12.3.5). The content length is not
/// known before the content is written, so the prefix is written with a guess first, and both
/// are written again while the guess is wrong.
fn unparse_prefixed(
    st: &mut PState<'_>,
    e: &Element,
    node: NodeId,
    tc: Option<&TextCtx>,
    prefix: ElementId,
    includes: bool,
    units: LengthUnits,
) -> PResult<()> {
    let what = e.common.description.as_str();
    let start = st.pos;
    let vars = st.vars.borrow().clone();
    let mut guess = 0;
    for _ in 0..MAX_PREFIX_TRIES {
        let pe = st.schema.element(prefix);
        let prim = pe.simple().map(|s| s.prim).unwrap_or(PrimType::Long);
        let pn = st.infoset.add(Some(node), pe.name.clone(), Some(prim), prefix.0);
        let v = Value::Integer(guess.into()).cast_to(prim).map_err(|m| st.ue_for(what, m))?;
        st.infoset.node_mut(pn).value = Some(v);
        let r = unparse_element(st, prefix, pn);
        st.infoset.remove_last(pn);
        r?;
        let content_start = st.pos;
        unparse_content(st, e, node, tc)?;
        let from = if includes { start } else { content_start };
        let bits = st.pos - from;
        let n = match (units, tc) {
            (LengthUnits::Bits, _) => bits,
            (LengthUnits::Bytes, _) => bits.div_ceil(8),
            (LengthUnits::Characters, Some(tc)) => markup::written_characters(st, tc, from),
            (LengthUnits::Characters, None) => {
                return Err(st.sde(what, "lengthUnits 'characters' requires the encoding property"));
            }
        };
        if n == guess {
            // The range facets of the prefix type are always checked (spec 12.3.4).
            if let Some(s) = pe.simple() {
                validation::check_range(&s.facets, &Value::Integer(n.into()))
                    .map_err(|m| st.ue_for(what, format!("The length prefix is not valid: {m}")))?;
            }
            return Ok(());
        }
        guess = n;
        st.truncate_output(start);
        *st.vars.borrow_mut() = vars.clone();
    }
    Err(st.ue_for(what, "The length prefix does not match the length of the content"))
}

/// A value of the type `prim` that stands in for a value that is not known yet.
fn placeholder(prim: PrimType) -> Value {
    let text = match prim {
        PrimType::String | PrimType::HexBinary | PrimType::AnyUri => "",
        PrimType::Boolean => "false",
        PrimType::Date => "1970-01-01",
        PrimType::Time => "00:00:00",
        PrimType::DateTime => "1970-01-01T00:00:00",
        _ => "0",
    };
    Value::parse_lexical(prim, text).unwrap_or(Value::String(String::new()))
}

/// The length of a content region in bits, or in characters of a variable-width encoding.
/// `None` means the content has its natural length, also when the length needs a value that
/// a later unparse pass will know.
fn unparse_region(st: &mut PState<'_>, e: &Element, node: NodeId, tc: Option<&TextCtx>) -> PResult<Option<Region>> {
    let what = e.common.description.as_str();
    let Length::Explicit { length, units } = &e.length else { return Ok(None) };
    let cur = Some(NodeRef::Real(node));
    let Ok(n) =
        st.pending_failure(|st| expr_ctx::prop(st, length, cur, what, expr_ctx::non_negative("dfdl:length")))?
    else {
        return Ok(None);
    };
    Ok(Some(match units {
        LengthUnits::Bits => Region::Bits(n),
        LengthUnits::Bytes => Region::Bits(n * 8),
        LengthUnits::Characters => match tc.and_then(|tc| tc.fixed_width()) {
            Some(w) => Region::Bits(n * w as u64),
            None => Region::Chars(n),
        },
    }))
}

fn unparse_simple(st: &mut PState<'_>, e: &Element, s: &SimpleType, node: NodeId, tc: Option<&TextCtx>) -> PResult<()> {
    let what = e.common.description.as_str();
    let fill = tc.map_or(e.common.fill_byte, |tc| tc.fill);
    let nil = match &e.nil {
        _ if !st.infoset.node(node).nilled => None,
        Some(spec) => Some(spec),
        None => return Err(st.sde(what, "The element is nilled but has no nil representation")),
    };
    let literal_nil = nil.filter(|n| n.kind != NilKind::LogicalValue);
    if s.representation == Representation::Text || literal_nil.is_some() {
        let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
        st.write_align(tc.charset.alignment_bits() as u64, fill, what)?;
    }
    let region = unparse_region(st, e, node, tc)?;
    let start = st.pos;
    if let Some(spec) = literal_nil {
        let range = unparse_literal_nil(st, e, s, spec, node, tc.expect("checked above"), region)?;
        st.infoset.node_mut(node).value_range = Some(range);
    } else {
        // A logical nil value is written like any other value (spec 13.15).
        let v = match nil.and_then(|n| n.logical_values.first()) {
            Some(lv) => Value::parse_lexical(s.prim, lv).map_err(|m| st.sde(what, m))?,
            None => {
                let v = st.infoset.node(node).value.clone();
                v.ok_or_else(|| st.ue_for(what, format!("Element {} has no value", e.name)))?
            }
        };
        match s.representation {
            Representation::Text => {
                let tc = tc.expect("checked above");
                let rep = s.text.as_ref().expect("text representation");
                let mut text = text::format(st, s.prim, rep, tc.charset, &v, node, what)?;
                if let (Length::Delimited, Some(es)) = (&e.length, &rep.escape_scheme) {
                    let (esc, esc_esc) = escape_chars(st, e, s, node)?;
                    text = markup::escape(st, &text, es, esc, esc_esc);
                }
                let range = write_text_value(st, e, s, tc, &text, region)?;
                st.infoset.node_mut(node).value_range = Some(range);
            }
            Representation::Binary => {
                let bits = match region {
                    Some(Region::Bits(b)) => Some(b),
                    None if matches!(e.length, Length::Prefixed { .. }) => binary::min_bits(st, s, &v, what)?,
                    Some(Region::Delimited) | None => None,
                    Some(Region::Chars(_)) => {
                        return Err(st.sde(what, "lengthUnits 'characters' is not allowed for binary data"));
                    }
                };
                binary::unparse(st, s, &v, bits, NodeRef::Real(node), fill, what)?;
            }
        }
    }
    st.infoset.node_mut(node).content_range = Some((start, st.pos));
    Ok(())
}

/// Writes the literal nil value of a simple element (spec 13.15). Returns the range of the
/// value without padding.
fn unparse_literal_nil(
    st: &mut PState<'_>,
    e: &Element,
    s: &SimpleType,
    spec: &NilSpec,
    node: NodeId,
    tc: &TextCtx,
    region: Option<Region>,
) -> PResult<(u64, u64)> {
    let what = e.common.description.as_str();
    let Some(literal) = spec.literals.first() else {
        return Err(st.sde(what, "dfdl:nilValue must not be empty"));
    };
    let mut literal = literal.clone();
    let is_byte = |p: &LiteralPart| matches!(p, LiteralPart::Byte(_));
    if spec.kind == NilKind::LiteralCharacter {
        // The character or byte is repeated to the length of the element.
        let width = if literal.parts.iter().any(is_byte) { 8 } else { tc.charset.min_width() as u64 };
        let times = match region {
            Some(Region::Chars(n)) => n,
            Some(Region::Bits(n)) => n / width,
            Some(Region::Delimited) | None => 1,
        };
        let parts = literal.parts.len() * times as usize;
        literal.parts = literal.parts.iter().cycle().take(parts).cloned().collect();
    }
    let new_line = markup::new_line(st, &e.common.markup.output_new_line, Some(NodeRef::Real(node)), what)?;
    if !literal.parts.iter().any(is_byte) {
        return write_text_value(st, e, s, tc, &literal.unparse_text(&new_line), region);
    }
    // Raw bytes are not characters of the encoding, so they do not go through text.
    let start = st.pos;
    markup::write_literal(st, tc, &literal, &new_line, what)?;
    let used = st.pos - start;
    let room = match region {
        Some(Region::Bits(n)) => n,
        Some(Region::Chars(n)) => n * tc.charset.min_width() as u64,
        Some(Region::Delimited) | None => used,
    };
    if used > room {
        return Err(too_long(st, what, used, room, "bits"));
    }
    let padding = s.text.as_ref().map(|t| t.padding.clone()).unwrap_or_default();
    let pad = padding.pad_char.filter(|_| padding.pad).and_then(|c| Some((c, tc.charset.encoded_bits(c)? as u64)));
    let Some((c, pad_bits)) = pad else {
        st.write_fill(room - used, tc.fill, what)?;
        return Ok((start, start + used));
    };
    let (before, after) = text::pad_split(0, &padding, (room - used) / pad_bits);
    let pads = |n: u64| c.to_string().repeat(n as usize);
    st.truncate_output(start);
    markup::write_text(st, tc, &pads(before), what)?;
    let value_start = st.pos;
    markup::write_literal(st, tc, &literal, &new_line, what)?;
    markup::write_text(st, tc, &pads(after), what)?;
    st.write_fill(room.saturating_sub(st.pos - start), tc.fill, what)?;
    Ok((value_start, value_start + used))
}

/// Writes the text of a simple element: padded or truncated to a specified length, and
/// with fill for the bits that remain (spec 12.3.7.1).
fn write_text_value(
    st: &mut PState<'_>,
    e: &Element,
    s: &SimpleType,
    tc: &TextCtx,
    text: &str,
    region: Option<Region>,
) -> PResult<(u64, u64)> {
    let what = e.common.description.as_str();
    let padding = s.text.as_ref().map(|t| t.padding.clone()).unwrap_or_default();
    let truncate = s.prim == PrimType::String && s.text.as_ref().is_some_and(|t| t.truncate);
    let left = padding.justification != Some(dfdl_core::props::Justification::Right);
    // Centered text is not truncated (spec 13.4).
    let center = padding.justification == Some(dfdl_core::props::Justification::Center);
    let too_long = |st: &PState<'_>, have: u64, room: u64, units: &str| {
        if truncate && center {
            st.ue_for(
                what,
                format!(
                    "The data is {have} {units} long, which is more than the specified length of {room} {units}. \
                     truncateSpecifiedLengthString 'yes' does not truncate when textStringJustification is 'center'."
                ),
            )
        } else {
            too_long(st, what, have, room, units)
        }
    };
    let chars: Vec<char> = text.chars().collect();
    let encoded = |cs: &[char]| -> u64 { cs.iter().map(|c| tc.output_bits(*c)).sum() };
    // Writes the value padded to `width` characters and returns the bits of the value.
    let write = |st: &mut PState<'_>, cs: &[char], width: u64| -> PResult<(u64, u64)> {
        let t: String = cs.iter().collect();
        let (t, lead) = if padding.pad {
            (text::pad(&t, &padding, width), text::pad_split(cs.len() as u64, &padding, width).0)
        } else {
            (t, 0)
        };
        let start = st.pos;
        markup::write_text(st, tc, &t, what)?;
        let pad_bits = padding.pad_char.and_then(|c| tc.charset.encoded_bits(c)).unwrap_or(8) as u64;
        let value_start = start + lead * pad_bits;
        Ok((value_start, value_start + encoded(cs)))
    };
    match region {
        None => {
            // Strings pad to their minLength facet, other types to textOutputMinLength.
            let facet = if s.prim == PrimType::String { s.facets.min_length.or(s.facets.length) } else { None };
            let min = padding.output_min_length.max(facet.unwrap_or(0));
            write(st, &chars, min)
        }
        Some(Region::Chars(n)) => {
            let mut cs = chars;
            if cs.len() as u64 > n {
                if !truncate || center {
                    return Err(too_long(st, cs.len() as u64, n, "characters"));
                }
                cs = if left { cs[..n as usize].to_vec() } else { cs[cs.len() - n as usize..].to_vec() };
            }
            let have = cs.len() as u64;
            if have < n && !padding.pad && matches!(e.length, Length::Explicit { length: Prop::Const(_), .. }) {
                let m = format!("The data has {have} characters, but the specified length is {n} characters");
                return Err(st.ue_for(what, format!("{m}. textPadKind 'none' does not pad it.")));
            }
            write(st, &cs, n)
        }
        Some(Region::Bits(n)) => {
            let mut cs = chars;
            if encoded(&cs) > n {
                if !truncate || center {
                    return Err(too_long(st, encoded(&cs), n, "bits"));
                }
                while encoded(&cs) > n {
                    if left {
                        cs.pop();
                    } else {
                        cs.remove(0);
                    }
                }
            }
            let pad_bits = padding.pad_char.and_then(|c| tc.charset.encoded_bits(c)).unwrap_or(8) as u64;
            let width = cs.len() as u64 + (n - encoded(&cs)) / pad_bits;
            let start = st.pos;
            let range = write(st, &cs, width)?;
            let used = st.pos - start;
            let left = n.saturating_sub(used);
            match (&e.length, tc.fill, tc.fixed_width()) {
                (Length::Explicit { units: LengthUnits::Characters, .. }, Ok(fill), Some(w @ 1..8)) => {
                    st.write_fill_characters(left, w, fill);
                }
                _ => st.write_fill(left, tc.fill, what)?,
            }
            Ok(range)
        }
        Some(Region::Delimited) => write(st, &chars, 0),
    }
}

fn too_long(st: &PState<'_>, what: &str, have: u64, room: u64, units: &str) -> crate::state::PErr {
    st.ue_for(
        what,
        format!(
            "Data too long: the data is {have} {units} long, which is more than the specified length of {room} {units}. \
             Unable to truncate the data."
        ),
    )
}

fn unparse_complex(st: &mut PState<'_>, e: &Element, term: &Term, node: NodeId, tc: Option<&TextCtx>) -> PResult<()> {
    let what = e.common.description.as_str();
    let start = st.pos;
    if !st.infoset.node(node).nilled {
        let saved = st.parent;
        st.parent = Some(node);
        let mut cursor = 0;
        let r = unparse_term(st, term, &mut cursor);
        st.parent = saved;
        r?;
        if let Some(&c) = st.infoset.node(node).children.get(cursor) {
            let name = st.infoset.node(c).name.clone();
            return Err(st.ue_for(what, format!("Element {name} was not unparsed: it does not fit the schema here")));
        }
    }
    st.infoset.node_mut(node).value_range = Some((start, st.pos));
    if let Some(region) = unparse_region(st, e, node, tc)? {
        let Region::Bits(bits) = region else {
            return Err(st.sde(what, length::characters_of_complex(e, tc)));
        };
        let used = st.pos - start;
        if used > bits {
            // The length can come from the pass before, when the content was shorter.
            if st.pass == 1 || !st.placeholders {
                return Err(too_long(st, what, used, bits, "bits"));
            }
            st.outdated = true;
        }
        let fill = tc.map_or(e.common.fill_byte, |tc| tc.fill);
        st.write_fill(bits.saturating_sub(used), fill, what)?;
    }
    st.infoset.node_mut(node).content_range = Some((start, st.pos));
    Ok(())
}
