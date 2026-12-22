// Generated from Python's iso8859_13 codec and the tables of Apache Daffodil
// (daffodil-core/.../io/processors/charset), Apache License 2.0.

use super::CharTable;
use crate::BitOrder;

/// The encodings that are defined by a table, by name.
pub(super) static TABLES: [&CharTable; 14] = [
    &ISO_8859_13,
    &ISO_8859_1_PACKED_LSBF,
    &ISO_8859_1_PACKED_MSBF,
    &ASCII_6BIT_MSBF,
    &PACKED_5BIT_LSBF,
    &DFI_264_DUI_001,
    &DFI_311_DUI_002,
    &ICAO_AIRCRAFT_ID,
    &DFI_336_DUI_001,
    &DFI_746_DUI_002_4BIT,
    &DFI_746_DUI_002_3BIT,
    &DFI_747_DUI_001,
    &DFI_769_DUI_002,
    &DFI_1661_DUI_001,
];

/// ISO-8859-13: Latin-7 (Baltic Rim).
static ISO_8859_13: CharTable = CharTable {
    name: "ISO-8859-13",
    bits: 8,
    bit_order: None,
    packed: false,
    chars: &[
        '\u{0}', '\u{1}', '\u{2}', '\u{3}', '\u{4}', '\u{5}', '\u{6}', '\u{7}', '\u{8}', '\u{9}', '\u{A}', '\u{B}',
        '\u{C}', '\u{D}', '\u{E}', '\u{F}', '\u{10}', '\u{11}', '\u{12}', '\u{13}', '\u{14}', '\u{15}', '\u{16}',
        '\u{17}', '\u{18}', '\u{19}', '\u{1A}', '\u{1B}', '\u{1C}', '\u{1D}', '\u{1E}', '\u{1F}', ' ', '!', '"', '#',
        '$', '%', '&', '\'', '(', ')', '*', '+', ',', '-', '.', '/', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
        ':', ';', '<', '=', '>', '?', '@', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O',
        'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '[', '\\', ']', '^', '_', '`', 'a', 'b', 'c', 'd', 'e',
        'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', '{',
        '|', '}', '~', '\u{7F}', '\u{80}', '\u{81}', '\u{82}', '\u{83}', '\u{84}', '\u{85}', '\u{86}', '\u{87}',
        '\u{88}', '\u{89}', '\u{8A}', '\u{8B}', '\u{8C}', '\u{8D}', '\u{8E}', '\u{8F}', '\u{90}', '\u{91}', '\u{92}',
        '\u{93}', '\u{94}', '\u{95}', '\u{96}', '\u{97}', '\u{98}', '\u{99}', '\u{9A}', '\u{9B}', '\u{9C}', '\u{9D}',
        '\u{9E}', '\u{9F}', '\u{A0}', '\u{201D}', '\u{A2}', '\u{A3}', '\u{A4}', '\u{201E}', '\u{A6}', '\u{A7}',
        '\u{D8}', '\u{A9}', '\u{156}', '\u{AB}', '\u{AC}', '\u{AD}', '\u{AE}', '\u{C6}', '\u{B0}', '\u{B1}', '\u{B2}',
        '\u{B3}', '\u{201C}', '\u{B5}', '\u{B6}', '\u{B7}', '\u{F8}', '\u{B9}', '\u{157}', '\u{BB}', '\u{BC}',
        '\u{BD}', '\u{BE}', '\u{E6}', '\u{104}', '\u{12E}', '\u{100}', '\u{106}', '\u{C4}', '\u{C5}', '\u{118}',
        '\u{112}', '\u{10C}', '\u{C9}', '\u{179}', '\u{116}', '\u{122}', '\u{136}', '\u{12A}', '\u{13B}', '\u{160}',
        '\u{143}', '\u{145}', '\u{D3}', '\u{14C}', '\u{D5}', '\u{D6}', '\u{D7}', '\u{172}', '\u{141}', '\u{15A}',
        '\u{16A}', '\u{DC}', '\u{17B}', '\u{17D}', '\u{DF}', '\u{105}', '\u{12F}', '\u{101}', '\u{107}', '\u{E4}',
        '\u{E5}', '\u{119}', '\u{113}', '\u{10D}', '\u{E9}', '\u{17A}', '\u{117}', '\u{123}', '\u{137}', '\u{12B}',
        '\u{13C}', '\u{161}', '\u{144}', '\u{146}', '\u{F3}', '\u{14D}', '\u{F5}', '\u{F6}', '\u{F7}', '\u{173}',
        '\u{142}', '\u{15B}', '\u{16B}', '\u{FC}', '\u{17C}', '\u{17E}', '\u{2019}',
    ],
    aliases: &[],
    replacement: Some('?'),
};

/// X-DFDL-ISO-88591-8-BIT-PACKED-LSB-FIRST: ISO-8859-1 characters that need not start at a byte boundary.
static ISO_8859_1_PACKED_LSBF: CharTable = CharTable {
    name: "X-DFDL-ISO-88591-8-BIT-PACKED-LSB-FIRST",
    bits: 8,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &[
        '\u{0}', '\u{1}', '\u{2}', '\u{3}', '\u{4}', '\u{5}', '\u{6}', '\u{7}', '\u{8}', '\u{9}', '\u{A}', '\u{B}',
        '\u{C}', '\u{D}', '\u{E}', '\u{F}', '\u{10}', '\u{11}', '\u{12}', '\u{13}', '\u{14}', '\u{15}', '\u{16}',
        '\u{17}', '\u{18}', '\u{19}', '\u{1A}', '\u{1B}', '\u{1C}', '\u{1D}', '\u{1E}', '\u{1F}', ' ', '!', '"', '#',
        '$', '%', '&', '\'', '(', ')', '*', '+', ',', '-', '.', '/', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
        ':', ';', '<', '=', '>', '?', '@', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O',
        'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '[', '\\', ']', '^', '_', '`', 'a', 'b', 'c', 'd', 'e',
        'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', '{',
        '|', '}', '~', '\u{7F}', '\u{80}', '\u{81}', '\u{82}', '\u{83}', '\u{84}', '\u{85}', '\u{86}', '\u{87}',
        '\u{88}', '\u{89}', '\u{8A}', '\u{8B}', '\u{8C}', '\u{8D}', '\u{8E}', '\u{8F}', '\u{90}', '\u{91}', '\u{92}',
        '\u{93}', '\u{94}', '\u{95}', '\u{96}', '\u{97}', '\u{98}', '\u{99}', '\u{9A}', '\u{9B}', '\u{9C}', '\u{9D}',
        '\u{9E}', '\u{9F}', '\u{A0}', '\u{A1}', '\u{A2}', '\u{A3}', '\u{A4}', '\u{A5}', '\u{A6}', '\u{A7}', '\u{A8}',
        '\u{A9}', '\u{AA}', '\u{AB}', '\u{AC}', '\u{AD}', '\u{AE}', '\u{AF}', '\u{B0}', '\u{B1}', '\u{B2}', '\u{B3}',
        '\u{B4}', '\u{B5}', '\u{B6}', '\u{B7}', '\u{B8}', '\u{B9}', '\u{BA}', '\u{BB}', '\u{BC}', '\u{BD}', '\u{BE}',
        '\u{BF}', '\u{C0}', '\u{C1}', '\u{C2}', '\u{C3}', '\u{C4}', '\u{C5}', '\u{C6}', '\u{C7}', '\u{C8}', '\u{C9}',
        '\u{CA}', '\u{CB}', '\u{CC}', '\u{CD}', '\u{CE}', '\u{CF}', '\u{D0}', '\u{D1}', '\u{D2}', '\u{D3}', '\u{D4}',
        '\u{D5}', '\u{D6}', '\u{D7}', '\u{D8}', '\u{D9}', '\u{DA}', '\u{DB}', '\u{DC}', '\u{DD}', '\u{DE}', '\u{DF}',
        '\u{E0}', '\u{E1}', '\u{E2}', '\u{E3}', '\u{E4}', '\u{E5}', '\u{E6}', '\u{E7}', '\u{E8}', '\u{E9}', '\u{EA}',
        '\u{EB}', '\u{EC}', '\u{ED}', '\u{EE}', '\u{EF}', '\u{F0}', '\u{F1}', '\u{F2}', '\u{F3}', '\u{F4}', '\u{F5}',
        '\u{F6}', '\u{F7}', '\u{F8}', '\u{F9}', '\u{FA}', '\u{FB}', '\u{FC}', '\u{FD}', '\u{FE}', '\u{FF}',
    ],
    aliases: &[],
    replacement: Some('?'),
};

/// X-DFDL-ISO-88591-8-BIT-PACKED-MSB-FIRST: ISO-8859-1 characters that need not start at a byte boundary.
static ISO_8859_1_PACKED_MSBF: CharTable = CharTable {
    name: "X-DFDL-ISO-88591-8-BIT-PACKED-MSB-FIRST",
    bits: 8,
    bit_order: Some(BitOrder::MostSignificantBitFirst),
    packed: true,
    chars: &[
        '\u{0}', '\u{1}', '\u{2}', '\u{3}', '\u{4}', '\u{5}', '\u{6}', '\u{7}', '\u{8}', '\u{9}', '\u{A}', '\u{B}',
        '\u{C}', '\u{D}', '\u{E}', '\u{F}', '\u{10}', '\u{11}', '\u{12}', '\u{13}', '\u{14}', '\u{15}', '\u{16}',
        '\u{17}', '\u{18}', '\u{19}', '\u{1A}', '\u{1B}', '\u{1C}', '\u{1D}', '\u{1E}', '\u{1F}', ' ', '!', '"', '#',
        '$', '%', '&', '\'', '(', ')', '*', '+', ',', '-', '.', '/', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
        ':', ';', '<', '=', '>', '?', '@', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O',
        'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '[', '\\', ']', '^', '_', '`', 'a', 'b', 'c', 'd', 'e',
        'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', '{',
        '|', '}', '~', '\u{7F}', '\u{80}', '\u{81}', '\u{82}', '\u{83}', '\u{84}', '\u{85}', '\u{86}', '\u{87}',
        '\u{88}', '\u{89}', '\u{8A}', '\u{8B}', '\u{8C}', '\u{8D}', '\u{8E}', '\u{8F}', '\u{90}', '\u{91}', '\u{92}',
        '\u{93}', '\u{94}', '\u{95}', '\u{96}', '\u{97}', '\u{98}', '\u{99}', '\u{9A}', '\u{9B}', '\u{9C}', '\u{9D}',
        '\u{9E}', '\u{9F}', '\u{A0}', '\u{A1}', '\u{A2}', '\u{A3}', '\u{A4}', '\u{A5}', '\u{A6}', '\u{A7}', '\u{A8}',
        '\u{A9}', '\u{AA}', '\u{AB}', '\u{AC}', '\u{AD}', '\u{AE}', '\u{AF}', '\u{B0}', '\u{B1}', '\u{B2}', '\u{B3}',
        '\u{B4}', '\u{B5}', '\u{B6}', '\u{B7}', '\u{B8}', '\u{B9}', '\u{BA}', '\u{BB}', '\u{BC}', '\u{BD}', '\u{BE}',
        '\u{BF}', '\u{C0}', '\u{C1}', '\u{C2}', '\u{C3}', '\u{C4}', '\u{C5}', '\u{C6}', '\u{C7}', '\u{C8}', '\u{C9}',
        '\u{CA}', '\u{CB}', '\u{CC}', '\u{CD}', '\u{CE}', '\u{CF}', '\u{D0}', '\u{D1}', '\u{D2}', '\u{D3}', '\u{D4}',
        '\u{D5}', '\u{D6}', '\u{D7}', '\u{D8}', '\u{D9}', '\u{DA}', '\u{DB}', '\u{DC}', '\u{DD}', '\u{DE}', '\u{DF}',
        '\u{E0}', '\u{E1}', '\u{E2}', '\u{E3}', '\u{E4}', '\u{E5}', '\u{E6}', '\u{E7}', '\u{E8}', '\u{E9}', '\u{EA}',
        '\u{EB}', '\u{EC}', '\u{ED}', '\u{EE}', '\u{EF}', '\u{F0}', '\u{F1}', '\u{F2}', '\u{F3}', '\u{F4}', '\u{F5}',
        '\u{F6}', '\u{F7}', '\u{F8}', '\u{F9}', '\u{FA}', '\u{FB}', '\u{FC}', '\u{FD}', '\u{FE}', '\u{FF}',
    ],
    aliases: &[],
    replacement: Some('?'),
};

/// X-DFDL-US-ASCII-6-BIT-PACKED-MSB-FIRST
static ASCII_6BIT_MSBF: CharTable = CharTable {
    name: "X-DFDL-US-ASCII-6-BIT-PACKED-MSB-FIRST",
    bits: 6,
    bit_order: Some(BitOrder::MostSignificantBitFirst),
    packed: true,
    chars: &[
        '@', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T', 'U',
        'V', 'W', 'X', 'Y', 'Z', '[', '\\', ']', '^', '_', ' ', '!', '"', '#', '$', '%', '&', '\'', '(', ')', '*', '+',
        ',', '-', '.', '/', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', ':', ';', '<', '=', '>', '?',
    ],
    aliases: &[],
    replacement: Some('_'),
};

/// X-DFDL-5-BIT-PACKED-LSBF: Digits and letters without I and O, which are written as 1 and 0.
static PACKED_5BIT_LSBF: CharTable = CharTable {
    name: "X-DFDL-5-BIT-PACKED-LSBF",
    bits: 5,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &[
        '0', '1', '2', '3', '4', '5', '6', '7', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'J', 'K', 'L', 'M', 'N', 'P',
        'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z',
    ],
    aliases: &[('I', '1'), ('O', '0')],
    replacement: Some('X'),
};

/// X-DFDL-6-BIT-DFI-264-DUI-001: MIL-STD-6016 data item.
static DFI_264_DUI_001: CharTable = CharTable {
    name: "X-DFDL-6-BIT-DFI-264-DUI-001",
    bits: 6,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &[
        ' ', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L',
        'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '0',
    ],
    aliases: &[],
    replacement: None,
};

/// X-DFDL-6-BIT-DFI-311-DUI-002: MIL-STD-6016 data item.
static DFI_311_DUI_002: CharTable = CharTable {
    name: "X-DFDL-6-BIT-DFI-311-DUI-002",
    bits: 6,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &[
        '\u{A0}', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T',
        'U', 'V', 'W', 'X', 'Y', 'Z', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', ' ', '\u{FFFD}',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}',
    ],
    aliases: &[],
    replacement: None,
};

/// X-DFDL-6-BIT-ICAO-Aircraft-ID
static ICAO_AIRCRAFT_ID: CharTable = CharTable {
    name: "X-DFDL-6-BIT-ICAO-Aircraft-ID",
    bits: 6,
    bit_order: Some(BitOrder::MostSignificantBitFirst),
    packed: true,
    chars: &[
        '\u{A0}', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T',
        'U', 'V', 'W', 'X', 'Y', 'Z', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', ' ', '\u{FFFD}',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9',
        '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}',
    ],
    aliases: &[],
    replacement: None,
};

/// X-DFDL-3-BIT-DFI-336-DUI-001: MIL-STD-6016 data item.
static DFI_336_DUI_001: CharTable = CharTable {
    name: "X-DFDL-3-BIT-DFI-336-DUI-001",
    bits: 3,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &['1', '2', '3', '4', '5', '6', '7', '8'],
    aliases: &[],
    replacement: None,
};

/// X-DFDL-4-BIT-DFI-746-DUI-002: MIL-STD-6016 data item.
static DFI_746_DUI_002_4BIT: CharTable = CharTable {
    name: "X-DFDL-4-BIT-DFI-746-DUI-002",
    bits: 4,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'P', 'Q'],
    aliases: &[],
    replacement: None,
};

/// X-DFDL-3-BIT-DFI-746-DUI-002: MIL-STD-6016 data item.
static DFI_746_DUI_002_3BIT: CharTable = CharTable {
    name: "X-DFDL-3-BIT-DFI-746-DUI-002",
    bits: 3,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &['A', 'B', 'C', 'D', 'E', 'F', 'G', 'H'],
    aliases: &[],
    replacement: None,
};

/// X-DFDL-3-BIT-DFI-747-DUI-001: MIL-STD-6016 data item.
static DFI_747_DUI_001: CharTable = CharTable {
    name: "X-DFDL-3-BIT-DFI-747-DUI-001",
    bits: 3,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &['A', 'E', 'G', 'H', 'J', 'K', 'L', 'M'],
    aliases: &[],
    replacement: None,
};

/// X-DFDL-5-BIT-DFI-769-DUI-002: MIL-STD-6016 data item.
static DFI_769_DUI_002: CharTable = CharTable {
    name: "X-DFDL-5-BIT-DFI-769-DUI-002",
    bits: 5,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &[
        '0', '1', '2', '3', '4', '5', '6', '7', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'J', 'K', 'L', 'M', 'N', 'P',
        'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z',
    ],
    aliases: &[],
    replacement: None,
};

/// X-DFDL-5-BIT-DFI-1661-DUI-001: MIL-STD-6016 data item.
static DFI_1661_DUI_001: CharTable = CharTable {
    name: "X-DFDL-5-BIT-DFI-1661-DUI-001",
    bits: 5,
    bit_order: Some(BitOrder::LeastSignificantBitFirst),
    packed: true,
    chars: &[
        '\u{A0}', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T',
        'U', 'V', 'W', 'X', 'Y', 'Z', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}', '\u{FFFD}',
    ],
    aliases: &[],
    replacement: None,
};
