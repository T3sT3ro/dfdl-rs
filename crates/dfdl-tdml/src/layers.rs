//! The layers that the tests of Daffodil define in Java and Scala, as fixtures for running
//! these tests: layers that compute checksums, the payload armoring of AIS messages, simple
//! layers that test how layers read and set variables, and a layer that fails on request.

use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError, Layers};
use dfdl_core::{PrimType, QName, Value};
use dfdl_io::{BitOrder, BitReader, Charset};
use std::sync::Arc;

/// The test layers.
pub fn layers() -> Layers {
    let all: Vec<Arc<dyn Layer>> = vec![
        Arc::new(Ipv4Checksum),
        Arc::new(CheckDigit),
        Arc::new(AisPayloadArmor),
        Arc::new(BombOut),
        Arc::new(AllTypes),
    ];
    let mut l = Layers::new();
    for layer in all.into_iter().chain(Simple::ALL.iter().map(|s| Arc::new(*s) as Arc<dyn Layer>)) {
        l.add(layer);
    }
    l
}

fn string(v: &Value) -> String {
    v.as_str().map(str::to_string).unwrap_or_else(|| v.to_canonical_string())
}

fn int(v: &Value, name: &str) -> Result<i64, LayerError> {
    v.as_i64().ok_or_else(|| LayerError::Schema(format!("The variable {name} must be an integer")))
}

fn charset(name: &str) -> Result<Charset, LayerError> {
    Charset::from_name(name).ok_or_else(|| LayerError::Processing(format!("Unknown encoding '{name}'")))
}

/// Decodes text; invalid data becomes U+FFFD.
fn decode(cs: Charset, data: &[u8]) -> String {
    let r = BitReader::new(data);
    let (mut pos, mut s) = (0, String::new());
    loop {
        match cs.decode(&r, pos, BitOrder::MostSignificantBitFirst) {
            dfdl_io::Decoded::Char(c, bits) => {
                s.push(c);
                pos += u64::from(bits);
            }
            dfdl_io::Decoded::Malformed(bits) => {
                s.push('\u{FFFD}');
                pos += u64::from(bits.max(8));
            }
            dfdl_io::Decoded::Truncated(_) | dfdl_io::Decoded::End => return s,
        }
    }
}

fn not_enough(needed: usize, found: usize) -> LayerError {
    LayerError::Processing(format!(
        "Insufficient data for the layer: it needs {needed} bytes, but only {found} are available"
    ))
}

/// Checks the length of the data of a checksum layer.
fn checked(data: &[u8], len: usize, unparsing: bool) -> Result<&[u8], LayerError> {
    if data.len() < len && !unparsing {
        return Err(not_enough(len, data.len()));
    }
    if data.len() > len && unparsing {
        return Err(LayerError::Processing(format!("Written data amount exceeded fixed layer length of {len}.")));
    }
    Ok(&data[..len.min(data.len())])
}

/// The checksum of an IPv4 header (RFC 791): its 20 bytes as 16-bit words, without the
/// checksum field. Parsing sets the variable `IPv4Checksum` to it, and unparsing also writes
/// it into the checksum field.
pub struct Ipv4Checksum;

const IPV4_LEN: usize = 20;
/// The index of the checksum field in 16-bit words.
const IPV4_CHECKSUM_WORD: usize = 5;

impl Ipv4Checksum {
    fn checksum(header: &[u8]) -> u16 {
        let mut sum: u32 = header
            .chunks(2)
            .enumerate()
            .filter(|(i, _)| *i != IPV4_CHECKSUM_WORD)
            .map(|(_, w)| u32::from(u16::from_be_bytes([w[0], *w.get(1).unwrap_or(&0)])))
            .sum();
        while sum > 0xffff {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }
}

impl Layer for Ipv4Checksum {
    fn name(&self) -> QName {
        QName::new("urn:org.apache.daffodil.layers.IPv4Checksum", "IPv4Checksum")
    }

    fn results(&self) -> &[(&str, PrimType)] {
        &[("IPv4Checksum", PrimType::UnsignedShort)]
    }

    fn decode(&self, _: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let header = checked(data, IPV4_LEN, false)?;
        let sum = Self::checksum(header);
        Ok(Decoded { data: header.to_vec(), consumed: IPV4_LEN, results: vec![Value::int(sum)] })
    }

    fn encode(&self, _: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let mut header = checked(data, IPV4_LEN, true)?.to_vec();
        if header.len() < IPV4_LEN {
            return Err(LayerError::Processing(format!(
                "The IPv4 header has {} bytes, but it must have {IPV4_LEN}",
                header.len()
            )));
        }
        let sum = Self::checksum(&header);
        let at = IPV4_CHECKSUM_WORD * 2;
        header[at..at + 2].copy_from_slice(&sum.to_be_bytes());
        Ok(Encoded { data: header, results: vec![Value::int(sum)] })
    }
}

/// A check digit: the last digit of the sum of the digits in the data. The variable `length`
/// gives the length of the data in bytes, and `digitEncoding` its encoding. The layer sets
/// the variable `checkDigit`.
pub struct CheckDigit;

impl CheckDigit {
    fn check_digit(params: &[Value], data: &[u8]) -> Result<Value, LayerError> {
        let cs = charset(&string(&params[2]))?;
        let digits: Vec<u32> = decode(cs, data).chars().filter_map(|c| c.to_digit(10)).collect();
        if digits.is_empty() {
            return Err(LayerError::Processing("No digits in data to compute a check digit from.".into()));
        }
        Ok(Value::int(digits.iter().sum::<u32>() % 10))
    }

    fn length(params: &[Value]) -> Result<usize, LayerError> {
        let n = int(&params[0], "length")?;
        usize::try_from(n).map_err(|_| LayerError::Processing(format!("The layer length is negative: {n}.")))
    }
}

impl Layer for CheckDigit {
    fn name(&self) -> QName {
        QName::new("urn:org.apache.daffodil.layers.checkDigit", "checkDigit")
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        &[("length", PrimType::Short), ("params", PrimType::String), ("digitEncoding", PrimType::String)]
    }

    fn results(&self) -> &[(&str, PrimType)] {
        &[("checkDigit", PrimType::UnsignedShort)]
    }

    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let len = Self::length(params)?;
        let data = checked(data, len, false)?;
        let digit = Self::check_digit(params, data)?;
        Ok(Decoded { data: data.to_vec(), consumed: len, results: vec![digit] })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let data = checked(data, Self::length(params)?, true)?;
        let digit = Self::check_digit(params, data)?;
        Ok(Encoded { data: data.to_vec(), results: vec![digit] })
    }
}

/// The payload armoring of AIS messages (AIVDM): each character holds 6 bits of the data.
pub struct AisPayloadArmor;

/// The characters for the values 0 to 63.
const AIS_CHARS: &[u8; 64] = b"0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVW`abcdefghijklmnopqrstuvw";

impl Layer for AisPayloadArmor {
    fn name(&self) -> QName {
        QName::new("urn:org.apache.daffodil.layers.ais", "aisPayloadArmor")
    }

    fn decode(&self, _: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let mut out = Vec::with_capacity(data.len() * 6 / 8);
        let (mut acc, mut bits) = (0u32, 0);
        for &c in data {
            // Daffodil writes an apostrophe for 40, where AIS has a grave accent.
            let c = if c == b'\'' { b'`' } else { c };
            let v = AIS_CHARS.iter().position(|a| *a == c).ok_or_else(|| {
                LayerError::Processing(format!("The character '{}' is not in the AIS payload armoring", c as char))
            })?;
            acc = (acc << 6 | v as u32) & 0xfff;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        Ok(Decoded { data: out, consumed: data.len(), results: vec![] })
    }

    fn encode(&self, _: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let mut out = Vec::with_capacity(data.len() * 8 / 6);
        let (mut acc, mut bits) = (0u32, 0);
        for &b in data {
            acc = (acc << 8 | u32::from(b)) & 0xffff;
            bits += 8;
            while bits >= 6 {
                bits -= 6;
                out.push(AIS_CHARS[((acc >> bits) & 63) as usize]);
            }
        }
        Ok(Encoded { data: out, results: vec![] })
    }
}

/// A simple test layer: it does not change the data, and computes its results from its
/// parameters. Some of them do not fit the schema, to test the checks of the layer variables.
#[derive(Clone, Copy)]
struct Simple {
    name: &'static str,
    ns: &'static str,
    params: &'static [(&'static str, PrimType)],
    results: &'static [(&'static str, PrimType)],
}

const INT: (&str, PrimType) = ("intVar", PrimType::Int);
const STRING: (&str, PrimType) = ("stringVar", PrimType::String);

impl Simple {
    const fn new(
        name: &'static str,
        params: &'static [(&'static str, PrimType)],
        results: &'static [(&'static str, PrimType)],
    ) -> Simple {
        Simple { name, ns: "urn:STL", params, results }
    }

    const ALL: &[Simple] = &[
        Simple::new("stlOk1", &[INT, STRING], &[]),
        Simple::new("stlOk2", &[], &[INT, STRING]),
        Simple::new("stlOk3", &[INT], &[STRING]),
        Simple::new("stlOk4", &[STRING], &[INT]),
        Simple::new("stlBadTypeInLayerCode1", &[("intVar", PrimType::String)], &[STRING]),
        Simple::new("stlBadTypeInLayerCode2", &[INT], &[("stringVar", PrimType::Int)]),
        Simple::new("stlBadMissingSetter", &[], &[STRING]),
        Simple::new("stlBadMissingSetterArg", &[], &[STRING]),
        Simple::new("stlBadMissingGetter", &[INT], &[]),
        Simple { ns: "urn:STL1", ..Simple::new("stlBadMissingSetterVar", &[INT], &[STRING]) },
        Simple { ns: "urn:STL2", ..Simple::new("stlBadMissingGetterVar", &[INT], &[STRING]) },
    ];

    /// The results: twice the integer, and the string twice.
    fn results(&self, params: &[Value]) -> Vec<Value> {
        let param = |n: &str| self.params.iter().position(|(p, _)| *p == n).map(|i| &params[i]);
        let i = param("intVar").and_then(Value::as_i64).unwrap_or(42);
        let s = param("stringVar").map(string).unwrap_or_else(|| "forty two".into());
        self.results
            .iter()
            .map(|(r, _)| if *r == "intVar" { Value::int(2 * i) } else { Value::String(format!("{s} {s}")) })
            .collect()
    }
}

impl Layer for Simple {
    fn name(&self) -> QName {
        QName::new(self.ns, self.name)
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        self.params
    }

    fn results(&self) -> &[(&str, PrimType)] {
        self.results
    }

    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        Ok(Decoded { data: data.to_vec(), consumed: data.len(), results: self.results(params) })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        Ok(Encoded { data: data.to_vec(), results: self.results(params) })
    }
}

/// A test layer that fails where the variable `bombWhere` says, in the way that `bombHow`
/// says. The places are the steps of a layer in the Java API of Daffodil.
struct BombOut;

impl BombOut {
    fn bomb(params: &[Value], at: &str) -> Result<(), LayerError> {
        if string(&params[1]) != at {
            return Ok(());
        }
        let m = format!("Bombed out at {at}.");
        match string(&params[2]).as_str() {
            "noBomb" => Ok(()),
            "procErr" | "procErrWithCause" | "throwEX" => Err(LayerError::Processing(m)),
            "RSDE" | "throwRE" | "abort" => Err(LayerError::Schema(m)),
            other => Err(LayerError::Schema(format!("Unknown value of bombHow: '{other}'"))),
        }
    }

    fn steps(params: &[Value], steps: &[&str], data: &[u8]) -> Result<Vec<Value>, LayerError> {
        for s in steps {
            // Reading and writing happen only for data.
            if !(data.is_empty() && matches!(*s, "read" | "write")) {
                Self::bomb(params, s)?;
            }
        }
        Ok(vec![Value::String("forty two forty two".into())])
    }
}

impl Layer for BombOut {
    fn name(&self) -> QName {
        QName::new("urn:STL", "stlBombOutLayer")
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        &[INT, ("bombWhere", PrimType::String), ("bombHow", PrimType::String)]
    }

    fn results(&self) -> &[(&str, PrimType)] {
        &[STRING]
    }

    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let results = Self::steps(params, &["setter", "wrapInput", "read", "closeInput", "getter"], data)?;
        Ok(Decoded { data: data.to_vec(), consumed: data.len(), results })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let results = Self::steps(params, &["setter", "wrapOutput", "write", "closeOutput", "getter"], data)?;
        Ok(Encoded { data: data.to_vec(), results })
    }
}

/// A test layer with a parameter and a result of each type. The results are the parameters
/// doubled; dates and times are a day or an hour later, and the boolean is negated.
struct AllTypes;

/// The variables of each type, with names that end with `$suffix`.
macro_rules! all_types {
    ($suffix:literal) => {
        [
            (concat!("b", $suffix), PrimType::Byte),
            (concat!("ub", $suffix), PrimType::UnsignedByte),
            (concat!("s", $suffix), PrimType::Short),
            (concat!("us", $suffix), PrimType::UnsignedShort),
            (concat!("i", $suffix), PrimType::Int),
            (concat!("ui", $suffix), PrimType::UnsignedInt),
            (concat!("l", $suffix), PrimType::Long),
            (concat!("ul", $suffix), PrimType::UnsignedLong),
            (concat!("integer", $suffix), PrimType::Integer),
            (concat!("nni", $suffix), PrimType::NonNegativeInteger),
            (concat!("dec", $suffix), PrimType::Decimal),
            (concat!("f", $suffix), PrimType::Float),
            (concat!("d", $suffix), PrimType::Double),
            (concat!("string", $suffix), PrimType::String),
            (concat!("hex", $suffix), PrimType::HexBinary),
            (concat!("date", $suffix), PrimType::Date),
            (concat!("time", $suffix), PrimType::Time),
            (concat!("dt", $suffix), PrimType::DateTime),
            (concat!("bool", $suffix), PrimType::Boolean),
        ]
    };
}

const ALL_TYPES_1: [(&str, PrimType); 19] = all_types!("1");
const ALL_TYPES_2: [(&str, PrimType); 19] = all_types!("2");

impl AllTypes {
    fn results(params: &[Value]) -> Vec<Value> {
        params
            .iter()
            .map(|v| match v {
                Value::Integer(i) => Value::Integer(i * 2),
                Value::Decimal(d) => Value::Decimal(d * dfdl_core::bigdecimal::BigDecimal::from(2)),
                Value::Float(f) => Value::Float(f * 2.0),
                Value::Double(d) => Value::Double(d * 2.0),
                Value::String(s) => Value::String(format!("{s} {s}")),
                Value::HexBinary(h) => Value::HexBinary([h.as_slice(), h.as_slice()].concat()),
                Value::Date(c) => Value::Date(c.plus_seconds(86_400, 0)),
                Value::Time(c) => Value::Time(c.plus_seconds(3_600, 0)),
                Value::DateTime(c) => Value::DateTime(c.plus_seconds(86_400, 0)),
                Value::Boolean(b) => Value::Boolean(!b),
                other => other.clone(),
            })
            .collect()
    }
}

impl Layer for AllTypes {
    fn name(&self) -> QName {
        QName::new("urn:org.apache.daffodil.layers.xsd.AllTypesLayer", "allTypesLayer")
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        &ALL_TYPES_1
    }

    fn results(&self) -> &[(&str, PrimType)] {
        &ALL_TYPES_2
    }

    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        Ok(Decoded { data: data.to_vec(), consumed: data.len(), results: Self::results(params) })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        Ok(Encoded { data: data.to_vec(), results: Self::results(params) })
    }
}
