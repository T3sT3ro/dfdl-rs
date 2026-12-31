//! Encodings with a variable number of bytes per character, for Japanese, Chinese and Korean
//! text. In all of them, the bytes 00 to 7F are ASCII.
//!
//! `encoding_rs` supplies the characters. It implements the encodings of web browsers, which
//! often have more characters than the encoding that the name stands for. [`Encoding::has`]
//! removes these characters, and [`Encoding::changes`] has the ones that differ.

use super::Decoded;
use encoding_rs::{DecoderResult, EncoderResult};
use std::collections::HashMap;
use std::sync::OnceLock;

/// An encoding with a variable number of bytes per character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MultiByte {
    ShiftJis,
    Windows31J,
    EucJp,
    Gb2312,
    Gbk,
    Gb18030,
    Big5,
    Big5Hkscs,
    EucKr,
    Windows949,
}

/// What defines an encoding.
struct Encoding {
    charset: MultiByte,
    name: &'static str,
    /// Other names, in upper case.
    aliases: &'static [&'static str],
    /// The coded character set identifier, or 0 if none is known.
    ccsid: u32,
    base: &'static encoding_rs::Encoding,
    /// True if the encoding has a character for these bytes.
    has: fn(&[u8]) -> bool,
    /// The two-byte characters of `base` that are other characters in this encoding.
    changes: &'static [(char, char)],
}

/// Characters that Windows maps to other code points than JIS X 0208 does.
const JIS: &[(char, char)] = &[
    ('\u{2015}', '\u{2014}'), // em dash
    ('\u{FF5E}', '\u{301C}'), // wave dash
    ('\u{2225}', '\u{2016}'), // double vertical line
    ('\u{FF0D}', '\u{2212}'), // minus sign
    ('\u{FFE0}', '\u{A2}'),   // cent sign
    ('\u{FFE1}', '\u{A3}'),   // pound sign
    ('\u{FFE2}', '\u{AC}'),   // not sign
];

/// A code for private use, which web browsers read as a space.
const A3A0: [u8; 2] = [0xA3, 0xA0];

/// Second codes of characters in Big5-HKSCS. They are only read, never written.
const OLD_HKSCS: [u32; 9] = [0x8FCC, 0x92C8, 0x9644, 0x96ED, 0xC6D7, 0xFB48, 0xFBF9, 0xFC6C, 0xFE52];

/// In the order of [`MultiByte`].
static ENCODINGS: [Encoding; 10] = [
    Encoding {
        charset: MultiByte::ShiftJis,
        name: "Shift_JIS",
        aliases: &["MS_KANJI", "CSSHIFTJIS", "SJIS"],
        ccsid: 0,
        base: encoding_rs::SHIFT_JIS,
        // One byte for half-width katakana, or the rows of JIS X 0208.
        has: |b| matches!(b, [0xA1..=0xDF] | [0x81..=0x84 | 0x88..=0x9F | 0xE0..=0xEA, _]),
        changes: JIS,
    },
    Encoding {
        charset: MultiByte::Windows31J,
        name: "Windows-31J",
        aliases: &["CSWINDOWS31J", "CP932", "MS932"],
        ccsid: 943,
        base: encoding_rs::SHIFT_JIS,
        has: |b| b != [0x80],
        changes: &[],
    },
    Encoding {
        charset: MultiByte::EucJp,
        name: "EUC-JP",
        aliases: &["EXTENDED_UNIX_CODE_PACKED_FORMAT_FOR_JAPANESE", "CSEUCPKDFMTJAPANESE"],
        ccsid: 954,
        base: encoding_rs::EUC_JP,
        // Without the rows that only Windows has.
        has: |b| !matches!(b, [0xAD | 0xF9..=0xFC, _]),
        changes: JIS,
    },
    Encoding {
        charset: MultiByte::Gb2312,
        name: "GB2312",
        aliases: &["CSGB2312", "EUC-CN"],
        ccsid: 1383,
        base: encoding_rs::GBK,
        has: |b| match *b {
            // GBK adds characters at the end of these rows, and between them.
            [0xA2, t] => matches!(t, 0xB1..=0xE2 | 0xE5..=0xEE | 0xF1..=0xFC),
            [0xA4, t] => matches!(t, 0xA1..=0xF3),
            [0xA5, t] => matches!(t, 0xA1..=0xF6),
            [0xA6, t] => matches!(t, 0xA1..=0xB8 | 0xC1..=0xD8),
            [0xA7, t] => matches!(t, 0xA1..=0xC1 | 0xD1..=0xF1),
            [0xA8, t] => matches!(t, 0xA1..=0xBA | 0xC5..=0xE9),
            [0xA9, t] => matches!(t, 0xA4..=0xEF),
            [0xD7, t] => matches!(t, 0xA1..=0xF9),
            [0xA1 | 0xA3 | 0xB0..=0xF7, t] => t >= 0xA1,
            _ => false,
        },
        changes: &[],
    },
    Encoding {
        charset: MultiByte::Gbk,
        name: "GBK",
        aliases: &["CP936", "MS936", "WINDOWS-936"],
        ccsid: 1386,
        base: encoding_rs::GBK,
        has: |b| b != A3A0,
        changes: &[],
    },
    Encoding {
        charset: MultiByte::Gb18030,
        name: "GB18030",
        aliases: &["CSGB18030"],
        ccsid: 1392,
        base: encoding_rs::GB18030,
        has: |b| b != [0x80] && b != A3A0,
        changes: &[],
    },
    Encoding {
        charset: MultiByte::Big5,
        name: "Big5",
        aliases: &["CSBIG5", "CP950", "MS950", "WINDOWS-950"],
        ccsid: 1373,
        base: encoding_rs::BIG5,
        // The characters of Windows code page 950, without those of the Hong Kong extension.
        has: |b| match *b {
            [0xA3, t] => t <= 0xBF || t == 0xE1,
            [0xC6, t] => t <= 0x7E,
            [lead, _] => matches!(lead, 0xA1..=0xC5 | 0xC9..=0xF9),
            _ => false,
        },
        changes: &[('\u{FFED}', '\u{2593}')], // dark shade
    },
    Encoding {
        charset: MultiByte::Big5Hkscs,
        name: "Big5-HKSCS",
        aliases: &["CSBIG5HKSCS"],
        ccsid: 1375,
        base: encoding_rs::BIG5,
        // Four of its codes are a letter with a combining accent. They stand for two
        // characters, so `Encoding::decode` does not have them.
        has: |_| true,
        changes: &[],
    },
    Encoding {
        charset: MultiByte::EucKr,
        name: "EUC-KR",
        aliases: &["CSEUCKR"],
        ccsid: 970,
        base: encoding_rs::EUC_KR,
        has: |b| matches!(b, [0xA1..=0xFE, 0xA1..=0xFE]),
        changes: &[],
    },
    Encoding {
        charset: MultiByte::Windows949,
        name: "windows-949",
        aliases: &["CP949", "MS949"],
        ccsid: 1363,
        base: encoding_rs::EUC_KR,
        has: |_| true,
        changes: &[],
    },
];

/// The characters of an encoding, by their bytes as one number, and the reverse. They do not
/// include ASCII and the four-byte characters of GB18030.
struct Characters {
    by_bytes: HashMap<u32, char>,
    by_char: HashMap<char, u32>,
}

impl MultiByte {
    fn encoding(self) -> &'static Encoding {
        &ENCODINGS[self as usize]
    }

    /// The encoding with a name in upper case.
    pub(super) fn by_name(name: &str) -> Option<MultiByte> {
        let found = |e: &&Encoding| e.name.eq_ignore_ascii_case(name) || e.aliases.contains(&name);
        ENCODINGS.iter().find(found).map(|e| e.charset)
    }

    pub(super) fn by_ccsid(ccsid: u32) -> Option<MultiByte> {
        ENCODINGS.iter().find(|e| e.ccsid == ccsid && ccsid != 0).map(|e| e.charset)
    }

    pub fn name(self) -> &'static str {
        self.encoding().name
    }

    fn characters(self) -> &'static Characters {
        static CHARACTERS: [OnceLock<Characters>; ENCODINGS.len()] = [const { OnceLock::new() }; ENCODINGS.len()];
        CHARACTERS[self as usize].get_or_init(|| self.encoding().characters())
    }

    /// Decodes a character from the bytes that `byte` returns, up to the end of the data.
    pub(super) fn decode(self, byte: impl Fn(u64) -> Option<u32>, available: u32) -> Decoded {
        let characters = &self.characters().by_bytes;
        let Some(b0) = byte(0) else { return Decoded::Truncated(available) };
        if b0 < 0x80 {
            return Decoded::Char(b0 as u8 as char, 8);
        }
        if let Some(c) = characters.get(&b0) {
            return Decoded::Char(*c, 8);
        }
        if !(0x81..=0xFE).contains(&b0) {
            return Decoded::Malformed(8);
        }
        let Some(b1) = byte(1) else { return Decoded::Truncated(available) };
        if self == MultiByte::Gb18030 && (0x30..=0x39).contains(&b1) {
            let (Some(b2), Some(b3)) = (byte(2), byte(3)) else { return Decoded::Truncated(available) };
            if !(0x81..=0xFE).contains(&b2) || !(0x30..=0x39).contains(&b3) {
                return Decoded::Malformed(8);
            }
            let bytes = [b0, b1, b2, b3].map(|b| b as u8);
            return self.encoding().decode(&bytes).map_or(Decoded::Malformed(32), |c| Decoded::Char(c, 32));
        }
        if self == MultiByte::EucJp && b0 == 0x8F && b1 >= 0xA1 {
            let Some(b2) = byte(2) else { return Decoded::Truncated(available) };
            return match characters.get(&(b0 << 16 | b1 << 8 | b2)) {
                Some(c) => Decoded::Char(*c, 24),
                None => Decoded::Malformed(if b2 < 0x80 { 16 } else { 24 }),
            };
        }
        match characters.get(&(b0 << 8 | b1)) {
            Some(c) => Decoded::Char(*c, 16),
            // A byte below 80 can be a character of its own, such as a delimiter.
            None => Decoded::Malformed(if b1 < 0x80 { 8 } else { 16 }),
        }
    }

    /// The bytes of a character, or `None` if the encoding does not have it.
    pub(super) fn encode(self, c: char) -> Option<Vec<u8>> {
        if c.is_ascii() {
            return Some(vec![c as u8]);
        }
        match self.characters().by_char.get(&c) {
            Some(n) => Some(n.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect()),
            None if self == MultiByte::Gb18030 => self.encoding().encode(c),
            None => None,
        }
    }
}

impl Encoding {
    /// The character that `base` has for exactly these bytes.
    fn decode(&self, bytes: &[u8]) -> Option<char> {
        let mut text = String::with_capacity(16);
        let mut decoder = self.base.new_decoder_without_bom_handling();
        let (result, read) = decoder.decode_to_string_without_replacement(bytes, &mut text, true);
        let mut chars = text.chars();
        match (result, chars.next(), chars.next()) {
            (DecoderResult::InputEmpty, Some(c), None) if read == bytes.len() => Some(c),
            _ => None,
        }
    }

    /// The bytes that `base` writes for a character.
    fn encode(&self, c: char) -> Option<Vec<u8>> {
        let mut bytes = Vec::with_capacity(16);
        let text = c.encode_utf8(&mut [0; 4]).to_string();
        let (result, _) = self.base.new_encoder().encode_from_utf8_to_vec_without_replacement(&text, &mut bytes, true);
        matches!(result, EncoderResult::InputEmpty).then_some(bytes)
    }

    fn characters(&self) -> Characters {
        let mut all = Characters { by_bytes: HashMap::new(), by_char: HashMap::new() };
        let mut add = |bytes: &[u8]| {
            let Some(c) = (self.has)(bytes).then(|| self.decode(bytes)).flatten() else { return };
            let change = self.changes.iter().find(|(from, _)| *from == c && bytes.len() == 2);
            let changed = change.map_or(c, |(_, to)| *to);
            let number = bytes.iter().fold(0, |n, b| n << 8 | *b as u32);
            all.by_bytes.insert(number, changed);
            if self.charset == MultiByte::Big5Hkscs && OLD_HKSCS.contains(&number) {
                return;
            }
            // Some characters have two codes. The one that encoding_rs writes comes first.
            if !all.by_char.contains_key(&changed) || self.encode(c).as_deref() == Some(bytes) {
                all.by_char.insert(changed, number);
            }
        };
        for lead in 0x80..=0xFF {
            add(&[lead]);
            for trail in 0x40..=0xFE {
                add(&[lead, trail]);
                if self.charset == MultiByte::EucJp && lead >= 0xA1 && trail >= 0xA1 {
                    add(&[0x8F, lead, trail]);
                }
            }
        }
        all
    }
}
