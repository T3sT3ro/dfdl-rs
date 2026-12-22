//! Turns `tdml:document` parts into test data.

use crate::suite::{Part, PartKind};
use dfdl_io::{BitOrder, ByteOrder, Charset, writer::BitWriter};
use std::path::PathBuf;

/// Finds the file that a `file` document part names.
pub type Locate<'a> = &'a dyn Fn(&str) -> Option<PathBuf>;

/// Test data: bytes and the exact length in bits.
#[derive(Clone, Debug, Default)]
pub struct Data {
    pub bytes: Vec<u8>,
    pub bit_len: u64,
}

pub fn build(parts: &[Part], locate: Locate) -> Result<Data, String> {
    let mut w = BitWriter::new();
    for p in parts {
        match &p.kind {
            PartKind::Byte => {
                let hex: Vec<u8> = p.content.chars().filter_map(|c| c.to_digit(16).map(|d| d as u8)).collect();
                if !hex.len().is_multiple_of(2) {
                    return Err(format!("Odd number of hex digits in byte document part: '{}'", p.content.trim()));
                }
                let mut bytes: Vec<u8> = hex.chunks(2).map(|c| c[0] << 4 | c[1]).collect();
                if p.rtl {
                    bytes.reverse();
                }
                for b in bytes {
                    w.write_unsigned(b as u64, 8, ByteOrder::BigEndian, p.bit_order);
                }
            }
            PartKind::Bits => {
                let bits: Vec<bool> = p.content.chars().filter(|c| *c == '0' || *c == '1').map(|c| c == '1').collect();
                write_bits(&mut w, &bits, p.bit_order, p.rtl);
            }
            PartKind::Text { encoding, replace_entities } => {
                let text =
                    if *replace_entities { dfdl_ir::literals::decode_text(&p.content)? } else { p.content.clone() };
                let cs = Charset::from_name(encoding)
                    .ok_or_else(|| format!("Unsupported document encoding '{encoding}'"))?;
                let bo = cs.required_bit_order().unwrap_or(p.bit_order);
                for c in text.chars() {
                    let c = dfdl_xml::from_xml_char(c);
                    let ok = cs.encode(c, |unit, width| w.write_code_unit(unit, width, bo));
                    if !ok {
                        return Err(format!("Character {c:?} cannot be encoded in {encoding}"));
                    }
                }
            }
            PartKind::File => {
                let name = p.content.trim();
                let path = locate(name).ok_or_else(|| format!("The document file '{name}' was not found"))?;
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                w.write_bytes(&bytes, p.bit_order);
            }
        }
    }
    let bit_len = w.bit_len();
    Ok(Data { bytes: w.into_bytes(), bit_len })
}

/// Writes the digits of a bits part. Most significant bit first parts are written in
/// order. Least significant bit first parts are written right to left with byteOrder
/// 'RTL'; otherwise each group of 8 digits is a byte written as usual (most significant
/// digit on the left).
fn write_bits(w: &mut BitWriter, bits: &[bool], bo: BitOrder, rtl: bool) {
    match (bo, rtl) {
        (BitOrder::MostSignificantBitFirst, _) => bits.iter().for_each(|b| w.push_bit(*b, bo)),
        (BitOrder::LeastSignificantBitFirst, true) => bits.iter().rev().for_each(|b| w.push_bit(*b, bo)),
        (BitOrder::LeastSignificantBitFirst, false) => {
            for chunk in bits.chunks(8) {
                chunk.iter().rev().for_each(|b| w.push_bit(*b, bo));
            }
        }
    }
}
