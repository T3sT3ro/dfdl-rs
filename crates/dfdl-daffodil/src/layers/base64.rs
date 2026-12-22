//! `base64_MIME`: base64 with MIME line breaks (RFC 2045).

use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError};
use dfdl_core::{QName, Value};

const NS: &str = "urn:org.apache.daffodil.layers.base64_MIME";
const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// The longest encoded line, without its CRLF.
const LINE: usize = 76;

/// Decodes base64 and ignores the characters that are not in the base64 alphabet, such as
/// line breaks. Encodes base64 in lines of 76 characters, separated by CRLF.
pub struct Base64Mime;

fn sextet(b: u8) -> Option<u32> {
    ALPHABET.iter().position(|a| *a == b).map(|i| i as u32)
}

impl Layer for Base64Mime {
    fn name(&self) -> QName {
        QName::new(NS, "base64_MIME")
    }

    fn decode(&self, _: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let mut out = Vec::with_capacity(data.len() / 4 * 3);
        let (mut acc, mut n) = (0u32, 0);
        for &b in data {
            if b == b'=' {
                break;
            }
            let Some(v) = sextet(b) else { continue };
            acc = acc << 6 | v;
            n += 1;
            if n == 4 {
                out.extend_from_slice(&acc.to_be_bytes()[1..]);
                (acc, n) = (0, 0);
            }
        }
        match n {
            0 => {}
            2 => out.push((acc >> 4) as u8),
            3 => out.extend_from_slice(&((acc >> 2) as u16).to_be_bytes()),
            _ => {
                return Err(LayerError::Processing(
                    "The last unit of the base64 data does not have enough bits".into(),
                ));
            }
        }
        Ok(Decoded { data: out, consumed: data.len(), results: vec![] })
    }

    fn encode(&self, _: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let mut chars = Vec::with_capacity(data.len().div_ceil(3) * 4);
        for chunk in data.chunks(3) {
            let mut word = [0u8; 3];
            word[..chunk.len()].copy_from_slice(chunk);
            let acc = u32::from_be_bytes([0, word[0], word[1], word[2]]);
            for i in 0..4 {
                chars.push(if i <= chunk.len() { ALPHABET[((acc >> (18 - 6 * i)) & 63) as usize] } else { b'=' });
            }
        }
        let mut out = Vec::with_capacity(chars.len() + chars.len() / LINE * 2);
        for (i, line) in chars.chunks(LINE).enumerate() {
            if i > 0 {
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(line);
        }
        Ok(Encoded { data: out, results: vec![] })
    }
}
