//! `fixedLength`: the data of the layer has a fixed length.

use crate::text;
use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError};
use dfdl_core::{PrimType, QName, Value};

const NS: &str = "urn:org.apache.daffodil.layers.fixedLength";

/// The longest data that the layer allows, as in Daffodil.
const MAX: i64 = i16::MAX as i64;

/// The data of the layer is the number of bytes in the variable `fixedLength`.
pub struct FixedLength;

fn length(params: &[Value]) -> Result<usize, LayerError> {
    let n = text::int(&params[0], "fixedLength")?;
    if !(0..=MAX).contains(&n) {
        return Err(LayerError::Processing(format!("fixedLength value of {n} is above the maximum of {MAX}.")));
    }
    Ok(n as usize)
}

impl Layer for FixedLength {
    fn name(&self) -> QName {
        QName::new(NS, "fixedLength")
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        &[("fixedLength", PrimType::UnsignedInt)]
    }

    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let n = length(params)?;
        if data.len() < n {
            return Err(text::not_enough(n, data.len()));
        }
        Ok(Decoded { data: data[..n].to_vec(), consumed: n, results: vec![] })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let n = length(params)?;
        if data.len() > n {
            return Err(LayerError::Processing(format!("Written data amount exceeded fixed layer length of {n}.")));
        }
        if data.len() < n {
            return Err(LayerError::Processing(format!(
                "Insufficient output data for fixed-length layer. Needed {n} bytes, but only {} were unparsed.",
                data.len()
            )));
        }
        Ok(Encoded { data: data.to_vec(), results: vec![] })
    }
}
