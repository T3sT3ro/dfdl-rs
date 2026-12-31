//! Binary representation properties (spec 13.7 to 13.10, 13.13).

use crate::lower::Lowerer;
use crate::props::PropSet;
use dfdl_core::props::LengthUnits;
use dfdl_core::props::{BinaryCalendarRep, BinaryFloatRep, BinaryNumberRep, ByteOrder, CheckPolicy};
use dfdl_core::{Calendar, Diagnostic, PrimType};
use dfdl_ir::binary::PackedSignCodes;
use dfdl_ir::{BinaryRep, Length, Prop, SimpleType, Tunables};

/// Packed decimals store digits in 4-bit nibbles, so their alignment and length must be
/// multiples of 4 bits (spec 12.1.2, 12.3.7.2.3).
pub fn check_packed(ps: &PropSet, s: &SimpleType, alignment_bits: u64, length: &Length) -> Result<(), Diagnostic> {
    if !s.is_packed() {
        return Ok(());
    }
    let format = match s.binary.as_ref().and_then(|b| b.calendar_rep).filter(|_| s.prim.is_calendar()) {
        Some(rep) => format!("binaryCalendarRep='{rep}'"),
        None => "packed binary formats".to_string(),
    };
    if !alignment_bits.is_multiple_of(4) {
        return Err(
            ps.sde(format!("The given alignment ({alignment_bits} bits) must be a multiple of 4 when using {format}"))
        );
    }
    if let Length::Explicit { length: Prop::Const(n), units: LengthUnits::Bits } = length
        && !n.is_multiple_of(4)
    {
        return Err(ps.sde(format!("The given length ({n} bits) must be a multiple of 4 when using {format}")));
    }
    Ok(())
}

/// A binary xs:float or xs:double is exactly 4 or 8 bytes long (spec 12.3.7.2.2). A length
/// from an expression is a Schema Definition Error, as in Daffodil.
pub fn check_float_length(ps: &PropSet, s: &SimpleType, length: &Length) -> Result<(), Diagnostic> {
    let bytes = match s.prim {
        PrimType::Float => 4,
        PrimType::Double => 8,
        _ => return Ok(()),
    };
    if s.binary.is_none() {
        return Ok(());
    }
    if let Some(bits) = constant_bits(length)
        && bits != bytes * 8
    {
        let m = format!(
            "The length of a binary xs:{} must be {} bits. Length in bits was {bits}",
            s.prim.xsd_name(),
            bytes * 8
        );
        return Err(ps.sde(m));
    }
    if matches!(length, Length::Explicit { length: Prop::Expr(_), .. }) {
        return Err(ps.sde(format!(
            "Floating point binary numbers may not have runtime-specified lengths: a binary xs:{} is always \
             {bytes} bytes long, so dfdl:length must not be an expression",
            s.prim.xsd_name()
        )));
    }
    Ok(())
}

/// The length in bits that dfdl:length gives, unless it is an expression or in characters.
fn constant_bits(length: &Length) -> Option<u64> {
    match length {
        Length::Explicit { length: Prop::Const(n), units: LengthUnits::Bits } => Some(*n),
        Length::Explicit { length: Prop::Const(n), units: LengthUnits::Bytes } => Some(n.saturating_mul(8)),
        _ => None,
    }
}

/// A binary xs:boolean has from 1 to 32 bits (spec 12.3.7.2.4), in which the values that stand
/// for true and false must fit.
pub fn check_boolean_length(ps: &PropSet, s: &SimpleType, length: &Length) -> Result<(), Diagnostic> {
    let (PrimType::Boolean, Some(b), Some(bits)) = (s.prim, &s.binary, constant_bits(length)) else { return Ok(()) };
    if !(1..=32).contains(&bits) {
        return Err(ps.sde(format!("A binary xs:boolean must have a length from 1 to 32 bits, not {bits} bits")));
    }
    for (name, v) in [("True", b.boolean_true), ("False", Some(b.boolean_false))] {
        if let Some(v) = v.filter(|v| v >> bits != 0) {
            return Err(
                ps.sde(format!("dfdl:binaryBoolean{name}Rep '{v}' does not fit in the length of {bits} bit(s)"))
            );
        }
    }
    Ok(())
}

/// The constant length of a base-2 integer must be in the range of its type (spec 12.3.7.2).
/// The spec does not say which kind of error it is for xs:decimal, whose range depends on the
/// implementation. Like Daffodil, the processor finds that one.
pub fn check_integer_length(
    ps: &PropSet,
    s: &SimpleType,
    length: &Length,
    tunables: &Tunables,
) -> Result<(), Diagnostic> {
    let Some(b) = &s.binary else { return Ok(()) };
    if let Length::Explicit { length: Prop::Const(n), units } = length
        && s.prim.is_integer()
        && b.number_rep == BinaryNumberRep::Binary
    {
        let bits = if *units == LengthUnits::Bits { *n } else { n.saturating_mul(8) };
        b.check_number_length(s.prim, bits, tunables).map_err(|m| ps.sde(m))?;
    }
    Ok(())
}

/// binarySeconds and binaryMilliseconds have a length of exactly 4 and 8 bytes (spec 13.13).
pub fn check_calendar_length(ps: &PropSet, s: &SimpleType, length: &Length) -> Result<(), Diagnostic> {
    let need = match s.binary.as_ref().and_then(|b| b.calendar_rep) {
        Some(BinaryCalendarRep::BinarySeconds) => 32,
        Some(BinaryCalendarRep::BinaryMilliseconds) => 64,
        _ => return Ok(()),
    };
    if let Length::Explicit { length: Prop::Const(n), units } = length {
        let bits = match units {
            LengthUnits::Bits => Some(*n),
            LengthUnits::Bytes => Some(n * 8),
            LengthUnits::Characters => None,
        };
        if bits.is_some_and(|b| b != need) {
            let rep = s.binary.as_ref().and_then(|b| b.calendar_rep).expect("matched above");
            return Err(ps.sde(format!(
                "A binary xs:{} with binaryCalendarRep='{rep}' must be {need} bits ({} bytes) long, not {n} {units}",
                s.prim.xsd_name(),
                need / 8
            )));
        }
    }
    Ok(())
}

pub fn lower(l: &mut Lowerer, ps: &PropSet, prim: PrimType) -> Result<BinaryRep, Diagnostic> {
    let needs_order = prim != PrimType::HexBinary;
    let byte_order = if needs_order {
        let v = ps.req("byteOrder")?;
        ps.prop(v, |s| {
            ByteOrder::parse(s).ok_or_else(|| {
                format!(
                    "Unknown value for the byteOrder property: '{}'. It must be 'bigEndian' or 'littleEndian'",
                    s.trim()
                )
            })
        })?
    } else {
        Prop::Const(ByteOrder::BigEndian)
    };
    let number_rep = if prim.is_integer() || prim == PrimType::Decimal {
        ps.req_enum("binaryNumberRep", BinaryNumberRep::parse)?
    } else {
        BinaryNumberRep::Binary
    };
    // The spec's table of binaryNumberRep values permits bcd for xs:integer and xs:decimal,
    // but not for the signed types of fixed size (spec 13.7).
    if number_rep == BinaryNumberRep::Bcd
        && matches!(prim, PrimType::Long | PrimType::Int | PrimType::Short | PrimType::Byte)
    {
        return Err(ps.sde(format!(
            "xs:{} is not an allowed type for bcd: binaryNumberRep 'bcd' needs xs:integer, xs:decimal or an \
             unsigned type",
            prim.xsd_name()
        )));
    }
    let float_rep = if matches!(prim, PrimType::Float | PrimType::Double) {
        let v = ps.req("binaryFloatRep")?;
        ps.prop(v, |s| {
            BinaryFloatRep::parse(s).ok_or_else(|| format!("Property binaryFloatRep has an invalid value '{s}'"))
        })?
    } else {
        Prop::Const(BinaryFloatRep::Ieee)
    };
    let decimal_virtual_point = if prim == PrimType::Decimal {
        let v = ps.req("binaryDecimalVirtualPoint")?;
        let n = v.value.trim().parse::<i32>().map_err(|_| ps.sde("binaryDecimalVirtualPoint must be an integer"))?;
        let t = &l.opts.tunables;
        if n > t.max_binary_decimal_virtual_point {
            return Err(ps.sde(format!(
                "Tunable Limit Exceeded: Property binaryDecimalVirtualPoint {n} is greater than the limit {} \
                 (tunable maxBinaryDecimalVirtualPoint)",
                t.max_binary_decimal_virtual_point
            )));
        }
        if n < t.min_binary_decimal_virtual_point {
            return Err(ps.sde(format!(
                "Tunable Limit Exceeded: Property binaryDecimalVirtualPoint {n} is less than the limit {} \
                 (tunable minBinaryDecimalVirtualPoint)",
                t.min_binary_decimal_virtual_point
            )));
        }
        n
    } else {
        0
    };
    let calendar_rep =
        if prim.is_calendar() { Some(ps.req_enum("binaryCalendarRep", BinaryCalendarRep::parse)?) } else { None };
    // Packed numbers and packed calendars need the sign codes (spec 13.7, 13.13).
    let packed_sign_codes = if number_rep == BinaryNumberRep::Packed || calendar_rep == Some(BinaryCalendarRep::Packed)
    {
        parse_sign_codes(&ps.req("binaryPackedSignCodes")?.value).map_err(|m| ps.sde(m))?
    } else {
        PackedSignCodes::default()
    };
    if matches!(calendar_rep, Some(BinaryCalendarRep::BinarySeconds | BinaryCalendarRep::BinaryMilliseconds))
        && prim != PrimType::DateTime
    {
        return Err(ps.sde(format!(
            "binaryCalendarRep='{}' is not allowed for type {}; only xs:dateTime may use it",
            calendar_rep.expect("matched above"),
            prim.to_string().trim_start_matches("xs:")
        )));
    }
    let (boolean_true, boolean_false) = if prim == PrimType::Boolean {
        // dfdl:binaryBooleanTrueRep is required, but may be empty (spec 13.10).
        let t = ps.req("binaryBooleanTrueRep")?.value.trim().to_string();
        let f = ps.req("binaryBooleanFalseRep")?;
        let fv = parse_rep(&f.value).map_err(|m| ps.sde(m))?;
        let tv = if t.is_empty() { None } else { Some(parse_rep(&t).map_err(|m| ps.sde(m))?) };
        (tv, fv)
    } else {
        (None, 0)
    };
    let is_packed = number_rep != BinaryNumberRep::Binary
        || matches!(
            calendar_rep,
            Some(BinaryCalendarRep::Packed | BinaryCalendarRep::Bcd | BinaryCalendarRep::Ibm4690Packed)
        );
    let number_check = if is_packed {
        ps.needed_enum("binaryNumberCheckPolicy", CheckPolicy::parse, "lax")?
    } else {
        ps.enum_or("binaryNumberCheckPolicy", CheckPolicy::parse, CheckPolicy::Lax)?
    };
    let calendar_epoch = if prim.is_calendar() { ps.get("binaryCalendarEpoch").map(|v| v.value.clone()) } else { None };
    // The epoch is an xs:dateTime, with an optional time zone (spec 13.13).
    if matches!(calendar_rep, Some(BinaryCalendarRep::BinarySeconds | BinaryCalendarRep::BinaryMilliseconds)) {
        let epoch = ps.needed("binaryCalendarEpoch", "1970-01-01T00:00:00+00:00")?;
        Calendar::parse_date_time(epoch.trim()).map_err(|m| {
            ps.sde(format!(
                "Failed to parse binaryCalendarEpoch '{}': {m}. The format must match the pattern \
                 'uuuu-MM-dd'T'HH:mm:ss', optionally followed by a time zone",
                epoch.trim()
            ))
        })?;
    }
    Ok(BinaryRep {
        byte_order,
        number_rep,
        float_rep,
        decimal_virtual_point,
        decimal_signed: prim != PrimType::Decimal || ps.req_yes_no("decimalSigned")?,
        packed_sign_codes,
        number_check,
        boolean_true,
        boolean_false,
        calendar_rep,
        calendar_epoch,
    })
}

fn parse_rep(s: &str) -> Result<u64, String> {
    let t = s.trim();
    if let Some(h) = t.strip_prefix('x').or_else(|| t.strip_prefix("0x")) {
        return u64::from_str_radix(h, 16).map_err(|_| format!("Invalid binary boolean representation '{t}'"));
    }
    if let Some(b) = t.strip_prefix('b') {
        return u64::from_str_radix(b, 2).map_err(|_| format!("Invalid binary boolean representation '{t}'"));
    }
    t.parse().map_err(|_| format!("Invalid binary boolean representation '{t}'"))
}

fn parse_sign_codes(s: &str) -> Result<PackedSignCodes, String> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() != 4 {
        return Err(format!("dfdl:binaryPackedSignCodes needs four values, not '{s}'"));
    }
    let nibbles = |p: &str| -> Result<Vec<u8>, String> {
        p.split(',')
            .map(|x| {
                u8::from_str_radix(x.trim(), 16)
                    .ok()
                    .filter(|n| *n >= 0xA)
                    .ok_or_else(|| format!("Invalid sign code '{x}'"))
            })
            .collect()
    };
    Ok(PackedSignCodes {
        positive: nibbles(parts[0])?,
        negative: nibbles(parts[1])?,
        unsigned: nibbles(parts[2])?,
        zero_sign: nibbles(parts[3])?,
    })
}
