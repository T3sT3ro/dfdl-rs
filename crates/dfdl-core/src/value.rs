//! Typed logical values of the DFDL infoset and of the expression language.
//!
//! DFDL uses a subset of the XML Schema built-in simple types (spec section 5.1).
//! [`PrimType`] names those types; [`Value`] holds a value of one of them.

use bigdecimal::BigDecimal;
use num_bigint::BigInt;
use num_traits::{Signed, ToPrimitive, Zero};
use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

/// The XML Schema primitive and built-in derived types that DFDL allows (spec 5.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PrimType {
    String,
    Boolean,
    Decimal,
    Float,
    Double,
    Integer,
    Long,
    Int,
    Short,
    Byte,
    NonNegativeInteger,
    UnsignedLong,
    UnsignedInt,
    UnsignedShort,
    UnsignedByte,
    HexBinary,
    AnyUri,
    Date,
    Time,
    DateTime,
}

impl PrimType {
    /// Maps an XSD local name (in the XML Schema namespace) to a type.
    pub fn from_xsd_name(local: &str) -> Option<PrimType> {
        use PrimType::*;
        Some(match local {
            "string" => String,
            "boolean" => Boolean,
            "decimal" => Decimal,
            "float" => Float,
            "double" => Double,
            "integer" => Integer,
            "long" => Long,
            "int" => Int,
            "short" => Short,
            "byte" => Byte,
            "nonNegativeInteger" => NonNegativeInteger,
            "unsignedLong" => UnsignedLong,
            "unsignedInt" => UnsignedInt,
            "unsignedShort" => UnsignedShort,
            "unsignedByte" => UnsignedByte,
            "hexBinary" => HexBinary,
            "anyURI" => AnyUri,
            "date" => Date,
            "time" => Time,
            "dateTime" => DateTime,
            _ => return None,
        })
    }

    pub fn xsd_name(self) -> &'static str {
        use PrimType::*;
        match self {
            String => "string",
            Boolean => "boolean",
            Decimal => "decimal",
            Float => "float",
            Double => "double",
            Integer => "integer",
            Long => "long",
            Int => "int",
            Short => "short",
            Byte => "byte",
            NonNegativeInteger => "nonNegativeInteger",
            UnsignedLong => "unsignedLong",
            UnsignedInt => "unsignedInt",
            UnsignedShort => "unsignedShort",
            UnsignedByte => "unsignedByte",
            HexBinary => "hexBinary",
            AnyUri => "anyURI",
            Date => "date",
            Time => "time",
            DateTime => "dateTime",
        }
    }

    /// True for xs:integer and all types derived from it.
    pub fn is_integer(self) -> bool {
        use PrimType::*;
        matches!(
            self,
            Integer
                | Long
                | Int
                | Short
                | Byte
                | NonNegativeInteger
                | UnsignedLong
                | UnsignedInt
                | UnsignedShort
                | UnsignedByte
        )
    }

    pub fn is_unsigned(self) -> bool {
        use PrimType::*;
        matches!(self, NonNegativeInteger | UnsignedLong | UnsignedInt | UnsignedShort | UnsignedByte)
    }

    /// True for the numeric types: integers, decimal, float and double.
    pub fn is_numeric(self) -> bool {
        self.is_integer() || matches!(self, PrimType::Decimal | PrimType::Float | PrimType::Double)
    }

    pub fn is_calendar(self) -> bool {
        matches!(self, PrimType::Date | PrimType::Time | PrimType::DateTime)
    }

    /// The width in bits of fixed-size integer types, or `None` for unbounded ones.
    pub fn fixed_bits(self) -> Option<u32> {
        use PrimType::*;
        match self {
            Long | UnsignedLong => Some(64),
            Int | UnsignedInt => Some(32),
            Short | UnsignedShort => Some(16),
            Byte | UnsignedByte => Some(8),
            Float => Some(32),
            Double => Some(64),
            _ => None,
        }
    }

    /// The inclusive value range of a bounded integer type.
    pub fn integer_range(self) -> Option<(BigInt, Option<BigInt>)> {
        use PrimType::*;
        let r = |lo: i128, hi: i128| Some((BigInt::from(lo), Some(BigInt::from(hi))));
        match self {
            Long => r(i64::MIN as i128, i64::MAX as i128),
            Int => r(i32::MIN as i128, i32::MAX as i128),
            Short => r(i16::MIN as i128, i16::MAX as i128),
            Byte => r(i8::MIN as i128, i8::MAX as i128),
            UnsignedLong => r(0, u64::MAX as i128),
            UnsignedInt => r(0, u32::MAX as i128),
            UnsignedShort => r(0, u16::MAX as i128),
            UnsignedByte => r(0, u8::MAX as i128),
            NonNegativeInteger => Some((BigInt::zero(), None)),
            _ => None,
        }
    }
}

impl fmt::Display for PrimType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "xs:{}", self.xsd_name())
    }
}

/// A date, a time, or a date with a time, as used by xs:date, xs:time and xs:dateTime.
///
/// Fields that do not apply to the type are zero (for example, the time fields of a date).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct Calendar {
    pub year: i64,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    /// Fractional seconds in nanoseconds.
    pub nanos: u32,
    /// Time zone offset from UTC in minutes, if the value has a time zone.
    pub tz_minutes: Option<i32>,
}

/// Reads one field of an XML Schema date or time. A year has at least four digits and the
/// other fields have exactly two.
fn field<T: std::str::FromStr>(v: Option<&str>, what: &str) -> Result<T, String> {
    let v = v.unwrap_or_default();
    let (ok, count) = if what == "year" { (v.len() >= 4, "at least four") } else { (v.len() == 2, "two") };
    if !ok || !v.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("the {what} must have {count} digits, not '{v}'"));
    }
    v.parse().map_err(|_| format!("the {what} '{v}' is too large"))
}

impl Calendar {
    fn fmt_date(&self, out: &mut String) {
        use std::fmt::Write;
        if self.year < 0 {
            let _ = write!(out, "-{:04}-{:02}-{:02}", -self.year, self.month, self.day);
        } else {
            let _ = write!(out, "{:04}-{:02}-{:02}", self.year, self.month, self.day);
        }
    }

    fn fmt_time(&self, out: &mut String) {
        use std::fmt::Write;
        let _ = write!(out, "{:02}:{:02}:{:02}", self.hour, self.minute, self.second);
        if self.nanos != 0 {
            let frac = format!("{:09}", self.nanos);
            let _ = write!(out, ".{}", frac.trim_end_matches('0'));
        }
    }

    fn fmt_tz(&self, out: &mut String) {
        use std::fmt::Write;
        if let Some(tz) = self.tz_minutes {
            if tz == 0 {
                out.push('Z');
            } else {
                let sign = if tz < 0 { '-' } else { '+' };
                let a = tz.abs();
                let _ = write!(out, "{sign}{:02}:{:02}", a / 60, a % 60);
            }
        }
    }

    /// Parses the time zone suffix of an XSD lexical calendar value; returns the rest of the text.
    fn split_tz(s: &str) -> Result<(&str, Option<i32>), String> {
        if let Some(rest) = s.strip_suffix('Z') {
            return Ok((rest, Some(0)));
        }
        if s.len() >= 6 {
            let (head, tail) = s.split_at(s.len() - 6);
            let b = tail.as_bytes();
            if (b[0] == b'+' || b[0] == b'-') && b[3] == b':' {
                let h: i32 = tail[1..3].parse().map_err(|_| "bad time zone".to_string())?;
                let m: i32 = tail[4..6].parse().map_err(|_| "bad time zone".to_string())?;
                let v = h * 60 + m;
                return Ok((head, Some(if b[0] == b'-' { -v } else { v })));
            }
        }
        Ok((s, None))
    }

    fn parse_date_part(s: &str, c: &mut Calendar) -> Result<(), String> {
        let (neg, s) = match s.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, s),
        };
        let mut it = s.splitn(3, '-');
        let y: i64 = field(it.next(), "year")?;
        let m: u8 = field(it.next(), "month")?;
        let d: u8 = field(it.next(), "day")?;
        if !(1..=12).contains(&m) {
            return Err(format!("the month {m} is not in the valid range 1 to 12"));
        }
        let last = days_in_month(if neg { -y } else { y }, m);
        if d == 0 || d > last {
            return Err(format!("the day {d} is not in the valid range 1 to {last}"));
        }
        c.year = if neg { -y } else { y };
        c.month = m;
        c.day = d;
        Ok(())
    }

    fn parse_time_part(s: &str, c: &mut Calendar) -> Result<(), String> {
        let mut it = s.splitn(3, ':');
        let h: u8 = field(it.next(), "hour")?;
        let mi: u8 = field(it.next(), "minute")?;
        let sec = it.next().unwrap_or_default();
        let (whole, frac) = sec.split_once('.').unwrap_or((sec, ""));
        let se: u8 = field(Some(whole), "second")?;
        let mut nanos = 0u32;
        if !frac.is_empty() {
            if !frac.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("the fractional seconds '{frac}' must only have digits"));
            }
            let f9: String = frac.chars().chain(std::iter::repeat('0')).take(9).collect();
            nanos = f9.parse().map_err(|_| "bad fractional seconds")?;
        }
        for (what, v, max) in [("hour", h, 24), ("minute", mi, 59), ("second", se, 60)] {
            if v > max {
                return Err(format!("the {what} {v} is not in the valid range 0 to {max}"));
            }
        }
        c.hour = h;
        c.minute = mi;
        c.second = se;
        c.nanos = nanos;
        Ok(())
    }

    /// Nanoseconds since 1970-01-01T00:00:00Z. A value without a time zone counts as UTC.
    pub fn unix_nanos(&self) -> i128 {
        let days = days_from_civil(self.year, self.month as u32, self.day as u32);
        let secs = days * 86_400 + self.hour as i64 * 3600 + self.minute as i64 * 60 + self.second as i64
            - self.tz_minutes.unwrap_or(0) as i64 * 60;
        secs as i128 * 1_000_000_000 + self.nanos as i128
    }

    /// Adds a number of seconds and nanoseconds; the time zone stays the same.
    pub fn plus_seconds(&self, secs: i64, nanos: u32) -> Calendar {
        let days = days_from_civil(self.year, self.month as u32, self.day as u32);
        let n = self.nanos as i64 + nanos as i64;
        let total = days * 86_400
            + self.hour as i64 * 3600
            + self.minute as i64 * 60
            + self.second as i64
            + secs
            + n / 1_000_000_000;
        let (d, r) = (total.div_euclid(86_400), total.rem_euclid(86_400));
        let (year, month, day) = civil_from_days(d);
        Calendar {
            year,
            month,
            day,
            hour: (r / 3600) as u8,
            minute: (r % 3600 / 60) as u8,
            second: (r % 60) as u8,
            nanos: (n % 1_000_000_000) as u32,
            tz_minutes: self.tz_minutes,
        }
    }

    pub fn parse_date(s: &str) -> Result<Calendar, String> {
        let (body, tz) = Self::split_tz(s.trim())?;
        let mut c = Calendar { tz_minutes: tz, ..Default::default() };
        Self::parse_date_part(body, &mut c)?;
        Ok(c)
    }

    pub fn parse_time(s: &str) -> Result<Calendar, String> {
        let (body, tz) = Self::split_tz(s.trim())?;
        let mut c = Calendar { tz_minutes: tz, ..Default::default() };
        Self::parse_time_part(body, &mut c)?;
        Ok(c)
    }

    pub fn parse_date_time(s: &str) -> Result<Calendar, String> {
        let (body, tz) = Self::split_tz(s.trim())?;
        let (d, t) = body.split_once('T').ok_or("missing 'T' in dateTime")?;
        let mut c = Calendar { tz_minutes: tz, ..Default::default() };
        Self::parse_date_part(d, &mut c)?;
        Self::parse_time_part(t, &mut c)?;
        Ok(c)
    }
}

/// Number of days in a month of the proleptic Gregorian calendar.
pub fn days_in_month(year: i64, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

/// A typed logical value.
///
/// All integer types share the [`Value::Integer`] variant; the declared type of the
/// element (kept in the schema IR) gives the exact XSD type and its range.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    String(String),
    Boolean(bool),
    Integer(BigInt),
    Decimal(BigDecimal),
    Float(f32),
    Double(f64),
    HexBinary(Vec<u8>),
    AnyUri(String),
    Date(Calendar),
    Time(Calendar),
    DateTime(Calendar),
}

impl Value {
    /// The most general type of this value.
    pub fn prim_type(&self) -> PrimType {
        match self {
            Value::String(_) => PrimType::String,
            Value::Boolean(_) => PrimType::Boolean,
            Value::Integer(_) => PrimType::Integer,
            Value::Decimal(_) => PrimType::Decimal,
            Value::Float(_) => PrimType::Float,
            Value::Double(_) => PrimType::Double,
            Value::HexBinary(_) => PrimType::HexBinary,
            Value::AnyUri(_) => PrimType::AnyUri,
            Value::Date(_) => PrimType::Date,
            Value::Time(_) => PrimType::Time,
            Value::DateTime(_) => PrimType::DateTime,
        }
    }

    pub fn int(v: impl Into<BigInt>) -> Value {
        Value::Integer(v.into())
    }

    pub fn as_bigint(&self) -> Option<BigInt> {
        match self {
            Value::Integer(i) => Some(i.clone()),
            Value::Decimal(d) if d.is_integer() => d.with_scale(0).as_bigint_and_exponent().0.into(),
            Value::Double(d) if d.fract() == 0.0 && d.is_finite() => BigInt::from_str(&format!("{d:.0}")).ok(),
            Value::Float(d) if d.fract() == 0.0 && d.is_finite() => BigInt::from_str(&format!("{d:.0}")).ok(),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.as_bigint().and_then(|b| b.to_i64())
    }

    pub fn as_u64(&self) -> Option<u64> {
        self.as_bigint().and_then(|b| b.to_u64())
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Integer(i) => i.to_f64(),
            Value::Decimal(d) => d.to_f64(),
            Value::Float(f) => Some(*f as f64),
            Value::Double(d) => Some(*d),
            _ => None,
        }
    }

    pub fn as_decimal(&self) -> Option<BigDecimal> {
        match self {
            Value::Integer(i) => Some(BigDecimal::from(i.clone())),
            Value::Decimal(d) => Some(d.clone()),
            Value::Float(f) if f.is_finite() => BigDecimal::from_str(&format!("{f}")).ok(),
            Value::Double(d) if d.is_finite() => BigDecimal::from_str(&format!("{d}")).ok(),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) | Value::AnyUri(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Boolean(b) => Some(*b),
            _ => None,
        }
    }

    /// The canonical XML lexical form of the value, as written to an XML infoset.
    pub fn to_canonical_string(&self) -> String {
        match self {
            Value::String(s) | Value::AnyUri(s) => s.clone(),
            Value::Boolean(b) => b.to_string(),
            Value::Integer(i) => i.to_string(),
            Value::Decimal(d) => format_decimal(d),
            Value::Float(f) => format_double(*f as f64, true),
            Value::Double(d) => format_double(*d, false),
            Value::HexBinary(b) => hex_upper(b),
            Value::Date(c) => {
                let mut s = String::new();
                c.fmt_date(&mut s);
                c.fmt_tz(&mut s);
                s
            }
            Value::Time(c) => {
                let mut s = String::new();
                c.fmt_time(&mut s);
                c.fmt_tz(&mut s);
                s
            }
            Value::DateTime(c) => {
                let mut s = String::new();
                c.fmt_date(&mut s);
                s.push('T');
                c.fmt_time(&mut s);
                c.fmt_tz(&mut s);
                s
            }
        }
    }

    /// Parses the XML Schema lexical form of a value of the given type.
    ///
    /// This is what xs:* constructor functions, XSD default values and the XML infoset reader use.
    /// The range of bounded integer types is checked.
    pub fn parse_lexical(ty: PrimType, s: &str) -> Result<Value, String> {
        let t = s.trim();
        let v = match ty {
            PrimType::String => Value::String(s.to_string()),
            PrimType::AnyUri => Value::AnyUri(t.to_string()),
            PrimType::Boolean => match t {
                "true" | "1" => Value::Boolean(true),
                "false" | "0" => Value::Boolean(false),
                _ => return Err(not_valid(s, ty)),
            },
            ty if ty.is_integer() => {
                let digits = t.strip_prefix('+').unwrap_or(t);
                let i = BigInt::from_str(digits).map_err(|_| not_valid(s, ty))?;
                check_integer_range(ty, &i)?;
                Value::Integer(i)
            }
            PrimType::Decimal => {
                if t.contains(['e', 'E']) || t.is_empty() {
                    return Err(not_valid(s, ty));
                }
                let d = BigDecimal::from_str(t.strip_prefix('+').unwrap_or(t)).map_err(|_| not_valid(s, ty))?;
                Value::Decimal(d)
            }
            PrimType::Float => Value::Float(parse_xsd_double(t).ok_or_else(|| not_valid(s, ty))? as f32),
            PrimType::Double => Value::Double(parse_xsd_double(t).ok_or_else(|| not_valid(s, ty))?),
            PrimType::HexBinary => {
                Value::HexBinary(parse_hex(t).ok_or_else(|| format!("{}: {}", not_valid(s, ty), hex_problem(t)))?)
            }
            PrimType::Date | PrimType::Time | PrimType::DateTime => {
                let fail = |m: String| format!("Failed to convert \"{s}\" to {ty}: {m}");
                match ty {
                    PrimType::Date => Value::Date(Calendar::parse_date(t).map_err(fail)?),
                    PrimType::Time => Value::Time(Calendar::parse_time(t).map_err(fail)?),
                    _ => Value::DateTime(Calendar::parse_date_time(t).map_err(fail)?),
                }
            }
            _ => unreachable!(),
        };
        Ok(v)
    }

    /// Converts a value to the given type, following XPath casting rules where they make sense.
    pub fn cast_to(&self, ty: PrimType) -> Result<Value, String> {
        let fail = || format!("Cannot convert '{}' ({}) to {}", self.to_canonical_string(), self.prim_type(), ty);
        match (self, ty) {
            (Value::String(s) | Value::AnyUri(s), _) => {
                if ty == PrimType::String {
                    return Ok(Value::String(s.clone()));
                }
                Value::parse_lexical(ty, s)
            }
            (_, PrimType::String) => Ok(Value::String(self.to_canonical_string())),
            (_, PrimType::AnyUri) => Ok(Value::AnyUri(self.to_canonical_string())),
            (Value::Boolean(b), t) if t.is_numeric() => Value::Integer(BigInt::from(*b as u8)).cast_to(t),
            (Value::Boolean(b), PrimType::Boolean) => Ok(Value::Boolean(*b)),
            (v, PrimType::Boolean) if v.prim_type().is_numeric() => {
                let f = v.as_f64().ok_or_else(fail)?;
                Ok(Value::Boolean(f != 0.0 && !f.is_nan()))
            }
            (v, t) if t.is_integer() && v.prim_type().is_numeric() => {
                let i = match v {
                    Value::Integer(i) => i.clone(),
                    Value::Decimal(d) => {
                        d.with_scale_round(0, bigdecimal::RoundingMode::Down).as_bigint_and_exponent().0
                    }
                    Value::Float(_) | Value::Double(_) => {
                        let f = v.as_f64().ok_or_else(fail)?;
                        if !f.is_finite() {
                            return Err(fail());
                        }
                        BigInt::from_str(&format!("{:.0}", f.trunc())).map_err(|_| fail())?
                    }
                    _ => return Err(fail()),
                };
                check_integer_range(t, &i)?;
                Ok(Value::Integer(i))
            }
            (v, PrimType::Decimal) if v.prim_type().is_numeric() => v.as_decimal().map(Value::Decimal).ok_or_else(fail),
            (v, PrimType::Double) if v.prim_type().is_numeric() => match v {
                Value::Decimal(d) => Ok(Value::Double(f64::from_str(&d.to_string()).map_err(|_| fail())?)),
                _ => v.as_f64().map(Value::Double).ok_or_else(fail),
            },
            (v, PrimType::Float) if v.prim_type().is_numeric() => match v {
                Value::Decimal(d) => Ok(Value::Float(f32::from_str(&d.to_string()).map_err(|_| fail())?)),
                _ => v.as_f64().map(|f| Value::Float(f as f32)).ok_or_else(fail),
            },
            (Value::HexBinary(b), PrimType::HexBinary) => Ok(Value::HexBinary(b.clone())),
            (Value::Date(c), PrimType::Date) => Ok(Value::Date(c.clone())),
            (Value::Time(c), PrimType::Time) => Ok(Value::Time(c.clone())),
            (Value::DateTime(c), PrimType::DateTime) => Ok(Value::DateTime(c.clone())),
            (Value::DateTime(c), PrimType::Date) => {
                Ok(Value::Date(Calendar { hour: 0, minute: 0, second: 0, nanos: 0, ..c.clone() }))
            }
            (Value::DateTime(c), PrimType::Time) => {
                Ok(Value::Time(Calendar { year: 0, month: 0, day: 0, ..c.clone() }))
            }
            (Value::Date(c), PrimType::DateTime) => Ok(Value::DateTime(c.clone())),
            (Value::Time(_), PrimType::Date | PrimType::DateTime) | (Value::Date(_), PrimType::Time) => {
                Err(format!("Casting from {} to {ty} can never succeed", self.prim_type()))
            }
            _ => Err(fail()),
        }
    }

    /// Compares two values of comparable types. Returns `None` if they are not comparable.
    pub fn compare(&self, other: &Value) -> Option<Ordering> {
        use Value::*;
        match (self, other) {
            (String(a) | AnyUri(a), String(b) | AnyUri(b)) => Some(a.cmp(b)),
            (Boolean(a), Boolean(b)) => Some(a.cmp(b)),
            (Integer(a), Integer(b)) => Some(a.cmp(b)),
            (HexBinary(a), HexBinary(b)) => Some(a.cmp(b)),
            (Float(_) | Double(_), _) | (_, Float(_) | Double(_))
                if self.prim_type().is_numeric() && other.prim_type().is_numeric() =>
            {
                self.as_f64()?.partial_cmp(&other.as_f64()?)
            }
            (a, b) if a.prim_type().is_numeric() && b.prim_type().is_numeric() => {
                Some(a.as_decimal()?.cmp(&b.as_decimal()?))
            }
            (Date(a), Date(b)) | (Time(a), Time(b)) | (DateTime(a), DateTime(b)) => {
                Some(calendar_key(a).cmp(&calendar_key(b)))
            }
            _ => None,
        }
    }
}

/// A sort key for calendars that normalizes the time zone to UTC (missing zone = UTC).
fn calendar_key(c: &Calendar) -> (i64, i64) {
    let days = days_from_civil(c.year, c.month.max(1) as u32, c.day.max(1) as u32);
    let secs = c.hour as i64 * 3600 + c.minute as i64 * 60 + c.second as i64 - c.tz_minutes.unwrap_or(0) as i64 * 60;
    let total = days * 86400 + secs;
    (total, c.nanos as i64)
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// The proleptic Gregorian date for a count of days since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u8, u8) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Checks that an integer fits the value space of an integer type.
pub fn check_integer_range(ty: PrimType, i: &BigInt) -> Result<(), String> {
    if let Some((lo, hi)) = ty.integer_range()
        && (i < &lo || hi.as_ref().is_some_and(|h| i > h))
    {
        return Err(format!("{}, because it is out of range for type {ty}", not_valid(&i.to_string(), ty)));
    }
    Ok(())
}

/// The error for a lexical form that is not a value of a type.
fn not_valid(s: &str, ty: PrimType) -> String {
    if ty == PrimType::Boolean {
        // The lexical forms of xs:boolean (XML Schema 1.0 part 2, 3.2.2.1).
        return format!("Cannot convert '{s}' to {ty}: it must be one of 0, 1, true or false");
    }
    format!("Cannot convert '{s}' to {ty}: it is not a valid {ty}")
}

/// Formats a decimal in plain notation without trailing fractional zeros.
pub fn format_decimal(d: &BigDecimal) -> String {
    if d.is_zero() {
        return "0".into();
    }
    let n = d.normalized();
    let (digits, scale) = n.as_bigint_and_exponent();
    let neg = digits.is_negative();
    let mut s = digits.abs().to_string();
    let out = if scale <= 0 {
        s.extend(std::iter::repeat_n('0', (-scale) as usize));
        s
    } else {
        let scale = scale as usize;
        if s.len() <= scale {
            let zeros = "0".repeat(scale - s.len());
            format!("0.{zeros}{s}")
        } else {
            let (a, b) = s.split_at(s.len() - scale);
            format!("{a}.{b}")
        }
    };
    if neg { format!("-{out}") } else { out }
}

/// Formats a float or double like Java's `Double.toString`, which Daffodil uses for infosets.
pub fn format_double(v: f64, is_float: bool) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    // Shortest representation that round-trips.
    let repr = if is_float { format!("{:e}", v as f32) } else { format!("{v:e}") };
    let (mant, exp) = repr.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let mant = mant.trim_start_matches('-');
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let sign = if neg { "-" } else { "" };
    let a = v.abs();
    if (1e-3..1e7).contains(&a) {
        // plain notation
        let point = exp + 1; // position of decimal point within digits
        let s = if point <= 0 {
            format!("0.{}{}", "0".repeat((-point) as usize), digits)
        } else if point as usize >= digits.len() {
            format!("{}{}.0", digits, "0".repeat(point as usize - digits.len()))
        } else {
            format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
        };
        format!("{sign}{s}")
    } else {
        let frac = if digits.len() > 1 { &digits[1..] } else { "0" };
        format!("{sign}{}.{}E{}", &digits[..1], frac, exp)
    }
}

/// Parses an xs:double lexical value (accepts INF, -INF, NaN and Java-style Infinity).
pub fn parse_xsd_double(t: &str) -> Option<f64> {
    match t {
        "INF" | "+INF" | "Infinity" | "+Infinity" => Some(f64::INFINITY),
        "-INF" | "-Infinity" => Some(f64::NEG_INFINITY),
        "NaN" => Some(f64::NAN),
        _ => {
            if t.is_empty() || t.contains(|c: char| c.is_ascii_alphabetic() && c != 'e' && c != 'E') {
                return None;
            }
            f64::from_str(t).ok()
        }
    }
}

pub fn hex_upper(b: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        s.push(HEX[(x >> 4) as usize] as char);
        s.push(HEX[(x & 15) as usize] as char);
    }
    s
}

pub fn parse_hex(t: &str) -> Option<Vec<u8>> {
    let t: String = t.chars().filter(|c| !c.is_whitespace()).collect();
    if !t.len().is_multiple_of(2) {
        return None;
    }
    (0..t.len()).step_by(2).map(|i| u8::from_str_radix(&t[i..i + 2], 16).ok()).collect()
}

/// Why text that `parse_hex` rejects is not hexadecimal.
fn hex_problem(t: &str) -> &'static str {
    if t.chars().filter(|c| !c.is_whitespace()).count() % 2 != 0 {
        "it must have an even number of characters"
    } else {
        "each hex character must be 0-9, a-f or A-F"
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_canonical_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_format_like_java() {
        assert_eq!(format_double(1.5, false), "1.5");
        assert_eq!(format_double(100.0, false), "100.0");
        assert_eq!(format_double(1e10, false), "1.0E10");
        assert_eq!(format_double(0.0001, false), "1.0E-4");
        assert_eq!(format_double(-2.25e-5, false), "-2.25E-5");
        assert_eq!(format_double(3.4028235e38, true), "3.4028235E38");
    }

    #[test]
    fn decimals_are_plain() {
        assert_eq!(format_decimal(&BigDecimal::from_str("1.500").unwrap()), "1.5");
        assert_eq!(format_decimal(&BigDecimal::from_str("1E+3").unwrap()), "1000");
        assert_eq!(format_decimal(&BigDecimal::from_str("-0.0012").unwrap()), "-0.0012");
    }

    #[test]
    fn integer_ranges() {
        assert!(Value::parse_lexical(PrimType::Byte, "127").is_ok());
        assert!(Value::parse_lexical(PrimType::Byte, "128").is_err());
        assert!(Value::parse_lexical(PrimType::UnsignedInt, "-1").is_err());
    }

    #[test]
    fn calendars_round_trip() {
        let v = Value::parse_lexical(PrimType::DateTime, "2020-02-29T13:01:02.5-05:00").unwrap();
        assert_eq!(v.to_canonical_string(), "2020-02-29T13:01:02.5-05:00");
        let d = days_from_civil(2000, 3, 1);
        assert_eq!(civil_from_days(d), (2000, 3, 1));
    }
}
