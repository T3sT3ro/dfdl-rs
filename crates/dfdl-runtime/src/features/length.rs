//! Lengths of simple and complex content (spec 12.3).

use crate::expr_ctx::{self, NodeRef};
use crate::features::element;
use crate::features::markup::TextCtx;
use crate::features::{statements, validation};
use crate::state::{PResult, PState};
use dfdl_core::infoset::NodeId;
use dfdl_core::props::LengthUnits;
use dfdl_ir::{Element, ElementId, Length};

/// Where the content of a simple element ends.
#[derive(Clone, Copy, Debug)]
pub enum Region {
    /// A fixed number of bits from the current position.
    Bits(u64),
    /// A number of characters of a variable-width encoding.
    Chars(u64),
    /// Up to the next in-scope delimiter.
    Delimited,
}

fn in_units(st: &PState<'_>, n: u64, units: LengthUnits, tc: Option<&TextCtx>, what: &str) -> PResult<Region> {
    Ok(match units {
        LengthUnits::Bits => Region::Bits(n),
        LengthUnits::Bytes => Region::Bits(n * 8),
        LengthUnits::Characters => {
            let tc = tc.ok_or_else(|| st.sde(what, "lengthUnits 'characters' requires the encoding property"))?;
            match tc.charset.fixed_width() {
                Some(w) => Region::Bits(n * w as u64),
                None => Region::Chars(n),
            }
        }
    })
}

/// The region of a simple element's content, starting at the current position.
pub fn simple_region(st: &mut PState<'_>, e: &Element, node: NodeId, tc: Option<&TextCtx>) -> PResult<Region> {
    let what = e.common.description.as_str();
    let cur = Some(NodeRef::Real(node));
    match &e.length {
        Length::Explicit { length, units } => {
            let n = expr_ctx::prop(st, length, cur, what, expr_ctx::non_negative("dfdl:length"))?;
            in_units(st, n, *units, tc, what)
        }
        Length::Delimited => Ok(Region::Delimited),
        Length::Implicit => Err(st.sde(what, "lengthKind 'implicit' is not supported for this simple type")),
        Length::Prefixed { prefix, includes_prefix_length, units } => {
            let n = prefix_length(st, *prefix, node, *includes_prefix_length, *units, what)?;
            in_units(st, n, *units, tc, what)
        }
        Length::Pattern { regex } => {
            let tc = tc.ok_or_else(|| st.sde(what, "lengthKind 'pattern' requires the encoding property"))?;
            let end = statements::pattern_matches(st, tc, regex, what)?.unwrap_or(st.pos);
            Ok(Region::Bits(end - st.pos))
        }
        Length::EndOfParent => Ok(Region::Bits(st.remaining())),
    }
}

/// The error for a complex element whose length is in characters of a variable-width
/// encoding: the number of bits is not known.
pub fn characters_of_complex(e: &Element, tc: Option<&TextCtx>) -> String {
    let kind = if matches!(e.length, Length::Prefixed { .. }) { "prefixed" } else { "explicit" };
    let encoding = tc.map(|t| t.charset.name()).unwrap_or("of the element");
    format!(
        "dfdl:lengthUnits 'characters' with dfdl:lengthKind '{kind}' needs a fixed-width encoding for a complex \
         element, not the variable-width encoding {encoding}"
    )
}

/// The end of a complex element's content, if its length is known in advance.
pub fn complex_end(st: &mut PState<'_>, e: &Element, node: NodeId, tc: Option<&TextCtx>) -> PResult<Option<u64>> {
    let what = e.common.description.as_str();
    let bits = match simple_or_complex_bits(st, e, node, tc)? {
        Some(Region::Bits(n)) => n,
        Some(Region::Chars(_)) => {
            return Err(st.sde(what, characters_of_complex(e, tc)));
        }
        Some(Region::Delimited) | None => return Ok(None),
    };
    // The end can be past the data. The content is parsed first, so that an error names the
    // child that is missing data.
    Ok(Some(st.pos + bits))
}

fn simple_or_complex_bits(
    st: &mut PState<'_>,
    e: &Element,
    node: NodeId,
    tc: Option<&TextCtx>,
) -> PResult<Option<Region>> {
    match &e.length {
        Length::Implicit | Length::Delimited => Ok(None),
        Length::EndOfParent => Ok(Some(Region::Bits(st.remaining()))),
        _ => simple_region(st, e, node, tc).map(Some),
    }
}

/// Parses a length prefix and returns the length of the content in `units`.
fn prefix_length(
    st: &mut PState<'_>,
    prefix: ElementId,
    node: NodeId,
    includes: bool,
    units: LengthUnits,
    what: &str,
) -> PResult<u64> {
    let saved = st.parent;
    st.parent = Some(node);
    let r = element::parse_element(st, prefix, false);
    st.parent = saved;
    let pn = r?;
    let (value, range) = {
        let n = st.infoset.node(pn);
        (n.value.clone(), n.data_range)
    };
    st.infoset.remove_last(pn);
    let value = value.ok_or_else(|| st.pe_for(what, "The length prefix has no value"))?;
    // The range facets of the prefix type are always checked (spec 12.3.4).
    if let Some(s) = st.schema.element(prefix).simple() {
        validation::check_range(&s.facets, &value)
            .map_err(|m| st.pe_for(what, format!("The length prefix is not valid: {m}")))?;
    }
    let mut n = expr_ctx::non_negative("The length prefix")(&value).map_err(|m| st.pe_for(what, m))?;
    if includes {
        let (s, e) = range.unwrap_or((0, 0));
        let prefix_units = match units {
            LengthUnits::Bits => e - s,
            LengthUnits::Bytes => (e - s) / 8,
            LengthUnits::Characters => (e - s) / 8,
        };
        n = n.checked_sub(prefix_units).ok_or_else(|| {
            st.pe_for(what, format!("The length prefix {n} is smaller than the length of the prefix itself"))
        })?;
    }
    Ok(n)
}
