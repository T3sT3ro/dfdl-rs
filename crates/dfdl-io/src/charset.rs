//! Character set encoders and decoders that work at bit positions.
//!
//! Besides the usual byte-oriented charsets, DFDL defines "bit-packed" encodings whose
//! characters are fewer than 8 bits wide (spec Appendix D), so decoding works on bit
//! positions and takes the bit order into account.

use crate::{BitOrder, BitReader};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[cfg(feature = "multibyte")]
mod multibyte;
#[cfg(not(feature = "multibyte"))]
#[path = "charset/no_multibyte.rs"]
mod multibyte;
mod pages;
mod tables;

pub use multibyte::MultiByte;

/// A supported character set encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Charset {
    UsAscii,
    Iso8859_1,
    Utf8,
    Utf16Be,
    Utf16Le,
    Utf32Be,
    Utf32Le,
    /// X-DFDL-US-ASCII-7-BIT-PACKED (spec 33.4).
    UsAscii7BitPacked,
    /// X-DFDL-US-ASCII-6-BIT-PACKED (spec 33.5).
    UsAscii6BitPacked,
    /// Daffodil's radix encodings: each character is one digit of `bits` width,
    /// such as X-DFDL-HEX-MSBF (4 bits) or X-DFDL-BITS-LSBF (1 bit).
    Radix {
        bits: u8,
        bit_order: BitOrder,
    },
    /// An encoding whose code units all have the same width and map to characters by a table.
    Table(&'static CharTable),
    /// An encoding for Japanese, Chinese or Korean text.
    MultiByte(MultiByte),
}

/// A character set whose code units all have the same width and map to characters by a
/// table, such as ISO-8859-13 or Daffodil's bit-packed encodings for MIL-STD-6016.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct CharTable {
    pub name: &'static str,
    pub bits: u8,
    /// The bit order that the encoding requires, if it requires one.
    pub bit_order: Option<BitOrder>,
    /// True if characters need not start at a byte boundary.
    pub packed: bool,
    /// The character of each code unit. U+FFFD marks a code unit that is not a character.
    pub chars: &'static [char],
    /// Characters that are written as the code unit of another character.
    pub aliases: &'static [(char, char)],
    /// The character that replaces a character that the encoding does not have, when
    /// dfdl:encodingErrorPolicy is 'replace'.
    pub replacement: Option<char>,
}

impl CharTable {
    /// A character set that a schema defines (Daffodil's dfdlx:defineCharacterSet), with
    /// `1 << bits` characters. `Charset` is `Copy`, so tables live for the rest of the
    /// process; equal definitions share one table.
    pub fn define(
        name: &str,
        bits: u8,
        chars: Vec<char>,
        bit_order: BitOrder,
        packed: bool,
        replacement: Option<char>,
    ) -> &'static CharTable {
        static DEFINED: Mutex<Vec<&'static CharTable>> = Mutex::new(Vec::new());
        let mut defined = DEFINED.lock().unwrap_or_else(|e| e.into_inner());
        let same = |t: &&&CharTable| {
            t.name == name
                && t.bits == bits
                && t.chars == chars.as_slice()
                && t.bit_order == Some(bit_order)
                && t.packed == packed
                && t.replacement == replacement
        };
        if let Some(t) = defined.iter().find(same) {
            return t;
        }
        let t: &'static CharTable = Box::leak(Box::new(CharTable {
            name: Box::leak(name.into()),
            bits,
            bit_order: Some(bit_order),
            packed,
            chars: Box::leak(chars.into_boxed_slice()),
            aliases: &[],
            replacement,
        }));
        defined.push(t);
        t
    }
}

/// The character sets that a schema defines, by name. Names are case-insensitive, and
/// predefined character sets cannot be defined again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Charsets(Arc<BTreeMap<String, Charset>>);

impl Charsets {
    /// Adds a character set. Fails if the name is already taken.
    pub fn add(&mut self, charset: Charset) -> Result<(), String> {
        let name = charset.name();
        if self.lookup(name).is_some() {
            return Err(format!("The character set {name} is already defined"));
        }
        Arc::make_mut(&mut self.0).insert(name.to_ascii_uppercase(), charset);
        Ok(())
    }

    /// Looks up a predefined or defined character set by name.
    pub fn lookup(&self, name: &str) -> Option<Charset> {
        Charset::from_name(name).or_else(|| self.0.get(&name.trim().to_ascii_uppercase()).copied())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The result of decoding one character.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decoded {
    /// A character and the number of bits that it occupies.
    Char(char, u32),
    /// Invalid data; `u32` is the number of bits that the invalid sequence occupies.
    Malformed(u32),
    /// Not enough data for a complete character; `u32` is the number of bits available.
    Truncated(u32),
    /// No data at all.
    End,
}

const DIGITS: &[u8; 16] = b"0123456789ABCDEF";

impl Charset {
    /// Looks up an encoding by its IANA name, CCSID or DFDL name. Names are case-insensitive
    /// (spec 11).
    pub fn from_name(name: &str) -> Option<Charset> {
        let n = name.trim().to_ascii_uppercase();
        Some(match n.as_str() {
            "US-ASCII" | "ASCII" | "ISO646-US" | "ANSI_X3.4-1968" | "ANSI_X3.4-1986" | "ISO_646.IRV:1991"
            | "ISO-IR-6" | "US" | "CSASCII" => Charset::UsAscii,
            "ISO-8859-1" | "ISO8859-1" | "ISO_8859-1" | "ISO_8859-1:1987" | "ISO-IR-100" | "LATIN1" | "L1"
            | "CSISOLATIN1" => Charset::Iso8859_1,
            "UTF-8" | "UTF8" => Charset::Utf8,
            "UTF-16" | "UTF-16BE" | "UTF16" | "UTF16BE" => Charset::Utf16Be,
            "UTF-16LE" | "UTF16LE" => Charset::Utf16Le,
            "UTF-32" | "UTF-32BE" | "UTF32" | "UTF32BE" => Charset::Utf32Be,
            "UTF-32LE" | "UTF32LE" => Charset::Utf32Le,
            "X-DFDL-US-ASCII-7-BIT-PACKED" => Charset::UsAscii7BitPacked,
            "X-DFDL-US-ASCII-6-BIT-PACKED" | "X-DFDL-US-ASCII-6-BIT-PACKED-LSB-FIRST" => Charset::UsAscii6BitPacked,
            "X-DFDL-HEX-MSBF" => Charset::Radix { bits: 4, bit_order: BitOrder::MostSignificantBitFirst },
            "X-DFDL-HEX-LSBF" => Charset::Radix { bits: 4, bit_order: BitOrder::LeastSignificantBitFirst },
            "X-DFDL-OCTAL-MSBF" => Charset::Radix { bits: 3, bit_order: BitOrder::MostSignificantBitFirst },
            "X-DFDL-OCTAL-LSBF" => Charset::Radix { bits: 3, bit_order: BitOrder::LeastSignificantBitFirst },
            "X-DFDL-BASE4-MSBF" => Charset::Radix { bits: 2, bit_order: BitOrder::MostSignificantBitFirst },
            "X-DFDL-BASE4-LSBF" => Charset::Radix { bits: 2, bit_order: BitOrder::LeastSignificantBitFirst },
            "X-DFDL-BITS-MSBF" => Charset::Radix { bits: 1, bit_order: BitOrder::MostSignificantBitFirst },
            "X-DFDL-BITS-LSBF" => Charset::Radix { bits: 1, bit_order: BitOrder::LeastSignificantBitFirst },
            _ => {
                let table = tables::TABLES.iter().copied().find(|t| t.name.eq_ignore_ascii_case(&n));
                return table
                    .or_else(|| pages::by_name(&n))
                    .map(Charset::Table)
                    .or_else(|| MultiByte::by_name(&n).map(Charset::MultiByte))
                    .or_else(|| Charset::from_ccsid(&n));
            }
        })
    }

    /// Looks up an encoding by its CCSID: a decimal number (spec 11), which can also follow
    /// "CCSID", "CP" or "IBM", as in many IANA names.
    fn from_ccsid(name: &str) -> Option<Charset> {
        let number = ["CCSID", "CP", "IBM-", "IBM"].iter().find_map(|p| name.strip_prefix(p)).unwrap_or(name);
        if !number.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        // UTF-8, UTF-16 and UTF-32 have a second CCSID, which adds the private use area of IBM.
        Some(match number.parse().ok()? {
            367 => Charset::UsAscii,
            819 => Charset::Iso8859_1,
            1208 | 1209 => Charset::Utf8,
            1200 | 1201 => Charset::Utf16Be,
            1202 | 1203 => Charset::Utf16Le,
            1232 | 1233 => Charset::Utf32Be,
            1234 | 1235 => Charset::Utf32Le,
            n => {
                let page = pages::by_ccsid(n).map(Charset::Table);
                return page.or_else(|| MultiByte::by_ccsid(n).map(Charset::MultiByte));
            }
        })
    }

    /// The characters of the encoding if it is based on EBCDIC, where the digits are F0 to F9.
    pub fn ebcdic(self) -> Option<&'static CharTable> {
        match self {
            Charset::Table(t) if t.bits == 8 && t.chars[0xF0] == '0' && t.chars[0xF9] == '9' => Some(t),
            _ => None,
        }
    }

    /// The canonical name of the encoding.
    pub fn name(self) -> &'static str {
        match self {
            Charset::UsAscii => "US-ASCII",
            Charset::Iso8859_1 => "ISO-8859-1",
            Charset::Utf8 => "UTF-8",
            Charset::Utf16Be => "UTF-16BE",
            Charset::Utf16Le => "UTF-16LE",
            Charset::Utf32Be => "UTF-32BE",
            Charset::Utf32Le => "UTF-32LE",
            Charset::UsAscii7BitPacked => "X-DFDL-US-ASCII-7-BIT-PACKED",
            Charset::UsAscii6BitPacked => "X-DFDL-US-ASCII-6-BIT-PACKED",
            Charset::Radix { bits: 4, bit_order: BitOrder::MostSignificantBitFirst } => "X-DFDL-HEX-MSBF",
            Charset::Radix { bits: 4, .. } => "X-DFDL-HEX-LSBF",
            Charset::Radix { bits: 3, bit_order: BitOrder::MostSignificantBitFirst } => "X-DFDL-OCTAL-MSBF",
            Charset::Radix { bits: 3, .. } => "X-DFDL-OCTAL-LSBF",
            Charset::Radix { bits: 2, bit_order: BitOrder::MostSignificantBitFirst } => "X-DFDL-BASE4-MSBF",
            Charset::Radix { bits: 2, .. } => "X-DFDL-BASE4-LSBF",
            Charset::Radix { bit_order: BitOrder::MostSignificantBitFirst, .. } => "X-DFDL-BITS-MSBF",
            Charset::Radix { .. } => "X-DFDL-BITS-LSBF",
            Charset::Table(t) => t.name,
            Charset::MultiByte(m) => m.name(),
        }
    }

    /// The width of every character in bits, or `None` for variable-width encodings.
    pub fn fixed_width(self) -> Option<u32> {
        match self {
            Charset::UsAscii | Charset::Iso8859_1 => Some(8),
            Charset::Utf8 | Charset::MultiByte(_) => None,
            // The width that dfdl:utf16Width 'fixed' gives, where a surrogate pair is two characters.
            Charset::Utf16Be | Charset::Utf16Le => Some(16),
            Charset::Utf32Be | Charset::Utf32Le => Some(32),
            Charset::UsAscii7BitPacked => Some(7),
            Charset::UsAscii6BitPacked => Some(6),
            Charset::Radix { bits, .. } => Some(bits as u32),
            Charset::Table(t) => Some(t.bits as u32),
        }
    }

    /// The narrowest character width in bits; also the mandatory alignment of text in
    /// this encoding is related to this value (spec 12.1.2).
    pub fn min_width(self) -> u32 {
        self.fixed_width().unwrap_or(8)
    }

    /// True for encodings whose characters are not whole bytes.
    pub fn is_bit_packed(self) -> bool {
        match self {
            Charset::Table(t) => t.packed,
            _ => !self.min_width().is_multiple_of(8),
        }
    }

    /// The bit order that the encoding requires, if it requires one.
    pub fn required_bit_order(self) -> Option<BitOrder> {
        match self {
            Charset::UsAscii7BitPacked | Charset::UsAscii6BitPacked => Some(BitOrder::LeastSignificantBitFirst),
            Charset::Radix { bit_order, .. } => Some(bit_order),
            Charset::Table(t) => t.bit_order,
            _ => None,
        }
    }

    /// The mandatory alignment of characters in bits (spec 12.1.2).
    pub fn alignment_bits(self) -> u32 {
        if self.is_bit_packed() { 1 } else { 8 }
    }

    /// Decodes the character at bit position `pos`.
    pub fn decode(self, r: &BitReader<'_>, pos: u64, bit_order: BitOrder) -> Decoded {
        let avail = r.bit_len().saturating_sub(pos);
        if avail == 0 {
            return Decoded::End;
        }
        let bo = self.required_bit_order().unwrap_or(bit_order);
        let byte = |k: u64| r.read_code_unit(pos + 8 * k, 8, bo);
        match self {
            Charset::UsAscii => match byte(0) {
                Some(b) if b < 0x80 => Decoded::Char(b as u8 as char, 8),
                Some(_) => Decoded::Malformed(8),
                None => Decoded::Truncated(avail as u32),
            },
            Charset::Iso8859_1 => match byte(0) {
                Some(b) => Decoded::Char(b as u8 as char, 8),
                None => Decoded::Truncated(avail as u32),
            },
            Charset::Utf8 => decode_utf8(r, pos, bo, avail),
            Charset::Utf16Be | Charset::Utf16Le => {
                let le = self == Charset::Utf16Le;
                let unit = |k: u64| -> Option<u32> {
                    let a = byte(2 * k)?;
                    let b = byte(2 * k + 1)?;
                    Some(if le { b << 8 | a } else { a << 8 | b })
                };
                let Some(u) = unit(0) else { return Decoded::Truncated(avail as u32) };
                if (0xD800..0xDC00).contains(&u) {
                    match unit(1) {
                        Some(l) if (0xDC00..0xE000).contains(&l) => {
                            let c = 0x10000 + ((u - 0xD800) << 10) + (l - 0xDC00);
                            Decoded::Char(char::from_u32(c).unwrap(), 32)
                        }
                        Some(_) => Decoded::Malformed(16),
                        None => Decoded::Malformed(16),
                    }
                } else if (0xDC00..0xE000).contains(&u) {
                    Decoded::Malformed(16)
                } else {
                    Decoded::Char(char::from_u32(u).unwrap(), 16)
                }
            }
            Charset::Utf32Be | Charset::Utf32Le => {
                let mut bytes = [0u32; 4];
                for (k, slot) in bytes.iter_mut().enumerate() {
                    match byte(k as u64) {
                        Some(b) => *slot = b,
                        None => return Decoded::Truncated(avail as u32),
                    }
                }
                let v = if self == Charset::Utf32Be {
                    bytes[0] << 24 | bytes[1] << 16 | bytes[2] << 8 | bytes[3]
                } else {
                    bytes[3] << 24 | bytes[2] << 16 | bytes[1] << 8 | bytes[0]
                };
                match char::from_u32(v) {
                    Some(c) => Decoded::Char(c, 32),
                    None => Decoded::Malformed(32),
                }
            }
            Charset::UsAscii7BitPacked => match r.read_code_unit(pos, 7, bo) {
                Some(b) => Decoded::Char(b as u8 as char, 7),
                None => Decoded::Truncated(avail as u32),
            },
            Charset::UsAscii6BitPacked => match r.read_code_unit(pos, 6, bo) {
                Some(b) => Decoded::Char(ASCII_6BIT[b as usize] as char, 6),
                None => Decoded::Truncated(avail as u32),
            },
            Charset::Radix { bits, .. } => match r.read_code_unit(pos, bits as u32, bo) {
                Some(d) => Decoded::Char(DIGITS[d as usize] as char, bits as u32),
                None => Decoded::Truncated(avail as u32),
            },
            Charset::Table(t) => match r.read_code_unit(pos, t.bits as u32, bo) {
                Some(u) => match t.chars[u as usize] {
                    char::REPLACEMENT_CHARACTER => Decoded::Malformed(t.bits as u32),
                    c => Decoded::Char(c, t.bits as u32),
                },
                None => Decoded::Truncated(avail as u32),
            },
            Charset::MultiByte(m) => m.decode(byte, avail as u32),
        }
    }

    /// Encodes a character, calling `emit(code_unit, width_in_bits)` for each code unit.
    /// Returns false if the character cannot be represented in this encoding.
    pub fn encode(self, c: char, mut emit: impl FnMut(u32, u32)) -> bool {
        let cp = c as u32;
        match self {
            Charset::UsAscii => {
                if cp < 0x80 {
                    emit(cp, 8);
                    true
                } else {
                    false
                }
            }
            Charset::Iso8859_1 => {
                if cp < 0x100 {
                    emit(cp, 8);
                    true
                } else {
                    false
                }
            }
            Charset::Utf8 => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    emit(b as u32, 8);
                }
                true
            }
            Charset::Utf16Be | Charset::Utf16Le => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf).iter() {
                    let (a, b) = ((*u >> 8) as u32, (*u & 0xFF) as u32);
                    if self == Charset::Utf16Be {
                        emit(a, 8);
                        emit(b, 8);
                    } else {
                        emit(b, 8);
                        emit(a, 8);
                    }
                }
                true
            }
            Charset::Utf32Be => {
                for s in [24, 16, 8, 0] {
                    emit((cp >> s) & 0xFF, 8);
                }
                true
            }
            Charset::Utf32Le => {
                for s in [0, 8, 16, 24] {
                    emit((cp >> s) & 0xFF, 8);
                }
                true
            }
            Charset::UsAscii7BitPacked => {
                if cp < 0x80 {
                    emit(cp, 7);
                    true
                } else {
                    false
                }
            }
            Charset::UsAscii6BitPacked => match ASCII_6BIT.iter().position(|x| *x as u32 == cp) {
                Some(i) => {
                    emit(i as u32, 6);
                    true
                }
                None => false,
            },
            Charset::Radix { bits, .. } => {
                let radix = 1u32 << bits;
                match c.to_ascii_uppercase().to_digit(16) {
                    Some(d) if d < radix => {
                        emit(d, bits as u32);
                        true
                    }
                    _ => false,
                }
            }
            Charset::Table(t) => {
                let c = t.aliases.iter().find(|(from, _)| *from == c).map_or(c, |(_, to)| *to);
                match t.chars.iter().position(|x| *x == c && c != char::REPLACEMENT_CHARACTER) {
                    Some(u) => {
                        emit(u as u32, t.bits as u32);
                        true
                    }
                    None => false,
                }
            }
            Charset::MultiByte(m) => match m.encode(c) {
                Some(bytes) => {
                    bytes.into_iter().for_each(|b| emit(b as u32, 8));
                    true
                }
                None => false,
            },
        }
    }

    /// The character that replaces a character that the encoding does not have, when
    /// unparsing with dfdl:encodingErrorPolicy 'replace' (spec 11.2). `None` if the encoding
    /// defines no such character.
    pub fn replacement(self) -> Option<char> {
        match self {
            Charset::Table(t) => t.replacement,
            Charset::Radix { .. } => Some('0'),
            Charset::UsAscii6BitPacked => Some('_'),
            _ => Some('?'),
        }
    }

    /// The number of bits needed to encode `c`, or `None` if it cannot be encoded.
    pub fn encoded_bits(self, c: char) -> Option<u32> {
        let mut n = 0;
        if self.encode(c, |_, w| n += w) { Some(n) } else { None }
    }
}

fn decode_utf8(r: &BitReader<'_>, pos: u64, bo: BitOrder, avail: u64) -> Decoded {
    let byte = |k: u64| r.read_code_unit(pos + 8 * k, 8, bo);
    let Some(b0) = byte(0) else { return Decoded::Truncated(avail as u32) };
    let (len, init) = match b0 {
        0x00..=0x7F => return Decoded::Char(b0 as u8 as char, 8),
        // C0 and C1 only start overlong forms, which are one malformed character as for
        // the longer overlong forms.
        0xC0..=0xDF => (2, b0 & 0x1F),
        0xE0..=0xEF => (3, b0 & 0x0F),
        0xF0..=0xF4 => (4, b0 & 0x07),
        _ => return Decoded::Malformed(8),
    };
    let mut cp = init;
    for k in 1..len {
        match byte(k) {
            Some(b) if (0x80..0xC0).contains(&b) => cp = (cp << 6) | (b & 0x3F),
            Some(_) => return Decoded::Malformed(8 * k as u32),
            None => return Decoded::Truncated(avail as u32),
        }
    }
    let min = [0, 0, 0x80, 0x800, 0x10000][len as usize];
    match char::from_u32(cp) {
        Some(c) if cp >= min => Decoded::Char(c, 8 * len as u32),
        _ => Decoded::Malformed(8 * len as u32),
    }
}

/// X-DFDL-US-ASCII-6-BIT-PACKED translation table (spec 33.5.2).
const ASCII_6BIT: [u8; 64] = *b"@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_ !\"#$%&'()*+,-./0123456789:;<=>?";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defined_charsets() {
        let msbf = BitOrder::MostSignificantBitFirst;
        let define = || CharTable::define("X-TEST-2BIT", 2, vec!['a', 'b', 'c', '\u{FFFD}'], msbf, true, Some('a'));
        let t = define();
        assert!(std::ptr::eq(t, define()), "equal definitions share one table");
        let mut c = Charsets::default();
        c.add(Charset::Table(t)).unwrap();
        assert_eq!(c.lookup("x-test-2bit"), Some(Charset::Table(t)));
        assert_eq!(c.lookup("utf-8"), Some(Charset::Utf8));
        assert!(c.add(Charset::Table(t)).is_err());
        assert!(c.add(Charset::Utf8).is_err());
        let r = BitReader::new(&[0b0110_1100]);
        assert_eq!(Charset::Table(t).decode(&r, 2, msbf), Decoded::Char('c', 2));
        assert_eq!(Charset::Table(t).decode(&r, 4, msbf), Decoded::Malformed(2));
        assert!(!Charset::Table(t).encode('d', |_, _| {}));
    }

    fn decode_all(cs: Charset, data: &[u8], bo: BitOrder) -> String {
        let r = BitReader::new(data);
        let mut pos = 0;
        let mut s = String::new();
        while let Decoded::Char(c, n) = cs.decode(&r, pos, bo) {
            s.push(c);
            pos += n as u64;
        }
        s
    }

    #[test]
    fn utf8_and_utf16() {
        let msb = BitOrder::MostSignificantBitFirst;
        assert_eq!(decode_all(Charset::Utf8, "zażółć €".as_bytes(), msb), "zażółć €");
        assert_eq!(decode_all(Charset::Utf16Be, &[0, b'a', 0xD8, 0x3D, 0xDE, 0x00], msb), "a😀");
        assert_eq!(decode_all(Charset::Utf16Le, &[b'a', 0], msb), "a");
    }

    #[test]
    fn ebcdic_letters() {
        let msb = BitOrder::MostSignificantBitFirst;
        let cs = Charset::from_name("ebcdic-cp-us").unwrap();
        assert_eq!(decode_all(cs, &[0xC1, 0xC2, 0xF1, 0x40], msb), "AB1 ");
    }

    #[test]
    fn seven_bit_packed() {
        // "ab" in 7-bit packed LSB first: 'a'=0x61, 'b'=0x62.
        let v: u32 = 0x61 | (0x62 << 7);
        let data = [(v & 0xFF) as u8, (v >> 8) as u8];
        let r = BitReader::with_bit_len(&data, 14);
        let s = decode_all(Charset::UsAscii7BitPacked, &data[..], BitOrder::LeastSignificantBitFirst);
        assert!(s.starts_with("ab"));
        assert_eq!(r.bit_len(), 14);
    }

    #[test]
    fn table_encodings() {
        let msb = BitOrder::MostSignificantBitFirst;
        let baltic = Charset::from_name("iso-8859-13").unwrap();
        assert_eq!(decode_all(baltic, &[b'a', 0xD0, 0xFE], msb), "aŠž");
        assert_eq!(baltic.encoded_bits('Š'), Some(8));
        assert_eq!(baltic.encoded_bits('€'), None);
        // Code units 0, 1 and 31 of the 5-bit encoding, packed LSB first.
        let five = Charset::from_name("X-DFDL-5-BIT-PACKED-LSBF").unwrap();
        let data = [0b0010_0000, 0b0111_1100];
        let r = BitReader::with_bit_len(&data, 15);
        let mut s = String::new();
        let mut pos = 0;
        while let Decoded::Char(c, n) = five.decode(&r, pos, msb) {
            s.push(c);
            pos += n as u64;
        }
        assert_eq!(s, "01Z");
        let mut units = vec![];
        assert!(five.encode('O', |u, _| units.push(u)) && five.encode('I', |u, _| units.push(u)));
        assert_eq!(units, [0, 1]);
        // Code unit 27 of DFI 1661 is not a character.
        let dfi = Charset::from_name("X-DFDL-5-BIT-DFI-1661-DUI-001").unwrap();
        assert_eq!(dfi.decode(&BitReader::with_bit_len(&[27], 5), 0, msb), Decoded::Malformed(5));
    }

    /// The characters that a page has for the bytes, with U+FFFD for the undefined ones.
    #[cfg(feature = "multibyte")]
    fn all_bytes(cs: Charset) -> Vec<char> {
        let decode = |b: u8| match cs.decode(&BitReader::new(&[b]), 0, BitOrder::MostSignificantBitFirst) {
            Decoded::Char(c, 8) => c,
            _ => char::REPLACEMENT_CHARACTER,
        };
        (0..=255).map(decode).collect()
    }

    fn encoded(cs: Charset, s: &str) -> Option<Vec<u8>> {
        let mut out = vec![];
        s.chars().all(|c| cs.encode(c, |unit, _| out.push(unit as u8))).then_some(out)
    }

    #[test]
    fn names_and_ccsids() {
        let name = |n: &str| Charset::from_name(n).map(Charset::name);
        for (names, expected) in [
            (["ebcdic-cp-us", "CP037", "37"], "IBM037"),
            (["IBM01140", "ccsid01140", "1140"], "IBM01140"),
            (["cp1252", "windows-1252", "5348"], "windows-1252"),
            (["latin2", "ISO_8859-2:1987", "912"], "ISO-8859-2"),
            (["ibm850", "cp850", "850"], "IBM850"),
            (["UTF-8", "utf-8", "1208"], "UTF-8"),
            (["UTF-16", "utf-16be", "1200"], "UTF-16BE"),
            (["ascii", "us-ascii", "367"], "US-ASCII"),
        ] {
            assert_eq!(names.map(name), [Some(expected); 3], "{names:?}");
        }
        #[cfg(feature = "multibyte")]
        assert_eq!(["csWindows31J", "MS932", "943"].map(name), [Some("Windows-31J"); 3]);
        for unknown in ["", "0", "IBM", "CP", "99999", "99999999999", "ISO-8859-12", "ISO-2022-JP", "-37"] {
            assert_eq!(name(unknown), None, "{unknown}");
        }
        let mut all: Vec<_> = pages::PAGES.iter().flat_map(|p| [&[p.table.name], p.aliases].concat()).collect();
        assert!(all.iter().all(|n| name(n).is_some()));
        all.sort();
        assert!(all.windows(2).all(|w| w[0] != w[1]), "a name stands for one page");
    }

    /// Compares the pages with the Encoding Standard, which has 26 of them.
    #[test]
    #[cfg(feature = "multibyte")]
    fn pages_are_like_in_encoding_rs() {
        let mut compared = 0;
        for page in pages::PAGES {
            let name = page.table.name;
            let chars = all_bytes(Charset::Table(&page.table));
            for c in chars.iter().filter(|c| **c != char::REPLACEMENT_CHARACTER) {
                assert_eq!(
                    encoded(Charset::Table(&page.table), &c.to_string()).map(|b| b.len()),
                    Some(1),
                    "{name} {c:?}"
                );
            }
            let Some(other) = encoding_rs::Encoding::for_label(name.as_bytes()) else { continue };
            // The standard replaces ISO-8859-9, ISO-8859-11 and TIS-620 by the Windows pages.
            if !other.name().eq_ignore_ascii_case(name) {
                continue;
            }
            compared += 1;
            for (b, c) in chars.into_iter().enumerate() {
                let theirs = other.decode_without_bom_handling(&[b as u8]).0.chars().next();
                // The standard gives bytes that are undefined on Windows a control character.
                let undefined = c == char::REPLACEMENT_CHARACTER && theirs == char::from_u32(b as u32);
                // It has one more Hebrew vowel, and two letters where RFC 2319 has box drawings.
                let differs = matches!((name, b), ("windows-1255", 0xCA) | ("KOI8-U", 0xAE | 0xBE));
                assert!(undefined || differs || theirs == Some(c), "{name} {b:02X}: {c:?} and {theirs:?}");
            }
        }
        assert_eq!(compared, 26);
    }

    #[test]
    fn ebcdic_pages() {
        let page = |n: &str| Charset::from_name(n).unwrap();
        assert_eq!(
            encoded(page("IBM273"), "Größe [1]"),
            Some(vec![0xC7, 0x99, 0x6A, 0xA1, 0x85, 0x40, 0x63, 0xF1, 0xFC])
        );
        assert_eq!(encoded(page("IBM1047"), "[1]"), Some(vec![0xAD, 0xF1, 0xBD]));
        assert_eq!((encoded(page("IBM037"), "€"), encoded(page("IBM01140"), "€")), (None, Some(vec![0x9F])));
        assert!(page("IBM500").ebcdic().is_some());
        assert!(page("IBM850").ebcdic().is_none() && Charset::UsAscii.ebcdic().is_none());
    }

    #[test]
    #[cfg(feature = "multibyte")]
    fn multi_byte_encodings() {
        let msb = BitOrder::MostSignificantBitFirst;
        for (name, text, bytes) in [
            ("Shift_JIS", "ｱ表A〜", &[0xB1, 0x95, 0x5C, b'A', 0x81, 0x60][..]),
            ("Windows-31J", "①～", &[0x87, 0x40, 0x81, 0x60]),
            ("EUC-JP", "ｱ日丂", &[0x8E, 0xB1, 0xC6, 0xFC, 0x8F, 0xB0, 0xA1]),
            ("GB2312", "中文", &[0xD6, 0xD0, 0xCE, 0xC4]),
            ("GBK", "€丂", &[0x80, 0x81, 0x40]),
            ("GB18030", "€丂ß😀", &[0xA2, 0xE3, 0x81, 0x40, 0x81, 0x30, 0x89, 0x38, 0x94, 0x39, 0xFC, 0x36]),
            ("Big5", "中文", &[0xA4, 0xA4, 0xA4, 0xE5]),
            ("Big5-HKSCS", "中啲嘅", &[0xA4, 0xA4, 0x9D, 0xF8, 0x9D, 0xEF]),
            ("EUC-KR", "한글", &[0xC7, 0xD1, 0xB1, 0xDB]),
            ("windows-949", "갂", &[0x81, 0x41]),
        ] {
            let cs = Charset::from_name(name).unwrap();
            assert_eq!(decode_all(cs, bytes, msb), text, "{name}");
            assert_eq!(encoded(cs, text).as_deref(), Some(bytes), "{name}");
            assert_eq!(cs.fixed_width(), None);
        }
        // Characters that only the Windows variant or a larger encoding has.
        for (name, text) in [
            ("Shift_JIS", "①"),
            ("Shift_JIS", "～"),
            ("EUC-JP", "①"),
            ("GB2312", "丂"),
            ("EUC-KR", "갂"),
            ("Big5", "啲"),
        ] {
            assert_eq!(encoded(Charset::from_name(name).unwrap(), text), None, "{name} {text}");
        }
        let first = |name: &str, bytes: &[u8]| Charset::from_name(name).unwrap().decode(&BitReader::new(bytes), 0, msb);
        assert_eq!(first("Shift_JIS", &[0x95]), Decoded::Truncated(8));
        assert_eq!(first("GB18030", &[0x81, 0x30, 0x89]), Decoded::Truncated(24));
        assert_eq!(first("EUC-JP", &[0x8F, 0xB0]), Decoded::Truncated(16));
        // The byte after an invalid first byte stays, if it can be a character of its own.
        assert_eq!(first("Shift_JIS", b"\x95,"), Decoded::Malformed(8));
        assert_eq!(first("Shift_JIS", &[0x87, 0x40]), Decoded::Malformed(8));
        assert_eq!(first("EUC-KR", &[0xC9, 0xA1]), Decoded::Malformed(16));
        assert_eq!(first("GBK", &[0xFF, 0xA1]), Decoded::Malformed(8));
    }
}
