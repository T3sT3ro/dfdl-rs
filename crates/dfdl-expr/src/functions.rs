//! The function library (spec 18.5): XSD and DFDL constructors, the XPath functions that
//! DFDL allows, the DFDL functions, and the common Daffodil extensions (`dfdlx:`).

use crate::ast::{Axis, Expr, Func, FunctionCall, NodeTest};
use crate::eval::{EmptyPaths, Evaluator, Item, Seq};
use crate::{Context, ExprError, ops};
use bigdecimal::{BigDecimal, RoundingMode};
use dfdl_core::qname::ns;
use dfdl_core::value::check_integer_range;
use dfdl_core::{Calendar, PrimType, Value};
use num_bigint::BigInt;
use num_traits::ToPrimitive;
use std::str::FromStr;

/// The farthest that `dfdlx:lookAhead` may read past the current position, in bits. Daffodil
/// has the same limit.
const LOOK_AHEAD_LIMIT: u64 = 512;
use std::sync::OnceLock;

impl Func {
    /// Finds the function with an expanded name.
    pub fn lookup(namespace: &str, local: &str) -> Option<Func> {
        use Func::*;
        Some(match namespace {
            ns::XSD => XsConstructor(PrimType::from_xsd_name(local)?),
            ns::FN => match local {
                "true" => True,
                "false" => False,
                "not" => Not,
                "boolean" => Boolean,
                "abs" => Abs,
                "ceiling" => Ceiling,
                "floor" => Floor,
                "round" => Round,
                "round-half-to-even" => RoundHalfToEven,
                "concat" => Concat,
                "substring" => Substring,
                "string-length" => StringLength,
                "upper-case" => UpperCase,
                "lower-case" => LowerCase,
                "contains" => Contains,
                "starts-with" => StartsWith,
                "ends-with" => EndsWith,
                "substring-before" => SubstringBefore,
                "substring-after" => SubstringAfter,
                "string" => String,
                "data" => Data,
                "year-from-dateTime" => YearFromDateTime,
                "month-from-dateTime" => MonthFromDateTime,
                "day-from-dateTime" => DayFromDateTime,
                "hours-from-dateTime" => HoursFromDateTime,
                "minutes-from-dateTime" => MinutesFromDateTime,
                "seconds-from-dateTime" => SecondsFromDateTime,
                "year-from-date" => YearFromDate,
                "month-from-date" => MonthFromDate,
                "day-from-date" => DayFromDate,
                "hours-from-time" => HoursFromTime,
                "minutes-from-time" => MinutesFromTime,
                "seconds-from-time" => SecondsFromTime,
                "dateTime" => DateTime,
                "empty" => Empty,
                "exists" => Exists,
                "exactly-one" => ExactlyOne,
                "count" => Count,
                "local-name" => LocalName,
                "name" => Name,
                "namespace-uri" => NamespaceUri,
                "nilled" => Nilled,
                "error" => Error,
                _ => return None,
            },
            ns::DFDL => match local {
                "byte" | "unsignedByte" | "short" | "unsignedShort" | "int" | "unsignedInt" | "long"
                | "unsignedLong" | "hexBinary" => DfdlConstructor(PrimType::from_xsd_name(local)?),
                "occursIndex" => OccursIndex,
                "valueLength" => ValueLength,
                "contentLength" => ContentLength,
                "checkConstraints" => CheckConstraints,
                "checkRangeInclusive" => CheckRangeInclusive,
                "checkRangeExclusive" => CheckRangeExclusive,
                "testBit" => TestBit,
                "setBits" => SetBits,
                "decodeDFDLEntities" => DecodeDfdlEntities,
                "encodeDFDLEntities" => EncodeDfdlEntities,
                "containsDFDLEntities" => ContainsDfdlEntities,
                "timeZoneFromDateTime" => TimeZoneFromDateTime,
                "timeZoneFromDate" => TimeZoneFromDate,
                "timeZoneFromTime" => TimeZoneFromTime,
                _ => return None,
            },
            ns::DFDLX => match local {
                "trace" => Trace,
                "leftShift" => LeftShift,
                "rightShift" => RightShift,
                "bitAnd" => BitAnd,
                "bitOr" => BitOr,
                "bitXor" => BitXor,
                "bitNot" => BitNot,
                "doubleFromRawLong" => DoubleFromRawLong,
                "doubleToRawLong" => DoubleToRawLong,
                "lookAhead" => LookAhead,
                "currentPosition" => CurrentPosition,
                _ => return None,
            },
            ns::DAF => match local {
                "trace" => Trace,
                "error" => Error,
                _ => return None,
            },
            ns::MATH => match local {
                "pow" => Pow,
                "pi" => Pi,
                _ => return None,
            },
            _ => return None,
        })
    }

    /// The minimum and maximum number of arguments; `None` means no maximum.
    pub fn arity(self) -> (usize, Option<usize>) {
        use Func::*;
        match self {
            XsConstructor(PrimType::DateTime) => (1, Some(2)),
            XsConstructor(_) | DfdlConstructor(_) => (1, Some(1)),
            True | False | OccursIndex | Pi => (0, Some(0)),
            Concat => (2, None),
            Substring => (2, Some(3)),
            RoundHalfToEven => (1, Some(2)),
            // DFDL has only the form of fn:string-length with an argument (spec 18.5.3).
            StringLength => (1, Some(1)),
            String | LocalName | Name | NamespaceUri => (0, Some(1)),
            Contains | StartsWith | EndsWith | SubstringBefore | SubstringAfter | DateTime | Trace | ValueLength
            | ContentLength | TestBit | LeftShift | RightShift | BitAnd | BitOr | BitXor | Pow | LookAhead => {
                (2, Some(2))
            }
            CheckRangeInclusive | CheckRangeExclusive => (3, Some(3)),
            SetBits => (8, Some(8)),
            Error => (0, Some(3)),
            // The parser checks calls against the parameters of the function.
            User => (0, None),
            Not | Boolean | Abs | Ceiling | Floor | Round | UpperCase | LowerCase | Data | YearFromDateTime
            | MonthFromDateTime | DayFromDateTime | HoursFromDateTime | MinutesFromDateTime | SecondsFromDateTime
            | YearFromDate | MonthFromDate | DayFromDate | HoursFromTime | MinutesFromTime | SecondsFromTime
            | Empty | Exists | ExactlyOne | Count | Nilled | CheckConstraints | DecodeDfdlEntities
            | EncodeDfdlEntities | ContainsDfdlEntities | TimeZoneFromDateTime | TimeZoneFromDate
            | TimeZoneFromTime | BitNot | DoubleFromRawLong | DoubleToRawLong | CurrentPosition => (1, Some(1)),
        }
    }

    /// True if a call with `nargs` arguments depends on the infoset or on the state of the
    /// runtime, so that it cannot be computed at compile time.
    pub fn depends_on_runtime(self, nargs: usize) -> bool {
        use Func::*;
        match self {
            OccursIndex | ValueLength | ContentLength | CheckConstraints | CheckRangeInclusive
            | CheckRangeExclusive | Nilled | Trace | Error | LookAhead | CurrentPosition => true,
            String | LocalName | Name | NamespaceUri => nargs == 0,
            _ => false,
        }
    }

    /// The type of the result, given the static types of the arguments where known.
    pub fn result_type(self, args: &[Option<PrimType>]) -> Option<PrimType> {
        use Func::*;
        let arg0 = args.first().copied().flatten();
        Some(match self {
            XsConstructor(t) | DfdlConstructor(t) => t,
            True | False | Not | Boolean | Contains | StartsWith | EndsWith | Empty | Exists | Nilled
            | CheckConstraints | CheckRangeInclusive | CheckRangeExclusive | TestBit | ContainsDfdlEntities => {
                PrimType::Boolean
            }
            Abs | Ceiling | Floor | Round | RoundHalfToEven => arg0.filter(|t| t.is_numeric())?,
            Concat | Substring | UpperCase | LowerCase | SubstringBefore | SubstringAfter | String | LocalName
            | Name | DecodeDfdlEntities | EncodeDfdlEntities | TimeZoneFromDateTime | TimeZoneFromDate
            | TimeZoneFromTime => PrimType::String,
            NamespaceUri => PrimType::AnyUri,
            StringLength | Count | YearFromDateTime | MonthFromDateTime | DayFromDateTime | HoursFromDateTime
            | MinutesFromDateTime | YearFromDate | MonthFromDate | DayFromDate | HoursFromTime | MinutesFromTime => {
                PrimType::Integer
            }
            SecondsFromDateTime | SecondsFromTime => PrimType::Decimal,
            DateTime => PrimType::DateTime,
            OccursIndex => PrimType::Long,
            ValueLength | ContentLength => PrimType::UnsignedLong,
            LookAhead => PrimType::NonNegativeInteger,
            CurrentPosition => PrimType::Long,
            SetBits => PrimType::UnsignedByte,
            DoubleFromRawLong | Pow | Pi => PrimType::Double,
            DoubleToRawLong => PrimType::Long,
            Data | ExactlyOne | Trace => arg0?,
            LeftShift | RightShift | BitNot => arg0.filter(|t| is_bit_type(*t))?,
            BitAnd | BitOr | BitXor => {
                let (a, b) = (arg0?, args.get(1).copied().flatten()?);
                if is_bit_type(a) && is_bit_type(b) { wider(a, b) } else { return None }
            }
            Error => return None,
            // The function gives its type; see Expr::static_type.
            User => return None,
        })
    }

    /// Static checks of a call: the number of arguments, and arguments whose type or
    /// literal value is known to be wrong.
    pub(crate) fn check_call(self, lexical: &str, args: &[Expr]) -> Result<(), ExprError> {
        use Func::*;
        let (min, max) = self.arity();
        if args.len() < min || max.is_some_and(|m| args.len() > m) {
            let expected = match max {
                Some(m) if m == min => format!("{min}"),
                Some(m) => format!("{min} to {m}"),
                None => format!("at least {min}"),
            };
            return Err(ExprError::static_err(format!(
                "The function {lexical} requires {expected} argument(s), but {}",
                given(args.len())
            )));
        }
        let types: Vec<Option<PrimType>> = args.iter().map(Expr::static_type).collect();
        let bad_type = |i: usize, expected: &str| {
            ExprError::static_err(format!(
                "The function {lexical} requires {expected}, but the argument '{}' has type {}",
                args[i],
                types[i].map_or("unknown".to_string(), |t| t.to_string())
            ))
        };
        let require = |i: usize, ok: &dyn Fn(PrimType) -> bool, expected: &str| match types[i] {
            Some(t) if !ok(t) => Err(bad_type(i, expected)),
            _ => Ok(()),
        };
        match self {
            Abs | Ceiling | Floor | Round | RoundHalfToEven => {
                require(0, &|t| t.is_numeric(), "a numeric argument")?;
                if args.len() == 2 {
                    require(1, &|t| t.is_integer(), "an integer precision")?;
                }
            }
            Pow => {
                require(0, &|t| t.is_numeric(), "numeric arguments")?;
                require(1, &|t| t.is_numeric(), "numeric arguments")?;
            }
            DfdlConstructor(PrimType::HexBinary) => {
                let ok = |t: PrimType| {
                    t.is_integer() || matches!(t, PrimType::String | PrimType::AnyUri | PrimType::HexBinary)
                };
                if types[0].is_some_and(|t| !ok(t)) {
                    return Err(unrecognized_type(lexical, &args[0], types[0]));
                }
            }
            DfdlConstructor(_) => {
                let ok = |t: PrimType| {
                    t.is_numeric() || matches!(t, PrimType::String | PrimType::AnyUri | PrimType::Boolean)
                };
                if types[0].is_some_and(|t| !ok(t)) {
                    return Err(unrecognized_type(lexical, &args[0], types[0]));
                }
            }
            TestBit => match &args[1] {
                Expr::Literal(Value::Integer(p)) if !(1..=8).contains(&p.to_i64().unwrap_or(0)) => {
                    return Err(ExprError::static_err(bit_position_message(lexical, p)));
                }
                _ => {}
            },
            ValueLength | ContentLength => match &args[1] {
                Expr::Literal(Value::String(u)) if dfdl_core::props::LengthUnits::parse(u).is_none() => {
                    return Err(ExprError::static_err(format!(
                        "Unknown value for the lengthUnits argument of {lexical}: '{u}'. It must be 'bytes', 'characters' or 'bits'"
                    )));
                }
                _ => {}
            },
            Empty | Exists | ExactlyOne | Count => {
                if let Expr::Path(p) = &args[0] {
                    let only_up = !p.absolute
                        && p.steps
                            .iter()
                            .all(|s| matches!(s.axis, Axis::SelfAxis | Axis::Parent) && s.test == NodeTest::AnyNode)
                        // The schema checks report a predicate on these steps.
                        && p.steps.iter().all(|s| s.predicate.is_none());
                    if only_up {
                        return Err(ExprError::static_err(format!(
                            "The function {lexical} cannot be applied to the current element or one of its ancestors ('{}')",
                            args[0]
                        )));
                    }
                }
            }
            YearFromDateTime | MonthFromDateTime | DayFromDateTime | HoursFromDateTime | MinutesFromDateTime
            | SecondsFromDateTime | TimeZoneFromDateTime => {
                require(0, &|t| t == PrimType::DateTime, "an argument of type xs:dateTime")?
            }
            YearFromDate | MonthFromDate | DayFromDate | TimeZoneFromDate => {
                require(0, &|t| t == PrimType::Date, "an argument of type xs:date")?
            }
            HoursFromTime | MinutesFromTime | SecondsFromTime | TimeZoneFromTime => {
                require(0, &|t| t == PrimType::Time, "an argument of type xs:time")?
            }
            DateTime => {
                require(0, &|t| t == PrimType::Date, "an xs:date and an xs:time")?;
                require(1, &|t| t == PrimType::Time, "an xs:date and an xs:time")?;
            }
            XsConstructor(PrimType::DateTime) if args.len() == 2 => {
                require(0, &|t| t == PrimType::Date, "an xs:date and an xs:time")?;
                require(1, &|t| t == PrimType::Time, "an xs:date and an xs:time")?;
            }
            LeftShift | RightShift | BitNot => {
                static_bit_type(lexical, &args[0])?;
            }
            BitAnd | BitOr | BitXor => {
                let a = static_bit_type(lexical, &args[0])?;
                let b = static_bit_type(lexical, &args[1])?;
                match (a, b) {
                    (Some(a), Some(b)) if a.is_unsigned() != b.is_unsigned() => {
                        return Err(ExprError::static_err(signedness_message(lexical, a, b)));
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Ok(())
    }
}

fn unrecognized_type(lexical: &str, arg: &Expr, t: Option<PrimType>) -> ExprError {
    ExprError::static_err(format!(
        "{lexical} received an unrecognized type: '{arg}' has type {}, which cannot be cast to {lexical}",
        t.map_or("unknown".to_string(), |t| t.to_string())
    ))
}

fn bit_position_message(lexical: &str, pos: &BigInt) -> String {
    format!("{lexical} $bitPos must be between 1 and 8 (inclusive). Was {pos}")
}

fn signedness_message(lexical: &str, a: PrimType, b: PrimType) -> String {
    format!("The arguments of {lexical} must match in signedness, but they have the types {a} and {b}")
}

fn bit_type_message(lexical: &str, arg: &dyn std::fmt::Display, t: PrimType) -> String {
    format!(
        "{lexical} requires arguments of type xs:unsignedLong or xs:long or a subtype of those, but '{arg}' has type {t}"
    )
}

/// True for the fixed-width integer types that the bit functions accept.
fn is_bit_type(t: PrimType) -> bool {
    t.is_integer() && t.fixed_bits().is_some()
}

fn wider(a: PrimType, b: PrimType) -> PrimType {
    if a.fixed_bits() >= b.fixed_bits() { a } else { b }
}

/// The static type of an argument of a bit function, if it is known and fixed-width.
/// Integer literals adapt to the other argument, so they have no type here.
fn static_bit_type(lexical: &str, arg: &Expr) -> Result<Option<PrimType>, ExprError> {
    if matches!(arg, Expr::Literal(Value::Integer(_))) {
        return Ok(None);
    }
    match explicit_type(arg) {
        Some(t) if is_bit_type(t) => Ok(Some(t)),
        Some(t) => Err(ExprError::static_err(bit_type_message(lexical, arg, t))),
        None => Ok(None),
    }
}

/// The static type of an expression if it is certain: the type of a constructor or of a
/// function with a declared result. The result of integer arithmetic is `xs:integer` in
/// XPath, but its width is not meaningful, so arithmetic gives `None` here.
fn explicit_type(e: &Expr) -> Option<PrimType> {
    match e {
        Expr::Binary { .. } | Expr::Unary { .. } => e.static_type().filter(|t| !t.is_integer()),
        _ => e.static_type(),
    }
}

/// The end of a message about the number of arguments of a call.
pub(crate) fn given(n: usize) -> String {
    if n == 1 { "1 was given".to_string() } else { format!("{n} were given") }
}

/// Evaluates a function call.
pub(crate) fn call<C: Context>(
    ev: &Evaluator<'_, C>,
    call: &FunctionCall,
    empty: EmptyPaths,
) -> Result<Seq<C::Node>, ExprError> {
    let a = Args { ev, call };
    let one = |v: Value| Ok(vec![Item::Atomic(v)]);
    let none = || Ok(Vec::new());
    use Func::*;
    match call.func {
        XsConstructor(PrimType::DateTime) if call.args.len() == 2 => match (a.opt(0)?, a.opt(1)?) {
            (Some(d), Some(t)) => one(a.date_time(&d, &t)?),
            _ => none(),
        },
        XsConstructor(t) => match a.opt(0)? {
            Some(v) => one(v.cast_to(t).map_err(|m| match &v {
                // Says that the argument is a string, which is not obvious from its value.
                Value::String(s) => a.err(m.replacen(&format!("'{s}'"), &format!("the string '{s}'"), 1)),
                _ => a.err(m),
            })?),
            None => none(),
        },
        DfdlConstructor(PrimType::HexBinary) => one(a.dfdl_hex_binary()?),
        DfdlConstructor(t) => one(a.dfdl_integer(t)?),

        True => one(Value::Boolean(true)),
        False => one(Value::Boolean(false)),
        Not => one(Value::Boolean(!ev.ebv(&a.seq(0, EmptyPaths::Allowed)?)?)),
        Boolean => one(Value::Boolean(ev.ebv(&a.seq(0, EmptyPaths::Allowed)?)?)),

        Abs | Ceiling | Floor | Round | RoundHalfToEven => match a.opt(0)? {
            Some(v) => one(a.numeric_function(&v)?),
            None => none(),
        },

        Concat => {
            let mut s = std::string::String::new();
            for i in 0..call.args.len() {
                s.push_str(&a.string(i)?);
            }
            one(Value::String(s))
        }
        Substring => {
            let s = a.string(0)?;
            let start = a.double(1)?;
            let len = if call.args.len() == 3 { Some(a.double(2)?) } else { None };
            one(Value::String(substring(&s, start, len)))
        }
        StringLength => {
            let s = if call.args.is_empty() { a.context_string()? } else { a.string(0)? };
            one(Value::Integer(BigInt::from(s.chars().count())))
        }
        UpperCase => one(Value::String(a.string(0)?.to_uppercase())),
        LowerCase => one(Value::String(a.string(0)?.to_lowercase())),
        Contains => one(Value::Boolean(a.string(0)?.contains(&a.string(1)?))),
        StartsWith => one(Value::Boolean(a.string(0)?.starts_with(&a.string(1)?))),
        EndsWith => one(Value::Boolean(a.string(0)?.ends_with(&a.string(1)?))),
        SubstringBefore => {
            let (s, t) = (a.string(0)?, a.string(1)?);
            one(Value::String(s.find(&t).map_or("", |i| &s[..i]).to_string()))
        }
        SubstringAfter => {
            let (s, t) = (a.string(0)?, a.string(1)?);
            one(Value::String(s.find(&t).map_or("", |i| &s[i + t.len()..]).to_string()))
        }
        String => {
            let s = if call.args.is_empty() { a.context_string()? } else { a.string(0)? };
            one(Value::String(s))
        }
        Data => Ok(ev.atomize(a.seq(0, empty)?)?.into_iter().map(Item::Atomic).collect()),

        YearFromDateTime | MonthFromDateTime | DayFromDateTime | HoursFromDateTime | MinutesFromDateTime
        | SecondsFromDateTime | YearFromDate | MonthFromDate | DayFromDate | HoursFromTime | MinutesFromTime
        | SecondsFromTime => match a.opt(0)? {
            Some(v) => one(a.calendar_component(&v)?),
            None => none(),
        },
        DateTime => match (a.opt(0)?, a.opt(1)?) {
            (Some(d), Some(t)) => one(a.date_time(&d, &t)?),
            _ => none(),
        },

        Empty => one(Value::Boolean(a.seq(0, EmptyPaths::Allowed)?.is_empty())),
        Exists => one(Value::Boolean(!a.seq(0, EmptyPaths::Allowed)?.is_empty())),
        Count => one(Value::Integer(BigInt::from(a.seq(0, EmptyPaths::Allowed)?.len()))),
        ExactlyOne => {
            let items = a.seq(0, EmptyPaths::Allowed)?;
            if items.len() == 1 {
                Ok(items)
            } else {
                // An expression value that is not a single node is a Schema Definition
                // Error (Appendix F).
                Err(a.type_err(format!(
                    "the argument '{}' does not contain exactly one item, but {}",
                    call.args[0],
                    items.len()
                )))
            }
        }

        LocalName | Name | NamespaceUri => {
            let n = if call.args.is_empty() { ev.context_node(&call.lexical)? } else { a.node(0)? };
            let q = ev.element_name(n);
            one(match call.func {
                LocalName => Value::String(q.local),
                NamespaceUri => Value::AnyUri(q.ns),
                _ => Value::String(lexical_name(&q, call)),
            })
        }
        Nilled => match a.seq(0, EmptyPaths::Error)?.as_slice() {
            [] => none(),
            [Item::Node(n)] => match ev.ctx.nilled(*n) {
                Some(b) => one(Value::Boolean(b)),
                None => none(),
            },
            _ => Err(a.err("the argument must be a single element")),
        },

        Error => {
            let mut parts = Vec::new();
            for i in 0..call.args.len() {
                let values = ev.atomize(a.seq(i, EmptyPaths::Allowed)?)?;
                parts.extend(values.iter().map(Value::to_canonical_string));
            }
            Err(ExprError::dynamic(if parts.is_empty() {
                format!("{} was called", call.lexical)
            } else {
                format!("{} was called: {}", call.lexical, parts.join(": "))
            }))
        }
        Trace => {
            let items = a.seq(0, empty)?;
            let label = a.string(1)?;
            let text: Vec<std::string::String> = items
                .iter()
                .map(|i| match i {
                    Item::Atomic(v) => v.to_canonical_string(),
                    Item::Node(n) => format!("<{}>", ev.element_name(*n)),
                })
                .collect();
            ev.ctx.trace(&label, &text.join(" "));
            Ok(items)
        }

        OccursIndex => one(Value::Integer(BigInt::from(ev.ctx.occurs_index()?))),
        CurrentPosition => {
            let bits = ev.ctx.current_position()?;
            let pos = match a.string(0)?.as_str() {
                "bits" => bits + 1,
                "bytes" => bits / 8 + 1,
                u => {
                    return Err(
                        a.type_err(format!("the units of {} must be 'bits' or 'bytes', not '{u}'", call.lexical))
                    );
                }
            };
            one(Value::Integer(BigInt::from(pos)))
        }
        LookAhead => {
            let (offset, bits) = (a.unsigned_int(0, "offset")?, a.unsigned_int(1, "bit size")?);
            if offset + bits > LOOK_AHEAD_LIMIT {
                return Err(a.type_err(format!(
                    "the look-ahead distance of {} bits exceeds the implementation-defined limit of \
                     {LOOK_AHEAD_LIMIT} bits",
                    offset + bits
                )));
            }
            one(Value::Integer(ev.ctx.look_ahead(offset, bits)?))
        }
        ValueLength | ContentLength => {
            let n = a.node(0)?;
            let units = ev.length_units(&a.string(1)?, &call.lexical)?;
            let len = if call.func == ValueLength {
                ev.ctx.value_length(n, units)?
            } else {
                ev.ctx.content_length(n, units)?
            };
            one(Value::Integer(BigInt::from(len)))
        }
        CheckConstraints => match a.seq(0, EmptyPaths::Allowed)?.as_slice() {
            [] => one(Value::Boolean(false)),
            [Item::Node(n)] => one(Value::Boolean(ev.ctx.check_constraints(*n)?)),
            _ => Err(a.err("the argument must be a single element")),
        },
        CheckRangeInclusive | CheckRangeExclusive => {
            let v = a.value(0)?;
            let (lo, hi) = (a.value(1)?, a.value(2)?);
            for x in [&v, &lo, &hi] {
                if !x.prim_type().is_numeric() {
                    return Err(
                        a.type_err(format!("the arguments must be numeric, but '{x}' has type {}", x.prim_type()))
                    );
                }
            }
            let (low_op, high_op) = if call.func == CheckRangeInclusive {
                (crate::ast::CompOp::Ge, crate::ast::CompOp::Le)
            } else {
                (crate::ast::CompOp::Gt, crate::ast::CompOp::Lt)
            };
            one(Value::Boolean(ops::compare(low_op, &v, &lo)? && ops::compare(high_op, &v, &hi)?))
        }
        TestBit => {
            let data = a.integer(0)?;
            if data.to_u8().is_none() {
                return Err(a.err(format!("the value {data} of $data is out of range for xs:unsignedByte")));
            }
            let pos = a.integer(1)?;
            let p = pos
                .to_u32()
                .filter(|p| (1..=8).contains(p))
                .ok_or_else(|| ExprError::runtime_sde(bit_position_message(&call.lexical, &pos)))?;
            one(Value::Boolean((data >> (p - 1)) & BigInt::from(1) == BigInt::from(1)))
        }
        SetBits => {
            let mut byte = 0u8;
            for i in 0..8 {
                let bit = match a.value(i)? {
                    Value::Boolean(b) => b,
                    v if v.prim_type().is_numeric() && (v.as_i64() == Some(0) || v.as_i64() == Some(1)) => {
                        v.as_i64() == Some(1)
                    }
                    v => return Err(a.err(format!("argument {} must be a boolean or 0 or 1, but is '{v}'", i + 1))),
                };
                byte |= (bit as u8) << i;
            }
            one(Value::Integer(BigInt::from(byte)))
        }
        DecodeDfdlEntities => one(Value::String(
            decode_entities(&a.string(0)?).map_err(|m| ExprError::runtime_sde(format!("{}: {m}", call.lexical)))?,
        )),
        EncodeDfdlEntities => one(Value::String(encode_entities(&a.string(0)?))),
        ContainsDfdlEntities => one(Value::Boolean(entity_regex().is_match(&a.string(0)?))),
        TimeZoneFromDateTime | TimeZoneFromDate | TimeZoneFromTime => match a.opt(0)? {
            Some(v) => {
                let c = a.calendar_arg(&v)?;
                one(Value::String(match c.tz_minutes {
                    None => std::string::String::new(),
                    Some(m) => format!("{}{:02}:{:02}", if m < 0 { '-' } else { '+' }, m.abs() / 60, m.abs() % 60),
                }))
            }
            None => none(),
        },

        LeftShift | RightShift => {
            let (v, t) = a.bit_arg(0)?;
            let t = t.unwrap_or_else(|| default_bit_type(&v));
            let bits = t.fixed_bits().expect("fixed-width type");
            let count = a.integer(1)?;
            let c = count.to_u32().filter(|c| *c < bits).ok_or_else(|| {
                a.err(format!("the shift count {count} must be at least 0 and less than {bits}, the width of {t}"))
            })?;
            let shifted = if call.func == LeftShift { v << c } else { v >> c };
            one(Value::Integer(ops::wrap_to_type(&shifted, t)))
        }
        BitAnd | BitOr | BitXor => {
            let (x, tx) = a.bit_arg(0)?;
            let (y, ty) = a.bit_arg(1)?;
            let t = match (tx, ty) {
                (Some(p), Some(q)) => {
                    if p.is_unsigned() != q.is_unsigned() {
                        return Err(ExprError::runtime_sde(signedness_message(&call.lexical, p, q)));
                    }
                    wider(p, q)
                }
                (Some(p), None) | (None, Some(p)) => p,
                (None, None) => wider(default_bit_type(&x), default_bit_type(&y)),
            };
            let r = match call.func {
                BitAnd => x & y,
                BitOr => x | y,
                _ => x ^ y,
            };
            one(Value::Integer(ops::wrap_to_type(&r, t)))
        }
        BitNot => {
            let (v, t) = a.bit_arg(0)?;
            let t = t.unwrap_or_else(|| default_bit_type(&v));
            one(Value::Integer(ops::wrap_to_type(&!v, t)))
        }
        DoubleFromRawLong => {
            let v = a.integer(0)?;
            let bits = v
                .to_i64()
                .map(|i| i as u64)
                .or_else(|| v.to_u64())
                .ok_or_else(|| a.err(format!("the value {v} does not fit in 64 bits")))?;
            one(Value::Double(f64::from_bits(bits)))
        }
        DoubleToRawLong => one(Value::Integer(BigInt::from(a.double(0)?.to_bits() as i64))),
        Pow => one(Value::Double(a.double(0)?.powf(a.double(1)?))),
        Pi => one(Value::Double(std::f64::consts::PI)),
        User => one(a.user()?),
    }
}

/// The type that bit functions use for values whose type is not known.
fn default_bit_type(v: &BigInt) -> PrimType {
    if v.to_i64().is_some() { PrimType::Long } else { PrimType::UnsignedLong }
}

/// The name of an element with a prefix from the namespace bindings of the expression.
fn lexical_name(q: &dfdl_core::QName, call: &FunctionCall) -> std::string::String {
    if q.ns.is_empty() {
        return q.local.clone();
    }
    let scope = call.namespaces.as_ref();
    if scope.and_then(|s| s.default_ns()) == Some(q.ns.as_str()) {
        return q.local.clone();
    }
    match scope.and_then(|s| s.prefix_for(&q.ns)) {
        Some(p) => format!("{p}:{}", q.local),
        None => q.local.clone(),
    }
}

/// Access to the arguments of a call, with the conversions that functions need.
struct Args<'a, 'c, C: Context> {
    ev: &'a Evaluator<'c, C>,
    call: &'a FunctionCall,
}

impl<C: Context> Args<'_, '_, C> {
    fn err(&self, msg: impl std::fmt::Display) -> ExprError {
        ExprError::dynamic(format!("{}: {msg}", self.call.lexical))
    }

    /// An argument of the wrong type. This is a static type error, which is a Schema
    /// Definition Error also when it is only found while processing data (Appendix F).
    fn type_err(&self, msg: impl std::fmt::Display) -> ExprError {
        ExprError::runtime_sde(format!("{}: {msg}", self.call.lexical))
    }

    /// The argument as a sequence. `empty` says whether a path in the argument may match
    /// no element: the functions that test for existence allow it, and the functions that
    /// pass their argument through (`fn:data`, `dfdlx:trace`) use the mode of the call.
    fn seq(&self, i: usize, empty: EmptyPaths) -> Result<Seq<C::Node>, ExprError> {
        self.ev.eval(&self.call.args[i], empty)
    }

    /// The argument as at most one atomic value.
    fn opt(&self, i: usize) -> Result<Option<Value>, ExprError> {
        self.ev.optional_atomic(&self.call.args[i])
    }

    /// Calls a function of the static context with the arguments converted to the types of its
    /// parameters, and converts the result to its declared type.
    fn user(&self) -> Result<Value, ExprError> {
        let f = &self.call.user.as_ref().expect("a call of Func::User names its function").0;
        let mut args = Vec::with_capacity(self.call.args.len());
        for (i, t) in f.parameters().iter().enumerate() {
            let v = self.value(i)?;
            args.push(v.cast_to(*t).map_err(|m| self.err(m))?);
        }
        let result = f.call(&args).map_err(|m| self.err(m))?;
        result.cast_to(f.result()).map_err(|m| self.err(m))
    }

    /// The argument as exactly one atomic value.
    fn value(&self, i: usize) -> Result<Value, ExprError> {
        self.opt(i)?.ok_or_else(|| self.err(format!("the argument '{}' returned no value", self.call.args[i])))
    }

    /// The argument as a string. An empty sequence gives the empty string.
    fn string(&self, i: usize) -> Result<std::string::String, ExprError> {
        Ok(self.opt(i)?.map(|v| v.to_canonical_string()).unwrap_or_default())
    }

    fn number(&self, i: usize) -> Result<Value, ExprError> {
        let v = self.value(i)?;
        if v.prim_type().is_numeric() {
            Ok(v)
        } else {
            Err(self.type_err(format!("the argument '{v}' must be numeric, but has type {}", v.prim_type())))
        }
    }

    /// The argument as an `xs:unsignedInt`. A value out of its range is a Schema Definition
    /// Error.
    fn unsigned_int(&self, i: usize, what: &str) -> Result<u64, ExprError> {
        let v = self.integer(i)?;
        v.to_u32()
            .map(u64::from)
            .ok_or_else(|| self.type_err(format!("the {what} {v} is out of range for xs:unsignedInt")))
    }

    fn double(&self, i: usize) -> Result<f64, ExprError> {
        Ok(ops::to_f64(&self.number(i)?))
    }

    fn integer(&self, i: usize) -> Result<BigInt, ExprError> {
        let v = self.number(i)?;
        v.as_bigint().ok_or_else(|| self.err(format!("the argument '{v}' must be an integer")))
    }

    /// The argument as exactly one element.
    fn node(&self, i: usize) -> Result<C::Node, ExprError> {
        match self.ev.eval(&self.call.args[i], EmptyPaths::Error)?.as_slice() {
            [Item::Node(n)] => Ok(*n),
            [] => Err(self.err(format!("the argument '{}' selected no element", self.call.args[i]))),
            [Item::Atomic(v)] => Err(self.type_err(format!(
                "the argument must be a path expression to an element, but is the {} value '{v}'",
                v.prim_type()
            ))),
            items => Err(self.err(format!(
                "the argument '{}' selected {} elements instead of one",
                self.call.args[i],
                items.len()
            ))),
        }
    }

    /// The string value of the current element.
    fn context_string(&self) -> Result<std::string::String, ExprError> {
        let n = self.ev.context_node(&self.call.lexical)?;
        Ok(self.ev.atomize_item(Item::Node(n))?.map(|v| v.to_canonical_string()).unwrap_or_default())
    }

    /// An argument of a bit function: an integer value and, if known, its fixed-width type.
    /// Integer literals and values of unknown type have no type.
    fn bit_arg(&self, i: usize) -> Result<(BigInt, Option<PrimType>), ExprError> {
        let arg = &self.call.args[i];
        let items = self.ev.eval(arg, EmptyPaths::Error)?;
        let [item] = items.as_slice() else {
            return Err(self.err(format!("the argument '{arg}' must be a single value")));
        };
        let (value, ty) = match item {
            Item::Node(n) => (self.ev.atomize_item(item.clone())?, self.ev.element_type(*n)),
            Item::Atomic(v) => {
                let ty = if matches!(arg, Expr::Literal(_)) { None } else { explicit_type(arg) };
                (Some(v.clone()), ty)
            }
        };
        let value = value.ok_or_else(|| self.err(format!("the element '{arg}' has no value")))?;
        let ty = ty.or_else(|| (!matches!(value, Value::Integer(_))).then(|| value.prim_type()));
        if let Some(t) = ty.filter(|t| !is_bit_type(*t)) {
            return Err(ExprError::runtime_sde(bit_type_message(&self.call.lexical, arg, t)));
        }
        let Value::Integer(v) = value else {
            return Err(ExprError::runtime_sde(bit_type_message(&self.call.lexical, arg, value.prim_type())));
        };
        Ok((v, ty))
    }

    fn numeric_function(&self, v: &Value) -> Result<Value, ExprError> {
        if !v.prim_type().is_numeric() {
            return Err(self.type_err(format!("the argument '{v}' must be numeric, but has type {}", v.prim_type())));
        }
        let float = |f: f64, is_float: bool| if is_float { Value::Float(f as f32) } else { Value::Double(f) };
        Ok(match (self.call.func, v) {
            (_, Value::Integer(i)) if self.call.func != Func::RoundHalfToEven => match self.call.func {
                Func::Abs => Value::Integer(num_traits::Signed::abs(i)),
                _ => v.clone(),
            },
            (Func::Abs, Value::Decimal(d)) => Value::Decimal(d.abs()),
            (Func::Ceiling, Value::Decimal(d)) => Value::Decimal(d.with_scale_round(0, RoundingMode::Ceiling)),
            (Func::Floor, Value::Decimal(d)) => Value::Decimal(d.with_scale_round(0, RoundingMode::Floor)),
            (Func::Round, Value::Decimal(d)) => Value::Decimal(ops::round_decimal(d)),
            (Func::RoundHalfToEven, _) => {
                let precision = if self.call.args.len() == 2 {
                    self.integer(1)?.to_i64().ok_or_else(|| self.err("the precision is too large"))?
                } else {
                    0
                };
                match v {
                    Value::Integer(i) if precision >= 0 => Value::Integer(i.clone()),
                    Value::Integer(i) => Value::Integer(ops::decimal_to_integer(&ops::round_half_even_decimal(
                        &BigDecimal::from(i.clone()),
                        precision,
                    ))),
                    Value::Decimal(d) => Value::Decimal(ops::round_half_even_decimal(d, precision)),
                    _ => {
                        let is_float = matches!(v, Value::Float(_));
                        let f = ops::to_f64(v);
                        if !f.is_finite() || f == 0.0 {
                            v.clone()
                        } else {
                            let d = v.as_decimal().ok_or_else(|| self.err(format!("cannot round '{v}'")))?;
                            let r = ops::round_half_even_decimal(&d, precision);
                            float(f64::from_str(&r.to_string()).unwrap_or(f), is_float)
                        }
                    }
                }
            }
            (func, Value::Float(_) | Value::Double(_)) => {
                let is_float = matches!(v, Value::Float(_));
                let f = ops::to_f64(v);
                let r = match func {
                    Func::Abs => f.abs(),
                    Func::Ceiling => f.ceil(),
                    Func::Floor => f.floor(),
                    _ => ops::round_f64(f),
                };
                float(r, is_float)
            }
            _ => unreachable!("numeric value"),
        })
    }

    fn calendar_arg<'v>(&self, v: &'v Value) -> Result<&'v Calendar, ExprError> {
        use Func::*;
        let expected = match self.call.func {
            YearFromDateTime | MonthFromDateTime | DayFromDateTime | HoursFromDateTime | MinutesFromDateTime
            | SecondsFromDateTime | TimeZoneFromDateTime => PrimType::DateTime,
            YearFromDate | MonthFromDate | DayFromDate | TimeZoneFromDate => PrimType::Date,
            _ => PrimType::Time,
        };
        match v {
            Value::DateTime(c) | Value::Date(c) | Value::Time(c) if v.prim_type() == expected => Ok(c),
            _ => Err(self.type_err(format!(
                "the argument '{v}' has type {}, which cannot be converted to {expected}",
                v.prim_type()
            ))),
        }
    }

    fn calendar_component(&self, v: &Value) -> Result<Value, ExprError> {
        use Func::*;
        let c = self.calendar_arg(v)?;
        let int = |i: i64| Value::Integer(BigInt::from(i));
        Ok(match self.call.func {
            YearFromDateTime | YearFromDate => int(c.year),
            MonthFromDateTime | MonthFromDate => int(c.month.into()),
            DayFromDateTime | DayFromDate => int(c.day.into()),
            HoursFromDateTime | HoursFromTime => int(c.hour.into()),
            MinutesFromDateTime | MinutesFromTime => int(c.minute.into()),
            _ => {
                let nanos = BigInt::from(c.second) * BigInt::from(1_000_000_000u32) + BigInt::from(c.nanos);
                Value::Decimal(BigDecimal::new(nanos, 9).normalized())
            }
        })
    }

    /// `fn:dateTime(date, time)`: the time zones must agree if both values have one.
    fn date_time(&self, d: &Value, t: &Value) -> Result<Value, ExprError> {
        let (Value::Date(dc), Value::Time(tc)) = (d, t) else {
            return Err(self.err(format!(
                "the arguments must be an xs:date and an xs:time, but have the types {} and {}",
                d.prim_type(),
                t.prim_type()
            )));
        };
        match (dc.tz_minutes, tc.tz_minutes) {
            (Some(a), Some(b)) if a != b => {
                return Err(self.err(format!("the time zones of '{d}' and '{t}' differ")));
            }
            _ => {}
        }
        Ok(Value::DateTime(Calendar {
            year: dc.year,
            month: dc.month,
            day: dc.day,
            hour: tc.hour,
            minute: tc.minute,
            second: tc.second,
            nanos: tc.nanos,
            tz_minutes: dc.tz_minutes.or(tc.tz_minutes),
        }))
    }

    /// `dfdl:byte(...)` and the other DFDL integer constructors.
    fn dfdl_integer(&self, ty: PrimType) -> Result<Value, ExprError> {
        let v = self.value(0)?;
        let lexical = &self.call.lexical;
        match &v {
            Value::String(s) | Value::AnyUri(s) => {
                let t = s.trim();
                let bits = ty.fixed_bits().expect("fixed-width DFDL constructor type") as usize;
                let (digits, radix, max_digits) = match t.chars().next() {
                    Some('x' | 'X') => (&t[1..], 16, bits / 4),
                    Some('b' | 'B') => (&t[1..], 2, bits),
                    _ => return Value::parse_lexical(ty, s).map_err(|m| self.err(m)),
                };
                let base = if radix == 16 { "hex" } else { "binary" };
                if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
                    return Err(self.err(format!(
                        "Cannot convert the string '{t}' to the type {ty}: '{digits}' has characters that are not {base} digits"
                    )));
                }
                if digits.len() > max_digits {
                    return Err(self.err(format!(
                        "'{t}' violates the maximum of {max_digits} {base} digits for {ty}: it has {}",
                        digits.len()
                    )));
                }
                let i = BigInt::parse_bytes(digits.as_bytes(), radix).expect("validated digits");
                check_integer_range(ty, &i).map_err(|m| self.err(m))?;
                Ok(Value::Integer(i))
            }
            v if v.prim_type().is_numeric() || v.prim_type() == PrimType::Boolean => {
                v.cast_to(ty).map_err(|m| self.err(m))
            }
            other => Err(ExprError::runtime_sde(format!(
                "{lexical} received an unrecognized type: '{other}' has type {}, which cannot be cast to {lexical}",
                other.prim_type()
            ))),
        }
    }

    /// `dfdl:hexBinary(x)`: strings are parsed as hexadecimal digits, and integers become
    /// their big-endian two's complement bytes. The number of bytes is the width of the
    /// integer type, or for `xs:integer` values the smallest of byte, short, int and long
    /// that holds the value.
    fn dfdl_hex_binary(&self) -> Result<Value, ExprError> {
        let arg = &self.call.args[0];
        let items = self.ev.eval(arg, EmptyPaths::Error)?;
        let [item] = items.as_slice() else {
            return Err(self.err(format!("the argument '{arg}' must be a single value")));
        };
        let ty = match item {
            Item::Node(n) => self.ev.element_type(*n),
            Item::Atomic(_) => explicit_type(arg),
        };
        let v = self.ev.atomize_item(item.clone())?.ok_or_else(|| self.err(format!("'{arg}' has no value")))?;
        match &v {
            Value::String(_) | Value::AnyUri(_) | Value::HexBinary(_) => {
                v.cast_to(PrimType::HexBinary).map_err(|m| self.err(m))
            }
            Value::Integer(i) => {
                let width = match ty.filter(|t| is_bit_type(*t)) {
                    Some(t) => (t.fixed_bits().expect("fixed-width") / 8) as usize,
                    None => match ops::smallest_signed_type(i) {
                        Some(t) => (t.fixed_bits().expect("fixed-width") / 8) as usize,
                        None => i.to_signed_bytes_be().len(),
                    },
                };
                Ok(Value::HexBinary(ops::twos_complement_bytes(i, width)))
            }
            other => Err(ExprError::runtime_sde(format!(
                "{0} received an unrecognized type: '{other}' has type {1}, which cannot be cast to {0}",
                self.call.lexical,
                other.prim_type()
            ))),
        }
    }
}

/// `fn:substring` (F&O 7.4.3): the characters at positions `p` with
/// `round(start) <= p < round(start) + round(length)`, counting from 1.
fn substring(s: &str, start: f64, len: Option<f64>) -> std::string::String {
    let first = ops::round_f64(start);
    let end = match len {
        Some(l) => first + ops::round_f64(l),
        None => f64::INFINITY,
    };
    s.chars()
        .enumerate()
        .filter(|(i, _)| {
            let p = (*i + 1) as f64;
            p >= first && p < end
        })
        .map(|(_, c)| c)
        .collect()
}

const ENTITY_NAMES: &[(&str, char)] = &[
    ("NUL", '\u{0}'),
    ("SOH", '\u{1}'),
    ("STX", '\u{2}'),
    ("ETX", '\u{3}'),
    ("EOT", '\u{4}'),
    ("ENQ", '\u{5}'),
    ("ACK", '\u{6}'),
    ("BEL", '\u{7}'),
    ("BS", '\u{8}'),
    ("HT", '\u{9}'),
    ("LF", '\u{A}'),
    ("VT", '\u{B}'),
    ("FF", '\u{C}'),
    ("CR", '\u{D}'),
    ("SO", '\u{E}'),
    ("SI", '\u{F}'),
    ("DLE", '\u{10}'),
    ("DC1", '\u{11}'),
    ("DC2", '\u{12}'),
    ("DC3", '\u{13}'),
    ("DC4", '\u{14}'),
    ("NAK", '\u{15}'),
    ("SYN", '\u{16}'),
    ("ETB", '\u{17}'),
    ("CAN", '\u{18}'),
    ("EM", '\u{19}'),
    ("SUB", '\u{1A}'),
    ("ESC", '\u{1B}'),
    ("FS", '\u{1C}'),
    ("GS", '\u{1D}'),
    ("RS", '\u{1E}'),
    ("US", '\u{1F}'),
    ("SP", '\u{20}'),
    ("DEL", '\u{7F}'),
    ("NBSP", '\u{A0}'),
    ("NEL", '\u{85}'),
    ("LS", '\u{2028}'),
];

/// Writes a string as a DFDL string literal (spec 6.3.1): `%` as `%%`, and characters that
/// have a named entity, such as spaces and control characters, as that entity.
fn encode_entities(s: &str) -> std::string::String {
    let mut out = std::string::String::with_capacity(s.len());
    for c in s.chars() {
        if c == '%' {
            out.push_str("%%");
        } else if let Some((name, _)) = ENTITY_NAMES.iter().find(|(_, e)| *e == c) {
            out.push_str(&format!("%{name};"));
        } else {
            out.push(c);
        }
    }
    out
}

/// Replaces DFDL character entities (spec 6.3.1.2) by their characters. Character class
/// entities such as `%NL;` stay unchanged; byte value entities (`%#rHH;`) are an error.
fn decode_entities(s: &str) -> Result<std::string::String, std::string::String> {
    let mut out = std::string::String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(r) = after.strip_prefix('%') {
            out.push('%');
            rest = r;
            continue;
        }
        if let Some(end) = after.find(';') {
            let name = &after[..end];
            if let Some(hex) = name.strip_prefix("#r") {
                return Err(format!("the byte value entity '%#r{hex};' is not allowed"));
            }
            let decoded = if let Some(hex) = name.strip_prefix("#x") {
                hex.chars()
                    .all(|c| c.is_ascii_hexdigit())
                    .then(|| u32::from_str_radix(hex, 16).ok())
                    .flatten()
                    .and_then(char::from_u32)
            } else if let Some(dec) = name.strip_prefix('#') {
                dec.chars()
                    .all(|c| c.is_ascii_digit())
                    .then(|| dec.parse::<u32>().ok())
                    .flatten()
                    .and_then(char::from_u32)
            } else {
                ENTITY_NAMES.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
            };
            if let Some(c) = decoded {
                out.push(c);
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push('%');
        rest = after;
    }
    out.push_str(rest);
    Ok(out)
}

fn entity_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let names: Vec<&str> = ENTITY_NAMES.iter().map(|(n, _)| *n).collect();
        let pattern = format!(
            r"%(%|#x[0-9a-fA-F]+;|#r[0-9a-fA-F]{{2}};|#[0-9]+;|(?:{}|NL|WSP|WSP\*|WSP\+|ES);)",
            names.join("|")
        );
        regex::Regex::new(&pattern).expect("valid entity pattern")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substring_rules() {
        assert_eq!(substring("motor car", 6.0, None), " car");
        assert_eq!(substring("metadata", 4.0, Some(3.0)), "ada");
        assert_eq!(substring("12345", 1.5, Some(2.6)), "234");
        assert_eq!(substring("12345", 0.0, Some(3.0)), "12");
        assert_eq!(substring("12345", 5.0, Some(-3.0)), "");
        assert_eq!(substring("12345", -3.0, Some(5.0)), "1");
        assert_eq!(substring("12345", f64::NAN, Some(3.0)), "");
        assert_eq!(substring("12345", 1.0, Some(f64::NAN)), "");
        assert_eq!(substring("12345", -42.0, Some(f64::INFINITY)), "12345");
        assert_eq!(substring("12345", f64::NEG_INFINITY, Some(f64::INFINITY)), "");
    }

    #[test]
    fn entities() {
        assert_eq!(decode_entities("a%NUL;b%#x41;%#66;%%%NL;%XYZ;%").unwrap(), "a\u{0}bAB%%NL;%XYZ;%");
        assert!(decode_entities("%#rFF;").is_err());
        assert!(entity_regex().is_match("TEST%NL;TEST"));
        assert!(entity_regex().is_match("%#x20;"));
        assert!(!entity_regex().is_match("100% sure"));
    }
}
