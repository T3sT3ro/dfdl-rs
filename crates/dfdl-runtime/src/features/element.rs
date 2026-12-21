//! Parsing one occurrence of an element: framing, content and statements (spec 9.2, 9.5).

use crate::expr_ctx::{self, NodeRef};
use crate::features::length::{self, Region};
use crate::features::markup::{self, TextCtx, text_ctx};
use crate::features::{binary, nil, parse_term, statements, text};
use crate::state::{DelimKind, PResult, PState};
use dfdl_core::infoset::NodeId;
use dfdl_core::props::Representation;
use dfdl_core::{PrimType, Value};
use dfdl_io::Charset;
use dfdl_ir::literals::Literal;
use dfdl_ir::{Content, Element, ElementId, SimpleType, Term};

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
    st.steps += 1;
    if st.steps > crate::state::MAX_STEPS {
        return Err(st.sde(what, "The parse stopped after creating too many elements"));
    }
    let node = st.infoset.add(st.parent, e.name.clone(), e.simple().map(|s| s.prim), id.0);
    st.infoset.node_mut(node).hidden = e.hidden;
    let cur = Some(NodeRef::Real(node));

    if let Some(ivc) = &e.input_value_calc {
        let prim = e.simple().map(|s| s.prim).unwrap_or(PrimType::String);
        let v = expr_ctx::eval(st, ivc, cur, what)?;
        let v = v.cast_to(prim).map_err(|m| st.pe_for(what, m))?;
        st.infoset.node_mut(node).value = Some(v);
        statements::after_element(st, &e.common.statements, cur, what)?;
        return Ok(node);
    }

    st.use_bit_order(e.common.bit_order, what)?;
    st.skip(e.common.leading_skip_bits)?;
    st.align(e.common.alignment_bits)?;
    let tc = match &e.common.encoding {
        Some(_) => Some(text_ctx(st, &e.common, cur)?),
        None => None,
    };
    statements::pattern_asserts(st, &e.common.statements, tc.as_ref(), what)?;
    let data_start = st.pos;

    if let Some(p) = &e.common.markup.initiator {
        let tc = tc.as_ref().ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
        let list = markup::delims(st, p, cur, what)?;
        if !markup::parse_markup(st, tc, &list)? {
            return Err(st.pe_for(what, format!("Initiator not found. Expected one of {}", markup::describe(&list))));
        }
        if initiated && let Some(p) = st.pous.last_mut() {
            p.resolved = true;
        }
    }
    let terminator = match &e.common.markup.terminator {
        Some(p) => Some(markup::delims(st, p, cur, what)?),
        None => None,
    };
    if let (Some(l), Some(tc)) = (&terminator, &tc) {
        markup::push_frame(st, DelimKind::Terminator, l.clone(), tc);
    }
    let r = content(st, e, node, tc.as_ref());
    if terminator.is_some() && tc.is_some() {
        st.delims.pop();
    }
    r?;
    if let Some(l) = &terminator {
        parse_terminator(st, e, l, tc.as_ref())?;
    }
    st.skip(e.common.trailing_skip_bits)?;
    st.infoset.node_mut(node).data_range = Some((data_start, st.pos));
    statements::after_element(st, &e.common.statements, cur, what)?;
    Ok(node)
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
    Err(st.pe_for(what, format!("Terminator not found. Expected one of {}", markup::describe(list))))
}

fn content(st: &mut PState<'_>, e: &Element, node: NodeId, tc: Option<&TextCtx>) -> PResult<()> {
    match &e.content {
        Content::Simple(s) => simple(st, e, s, node, tc),
        Content::Complex(t) => complex(st, e, t, node, tc),
    }
}

fn escape_chars(st: &PState<'_>, e: &Element, s: &SimpleType, node: NodeId) -> PResult<(Option<char>, Option<char>)> {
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
    Ok((one(&es.escape_char)?, one(&es.escape_escape_char)?))
}

fn simple(st: &mut PState<'_>, e: &Element, s: &SimpleType, node: NodeId, tc: Option<&TextCtx>) -> PResult<()> {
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
                    let t = text::decode_region(st, tc, start, start + n, what)?;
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
                    let sc = markup::scan(st, tc, es.map(|es| (es, esc, esc_esc)));
                    st.pos = sc.end;
                    sc.text
                }
            };
            st.infoset.node_mut(node).content_range = Some((start, st.pos));
            let rep = s.text.as_ref().expect("text representation");
            let trimmed = text::trim(&raw, &rep.padding);
            if nil::text_is_nil(e, &raw, trimmed, tc.ignore_case) {
                st.infoset.node_mut(node).nilled = true;
                return Ok(());
            }
            if trimmed.is_empty() && s.prim != PrimType::String {
                if let Some(d) = &e.default {
                    Value::parse_lexical(s.prim, d).map_err(|m| st.sde(what, m))?
                } else {
                    return Err(st.pe_for(what, format!("Unable to parse {} from empty string", s.prim)));
                }
            } else {
                text::convert(st, s.prim, rep, trimmed, node, what)?
            }
        }
        Representation::Binary => match region {
            Region::Bits(n) => binary::parse(st, s, n, NodeRef::Real(node), what)?,
            Region::Chars(_) => return Err(st.sde(what, "lengthUnits 'characters' is not allowed for binary data")),
            Region::Delimited => delimited_binary(st, e, s, tc)?,
        },
    };
    st.infoset.node_mut(node).content_range = Some((start, st.pos));
    if nil::value_is_nil(e, &value) {
        st.infoset.node_mut(node).nilled = true;
        return Ok(());
    }
    st.infoset.node_mut(node).value = Some(value);
    Ok(())
}

/// Binary data with lengthKind 'delimited': the bytes up to the next delimiter.
fn delimited_binary(st: &mut PState<'_>, e: &Element, s: &SimpleType, tc: Option<&TextCtx>) -> PResult<Value> {
    let what = e.common.description.as_str();
    if s.prim != PrimType::HexBinary {
        return Err(st.sde(what, format!("lengthKind 'delimited' is not supported for binary {}", s.prim)));
    }
    let tc = tc.ok_or_else(|| st.sde(what, "Property encoding is not defined."))?;
    let raw = TextCtx { charset: Charset::Iso8859_1, ..*tc };
    let sc = markup::scan(st, &raw, None);
    st.pos = sc.end;
    Ok(Value::HexBinary(sc.text.chars().map(|c| c as u32 as u8).collect()))
}

fn insufficient(st: &PState<'_>, what: &str, needed: u64) -> crate::state::PErr {
    st.pe_for(
        what,
        format!("Insufficient bits in data. Needed {needed} bit(s) but found only {} available", st.remaining()),
    )
}

fn complex(st: &mut PState<'_>, e: &Element, term: &Term, node: NodeId, tc: Option<&TextCtx>) -> PResult<()> {
    let start = st.pos;
    let end = length::complex_end(st, e, node, tc)?;
    if nil::complex_can_be_nil(e) {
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
    let saved_parent = st.parent;
    let saved_limit = st.limit;
    st.parent = Some(node);
    if let Some(end) = end {
        st.limit = end;
    }
    let r = parse_term(st, term, false);
    st.parent = saved_parent;
    st.limit = saved_limit;
    r?;
    if let Some(end) = end {
        st.pos = end;
    }
    st.infoset.node_mut(node).content_range = Some((start, st.pos));
    Ok(())
}
