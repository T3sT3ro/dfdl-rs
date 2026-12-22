//! `boundaryMark`: the data of the layer ends at a boundary mark.

use crate::text;
use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError};
use dfdl_core::{PrimType, QName, Value};

const NS: &str = "urn:org.apache.daffodil.layers.boundaryMark";

/// The longest boundary mark, in characters, as in Daffodil.
const MAX: usize = i16::MAX as usize;

/// The data of the layer ends at the string in the variable `boundaryMark`, encoded in the
/// encoding that the variable `layerEncoding` names. Unlike a terminator, the boundary mark
/// has no escape scheme, and the lengths of the elements in the layer do not matter. The
/// boundary mark is not part of the data of the layer: parsing removes it, and unparsing
/// writes it after the data. Data without the boundary mark ends at the end of the data.
pub struct BoundaryMark;

fn mark(params: &[Value]) -> Result<Vec<u8>, LayerError> {
    let mark = text::string(&params[0]);
    if mark.is_empty() {
        return Err(LayerError::Processing("The boundaryMark variable value may not be empty string.".into()));
    }
    if mark.chars().count() > MAX {
        return Err(LayerError::Processing(format!(
            "The boundaryMark string length may not be greater than the limit: {MAX}"
        )));
    }
    let cs = text::charset(&text::string(&params[1]))?;
    text::encode(cs, &mark)
}

impl Layer for BoundaryMark {
    fn name(&self) -> QName {
        QName::new(NS, "boundaryMark")
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        &[("boundaryMark", PrimType::String), ("layerEncoding", PrimType::String)]
    }

    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let mark = mark(params)?;
        let found = data.windows(mark.len()).position(|w| w == mark.as_slice());
        let (end, consumed) = match found {
            Some(i) => (i, i + mark.len()),
            None => (data.len(), data.len()),
        };
        Ok(Decoded { data: data[..end].to_vec(), consumed, results: vec![] })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let mut out = data.to_vec();
        out.extend(mark(params)?);
        Ok(Encoded { data: out, results: vec![] })
    }
}
