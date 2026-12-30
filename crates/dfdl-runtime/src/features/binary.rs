//! Binary numbers, booleans, hexBinary and calendars (spec 13.7 to 13.10, 13.13).

use crate::expr_ctx::{self, NodeRef};
use crate::state::{PErr, PResult, PState};
use bigdecimal::BigDecimal;
use dfdl_core::props::{BinaryCalendarRep, BinaryFloatRep, BinaryNumberRep, ByteOrder, CheckPolicy};
use dfdl_core::value::check_integer_range;
use dfdl_core::{Calendar, DiagKind, Diagnostic, PrimType, Value};
use dfdl_io::BitOrder;
use dfdl_ir::{BinaryRep, FillByte, SimpleType};
use num_bigint::{BigInt, Sign};

fn io_byte_order(b: ByteOrder) -> dfdl_io::ByteOrder {
    match b {
        ByteOrder::BigEndian => dfdl_io::ByteOrder::BigEndian,
        ByteOrder::LittleEndian => dfdl_io::ByteOrder::LittleEndian,
    }
}

/// Reads `bits` bits as an unsigned number of any size.
fn read_big_unsigned(st: &PState<'_>, pos: u64, bits: u64, bo: ByteOrder, bit_order: BitOrder) -> Option<BigInt> {
    if bits <= 64 {
        return st.input.read_unsigned(pos, bits as u32, io_byte_order(bo), bit_order).map(BigInt::from);
    }
    let le = st.input.read_unsigned_le_bytes(pos, bits, io_byte_order(bo), bit_order)?;
    Some(BigInt::from_bytes_le(Sign::Plus, &le))
}

/// The length of an xs:hexBinary value must not exceed the tunable maxHexBinaryLengthInBytes.
fn check_hex_binary_length(st: &PState<'_>, bytes: u64, what: &str) -> PResult<()> {
    let max = st.schema.tunables.max_hex_binary_length_in_bytes;
    if bytes > max {
        return Err(st.limit(
            what,
            format!(
                "The length of the xs:hexBinary value is {bytes} bytes, which is more than the maximum of {max} bytes \
                 (tunable maxHexBinaryLengthInBytes)"
            ),
        ));
    }
    Ok(())
}

/// Parses a simple element with binary representation from `bits` bits at the current
/// position.
pub fn parse(st: &mut PState<'_>, s: &SimpleType, bits: u64, node: NodeRef, what: &str) -> PResult<Value> {
    let b = s.binary.as_ref().expect("binary representation");
    let bit_order = st.bit_order;
    // The length is checked before the data, so that a wrong length is reported as such.
    let number = (s.prim.is_integer() || s.prim == PrimType::Decimal) && b.number_rep == BinaryNumberRep::Binary;
    let length_check = if number { Some(check_number_length(st, b, s.prim, bits, what)?) } else { None };
    if s.prim == PrimType::HexBinary {
        check_hex_binary_length(st, bits.div_ceil(8), what)?;
    }
    if bits > st.remaining() {
        return Err(st.pe_for(
            what,
            format!("Insufficient bits in data. Needed {bits} bit(s) but found only {} available", st.remaining()),
        ));
    }
    let pos = st.pos;
    let bo = || -> PResult<ByteOrder> {
        expr_ctx::prop(st, &b.byte_order, Some(node), what, |v| {
            ByteOrder::parse(&v.to_canonical_string()).ok_or_else(|| {
                format!("Unknown value for the byteOrder property: '{v}'. It must be 'bigEndian' or 'littleEndian'")
            })
        })
    };
    let value = match s.prim {
        // The data of a blob stays in the infoset until the parse succeeds; see
        // crate::store_blobs.
        PrimType::HexBinary | PrimType::AnyUri if s.prim == PrimType::HexBinary || s.blob => {
            let n = bits / 8;
            let mut bytes = st.input.read_bytes(pos, n, bit_order).unwrap_or_default();
            let rest = bits % 8;
            if rest != 0 {
                let v = st
                    .input
                    .read_unsigned(pos + n * 8, rest as u32, dfdl_io::ByteOrder::BigEndian, bit_order)
                    .unwrap_or(0);
                bytes.push(partial_byte(v as u8, rest as u32, bit_order));
            }
            Value::HexBinary(bytes)
        }
        PrimType::Boolean => {
            let v = read_big_unsigned(st, pos, bits, bo()?, bit_order).expect("checked length");
            let v: u64 = v.try_into().unwrap_or(u64::MAX);
            if v == b.boolean_false {
                Value::Boolean(false)
            } else if b.boolean_true.is_none_or(|t| t == v) {
                Value::Boolean(true)
            } else {
                return Err(st.pe_for(what, format!("Unable to parse xs:boolean from binary value {v}")));
            }
        }
        PrimType::Float | PrimType::Double => {
            let want = if s.prim == PrimType::Float { 32 } else { 64 };
            if bits != want {
                return Err(st.sde(what, format!("A binary {} must be {want} bits long, not {bits}", s.prim)));
            }
            let raw =
                st.input.read_unsigned(pos, bits as u32, io_byte_order(bo()?), bit_order).expect("checked length");
            match (float_rep(st, b, node, what)?, s.prim) {
                (BinaryFloatRep::Ieee, PrimType::Float) => Value::Float(f32::from_bits(raw as u32)),
                (BinaryFloatRep::Ieee, _) => Value::Double(f64::from_bits(raw)),
                (BinaryFloatRep::Ibm390Hex, PrimType::Float) => Value::Float(ibm_hex_to_f64(raw, 32) as f32),
                (BinaryFloatRep::Ibm390Hex, _) => Value::Double(ibm_hex_to_f64(raw, 64)),
            }
        }
        p if p.is_calendar() => {
            let v = parse_calendar(st, b, s, bits, bo, what)?;
            crate::features::calendar::check_year(st, &v, what)?;
            v
        }
        p if p.is_integer() || p == PrimType::Decimal => {
            let (int, scale) = match b.number_rep {
                BinaryNumberRep::Binary => {
                    let (signed, warning) = length_check.clone().expect("checked above");
                    let mut v = read_big_unsigned(st, pos, bits, bo()?, bit_order).expect("checked length");
                    st.warnings.extend(warning);
                    if signed && v.bit(bits - 1) {
                        v -= BigInt::from(1) << bits;
                    }
                    (v, b.decimal_virtual_point)
                }
                rep => {
                    if bits == 0 {
                        return Err(st.pe_for(what, format!("The length of a {rep} number must be greater than zero")));
                    }
                    // A length from an expression is checked here (spec 12.3.7.2.3).
                    if !bits.is_multiple_of(4) {
                        return Err(st.pe_for(
                            what,
                            format!("The length of a {rep} number must be a multiple of 4 bits, but is {bits} bits"),
                        ));
                    }
                    check_packed_length(st, rep, bits).map_err(|m| st.pe_for(what, m))?;
                    let nibbles = packed_nibbles(st, pos, bits, bo()?, bit_order);
                    let v = decode_packed(rep, &nibbles, b).map_err(|m| st.pe_for(what, m))?;
                    if v.sign() == Sign::Minus && !b.decimal_signed {
                        return Err(st.pe_for(
                            what,
                            format!("Packed binary numbers cannot be negative when decimalSigned is 'no': {v}"),
                        ));
                    }
                    (v, b.decimal_virtual_point)
                }
            };
            if p == PrimType::Decimal {
                Value::Decimal(BigDecimal::new(int, scale as i64))
            } else {
                if scale != 0 {
                    return Err(st.sde(what, "binaryDecimalVirtualPoint is only allowed for xs:decimal"));
                }
                check_integer_range(p, &int).map_err(|m| st.pe_for(what, m))?;
                Value::Integer(int)
            }
        }
        other => return Err(st.sde(what, format!("Binary representation of {other} is not supported"))),
    };
    st.pos += bits;
    Ok(value)
}

/// Checks the length of a binary integer or decimal and returns whether it is read as a
/// signed number. Daffodil reads a signed number of 1 bit as unsigned.
/// A packed number must not be longer than the tunable maxBinaryNumberLengthInBits, as in
/// Daffodil.
fn check_packed_length(st: &PState<'_>, rep: BinaryNumberRep, bits: u64) -> Result<(), String> {
    match st.schema.tunables.max_binary_number_length_in_bits {
        Some(max) if bits > max => Err(format!(
            "The length of a {rep} number must be less than or equal to {max} bits (tunable \
             maxBinaryNumberLengthInBits), but was {bits} bits"
        )),
        _ => Ok(()),
    }
}

fn check_number_length(
    st: &PState<'_>,
    b: &BinaryRep,
    p: PrimType,
    bits: u64,
    what: &str,
) -> PResult<(bool, Option<Diagnostic>)> {
    // The compiler has checked the constant length of an integer, so this length comes from an
    // expression or a length prefix, where the spec calls it a Processing Error (12.3.7.2).
    b.check_number_length(p, bits, &st.schema.tunables).map_err(|m| st.pe_for(what, m))?;
    let signed = b.is_signed(p);
    let warning = (signed && bits == 1 && p != PrimType::Decimal).then(|| {
        let m = "Minimum length for signed binary integer is 2 bit(s), number of bits 1 out of range. \
                 The value is read as an unsigned integer";
        Diagnostic { kind: DiagKind::SchemaDefinitionWarning, ..st.sde(what, m).diagnostic().clone() }
    });
    Ok((signed && bits > 1, warning))
}

/// The `bits / 4` nibbles at `pos`, the most significant one first. The byte order applies to
/// packed numbers like to binary integers (spec 13.7). The length must be available.
fn packed_nibbles(st: &PState<'_>, pos: u64, bits: u64, bo: ByteOrder, bit_order: BitOrder) -> Vec<u8> {
    let v = read_big_unsigned(st, pos, bits, bo, bit_order).expect("checked length");
    let digits = v.magnitude().to_radix_be(16);
    let mut nibbles = vec![0; (bits / 4) as usize - digits.len().min((bits / 4) as usize)];
    nibbles.extend(digits);
    nibbles
}

/// Decodes the nibbles of packed decimal, BCD and IBM 4690 packed digits (spec 13.7).
pub fn decode_packed(rep: BinaryNumberRep, nibbles: &[u8], b: &BinaryRep) -> Result<BigInt, String> {
    // The digits are the nibbles from `start` on; the first nibble of each byte is the high one.
    let digits_to_int = |ds: &[u8], start: usize| -> Result<BigInt, String> {
        let mut v = BigInt::from(0);
        for (i, d) in ds.iter().enumerate() {
            if *d > 9 {
                let half = if (start + i).is_multiple_of(2) { "high" } else { "low" };
                return Err(format!("Invalid {half} nibble 0x{d:X}: it is not a decimal digit of a {rep} number"));
            }
            v = v * 10 + *d;
        }
        Ok(v)
    };
    match rep {
        BinaryNumberRep::Bcd => digits_to_int(nibbles, 0),
        BinaryNumberRep::Packed => {
            let (sign, digits) = nibbles.split_last().ok_or("A packed decimal needs at least one byte")?;
            let v = digits_to_int(digits, 0)?;
            let c = &b.packed_sign_codes;
            // With binaryNumberCheckPolicy 'lax' every valid sign nibble is accepted (spec 13.7).
            let lax = b.number_check == CheckPolicy::Lax;
            if c.negative.contains(sign) || lax && matches!(sign, 0xB | 0xD) {
                Ok(-v)
            } else if c.positive.contains(sign)
                || c.unsigned.contains(sign)
                || c.zero_sign.contains(sign)
                || lax && matches!(sign, 0xA | 0xC | 0xE | 0xF)
            {
                Ok(v)
            } else {
                Err(format!("Invalid sign nibble 0x{sign:X} in packed decimal"))
            }
        }
        BinaryNumberRep::Ibm4690Packed => {
            let mut neg = false;
            let mut ds = nibbles;
            while let Some((f, rest)) = ds.split_first() {
                if *f == 0xF {
                    ds = rest;
                } else {
                    break;
                }
            }
            if let Some((0xD, rest)) = ds.split_first() {
                neg = true;
                ds = rest;
            }
            let v = digits_to_int(ds, nibbles.len() - ds.len())?;
            Ok(if neg { -v } else { v })
        }
        BinaryNumberRep::Binary => unreachable!(),
    }
}

/// The integer that a binary number stores: decimals move their point by
/// dfdl:binaryDecimalVirtualPoint (unparsing).
/// The length of a binary number or boolean that has no specified length, such as one
/// with a length prefix: like Daffodil, the fewest whole bytes that hold the value.
pub fn min_bits(st: &PState<'_>, s: &SimpleType, v: &Value, what: &str) -> PResult<Option<u64>> {
    let b = s.binary.as_ref().expect("binary representation");
    let bits = match (s.prim, v) {
        (PrimType::Boolean, _) => 64 - (b.boolean_false | b.boolean_true.unwrap_or(0)).leading_zeros() as u64,
        (p, v) if (p.is_integer() || p == PrimType::Decimal) && b.number_rep == BinaryNumberRep::Binary => {
            let int = scaled_integer(st, b, v, what)?;
            let signed = b.is_signed(p);
            match (signed, int.sign() == Sign::Minus) {
                (true, true) => (-int - 1u32).bits() + 1,
                (true, false) => int.bits() + 1,
                (false, _) => int.bits(),
            }
        }
        _ => return Ok(None),
    };
    Ok(Some(bits.max(1).div_ceil(8) * 8))
}

fn scaled_integer(st: &PState<'_>, b: &BinaryRep, v: &Value, what: &str) -> PResult<BigInt> {
    match v {
        Value::Decimal(d) => {
            let (digits, scale) = d.as_bigint_and_exponent();
            let shift = b.decimal_virtual_point as i64 - scale;
            if shift >= 0 {
                return Ok(digits * BigInt::from(10).pow(shift as u32));
            }
            // A negative virtual point drops trailing zeros of the integer part.
            let div = BigInt::from(10).pow((-shift) as u32);
            if (&digits % &div).sign() != Sign::NoSign {
                return Err(st.ue_for(
                    what,
                    format!("The value {d} has more fraction digits than binaryDecimalVirtualPoint allows"),
                ));
            }
            Ok(digits / div)
        }
        other => other.as_bigint().ok_or_else(|| st.ue_for(what, format!("{other} is not an integer"))),
    }
}

/// Encodes packed decimal, BCD and IBM 4690 packed digits (spec 13.7) as nibbles, the
/// reverse of [`decode_packed`]. With `len`, the digits are padded to that many nibbles.
/// Without it, they fill whole bytes.
pub fn encode_packed(rep: BinaryNumberRep, v: &BigInt, b: &BinaryRep, len: Option<u64>) -> Result<Vec<u8>, String> {
    let negative = v.sign() == Sign::Minus;
    let mut nibbles: Vec<u8> = v.magnitude().to_str_radix(10).bytes().map(|d| d - b'0').collect();
    let pad = match rep {
        BinaryNumberRep::Bcd => {
            if negative {
                return Err(format!("BCD numbers can only be positive, not {v}"));
            }
            0
        }
        BinaryNumberRep::Packed => {
            let c = &b.packed_sign_codes;
            let sign = if negative { c.negative.first() } else { c.positive.first() };
            nibbles.push(*sign.ok_or("binaryPackedSignCodes has no sign code")?);
            0
        }
        BinaryNumberRep::Ibm4690Packed => {
            if negative {
                nibbles.insert(0, 0xD);
            }
            0xF
        }
        BinaryNumberRep::Binary => unreachable!(),
    };
    let want = match len {
        Some(n) => {
            if nibbles.len() as u64 > n {
                return Err(format!("The value {v} does not fit in {} bits of {rep} digits", n * 4));
            }
            n as usize
        }
        None => nibbles.len().div_ceil(2) * 2,
    };
    while nibbles.len() < want {
        nibbles.insert(0, pad);
    }
    Ok(nibbles)
}

/// Writes the nibbles of a packed number, which start with the most significant one.
fn write_nibbles(st: &mut PState<'_>, nibbles: &[u8], bo: ByteOrder) {
    let v = BigInt::from_radix_be(Sign::Plus, nibbles, 16).unwrap_or_default();
    write_big_unsigned(st, &v, nibbles.len() as u64 * 4, bo);
}

/// Converts an IBM System/390 hexadecimal floating point number.
fn ibm_hex_to_f64(raw: u64, bits: u32) -> f64 {
    let sign = (raw >> (bits - 1)) & 1;
    let exp = ((raw >> (bits - 8)) & 0x7F) as i32 - 64;
    let frac_bits = bits - 8;
    let frac = (raw & ((1u64 << frac_bits) - 1)) as f64 / (1u64 << frac_bits) as f64;
    let v = frac * 16f64.powi(exp);
    if sign == 1 { -v } else { v }
}

/// The inverse of [`ibm_hex_to_f64`], rounded to the nearest number with a normalized
/// fraction. `None` if there is none: the exponent is too large or too small, or the value is
/// NaN or infinite.
fn f64_to_ibm_hex(v: f64, bits: u32) -> Option<u64> {
    let frac_bits = bits - 8;
    let sign = u64::from(v.is_sign_negative()) << (bits - 1);
    if v == 0.0 {
        return Some(sign);
    }
    if !v.is_finite() {
        return None;
    }
    // Multiplication and division by 16 are exact.
    let (mut frac, mut exp) = (v.abs(), 64);
    while frac >= 1.0 {
        frac /= 16.0;
        exp += 1;
    }
    while frac < 1.0 / 16.0 {
        frac *= 16.0;
        exp -= 1;
    }
    let mut frac = (frac * (1u64 << frac_bits) as f64).round_ties_even() as u64;
    if frac == 1 << frac_bits {
        frac >>= 4;
        exp += 1;
    }
    let exp = u64::try_from(exp).ok().filter(|e| *e <= 0x7F)?;
    Some(sign | exp << frac_bits | frac)
}

fn not_ibm_hex(st: &PState<'_>, v: &Value, what: &str) -> PErr {
    st.ue_for(what, format!("The value {v} has no representation with binaryFloatRep 'ibm390Hex'"))
}

fn float_rep(st: &PState<'_>, b: &BinaryRep, node: NodeRef, what: &str) -> PResult<BinaryFloatRep> {
    expr_ctx::prop(st, &b.float_rep, Some(node), what, |v| {
        BinaryFloatRep::parse(v.to_canonical_string().trim())
            .ok_or_else(|| format!("Property binaryFloatRep has an invalid value '{v}'"))
    })
}

fn parse_calendar(
    st: &PState<'_>,
    b: &BinaryRep,
    s: &SimpleType,
    bits: u64,
    bo: impl Fn() -> PResult<ByteOrder>,
    what: &str,
) -> PResult<Value> {
    let rep = b.calendar_rep.unwrap_or(BinaryCalendarRep::BinarySeconds);
    let pos = st.pos;
    match rep {
        BinaryCalendarRep::BinarySeconds | BinaryCalendarRep::BinaryMilliseconds => {
            let mut v = read_big_unsigned(st, pos, bits, bo()?, st.bit_order).expect("checked length");
            if v.bit(bits - 1) {
                v -= BigInt::from(1) << bits;
            }
            let v: i64 = v.try_into().map_err(|_| st.pe_for(what, "Binary calendar value is out of range"))?;
            let epoch_text = b.calendar_epoch.as_deref().unwrap_or("1970-01-01T00:00:00+00:00");
            let epoch = Calendar::parse_date_time(epoch_text)
                .map_err(|m| st.sde(what, format!("Invalid binaryCalendarEpoch: {m}")))?;
            let (secs, nanos) = if rep == BinaryCalendarRep::BinaryMilliseconds {
                (v.div_euclid(1000), (v.rem_euclid(1000) * 1_000_000) as u32)
            } else {
                (v, 0)
            };
            let cal = epoch.plus_seconds(secs, nanos);
            Ok(match s.prim {
                PrimType::Date => Value::Date(cal),
                PrimType::Time => Value::Time(cal),
                _ => Value::DateTime(cal),
            })
        }
        BinaryCalendarRep::Bcd | BinaryCalendarRep::Packed | BinaryCalendarRep::Ibm4690Packed => {
            if !bits.is_multiple_of(4) {
                return Err(st.sde(
                    what,
                    format!(
                        "The given length ({bits} bits) must be a multiple of 4 when using binaryCalendarRep='{rep}'"
                    ),
                ));
            }
            let nibbles = packed_nibbles(st, pos, bits, bo()?, st.bit_order);
            let nrep = match rep {
                BinaryCalendarRep::Bcd => BinaryNumberRep::Bcd,
                BinaryCalendarRep::Packed => BinaryNumberRep::Packed,
                _ => BinaryNumberRep::Ibm4690Packed,
            };
            let v = decode_packed(nrep, &nibbles, b).map_err(|m| st.pe_for(what, m))?;
            let tc = s.text.as_ref().and_then(|t| t.calendar.as_ref());
            let Some(tc) = tc else {
                return Err(st.sde(what, "A packed calendar needs dfdl:calendarPattern"));
            };
            let digits = tc.pattern.chars().filter(|c| c.is_ascii_alphabetic()).count();
            let text = format!("{:0>width$}", v.to_string(), width = digits);
            // A packed calendar has only digits, so the language does not matter.
            crate::features::calendar::parse(&text, s.prim, tc, "en").map_err(|m| st.pe_for(what, m))
        }
    }
}

/// The last byte of a hexBinary that is `rest` bits too long: with
/// mostSignificantBitFirst its bits are the high bits of the byte, otherwise the low bits.
fn partial_byte(v: u8, rest: u32, bit_order: BitOrder) -> u8 {
    if bit_order == BitOrder::MostSignificantBitFirst { v << (8 - rest) } else { v }
}

/// The inverse of `partial_byte`: the `rest` data bits of the last byte.
fn partial_bits(byte: u8, rest: u32, bit_order: BitOrder) -> u8 {
    if bit_order == BitOrder::MostSignificantBitFirst { byte >> (8 - rest) } else { byte & ((1u16 << rest) - 1) as u8 }
}

/// Writes a non-negative number in `bits` bits (unparsing).
fn write_big_unsigned(st: &mut PState<'_>, v: &BigInt, bits: u64, bo: ByteOrder) {
    let bit_order = st.bit_order;
    if bits <= 64 {
        let x: u64 = v.try_into().unwrap_or(0);
        st.out.write_unsigned(x, bits as u32, io_byte_order(bo), bit_order);
    } else {
        // The bits that do not fill a byte come last: the least significant ones in big
        // endian, and the most significant ones in little endian (spec 13.7.1.4).
        let (whole, rest) = ((bits / 8) as usize, bits % 8);
        let big = bo == ByteOrder::BigEndian;
        let mut le = if big { v >> rest } else { v.clone() }.to_bytes_le().1;
        le.resize(whole + 1, 0);
        let last = if big { v.iter_u64_digits().next().unwrap_or(0) as u8 } else { le[whole] };
        le.truncate(whole);
        if big {
            le.reverse();
        }
        st.out.write_bytes(&le, bit_order);
        if rest > 0 {
            st.out.write_unsigned(u64::from(last) & ((1 << rest) - 1), rest as u32, io_byte_order(bo), bit_order);
        }
    }
    st.pos = st.out.bit_len();
}

/// Writes the bytes of an xs:hexBinary value or of a blob in `bits` bits, if the length is
/// known.
fn write_bytes(
    st: &mut PState<'_>,
    s: &SimpleType,
    bytes: &[u8],
    bits: Option<u64>,
    fill: FillByte,
    what: &str,
) -> PResult<()> {
    let len = bytes.len() as u64 * 8;
    // Without a specified length, the data is filled up to the minLength facet.
    let bits = bits.or_else(|| s.facets.min_length.map(|m| (m * 8).max(len)));
    // A length that is not whole bytes: only some bits of the last byte are data.
    let bit_order = st.bit_order;
    if let (Some(n), Some((&last, whole))) = (bits, bytes.split_last())
        && n % 8 != 0
        && len == n.div_ceil(8) * 8
        && partial_byte(partial_bits(last, (n % 8) as u32, bit_order), (n % 8) as u32, bit_order) == last
    {
        let rest = (n % 8) as u32;
        st.out.write_bytes(whole, bit_order);
        let v = partial_bits(last, rest, bit_order);
        st.out.write_unsigned(u64::from(v), rest, dfdl_io::ByteOrder::BigEndian, bit_order);
        st.pos = st.out.bit_len();
        return Ok(());
    }
    if let Some(n) = bits
        && len > n
    {
        let msg = if s.blob {
            format!("Blob length {len} bits exceeds the explicit length of {n} bits")
        } else {
            format!("Data length {len} bits exceeds the calculated length of {n} bits for {}", s.prim)
        };
        return Err(st.ue_for(what, msg));
    }
    st.out.write_bytes(bytes, bit_order);
    st.pos = st.out.bit_len();
    if let Some(n) = bits {
        st.write_fill(n - len, fill, what)?;
    }
    Ok(())
}

/// Writes a simple value with binary representation (unparsing), the inverse of [`parse`].
/// `bits` is the length of the content region, if it is known.
pub fn unparse(
    st: &mut PState<'_>,
    s: &SimpleType,
    v: &Value,
    bits: Option<u64>,
    node: NodeRef,
    fill: FillByte,
    what: &str,
) -> PResult<()> {
    let b = s.binary.as_ref().expect("binary representation");
    let bo = expr_ctx::prop(st, &b.byte_order, Some(node), what, |v| {
        ByteOrder::parse(&v.to_canonical_string()).ok_or_else(|| {
            format!("Unknown value for the byteOrder property: '{v}'. It must be 'bigEndian' or 'littleEndian'")
        })
    })?;
    let need =
        |st: &PState<'_>| bits.ok_or_else(|| st.sde(what, format!("The length of a binary {} is not known", s.prim)));
    match (s.prim, v) {
        (PrimType::HexBinary, Value::HexBinary(bytes)) => {
            check_hex_binary_length(st, bytes.len() as u64, what)?;
            write_bytes(st, s, bytes, bits, fill, what)?;
        }
        (PrimType::AnyUri, Value::AnyUri(uri)) if s.blob => {
            let store = st.blobs.clone().ok_or_else(|| {
                st.ue_for(what, "The element is a blob (dfdlx:objectKind='bytes'), but no blob store was given")
            })?;
            let bytes = store.load(uri).map_err(|m| st.ue_for(what, m))?;
            write_bytes(st, s, &bytes, bits, fill, what)?;
        }
        (PrimType::Boolean, Value::Boolean(x)) => {
            let n = need(st)?;
            let raw = match (*x, b.boolean_true) {
                (false, _) => b.boolean_false,
                (true, Some(t)) => t,
                (true, None) => !b.boolean_false & if n >= 64 { u64::MAX } else { (1u64 << n) - 1 },
            };
            write_big_unsigned(st, &BigInt::from(raw), n, bo);
        }
        (PrimType::Float, Value::Float(f)) => {
            let raw = match float_rep(st, b, node, what)? {
                BinaryFloatRep::Ieee => Some(f.to_bits().into()),
                BinaryFloatRep::Ibm390Hex => f64_to_ibm_hex((*f).into(), 32),
            };
            write_big_unsigned(st, &raw.ok_or_else(|| not_ibm_hex(st, v, what))?.into(), 32, bo);
        }
        (PrimType::Double, Value::Double(d)) => {
            let raw = match float_rep(st, b, node, what)? {
                BinaryFloatRep::Ieee => Some(d.to_bits()),
                BinaryFloatRep::Ibm390Hex => f64_to_ibm_hex(*d, 64),
            };
            write_big_unsigned(st, &raw.ok_or_else(|| not_ibm_hex(st, v, what))?.into(), 64, bo);
        }
        (p, v) if (p.is_integer() || p == PrimType::Decimal) && b.number_rep != BinaryNumberRep::Binary => {
            if let Some(n) = bits {
                check_packed_length(st, b.number_rep, n).map_err(|m| st.ue_for(what, m))?;
            }
            let int = scaled_integer(st, b, v, what)?;
            if int.sign() == Sign::Minus {
                if b.number_rep == BinaryNumberRep::Bcd {
                    let name = match node {
                        NodeRef::Real(id) => st.infoset.node(id).name.local.clone(),
                        _ => what.to_string(),
                    };
                    return Err(st.ue_for(
                        what,
                        format!("Signed values are not allowed for bcd (only positive values): {name} cannot be negative ({v})"),
                    ));
                }
                if !b.decimal_signed {
                    return Err(st.ue_for(
                        what,
                        format!("Packed binary numbers cannot be negative when decimalSigned is 'no': {v}"),
                    ));
                }
            }
            let nibbles = encode_packed(b.number_rep, &int, b, bits.map(|n| n / 4)).map_err(|m| st.ue_for(what, m))?;
            write_nibbles(st, &nibbles, bo);
        }
        (p, v) if (p.is_integer() || p == PrimType::Decimal) && b.number_rep == BinaryNumberRep::Binary => {
            let n = need(st)?;
            let (signed, _) = check_number_length(st, b, p, n, what)?;
            let int = scaled_integer(st, b, v, what)?;
            if int.sign() == Sign::Minus && p == PrimType::Decimal && !b.decimal_signed {
                return Err(
                    st.ue_for(what, format!("Binary numbers cannot be negative when decimalSigned is 'no': {v}"))
                );
            }
            // A signed type also accepts the values of the unsigned range and writes their
            // bit pattern, as Daffodil does. The spec does not say what happens there.
            let (lo, hi) = if signed {
                (-(BigInt::from(1) << (n - 1)), (BigInt::from(1) << n) - 1)
            } else if n == 1 && b.is_signed(p) {
                // A 1-bit signed integer is read as unsigned (a Daffodil tunable). Both -1
                // and 1 are written as the bit 1.
                (BigInt::from(-1), BigInt::from(1))
            } else {
                (BigInt::from(0), (BigInt::from(1) << n) - 1)
            };
            if int < lo || int > hi {
                return Err(st.ue_for(what, format!("Value {int} does not fit in {n} bits")));
            }
            let raw = if int.sign() == Sign::Minus { int + (BigInt::from(1) << n) } else { int };
            write_big_unsigned(st, &raw, n, bo);
        }
        (p, v) if p.is_calendar() => unparse_calendar(st, s, v, bits, bo, what)?,
        (p, _) => {
            return Err(st.ue_for(what, format!("Unparsing binary {p} with this representation is not supported")));
        }
    }
    Ok(())
}

/// Writes a binary calendar: seconds or milliseconds since dfdl:binaryCalendarEpoch, or the
/// digits of dfdl:calendarPattern as packed decimal (spec 13.15).
fn unparse_calendar(
    st: &mut PState<'_>,
    s: &SimpleType,
    v: &Value,
    bits: Option<u64>,
    bo: ByteOrder,
    what: &str,
) -> PResult<()> {
    let b = s.binary.as_ref().expect("binary representation");
    let (Value::Date(cal) | Value::Time(cal) | Value::DateTime(cal)) = v else {
        return Err(st.ue_for(what, format!("Cannot write {} as {}", v.prim_type(), s.prim)));
    };
    let rep = b.calendar_rep.unwrap_or(BinaryCalendarRep::BinarySeconds);
    match rep {
        BinaryCalendarRep::BinarySeconds | BinaryCalendarRep::BinaryMilliseconds => {
            let n = bits.ok_or_else(|| st.sde(what, format!("The length of a binary {} is not known", s.prim)))?;
            let epoch_text = b.calendar_epoch.as_deref().unwrap_or("1970-01-01T00:00:00+00:00");
            let epoch = Calendar::parse_date_time(epoch_text)
                .map_err(|m| st.sde(what, format!("Invalid binaryCalendarEpoch: {m}")))?;
            // A time has no date: it is a time on the day of the epoch.
            let cal = if s.prim == PrimType::Time {
                Calendar { year: epoch.year, month: epoch.month, day: epoch.day, ..cal.clone() }
            } else {
                cal.clone()
            };
            let nanos = cal.unix_nanos() - epoch.unix_nanos();
            let unit = if rep == BinaryCalendarRep::BinaryMilliseconds { 1_000_000 } else { 1_000_000_000 };
            let x = BigInt::from(nanos.div_euclid(unit));
            let lo = -(BigInt::from(1) << (n - 1));
            let hi = (BigInt::from(1) << (n - 1)) - 1;
            if x < lo || x > hi {
                return Err(st.ue_for(what, format!("The value {v} does not fit in {n} bits of {rep}")));
            }
            let raw = if x.sign() == Sign::Minus { x + (BigInt::from(1) << n) } else { x };
            write_big_unsigned(st, &raw, n, bo);
        }
        BinaryCalendarRep::Bcd | BinaryCalendarRep::Packed | BinaryCalendarRep::Ibm4690Packed => {
            let Some(tc) = s.text.as_ref().and_then(|t| t.calendar.as_ref()) else {
                return Err(st.sde(what, "A packed calendar needs dfdl:calendarPattern"));
            };
            // A packed calendar has only digits, so the language does not matter.
            let text = crate::features::calendar::format(v, s.prim, tc, "en").map_err(|m| st.ue_for(what, m))?;
            if !text.bytes().all(|c| c.is_ascii_digit()) {
                return Err(st.sde(
                    what,
                    format!("The calendar pattern of a packed {rep} calendar must give only digits, not '{text}'"),
                ));
            }
            let nrep = match rep {
                BinaryCalendarRep::Bcd => BinaryNumberRep::Bcd,
                BinaryCalendarRep::Packed => BinaryNumberRep::Packed,
                _ => BinaryNumberRep::Ibm4690Packed,
            };
            // Like Daffodil, the digits are written as a number, without leading zeros.
            let int: BigInt = text.parse().unwrap_or_default();
            let nibbles = encode_packed(nrep, &int, b, bits.map(|n| n / 4)).map_err(|m| st.ue_for(what, m))?;
            write_nibbles(st, &nibbles, bo);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use dfdl_ir::Prop;
    use dfdl_ir::binary::PackedSignCodes;

    fn rep(number_rep: BinaryNumberRep) -> BinaryRep {
        BinaryRep {
            byte_order: Prop::Const(ByteOrder::BigEndian),
            number_rep,
            float_rep: Prop::Const(BinaryFloatRep::Ieee),
            decimal_virtual_point: 0,
            decimal_signed: true,
            packed_sign_codes: PackedSignCodes::default(),
            number_check: CheckPolicy::Strict,
            boolean_true: None,
            boolean_false: 0,
            calendar_rep: None,
            calendar_epoch: None,
        }
    }

    #[test]
    fn ibm_floats() {
        for (v, raw) in [
            (118.625, 0x4276_A000),
            (-0.15625, 0xC028_0000),
            (0.0, 0),
            (-0.0, 0x8000_0000),
            (1.0, 0x4110_0000),
            (f32::MAX.into(), 0x60FF_FFFF),
            // Rounded up to the next exponent.
            (15.999_999_999, 0x4210_0000),
        ] {
            assert_eq!(f64_to_ibm_hex(v, 32), Some(raw), "{v}");
        }
        for v in [1.0, 0.1, -1234.5678, 7.0e75, 5.4e-79, f64::EPSILON] {
            assert_eq!(ibm_hex_to_f64(f64_to_ibm_hex(v, 64).unwrap(), 64), v);
        }
        for v in [7.3e75, 5.3e-79, f64::NAN, f64::INFINITY] {
            assert_eq!(f64_to_ibm_hex(v, 64), None);
        }
    }

    #[test]
    fn packed_numbers_with_an_odd_number_of_nibbles() {
        let b = rep(BinaryNumberRep::Packed);
        // 12 bits: two digits and a sign.
        let n = encode_packed(BinaryNumberRep::Packed, &BigInt::from(-45), &b, Some(3)).unwrap();
        assert_eq!(n, [4, 5, 0xD]);
        assert_eq!(decode_packed(BinaryNumberRep::Packed, &n, &b).unwrap(), BigInt::from(-45));
        assert!(encode_packed(BinaryNumberRep::Packed, &BigInt::from(123), &b, Some(3)).is_err());
        let bcd = rep(BinaryNumberRep::Bcd);
        assert_eq!(encode_packed(BinaryNumberRep::Bcd, &BigInt::from(7), &bcd, Some(3)).unwrap(), [0, 0, 7]);
    }
}
