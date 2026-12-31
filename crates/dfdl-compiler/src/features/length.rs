//! dfdl:lengthKind and dfdl:length (spec 12.3), including implicit lengths (Table 19).

use crate::lower::{Lowerer, TypeInfo};
use crate::props::{PropSet, parse_u64};
use dfdl_core::props::{BinaryCalendarRep, BinaryNumberRep, LengthKind, LengthUnits, Representation};
use dfdl_core::{Check, Diagnostic, PrimType};
use dfdl_io::Charset;
use dfdl_ir::regex::DfdlRegex;
use dfdl_ir::{Length, Prop, SimpleType, TermCommon};

pub fn lower(
    l: &mut Lowerer,
    ps: &PropSet,
    simple: Option<&SimpleType>,
    has_rep: bool,
    common: &TermCommon,
) -> Result<Length, Diagnostic> {
    if !has_rep {
        return Ok(Length::Implicit);
    }
    let kind = ps.req_enum("lengthKind", LengthKind::parse)?;
    Ok(match kind {
        LengthKind::Explicit => {
            let v = ps.req("length")?;
            let length = ps.prop(v, parse_u64)?;
            let units = ps.length_units()?;
            check_units(ps, simple, units, common)?;
            Length::Explicit { length, units }
        }
        LengthKind::Implicit => match simple {
            None => Length::Implicit,
            Some(s) => implicit_simple(ps, s, common)?,
        },
        LengthKind::Delimited => {
            // Binary data has no delimiters, except for xs:hexBinary and packed decimals
            // (spec 12.3.2).
            if let Some(s) = simple
                && s.binary.is_some()
                && s.prim != PrimType::HexBinary
                && !s.is_packed()
            {
                return Err(ps.sde(format!(
                    "lengthKind='delimited' is only supported for packed binary formats and xs:hexBinary, not for \
                     binary xs:{}",
                    s.prim.xsd_name()
                )));
            }
            if simple.is_some_and(|s| s.prim == PrimType::HexBinary)
                && let Some(Prop::Const(cs)) = &common.encoding
                && *cs != Charset::Iso8859_1
            {
                let m = format!(
                    "Delimited xs:hexBinary has the encoding {}, but Daffodil only supports ISO-8859-1",
                    cs.name()
                );
                ps.report(Check::DelimitedHexBinaryEncoding, ps.sde(m))?;
            }
            Length::Delimited
        }
        LengthKind::Pattern => {
            // The pattern applies to characters (spec 12.3.5).
            ps.req("encoding")?;
            let p = &ps.req("lengthPattern")?.value;
            let regex = DfdlRegex::new(p).map_err(|e| ps.sde(format!("Invalid lengthPattern: {e}")))?;
            Length::Pattern { regex }
        }
        LengthKind::EndOfParent => Length::EndOfParent,
        LengthKind::Prefixed => {
            let units = ps.length_units()?;
            check_units(ps, simple, units, common)?;
            let v = ps.req("prefixLengthType")?.clone();
            let q = ps.qname(&l.set, &v)?;
            let g = l.set.simple_types.get(&q).cloned().ok_or_else(|| {
                ps.sde(format!("dfdl:prefixLengthType {} is not a global simple type", v.value.trim()))
            })?;
            let TypeInfo::Simple { prim, .. } = l.simple_type_chain(g.xml.clone(), g.doc)? else { unreachable!() };
            if !prim.is_integer() {
                return Err(ps.sde(format!(
                    "dfdl:prefixLengthType {} must be derived from xs:integer, not xs:{}",
                    v.value.trim(),
                    prim.xsd_name()
                )));
            }
            let prefix = crate::features::simple::lower_prefix_element(l, &q, g)?;
            let includes_prefix_length = ps.req_yes_no("prefixIncludesPrefixLength")?;
            // Spec 12.3.5.1: when the prefix counts its own length, it is in the units of the
            // element.
            if includes_prefix_length
                && let Some(prefix_units) = l.prefix_units.take()
                && prefix_units != units
            {
                return Err(ps.sde(format!(
                    "With dfdl:prefixIncludesPrefixLength=\"yes\", the dfdl:lengthUnits of the \
                     dfdl:prefixLengthType {} ('{}') must be the same as those of the element ('{}')",
                    v.value.trim(),
                    prefix_units.as_str(),
                    units.as_str()
                )));
            }
            Length::Prefixed { prefix, includes_prefix_length, units }
        }
    })
}

fn check_units(
    ps: &PropSet,
    simple: Option<&SimpleType>,
    units: LengthUnits,
    common: &TermCommon,
) -> Result<(), Diagnostic> {
    let needs_bytes = match simple {
        None => Some("a complex element".to_string()),
        Some(s) if s.representation == Representation::Text || s.prim == PrimType::String => {
            check_padding(ps, s, units, common)?;
            Some("an element with text representation".to_string())
        }
        Some(_) if units == LengthUnits::Characters => {
            return Err(ps.sde("lengthUnits 'characters' is not allowed for binary representation"));
        }
        Some(s) => {
            let b = s.binary.as_ref();
            let calendar = b.and_then(|b| b.calendar_rep);
            let binary = b.is_some_and(|b| b.number_rep == BinaryNumberRep::Binary);
            match (s.prim, calendar) {
                (_, Some(rep @ (BinaryCalendarRep::BinarySeconds | BinaryCalendarRep::BinaryMilliseconds))) => {
                    Some(format!("a calendar with binaryCalendarRep '{rep}'"))
                }
                (PrimType::Float | PrimType::Double | PrimType::HexBinary, _) => Some(format!("binary {}", s.prim)),
                (PrimType::Decimal, _) if binary => Some(format!("binary {}", s.prim)),
                _ => None,
            }
        }
    };
    if units == LengthUnits::Bits
        && let Some(what) = needs_bytes
    {
        ps.report(Check::LengthUnits, ps.sde(format!("dfdl:lengthUnits 'bits' cannot be used for {what}")))?;
    }
    Ok(())
}

/// The encoding, if a character can have more than one byte or fewer than 8 bits.
fn multi_byte(common: &TermCommon) -> Option<Charset> {
    common.encoding.as_ref().and_then(Prop::as_const).copied().filter(|c| c.fixed_width() != Some(8))
}

/// Padding of a length in bytes needs characters of one byte (spec 12.3.7.1.1, 13.2). Text
/// whose content is longer than the length is not padded, so other pad characters only have an
/// effect in some of the data.
fn check_padding(ps: &PropSet, s: &SimpleType, units: LengthUnits, common: &TermCommon) -> Result<(), Diagnostic> {
    let Some(p) = s.text.as_ref().map(|t| &t.padding) else { return Ok(()) };
    let Some(cs) = multi_byte(common).filter(|_| units == LengthUnits::Bytes) else { return Ok(()) };
    if p.pad && s.prim == PrimType::String && s.facets.min_length.or(s.facets.length).is_some_and(|n| n > 0) {
        let m = format!(
            "The minLength facet is in characters, but padding is in bytes, because dfdl:lengthUnits is 'bytes'. The \
             characters of the encoding {} do not all have one byte",
            cs.name()
        );
        ps.report(Check::LengthUnits, ps.sde(m))?;
    }
    if let Some(c) = p.pad_char.filter(|c| !p.pad_is_byte && cs.encoded_bits(*c) != Some(8)) {
        let m = format!(
            "With dfdl:lengthUnits 'bytes', the pad character must have one byte, but '{c}' does not in {}",
            cs.name()
        );
        ps.report(Check::LengthUnits, ps.sde(m))?;
    }
    Ok(())
}

/// Implicit lengths of simple types (spec 12.3.3, Table 19).
fn implicit_simple(ps: &PropSet, s: &SimpleType, common: &TermCommon) -> Result<Length, Diagnostic> {
    let bits = |n: u64| Ok(Length::Explicit { length: Prop::Const(n), units: LengthUnits::Bits });
    let not_allowed = || {
        Err(ps.sde(format!(
            "lengthKind='implicit' is not allowed for type {} with representation='{}'",
            s.prim, s.representation
        )))
    };
    let type_name = s.prim.to_string();
    let type_name = type_name.trim_start_matches("xs:");
    let undetermined =
        |rep: String| Err(ps.sde(format!("Length of binary data '{type_name}'{rep} cannot be determined implicitly.")));
    // The length is the maxLength facet, which must equal the minLength facet (spec 5.3).
    // A missing minLength facet is 0.
    if matches!(s.prim, PrimType::String | PrimType::HexBinary)
        && let Some(max) = s.facets.max_length
        && s.facets.min_length != Some(max)
    {
        let ty = if s.prim == PrimType::String { "string" } else { "hexBinary" };
        let min = match s.facets.min_length {
            Some(min) => format!("not {min} and {max}"),
            None => format!("but minLength is missing and maxLength is {max}"),
        };
        return Err(
            ps.sde(format!("minLength and maxLength must be equal for type {ty} with lengthKind='implicit', {min}"))
        );
    }
    // Validation and the length would use different units (spec 12.3.3).
    if s.prim == PrimType::String
        && ps.get("lengthUnits").is_some_and(|v| v.value.trim() == "bytes")
        && let Some(cs) = multi_byte(common)
    {
        let m = format!(
            "dfdl:lengthKind 'implicit' for xs:string with dfdl:lengthUnits 'bytes' needs an encoding whose characters \
             all have one byte, but the encoding is {}. The length is in characters",
            cs.name()
        );
        ps.report(Check::LengthUnits, ps.sde(m))?;
    }
    match (s.prim, s.representation) {
        (PrimType::String, _) => match s.facets.max_length.or(s.facets.length) {
            Some(n) => Ok(Length::Explicit { length: Prop::Const(n), units: LengthUnits::Characters }),
            None => Err(ps.sde("dfdl:lengthKind 'implicit' for xs:string requires the maxLength facet")),
        },
        (PrimType::HexBinary, _) => match s.facets.max_length.or(s.facets.length) {
            Some(n) => Ok(Length::Explicit { length: Prop::Const(n), units: LengthUnits::Bytes }),
            None => Err(ps.sde("dfdl:lengthKind 'implicit' for xs:hexBinary requires the maxLength facet")),
        },
        (PrimType::Boolean, Representation::Text) => {
            let b = s.text.as_ref().and_then(|t| t.boolean.as_ref()).expect("text booleans have reps");
            let (Some(t), Some(f)) = (b.true_reps.as_const(), b.false_reps.as_const()) else {
                return Err(ps.sde(
                    "lengthKind 'implicit' for xs:boolean needs textBooleanTrueRep and textBooleanFalseRep \
                     that are not expressions",
                ));
            };
            let n = t.iter().chain(f).map(|r| r.chars().count()).max().unwrap_or(0) as u64;
            Ok(Length::Explicit { length: Prop::Const(n), units: LengthUnits::Characters })
        }
        (_, Representation::Text) => not_allowed(),
        (PrimType::Boolean, Representation::Binary) => bits(32),
        (PrimType::Float, _) => bits(32),
        (PrimType::Double, _) => bits(64),
        (p, Representation::Binary) if p.is_integer() || p == PrimType::Decimal => {
            let rep = s.binary.as_ref().map(|b| b.number_rep).unwrap_or(BinaryNumberRep::Binary);
            match (rep, p.fixed_bits()) {
                (BinaryNumberRep::Binary, Some(n)) => bits(n as u64),
                (BinaryNumberRep::Binary, None) => undetermined(String::new()),
                _ => Err(ps.sde("lengthKind='implicit' is not allowed with packed binary formats")),
            }
        }
        (PrimType::DateTime | PrimType::Date | PrimType::Time, Representation::Binary) => {
            match s.binary.as_ref().and_then(|b| b.calendar_rep) {
                Some(BinaryCalendarRep::BinarySeconds) if s.prim == PrimType::DateTime => bits(32),
                Some(BinaryCalendarRep::BinaryMilliseconds) if s.prim == PrimType::DateTime => bits(64),
                Some(rep) => undetermined(format!(" with binaryCalendarRep='{rep}'")),
                None => not_allowed(),
            }
        }
        _ => not_allowed(),
    }
}
