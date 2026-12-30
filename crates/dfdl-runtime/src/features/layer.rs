//! Layers: dfdlx:layer, a Daffodil extension that transforms the data of a sequence.

use crate::expr_ctx;
use crate::features::statements;
use crate::state::{PErr, PResult, PState};
use dfdl_core::Value;
use dfdl_core::ports::LayerError;
use dfdl_io::BitReader;
use dfdl_ir::group::LayerUse;

/// Parses the content of a layered sequence with `content`, from the data that the layer
/// decodes. The position after the layer is the end of the data that the layer used.
pub fn parse<'a>(
    st: &mut PState<'a>,
    l: &LayerUse,
    what: &str,
    content: impl FnOnce(&mut PState<'a>) -> PResult<()>,
) -> PResult<()> {
    byte_aligned(st, l, what)?;
    let params = params(st, l, what)?;
    let start = st.pos / 8;
    let end = st.limit.min(st.input.bit_len()) / 8;
    let data = &st.input.data()[start as usize..end.max(start) as usize];
    let decoded = l.layer.decode(&params, data).map_err(|e| error(st, l, what, e))?;
    let buf: &'a [u8] = st.buffers.alloc(decoded.data);
    let outer = (st.input, st.limit);
    st.input = BitReader::new(buf);
    st.pos = 0;
    st.limit = st.input.bit_len();
    let r = content(st);
    (st.input, st.limit) = outer;
    st.pos = (start + decoded.consumed as u64) * 8;
    r?;
    results(st, l, &decoded.results, what)
}

/// Writes the content of a layered sequence with `content`, and then the data that the layer
/// encodes from it (unparsing).
pub fn unparse<'a>(
    st: &mut PState<'a>,
    l: &LayerUse,
    what: &str,
    content: impl FnOnce(&mut PState<'a>) -> PResult<()>,
) -> PResult<()> {
    byte_aligned(st, l, what)?;
    let params = params(st, l, what)?;
    let outer = std::mem::take(&mut st.out);
    let start = st.pos;
    st.pos = 0;
    let r = content(st);
    let inner = std::mem::replace(&mut st.out, outer);
    st.pos = start;
    r?;
    let encoded = l.layer.encode(&params, &inner.into_bytes()).map_err(|e| error(st, l, what, e))?;
    st.out.write_bytes(&encoded.data, st.bit_order);
    st.pos = st.out.bit_len();
    results(st, l, &encoded.results, what)
}

fn byte_aligned(st: &PState<'_>, l: &LayerUse, what: &str) -> PResult<()> {
    if st.pos.is_multiple_of(8) {
        return Ok(());
    }
    let m = format!(
        "The layer {} must start on a byte boundary, but it starts at bit {} (counting from 1)",
        l.name,
        st.pos + 1
    );
    Err(if st.unparsing { st.ue_for(what, m) } else { st.pe_for(what, m) })
}

/// The values of the parameter variables.
fn params(st: &PState<'_>, l: &LayerUse, what: &str) -> PResult<Vec<Value>> {
    l.params
        .iter()
        .map(|v| statements::read_variable_id(st, *v).map_err(|e| expr_ctx::expr_err(e, what, st.pos)))
        .collect()
}

fn results(st: &mut PState<'_>, l: &LayerUse, values: &[Value], what: &str) -> PResult<()> {
    if values.len() != l.results.len() {
        let m = format!(
            "The layer {} returned {} result(s), but it has {} result variable(s)",
            l.name,
            values.len(),
            l.results.len()
        );
        return Err(st.sde(what, m));
    }
    for (var, v) in l.results.iter().zip(values) {
        statements::set_variable_value(st, *var, v)?;
    }
    Ok(())
}

fn error(st: &PState<'_>, l: &LayerUse, what: &str, e: LayerError) -> PErr {
    match e {
        LayerError::Processing(m) if st.unparsing => st.ue_for(what, format!("Layer {}: {m}", l.name)),
        LayerError::Processing(m) => st.pe_for(what, format!("Layer {}: {m}", l.name)),
        LayerError::Schema(m) => st.sde(what, format!("Layer {}: {m}", l.name)),
    }
}
