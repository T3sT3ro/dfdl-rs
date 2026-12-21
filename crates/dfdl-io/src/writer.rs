//! Bit-level output, the counterpart of [`BitReader`](crate::BitReader).

use crate::{BitOrder, ByteOrder};

/// Writes bits into a growing byte buffer.
#[derive(Clone, Debug, Default)]
pub struct BitWriter {
    data: Vec<u8>,
    bit_len: u64,
}

impl BitWriter {
    pub fn new() -> Self {
        Self::default()
    }

    /// The number of bits written so far.
    pub fn bit_len(&self) -> u64 {
        self.bit_len
    }

    /// The written bytes. A final partial byte has its unused bits set to zero.
    pub fn into_bytes(self) -> Vec<u8> {
        self.data
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.data
    }

    /// Removes the bits after the first `bit_len` bits.
    pub fn truncate(&mut self, bit_len: u64, bit_order: BitOrder) {
        if bit_len >= self.bit_len {
            return;
        }
        self.data.truncate(bit_len.div_ceil(8) as usize);
        let k = (bit_len % 8) as u32;
        if k != 0 {
            let last = self.data.last_mut().unwrap();
            *last &= match bit_order {
                BitOrder::MostSignificantBitFirst => 0xFF << (8 - k),
                BitOrder::LeastSignificantBitFirst => (1u8 << k) - 1,
            };
        }
        self.bit_len = bit_len;
    }

    /// Writes one bit. Bit numbering within a byte follows `bit_order`.
    pub fn push_bit(&mut self, bit: bool, bit_order: BitOrder) {
        let k = (self.bit_len % 8) as u32;
        if k == 0 {
            self.data.push(0);
        }
        if bit {
            let last = self.data.last_mut().unwrap();
            match bit_order {
                BitOrder::MostSignificantBitFirst => *last |= 1 << (7 - k),
                BitOrder::LeastSignificantBitFirst => *last |= 1 << k,
            }
        }
        self.bit_len += 1;
    }

    /// Writes the low `n` bits of `v`, most significant bit first.
    fn push_msb_first(&mut self, v: u64, n: u32, bit_order: BitOrder) {
        for i in (0..n).rev() {
            self.push_bit((v >> i) & 1 == 1, bit_order);
        }
    }

    /// Writes the low `n` bits of `v`, least significant bit first.
    fn push_lsb_first(&mut self, v: u64, n: u32, bit_order: BitOrder) {
        for i in 0..n {
            self.push_bit((v >> i) & 1 == 1, bit_order);
        }
    }

    /// Writes an unsigned number as a bit string of `n` bits (at most 64), the inverse of
    /// [`BitReader::read_unsigned`](crate::BitReader::read_unsigned).
    pub fn write_unsigned(&mut self, v: u64, n: u32, byte_order: ByteOrder, bit_order: BitOrder) {
        match (byte_order, bit_order) {
            (_, BitOrder::LeastSignificantBitFirst) => self.push_lsb_first(v, n, bit_order),
            (ByteOrder::BigEndian, BitOrder::MostSignificantBitFirst) => self.push_msb_first(v, n, bit_order),
            (ByteOrder::LittleEndian, BitOrder::MostSignificantBitFirst) => {
                let mut j = 0;
                while j * 8 < n {
                    let w = (n - j * 8).min(8);
                    self.push_msb_first((v >> (8 * j)) & 0xFF, w, bit_order);
                    j += 1;
                }
            }
        }
    }

    /// Writes whole bytes.
    pub fn write_bytes(&mut self, bytes: &[u8], bit_order: BitOrder) {
        if self.bit_len.is_multiple_of(8) {
            self.data.extend_from_slice(bytes);
            self.bit_len += bytes.len() as u64 * 8;
            return;
        }
        for b in bytes {
            match bit_order {
                BitOrder::MostSignificantBitFirst => self.push_msb_first(*b as u64, 8, bit_order),
                BitOrder::LeastSignificantBitFirst => self.push_lsb_first(*b as u64, 8, bit_order),
            }
        }
    }

    /// Writes a character code unit of `width` bits (8 or less).
    pub fn write_code_unit(&mut self, unit: u32, width: u32, bit_order: BitOrder) {
        match bit_order {
            BitOrder::MostSignificantBitFirst => self.push_msb_first(unit as u64, width, bit_order),
            BitOrder::LeastSignificantBitFirst => self.push_lsb_first(unit as u64, width, bit_order),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BitReader;

    #[test]
    fn writes_what_reader_reads() {
        for (bo, bito) in [
            (ByteOrder::BigEndian, BitOrder::MostSignificantBitFirst),
            (ByteOrder::LittleEndian, BitOrder::MostSignificantBitFirst),
            (ByteOrder::LittleEndian, BitOrder::LeastSignificantBitFirst),
        ] {
            let mut w = BitWriter::new();
            w.write_unsigned(5, 3, bo, bito);
            w.write_unsigned(0x1ABC, 13, bo, bito);
            w.write_unsigned(0xDEADBEEF, 32, bo, bito);
            let bytes = w.into_bytes();
            let r = BitReader::new(&bytes);
            assert_eq!(r.read_unsigned(0, 3, bo, bito), Some(5));
            assert_eq!(r.read_unsigned(3, 13, bo, bito), Some(0x1ABC));
            assert_eq!(r.read_unsigned(16, 32, bo, bito), Some(0xDEADBEEF));
        }
    }
}
