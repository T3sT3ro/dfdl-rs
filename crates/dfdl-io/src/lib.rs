//! Bit-level input and output for DFDL, with no dependencies.
//!
//! This crate is the small runtime that both the dfdl-rs interpreter and generated
//! parsers/serializers use. It knows nothing about schemas: it reads and writes bit strings
//! with a given byte order and bit order (DFDL spec 11.3 and 13.7.1), and decodes and
//! encodes characters in the supported character sets.
//!
//! Positions are counted in bits from the start of the data, starting at 0.

pub mod charset;
pub mod writer;

pub use charset::{CharTable, Charset, Charsets, Decoded};
pub use writer::BitWriter;

/// The order of bytes in a multi-byte binary number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ByteOrder {
    BigEndian,
    LittleEndian,
}

/// The order in which the bits of a byte are used (DFDL spec 11.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BitOrder {
    /// Bit 1 of a byte is its most significant bit.
    MostSignificantBitFirst,
    /// Bit 1 of a byte is its least significant bit.
    LeastSignificantBitFirst,
}

/// Read access to a byte buffer at bit granularity.
///
/// The reader has no position of its own: callers pass the bit position to every call,
/// which makes backtracking free.
#[derive(Clone, Copy, Debug)]
pub struct BitReader<'a> {
    data: &'a [u8],
    bit_len: u64,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, bit_len: data.len() as u64 * 8 }
    }

    /// A reader over the first `bit_len` bits of `data`, for data whose length is not a
    /// whole number of bytes.
    pub fn with_bit_len(data: &'a [u8], bit_len: u64) -> Self {
        assert!(bit_len <= data.len() as u64 * 8);
        BitReader { data, bit_len }
    }

    pub fn data(&self) -> &'a [u8] {
        self.data
    }

    /// Total length of the data in bits.
    pub fn bit_len(&self) -> u64 {
        self.bit_len
    }

    /// True if `n` bits are available at position `pos`.
    pub fn has(&self, pos: u64, n: u64) -> bool {
        pos.checked_add(n).is_some_and(|end| end <= self.bit_len)
    }

    /// Reads one bit. Bit numbering within a byte follows `bit_order`.
    #[inline]
    pub fn bit(&self, pos: u64, bit_order: BitOrder) -> bool {
        let byte = self.data[(pos / 8) as usize];
        let k = (pos % 8) as u32;
        match bit_order {
            BitOrder::MostSignificantBitFirst => (byte >> (7 - k)) & 1 == 1,
            BitOrder::LeastSignificantBitFirst => (byte >> k) & 1 == 1,
        }
    }

    /// Reads `n` (at most 64) bits as an unsigned number, where the first bit read is the
    /// most significant one. Byte-aligned reads take a fast path.
    fn read_msb_first(&self, pos: u64, n: u32, bit_order: BitOrder) -> u64 {
        if bit_order == BitOrder::MostSignificantBitFirst && pos.is_multiple_of(8) && n.is_multiple_of(8) {
            let start = (pos / 8) as usize;
            return self.data[start..start + (n / 8) as usize].iter().fold(0u64, |acc, b| (acc << 8) | *b as u64);
        }
        let mut v = 0u64;
        for i in 0..n as u64 {
            v = (v << 1) | self.bit(pos + i, bit_order) as u64;
        }
        v
    }

    /// Reads `n` (at most 64) bits as an unsigned number, where the first bit read is the
    /// least significant one.
    fn read_lsb_first(&self, pos: u64, n: u32, bit_order: BitOrder) -> u64 {
        let mut v = 0u64;
        for i in 0..n as u64 {
            v |= (self.bit(pos + i, bit_order) as u64) << i;
        }
        v
    }

    /// Reads a bit string of `n` bits (at most 64) as an unsigned integer, using the
    /// conversion rules of DFDL spec 13.7.1.4.
    ///
    /// Returns `None` if there is not enough data.
    pub fn read_unsigned(&self, pos: u64, n: u32, byte_order: ByteOrder, bit_order: BitOrder) -> Option<u64> {
        assert!(n <= 64, "use read_unsigned_le_bytes for more than 64 bits");
        if !self.has(pos, n as u64) {
            return None;
        }
        Some(match (byte_order, bit_order) {
            (_, BitOrder::LeastSignificantBitFirst) => self.read_lsb_first(pos, n, bit_order),
            (ByteOrder::BigEndian, BitOrder::MostSignificantBitFirst) => self.read_msb_first(pos, n, bit_order),
            (ByteOrder::LittleEndian, BitOrder::MostSignificantBitFirst) => {
                // Each group of 8 bits (the last one may be partial) is a byte, read most
                // significant bit first; the bytes are combined least significant first.
                let mut v = 0u64;
                let mut j = 0u32;
                while j * 8 < n {
                    let w = (n - j * 8).min(8);
                    let chunk = self.read_msb_first(pos + (j * 8) as u64, w, bit_order);
                    v |= chunk << (8 * j);
                    j += 1;
                }
                v
            }
        })
    }

    /// Reads a bit string of any length as an unsigned integer and returns its magnitude as
    /// little-endian bytes (least significant byte first).
    pub fn read_unsigned_le_bytes(
        &self,
        pos: u64,
        n: u64,
        byte_order: ByteOrder,
        bit_order: BitOrder,
    ) -> Option<Vec<u8>> {
        if !self.has(pos, n) {
            return None;
        }
        let nbytes = n.div_ceil(8) as usize;
        let mut out = vec![0u8; nbytes];
        match (byte_order, bit_order) {
            (_, BitOrder::LeastSignificantBitFirst) => {
                for i in 0..n {
                    if self.bit(pos + i, bit_order) {
                        out[(i / 8) as usize] |= 1 << (i % 8);
                    }
                }
            }
            (ByteOrder::LittleEndian, BitOrder::MostSignificantBitFirst) => {
                for (j, byte) in out.iter_mut().enumerate() {
                    let w = (n - j as u64 * 8).min(8) as u32;
                    *byte = self.read_msb_first(pos + j as u64 * 8, w, bit_order) as u8;
                }
            }
            (ByteOrder::BigEndian, BitOrder::MostSignificantBitFirst) => {
                // Bit i (0-based from the first) has place value 2^(n-1-i).
                for i in 0..n {
                    if self.bit(pos + i, bit_order) {
                        let place = n - 1 - i;
                        out[(place / 8) as usize] |= 1 << (place % 8);
                    }
                }
            }
        }
        Some(out)
    }

    /// Reads `n` whole bytes starting at a bit position. Each byte takes the next 8 bits,
    /// numbered according to `bit_order`.
    pub fn read_bytes(&self, pos: u64, n: u64, bit_order: BitOrder) -> Option<Vec<u8>> {
        if !self.has(pos, n * 8) {
            return None;
        }
        if pos.is_multiple_of(8) {
            let s = (pos / 8) as usize;
            return Some(self.data[s..s + n as usize].to_vec());
        }
        Some(
            (0..n)
                .map(|j| match bit_order {
                    BitOrder::MostSignificantBitFirst => self.read_msb_first(pos + j * 8, 8, bit_order) as u8,
                    BitOrder::LeastSignificantBitFirst => self.read_lsb_first(pos + j * 8, 8, bit_order) as u8,
                })
                .collect(),
        )
    }

    /// Reads a code unit of `width` bits for character decoding. Wide units (16 and 32
    /// bits) are assembled from bytes by the charset; this reads up to 8 bits.
    pub fn read_code_unit(&self, pos: u64, width: u32, bit_order: BitOrder) -> Option<u32> {
        if !self.has(pos, width as u64) {
            return None;
        }
        Some(match bit_order {
            BitOrder::MostSignificantBitFirst => self.read_msb_first(pos, width, bit_order) as u32,
            BitOrder::LeastSignificantBitFirst => self.read_lsb_first(pos, width, bit_order) as u32,
        })
    }
}

/// Interprets an unsigned value of `n` bits as a two's complement signed value.
pub fn sign_extend(v: u64, n: u32) -> i64 {
    if n == 0 {
        return 0;
    }
    if n >= 64 {
        return v as i64;
    }
    let shift = 64 - n;
    ((v << shift) as i64) >> shift
}

#[cfg(test)]
mod tests {
    use super::*;
    use BitOrder::*;
    use ByteOrder::*;

    #[test]
    fn spec_example_big_endian_13_bits() {
        // DFDL spec 13.7.1.4.1: bytes 5A 92 00, 13 bits from position 2 (1-based).
        let r = BitReader::new(&[0x5A, 0x92, 0x00]);
        assert_eq!(r.read_unsigned(0, 16, BigEndian, MostSignificantBitFirst), Some(0x5A92));
        assert_eq!(r.read_unsigned(0, 16, LittleEndian, MostSignificantBitFirst), Some(0x925A));
        assert_eq!(r.read_unsigned(1, 13, BigEndian, MostSignificantBitFirst), Some(0x16A4));
        assert_eq!(r.read_unsigned(1, 13, LittleEndian, MostSignificantBitFirst), Some(0x04B5));
        assert_eq!(r.read_unsigned(1, 13, LittleEndian, LeastSignificantBitFirst), Some(0x092D));
    }

    #[test]
    fn spec_example_bit_order_fields() {
        // DFDL spec 11.4: A=3 (3 bits), B=9 (7 bits), C=5 (4 bits), D=1 (2 bits).
        let msb = BitReader::new(&[0b0110_0010, 0b0101_0101]);
        let f = |r: &BitReader, p, n, bo| {
            r.read_unsigned(p, n, if bo == MostSignificantBitFirst { BigEndian } else { LittleEndian }, bo).unwrap()
        };
        assert_eq!(f(&msb, 0, 3, MostSignificantBitFirst), 3);
        assert_eq!(f(&msb, 3, 7, MostSignificantBitFirst), 9);
        assert_eq!(f(&msb, 10, 4, MostSignificantBitFirst), 5);
        assert_eq!(f(&msb, 14, 2, MostSignificantBitFirst), 1);
        let lsb = BitReader::new(&[0b0100_1011, 0b0101_0100]);
        assert_eq!(f(&lsb, 0, 3, LeastSignificantBitFirst), 3);
        assert_eq!(f(&lsb, 3, 7, LeastSignificantBitFirst), 9);
        assert_eq!(f(&lsb, 10, 4, LeastSignificantBitFirst), 5);
        assert_eq!(f(&lsb, 14, 2, LeastSignificantBitFirst), 1);
    }

    #[test]
    fn wide_reads_agree_with_narrow() {
        let data = [0x5A, 0x92, 0x00, 0xFF, 0x13];
        let r = BitReader::new(&data);
        for (bo, bito) in [
            (BigEndian, MostSignificantBitFirst),
            (LittleEndian, MostSignificantBitFirst),
            (LittleEndian, LeastSignificantBitFirst),
        ] {
            for pos in 0..8 {
                for n in 1..=32u32 {
                    let a = r.read_unsigned(pos, n, bo, bito).unwrap();
                    let b = r.read_unsigned_le_bytes(pos, n as u64, bo, bito).unwrap();
                    let b = b.iter().rev().fold(0u64, |acc, x| (acc << 8) | *x as u64);
                    assert_eq!(a, b, "pos {pos} n {n} {bo:?} {bito:?}");
                }
            }
        }
    }

    #[test]
    fn sign_extension() {
        assert_eq!(sign_extend(0b111, 3), -1);
        assert_eq!(sign_extend(0b011, 3), 3);
        assert_eq!(sign_extend(0xFF, 8), -1);
    }
}
