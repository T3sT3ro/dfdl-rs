//! Character set encoders and decoders that work at bit positions.
//!
//! Besides the usual byte-oriented charsets, DFDL defines "bit-packed" encodings whose
//! characters are fewer than 8 bits wide (spec Appendix D), so decoding works on bit
//! positions and takes the bit order into account.

use crate::{BitOrder, BitReader};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

mod tables;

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
    /// EBCDIC code page 037 (IANA name EBCDIC-CP-US).
    Ibm037,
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
    /// Looks up an encoding by name. Names are case-insensitive (spec 11).
    pub fn from_name(name: &str) -> Option<Charset> {
        let n = name.trim().to_ascii_uppercase();
        Some(match n.as_str() {
            "US-ASCII" | "ASCII" | "ISO646-US" | "ANSI_X3.4-1968" | "CP367" | "IBM367" => Charset::UsAscii,
            "ISO-8859-1" | "ISO8859-1" | "ISO_8859-1" | "LATIN1" | "L1" | "CP819" | "IBM819" => Charset::Iso8859_1,
            "UTF-8" | "UTF8" => Charset::Utf8,
            "UTF-16" | "UTF-16BE" | "UTF16" | "UTF16BE" => Charset::Utf16Be,
            "UTF-16LE" | "UTF16LE" => Charset::Utf16Le,
            "UTF-32" | "UTF-32BE" | "UTF32" | "UTF32BE" => Charset::Utf32Be,
            "UTF-32LE" | "UTF32LE" => Charset::Utf32Le,
            "EBCDIC-CP-US" | "IBM037" | "CP037" | "IBM-037" | "CCSID037" | "EBCDIC-US" => Charset::Ibm037,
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
            _ => return tables::TABLES.iter().find(|t| t.name.eq_ignore_ascii_case(&n)).map(|t| Charset::Table(t)),
        })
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
            Charset::Ibm037 => "EBCDIC-CP-US",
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
        }
    }

    /// The width of every character in bits, or `None` for variable-width encodings.
    pub fn fixed_width(self) -> Option<u32> {
        match self {
            Charset::UsAscii | Charset::Iso8859_1 | Charset::Ibm037 => Some(8),
            Charset::Utf8 => None,
            // Surrogate pairs make UTF-16 variable unless dfdl:utf16Width is 'fixed'.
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
        match self {
            Charset::Utf8 => 8,
            other => other.fixed_width().unwrap(),
        }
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
            Charset::Ibm037 => match byte(0) {
                Some(b) => Decoded::Char(IBM037_TO_UNICODE[b as usize], 8),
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
            Charset::Ibm037 => match IBM037_TO_UNICODE.iter().position(|x| *x == c) {
                Some(b) => {
                    emit(b as u32, 8);
                    true
                }
                None => false,
            },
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
        }
    }

    /// The number of bits needed to encode `c`, or `None` if it cannot be encoded.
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

/// EBCDIC code page 037 to Unicode.
const IBM037_TO_UNICODE: [char; 256] = {
    const T: [u16; 256] = [
        0x0000, 0x0001, 0x0002, 0x0003, 0x009C, 0x0009, 0x0086, 0x007F, 0x0097, 0x008D, 0x008E, 0x000B, 0x000C, 0x000D,
        0x000E, 0x000F, 0x0010, 0x0011, 0x0012, 0x0013, 0x009D, 0x0085, 0x0008, 0x0087, 0x0018, 0x0019, 0x0092, 0x008F,
        0x001C, 0x001D, 0x001E, 0x001F, 0x0080, 0x0081, 0x0082, 0x0083, 0x0084, 0x000A, 0x0017, 0x001B, 0x0088, 0x0089,
        0x008A, 0x008B, 0x008C, 0x0005, 0x0006, 0x0007, 0x0090, 0x0091, 0x0016, 0x0093, 0x0094, 0x0095, 0x0096, 0x0004,
        0x0098, 0x0099, 0x009A, 0x009B, 0x0014, 0x0015, 0x009E, 0x001A, 0x0020, 0x00A0, 0x00E2, 0x00E4, 0x00E0, 0x00E1,
        0x00E3, 0x00E5, 0x00E7, 0x00F1, 0x00A2, 0x002E, 0x003C, 0x0028, 0x002B, 0x007C, 0x0026, 0x00E9, 0x00EA, 0x00EB,
        0x00E8, 0x00ED, 0x00EE, 0x00EF, 0x00EC, 0x00DF, 0x0021, 0x0024, 0x002A, 0x0029, 0x003B, 0x00AC, 0x002D, 0x002F,
        0x00C2, 0x00C4, 0x00C0, 0x00C1, 0x00C3, 0x00C5, 0x00C7, 0x00D1, 0x00A6, 0x002C, 0x0025, 0x005F, 0x003E, 0x003F,
        0x00F8, 0x00C9, 0x00CA, 0x00CB, 0x00C8, 0x00CD, 0x00CE, 0x00CF, 0x00CC, 0x0060, 0x003A, 0x0023, 0x0040, 0x0027,
        0x003D, 0x0022, 0x00D8, 0x0061, 0x0062, 0x0063, 0x0064, 0x0065, 0x0066, 0x0067, 0x0068, 0x0069, 0x00AB, 0x00BB,
        0x00F0, 0x00FD, 0x00FE, 0x00B1, 0x00B0, 0x006A, 0x006B, 0x006C, 0x006D, 0x006E, 0x006F, 0x0070, 0x0071, 0x0072,
        0x00AA, 0x00BA, 0x00E6, 0x00B8, 0x00C6, 0x00A4, 0x00B5, 0x007E, 0x0073, 0x0074, 0x0075, 0x0076, 0x0077, 0x0078,
        0x0079, 0x007A, 0x00A1, 0x00BF, 0x00D0, 0x00DD, 0x00DE, 0x00AE, 0x005E, 0x00A3, 0x00A5, 0x00B7, 0x00A9, 0x00A7,
        0x00B6, 0x00BC, 0x00BD, 0x00BE, 0x005B, 0x005D, 0x00AF, 0x00A8, 0x00B4, 0x00D7, 0x007B, 0x0041, 0x0042, 0x0043,
        0x0044, 0x0045, 0x0046, 0x0047, 0x0048, 0x0049, 0x00AD, 0x00F4, 0x00F6, 0x00F2, 0x00F3, 0x00F5, 0x007D, 0x004A,
        0x004B, 0x004C, 0x004D, 0x004E, 0x004F, 0x0050, 0x0051, 0x0052, 0x00B9, 0x00FB, 0x00FC, 0x00F9, 0x00FA, 0x00FF,
        0x005C, 0x00F7, 0x0053, 0x0054, 0x0055, 0x0056, 0x0057, 0x0058, 0x0059, 0x005A, 0x00B2, 0x00D4, 0x00D6, 0x00D2,
        0x00D3, 0x00D5, 0x0030, 0x0031, 0x0032, 0x0033, 0x0034, 0x0035, 0x0036, 0x0037, 0x0038, 0x0039, 0x00B3, 0x00DB,
        0x00DC, 0x00D9, 0x00DA, 0x009F,
    ];
    let mut out = ['\0'; 256];
    let mut i = 0;
    while i < 256 {
        out[i] = match char::from_u32(T[i] as u32) {
            Some(c) => c,
            None => '\u{FFFD}',
        };
        i += 1;
    }
    out
};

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
        assert_eq!(decode_all(Charset::Ibm037, &[0xC1, 0xC2, 0xF1, 0x40], msb), "AB1 ");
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
}
