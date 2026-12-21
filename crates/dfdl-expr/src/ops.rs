//! Arithmetic and comparison of atomic values, following XPath 2.0 (F&O sections 6 and 7)
//! as restricted by DFDL.

use crate::ExprError;
use crate::ast::{BinaryOp, CompOp, UnaryOp, promote_numeric};
use crate::parser::comparable_class;
use bigdecimal::{BigDecimal, RoundingMode};
use dfdl_core::{PrimType, Value};
use num_bigint::BigInt;
use num_integer::Integer;
use num_traits::{FromPrimitive, ToPrimitive, Zero};
use std::cmp::Ordering;
use std::num::NonZeroU64;
use std::str::FromStr;

/// The number of significant digits of a decimal quotient. This is the precision of
/// IEEE 754 decimal128, which Daffodil uses for decimal division.
const DECIMAL_DIVISION_DIGITS: u64 = 34;

fn division_by_zero(op: BinaryOp) -> ExprError {
    ExprError::dynamic(format!("Division by zero (/ by zero) in the '{}' operator", op.symbol()))
}

fn require_numeric(op: &str, v: &Value) -> Result<(), ExprError> {
    if v.prim_type().is_numeric() {
        Ok(())
    } else {
        Err(ExprError::runtime_sde(format!(
            "The '{op}' operator requires numeric operands, but '{v}' has type {}",
            v.prim_type()
        )))
    }
}

pub(crate) fn to_f32(v: &Value) -> f32 {
    match v {
        Value::Float(f) => *f,
        Value::Decimal(d) => f32::from_str(&d.to_string()).unwrap_or(f32::NAN),
        other => other.as_f64().map_or(f32::NAN, |d| d as f32),
    }
}

pub(crate) fn to_f64(v: &Value) -> f64 {
    match v {
        Value::Decimal(d) => f64::from_str(&d.to_string()).unwrap_or(f64::NAN),
        other => other.as_f64().unwrap_or(f64::NAN),
    }
}

/// Applies an arithmetic operator to two atomic values.
pub(crate) fn arithmetic(op: BinaryOp, a: &Value, b: &Value) -> Result<Value, ExprError> {
    require_numeric(op.symbol(), a)?;
    require_numeric(op.symbol(), b)?;
    match promote_numeric(a.prim_type(), b.prim_type()) {
        PrimType::Integer => {
            let (Value::Integer(x), Value::Integer(y)) = (a, b) else { unreachable!() };
            integer_arithmetic(op, x, y)
        }
        PrimType::Decimal => {
            let x = a.as_decimal().expect("numeric value");
            let y = b.as_decimal().expect("numeric value");
            decimal_arithmetic(op, &x, &y)
        }
        PrimType::Float => {
            let (x, y) = (to_f32(a), to_f32(b));
            Ok(match op {
                BinaryOp::Add => Value::Float(x + y),
                BinaryOp::Sub => Value::Float(x - y),
                BinaryOp::Mul => Value::Float(x * y),
                BinaryOp::Div => Value::Float(x / y),
                BinaryOp::Mod => Value::Float(x % y),
                BinaryOp::IDiv => Value::Integer(float_idiv(x as f64, y as f64)?),
                _ => unreachable!("not an arithmetic operator"),
            })
        }
        _ => {
            let (x, y) = (to_f64(a), to_f64(b));
            Ok(match op {
                BinaryOp::Add => Value::Double(x + y),
                BinaryOp::Sub => Value::Double(x - y),
                BinaryOp::Mul => Value::Double(x * y),
                BinaryOp::Div => Value::Double(x / y),
                BinaryOp::Mod => Value::Double(x % y),
                BinaryOp::IDiv => Value::Integer(float_idiv(x, y)?),
                _ => unreachable!("not an arithmetic operator"),
            })
        }
    }
}

fn integer_arithmetic(op: BinaryOp, x: &BigInt, y: &BigInt) -> Result<Value, ExprError> {
    Ok(match op {
        BinaryOp::Add => Value::Integer(x + y),
        BinaryOp::Sub => Value::Integer(x - y),
        BinaryOp::Mul => Value::Integer(x * y),
        BinaryOp::Div => {
            if y.is_zero() {
                return Err(division_by_zero(op));
            }
            Value::Decimal(decimal_div(&BigDecimal::from(x.clone()), &BigDecimal::from(y.clone())))
        }
        BinaryOp::IDiv => {
            if y.is_zero() {
                return Err(division_by_zero(op));
            }
            // BigInt division truncates toward zero, as idiv requires.
            Value::Integer(x / y)
        }
        BinaryOp::Mod => {
            if y.is_zero() {
                return Err(division_by_zero(op));
            }
            // The remainder of a truncating division has the sign of the dividend.
            Value::Integer(x % y)
        }
        _ => unreachable!("not an arithmetic operator"),
    })
}

fn decimal_arithmetic(op: BinaryOp, x: &BigDecimal, y: &BigDecimal) -> Result<Value, ExprError> {
    Ok(match op {
        BinaryOp::Add => Value::Decimal(x + y),
        BinaryOp::Sub => Value::Decimal(x - y),
        BinaryOp::Mul => Value::Decimal(x * y),
        BinaryOp::Div => {
            if y.is_zero() {
                return Err(division_by_zero(op));
            }
            Value::Decimal(decimal_div(x, y))
        }
        BinaryOp::IDiv | BinaryOp::Mod => {
            if y.is_zero() {
                return Err(division_by_zero(op));
            }
            let (xi, yi, scale) = common_scale(x, y);
            if op == BinaryOp::IDiv { Value::Integer(xi / yi) } else { Value::Decimal(BigDecimal::new(xi % yi, scale)) }
        }
        _ => unreachable!("not an arithmetic operator"),
    })
}

/// Writes two decimals as integers with a common scale: `x = xi * 10^-scale` and
/// `y = yi * 10^-scale`.
fn common_scale(x: &BigDecimal, y: &BigDecimal) -> (BigInt, BigInt, i64) {
    let (xi, xs) = x.as_bigint_and_exponent();
    let (yi, ys) = y.as_bigint_and_exponent();
    let scale = xs.max(ys);
    let widen = |i: BigInt, s: i64| -> BigInt {
        let diff = u32::try_from(scale - s).expect("decimal scale difference fits u32");
        i * BigInt::from(10).pow(diff)
    };
    (widen(xi, xs), widen(yi, ys), scale)
}

/// Decimal division rounded to 34 significant digits (half to even).
pub(crate) fn decimal_div(x: &BigDecimal, y: &BigDecimal) -> BigDecimal {
    let q = x / y;
    let q = if q.digits() > DECIMAL_DIVISION_DIGITS {
        q.with_precision_round(NonZeroU64::new(DECIMAL_DIVISION_DIGITS).expect("nonzero"), RoundingMode::HalfEven)
    } else {
        q
    };
    q.normalized()
}

/// `idiv` of floating point numbers (F&O 6.2.5).
fn float_idiv(x: f64, y: f64) -> Result<BigInt, ExprError> {
    if y == 0.0 {
        return Err(division_by_zero(BinaryOp::IDiv));
    }
    if x.is_nan() || y.is_nan() || x.is_infinite() {
        return Err(ExprError::dynamic(format!(
            "The 'idiv' operator (integer division) is not defined for the operands {} and {}",
            dfdl_core::value::format_double(x, false),
            dfdl_core::value::format_double(y, false)
        )));
    }
    Ok(BigInt::from_f64((x / y).trunc()).unwrap_or_default())
}

/// Applies unary `-` or `+` to an atomic value.
pub(crate) fn unary(op: UnaryOp, v: &Value) -> Result<Value, ExprError> {
    let symbol = if op == UnaryOp::Minus { "-" } else { "+" };
    require_numeric(symbol, v)?;
    if op == UnaryOp::Plus {
        return Ok(v.clone());
    }
    Ok(match v {
        Value::Integer(i) => Value::Integer(-i),
        Value::Decimal(d) => Value::Decimal(-d),
        Value::Float(f) => Value::Float(-f),
        Value::Double(d) => Value::Double(-d),
        _ => unreachable!("checked numeric"),
    })
}

/// Compares two atomic values. Values of incompatible types give a dynamic type error.
pub(crate) fn compare(op: CompOp, a: &Value, b: &Value) -> Result<bool, ExprError> {
    let (ta, tb) = (a.prim_type(), b.prim_type());
    let incompatible = || {
        ExprError::runtime_sde(format!(
            "Cannot compare '{a}' of type {ta} with '{b}' of type {tb} using '{}'",
            op.value_keyword()
        ))
    };
    if comparable_class(ta) != comparable_class(tb) {
        return Err(incompatible());
    }
    let ordering = if ta.is_numeric() && matches!(promote_numeric(ta, tb), PrimType::Float | PrimType::Double) {
        match to_f64(a).partial_cmp(&to_f64(b)) {
            Some(o) => o,
            // A comparison with NaN is false, except `ne`.
            None => return Ok(op == CompOp::Ne),
        }
    } else if ta == PrimType::HexBinary {
        return match op {
            CompOp::Eq => Ok(a == b),
            CompOp::Ne => Ok(a != b),
            _ => Err(ExprError::runtime_sde(format!(
                "Values of type xs:hexBinary cannot be ordered with '{}'",
                op.value_keyword()
            ))),
        };
    } else {
        a.compare(b).ok_or_else(incompatible)?
    };
    Ok(match op {
        CompOp::Eq => ordering == Ordering::Equal,
        CompOp::Ne => ordering != Ordering::Equal,
        CompOp::Lt => ordering == Ordering::Less,
        CompOp::Le => ordering != Ordering::Greater,
        CompOp::Gt => ordering == Ordering::Greater,
        CompOp::Ge => ordering != Ordering::Less,
    })
}

/// XPath `fn:round` for doubles: rounds half toward positive infinity.
pub(crate) fn round_f64(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let f = x.floor();
    let r = if x - f >= 0.5 { f + 1.0 } else { f };
    if r == 0.0 && x.is_sign_negative() { -0.0 } else { r }
}

/// XPath `fn:round` for decimals: rounds half toward positive infinity.
pub(crate) fn round_decimal(d: &BigDecimal) -> BigDecimal {
    (d + BigDecimal::new(BigInt::from(5), 1)).with_scale_round(0, RoundingMode::Floor)
}

/// Rounds a decimal half to even at `precision` digits after the decimal point. A
/// negative precision rounds to tens, hundreds, and so on.
pub(crate) fn round_half_even_decimal(d: &BigDecimal, precision: i64) -> BigDecimal {
    d.with_scale_round(precision, RoundingMode::HalfEven)
}

/// Converts an integral decimal to an integer.
pub(crate) fn decimal_to_integer(d: &BigDecimal) -> BigInt {
    d.with_scale_round(0, RoundingMode::Down).as_bigint_and_exponent().0
}

/// Wraps an integer into the value range of a fixed-width integer type, as two's
/// complement arithmetic of that width does.
pub(crate) fn wrap_to_type(v: &BigInt, ty: PrimType) -> BigInt {
    let Some(bits) = ty.fixed_bits() else { return v.clone() };
    let modulus = BigInt::from(1) << bits;
    let m = v.mod_floor(&modulus);
    if !ty.is_unsigned() && m >= (BigInt::from(1) << (bits - 1)) { m - modulus } else { m }
}

/// The big-endian two's complement bytes of `v` in `width` bytes.
pub(crate) fn twos_complement_bytes(v: &BigInt, width: usize) -> Vec<u8> {
    let modulus = BigInt::from(1) << (8 * width);
    let m = v.mod_floor(&modulus);
    let (_, mut bytes) = m.to_bytes_be();
    if m.is_zero() {
        bytes.clear();
    }
    let mut out = vec![0u8; width.saturating_sub(bytes.len())];
    out.extend(bytes);
    out
}

/// The smallest signed fixed-width type (byte, short, int or long) that holds `v`.
pub(crate) fn smallest_signed_type(v: &BigInt) -> Option<PrimType> {
    let i = v.to_i64()?;
    Some(if i8::try_from(i).is_ok() {
        PrimType::Byte
    } else if i16::try_from(i).is_ok() {
        PrimType::Short
    } else if i32::try_from(i).is_ok() {
        PrimType::Int
    } else {
        PrimType::Long
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(s: &str) -> Value {
        Value::Decimal(BigDecimal::from_str(s).unwrap())
    }

    #[test]
    fn integer_division_gives_decimal() {
        let v = arithmetic(BinaryOp::Div, &Value::int(5), &Value::int(2)).unwrap();
        assert_eq!(v, dec("2.5"));
        let v = arithmetic(BinaryOp::Div, &Value::int(45), &Value::int(1600)).unwrap();
        assert_eq!(v.to_string(), "0.028125");
        let v = arithmetic(BinaryOp::Div, &Value::int(1), &Value::int(3)).unwrap();
        assert_eq!(v.to_string(), format!("0.{}", "3".repeat(34)));
    }

    #[test]
    fn idiv_and_mod_truncate() {
        assert_eq!(arithmetic(BinaryOp::IDiv, &Value::int(-7), &Value::int(2)).unwrap(), Value::int(-3));
        assert_eq!(arithmetic(BinaryOp::Mod, &Value::int(-7), &Value::int(2)).unwrap(), Value::int(-1));
        assert_eq!(arithmetic(BinaryOp::Mod, &dec("10.5"), &dec("3")).unwrap(), dec("1.5"));
        assert_eq!(arithmetic(BinaryOp::IDiv, &dec("10.5"), &dec("3")).unwrap(), Value::int(3));
        assert_eq!(arithmetic(BinaryOp::IDiv, &Value::Double(5.0), &Value::Double(2.0)).unwrap(), Value::int(2));
        assert_eq!(arithmetic(BinaryOp::Mod, &Value::Double(10.5), &Value::Double(3.0)).unwrap(), Value::Double(1.5));
    }

    #[test]
    fn division_by_zero_errors() {
        for (a, b) in [(Value::int(5), Value::int(0)), (dec("5"), dec("0"))] {
            for op in [BinaryOp::Div, BinaryOp::IDiv, BinaryOp::Mod] {
                let e = arithmetic(op, &a, &b).unwrap_err();
                assert_eq!(e.kind, crate::ExprErrorKind::Dynamic);
                assert!(e.message.contains("by zero"));
            }
        }
        assert!(arithmetic(BinaryOp::IDiv, &Value::Double(5.0), &Value::Double(0.0)).is_err());
        assert!(arithmetic(BinaryOp::IDiv, &Value::Double(f64::NAN), &Value::Double(2.0)).is_err());
        assert!(arithmetic(BinaryOp::IDiv, &Value::Double(f64::INFINITY), &Value::Double(2.0)).is_err());
        assert_eq!(
            arithmetic(BinaryOp::IDiv, &Value::Double(5.0), &Value::Double(f64::INFINITY)).unwrap(),
            Value::int(0)
        );
        assert_eq!(
            arithmetic(BinaryOp::Div, &Value::Double(5.0), &Value::Double(0.0)).unwrap(),
            Value::Double(f64::INFINITY)
        );
    }

    #[test]
    fn promotion() {
        assert_eq!(arithmetic(BinaryOp::Add, &Value::int(1), &dec("0.5")).unwrap(), dec("1.5"));
        assert_eq!(arithmetic(BinaryOp::Add, &Value::int(1), &Value::Float(0.5)).unwrap(), Value::Float(1.5));
        assert_eq!(arithmetic(BinaryOp::Mul, &Value::Float(2.0), &Value::Double(0.25)).unwrap(), Value::Double(0.5));
        assert!(arithmetic(BinaryOp::Add, &Value::int(1), &Value::String("1".into())).is_err());
    }

    #[test]
    fn comparisons() {
        assert!(compare(CompOp::Eq, &Value::int(1), &dec("1.0")).unwrap());
        assert!(compare(CompOp::Lt, &Value::int(1), &Value::Double(1.5)).unwrap());
        assert!(!compare(CompOp::Eq, &Value::Double(f64::NAN), &Value::Double(f64::NAN)).unwrap());
        assert!(compare(CompOp::Ne, &Value::Double(f64::NAN), &Value::Double(f64::NAN)).unwrap());
        assert!(compare(CompOp::Lt, &Value::String("abc".into()), &Value::String("abd".into())).unwrap());
        assert!(compare(CompOp::Lt, &Value::Boolean(false), &Value::Boolean(true)).unwrap());
        assert!(compare(CompOp::Eq, &Value::String("1".into()), &Value::int(1)).is_err());
        assert!(compare(CompOp::Lt, &Value::HexBinary(vec![1]), &Value::HexBinary(vec![2])).is_err());
    }

    #[test]
    fn rounding() {
        assert_eq!(round_f64(2.5), 3.0);
        assert_eq!(round_f64(-2.5), -2.0);
        assert_eq!(round_f64(0.49999999999999994), 0.0);
        assert_eq!(round_decimal(&BigDecimal::from_str("-2.5").unwrap()), BigDecimal::from(-2));
        assert_eq!(round_decimal(&BigDecimal::from_str("0.125").unwrap()), BigDecimal::from(0));
        assert_eq!(round_half_even_decimal(&BigDecimal::from_str("2.5").unwrap(), 0), BigDecimal::from(2));
        assert_eq!(round_half_even_decimal(&BigDecimal::from(12450), -2), BigDecimal::from(12400));
    }

    #[test]
    fn bit_helpers() {
        assert_eq!(wrap_to_type(&BigInt::from(256), PrimType::UnsignedByte), BigInt::from(0));
        assert_eq!(wrap_to_type(&BigInt::from(128), PrimType::Byte), BigInt::from(-128));
        assert_eq!(twos_complement_bytes(&BigInt::from(-2084), 2), vec![0xF7, 0xDC]);
        assert_eq!(twos_complement_bytes(&BigInt::from(208), 2), vec![0x00, 0xD0]);
        assert_eq!(twos_complement_bytes(&BigInt::from(0), 1), vec![0x00]);
        assert_eq!(smallest_signed_type(&BigInt::from(208)), Some(PrimType::Short));
        assert_eq!(smallest_signed_type(&BigInt::from(32768)), Some(PrimType::Int));
    }
}
