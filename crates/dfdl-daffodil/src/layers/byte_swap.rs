//! `twobyteswap` and `fourbyteswap`: reverse the order of the bytes in each word.

use crate::text;
use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError};
use dfdl_core::{PrimType, QName, Value};

const NS: &str = "urn:org.apache.daffodil.layers.byteSwap";

/// Reverses the bytes of each word. A last word that is shorter is reversed too, unless the
/// variable `requireLengthInWholeWords` is 'yes': then it is an error.
pub struct ByteSwap {
    name: &'static str,
    word: usize,
}

impl ByteSwap {
    pub const TWO: ByteSwap = ByteSwap { name: "twobyteswap", word: 2 };
    pub const FOUR: ByteSwap = ByteSwap { name: "fourbyteswap", word: 4 };

    fn swap(&self, params: &[Value], data: &[u8]) -> Result<Vec<u8>, LayerError> {
        let whole_words = match text::string(&params[0]).as_str() {
            "yes" => true,
            "no" => false,
            other => {
                return Err(LayerError::Schema(format!(
                    "The variable requireLengthInWholeWords must be 'yes' or 'no', but it is '{other}'"
                )));
            }
        };
        if whole_words && !data.len().is_multiple_of(self.word) {
            return Err(LayerError::Processing(format!("Data length is not a multiple of {}", self.word)));
        }
        Ok(data.chunks(self.word).flat_map(|w| w.iter().rev().copied()).collect())
    }
}

impl Layer for ByteSwap {
    fn name(&self) -> QName {
        QName::new(NS, self.name)
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        &[("requireLengthInWholeWords", PrimType::String)]
    }

    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        Ok(Decoded { data: self.swap(params, data)?, consumed: data.len(), results: vec![] })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        Ok(Encoded { data: self.swap(params, data)?, results: vec![] })
    }
}
