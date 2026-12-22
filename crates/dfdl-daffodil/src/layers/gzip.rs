//! `gzip`: gzip compression (RFC 1952).

use crate::text;
use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError};
use dfdl_core::{PrimType, QName, Value};
use flate2::Compression;
use std::io::{Read, Write};

const NS: &str = "urn:org.apache.daffodil.layers.gzip";

/// The header that Java writes: no file name, no modification time, unknown system.
const HEADER: [u8; 10] = [0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];

/// Decompresses one gzip member, and compresses with the level in the variable
/// `compressionLevel`: 0 to 9, or -1 for the default level.
pub struct Gzip;

impl Layer for Gzip {
    fn name(&self) -> QName {
        QName::new(NS, "gzip")
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        &[("compressionLevel", PrimType::Int)]
    }

    fn decode(&self, _: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let mut d = flate2::bufread::GzDecoder::new(data);
        let mut out = Vec::new();
        d.read_to_end(&mut out).map_err(|e| LayerError::Processing(format!("The gzip data is not valid: {e}")))?;
        let rest = d.into_inner().len();
        Ok(Decoded { data: out, consumed: data.len() - rest, results: vec![] })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let level = match text::int(&params[0], "compressionLevel")? {
            -1 => Compression::default(),
            n @ 0..=9 => Compression::new(n as u32),
            n => return Err(LayerError::Schema(format!("Invalid compression level: {n}"))),
        };
        let mut e = flate2::write::DeflateEncoder::new(HEADER.to_vec(), level);
        let io = |e: std::io::Error| LayerError::Processing(e.to_string());
        e.write_all(data).map_err(io)?;
        let mut out = e.finish().map_err(io)?;
        let mut crc = flate2::Crc::new();
        crc.update(data);
        out.extend_from_slice(&crc.sum().to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        Ok(Encoded { data: out, results: vec![] })
    }
}
