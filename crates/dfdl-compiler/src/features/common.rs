//! Properties that every term has: alignment, skips, markup, encoding and bit order.

use crate::lower::Lowerer;
use crate::props::PropSet;
use dfdl_core::props::{AlignmentKind, AlignmentUnits, BitOrder, DelimiterPolicy, EncodingErrorPolicy, Utf16Width};
use dfdl_core::{Check, Diagnostic, PrimType};
use dfdl_io::Charset;
use dfdl_ir::literals::{EntityRules, LiteralPart, parse_literal, parse_literal_list};
use dfdl_ir::markup::DelimList;
use dfdl_ir::{FillByte, Markup, NoFillByte, Prop, Statements, TermCommon};

/// Checks dfdl:textBidi, whose only valid value is 'no' (spec 13.3).
fn check_text_bidi(ps: &PropSet, required: bool) -> Result<(), Diagnostic> {
    let value = if required { Some(ps.req("textBidi")?) } else { ps.get("textBidi") };
    match value.map(|v| v.value.trim()) {
        None | Some("no") => Ok(()),
        Some(v) => Err(ps.sde(format!("Property textBidi must be 'no', not '{v}'"))),
    }
}

/// dfdl:floating of an element (spec 14.4).
pub fn floating(l: &Lowerer, ps: &PropSet, has_rep: bool) -> Result<bool, Diagnostic> {
    if l.opts.tunables.require_floating_property {
        ps.req("floating")?;
    }
    if has_rep {
        ps.needed("floating", "no")?;
    }
    ps.yes_no("floating", false)
}

/// Builds the common part of a term. `needs_text` is true when the term itself has text
/// (text content, separators); markup also makes the encoding required.
pub fn lower_term_common(
    l: &mut Lowerer,
    ps: &PropSet,
    description: String,
    statements: Statements,
    has_rep: bool,
    needs_text: bool,
) -> Result<TermCommon, Diagnostic> {
    let markup = if has_rep { lower_markup(ps)? } else { Markup::default() };
    // Terms with a representation need the properties of alignment (spec 10, Appendix G).
    let units = if has_rep {
        ps.req_enum("alignmentUnits", AlignmentUnits::parse)?
    } else {
        ps.enum_or("alignmentUnits", AlignmentUnits::parse, AlignmentUnits::Bytes)?
    };
    let unit_bits = if units == AlignmentUnits::Bytes { 8 } else { 1 };
    let alignment_bits = match ps.get("alignment").map(|v| v.value.trim().to_string()) {
        None if has_rep => return Err(ps.sde("Property alignment is not defined.")),
        None => 1,
        Some(a) if a == "implicit" => 1,
        Some(a) => {
            let n: u64 = a.parse().map_err(|_| {
                ps.sde(format!("Property alignment must be 'implicit' or a positive integer, not '{a}'"))
            })?;
            // The spec allows any alignment, not only powers of 2 (12.1).
            if n == 0 {
                return Err(ps.sde("Property alignment must be 'implicit' or a positive integer, not 0"));
            }
            n * unit_bits
        }
    };
    let alignment_kind = ps.enum_or("dfdlx:alignmentKind", AlignmentKind::parse, AlignmentKind::Automatic)?;
    let manual_alignment = alignment_kind == AlignmentKind::Manual;
    let alignment_bits = if manual_alignment { 1 } else { alignment_bits };
    let skip = |name: &str| -> Result<u64, Diagnostic> {
        let bits = if has_rep { ps.req_u64(name)?.saturating_mul(unit_bits) } else { 0 };
        let limit = l.opts.tunables.max_skip_length_in_bytes.saturating_mul(8);
        if bits > limit {
            return Err(ps.sde(format!(
                "Tunable Limit Exceeded: Property {name} is {bits} bits, which is larger than the limit of {limit} \
                 bits (tunable maxSkipLengthInBytes)"
            )));
        }
        Ok(bits)
    };
    let leading_skip_bits = skip("leadingSkip")?;
    let trailing_skip_bits = skip("trailingSkip")?;
    let has_markup = markup.initiator.is_some() || markup.terminator.is_some();
    let encoding = if has_rep && (needs_text || has_markup) {
        Some(lower_encoding(ps)?)
    } else {
        match ps.get("encoding") {
            Some(_) if has_rep => lower_encoding(ps).ok(),
            _ => None,
        }
    };
    let bit_order = if has_rep {
        ps.needed_enum("bitOrder", BitOrder::parse, "mostSignificantBitFirst")?
    } else {
        ps.enum_or("bitOrder", BitOrder::parse, BitOrder::MostSignificantBitFirst)?
    };
    let bit_order = match bit_order {
        BitOrder::MostSignificantBitFirst => dfdl_io::BitOrder::MostSignificantBitFirst,
        BitOrder::LeastSignificantBitFirst => dfdl_io::BitOrder::LeastSignificantBitFirst,
    };
    let t = &l.opts.tunables;
    if t.require_encoding_error_policy_property && encoding.is_some() {
        ps.req("encodingErrorPolicy")?;
    }
    let has_text = has_rep && (needs_text || has_markup);
    let encoding_error_policy = if has_text {
        ps.needed_enum("encodingErrorPolicy", EncodingErrorPolicy::parse, "replace")?
    } else {
        ps.enum_or("encodingErrorPolicy", EncodingErrorPolicy::parse, EncodingErrorPolicy::Replace)?
    };
    if has_text {
        ps.needed("textBidi", "no")?;
    }
    if encoding.is_some() {
        check_text_bidi(ps, t.require_text_bidi_property)?;
    }
    let utf16 = matches!(encoding, Some(Prop::Const(Charset::Utf16Be | Charset::Utf16Le)));
    let utf16_width = if has_text && utf16 {
        ps.needed_enum("utf16Width", Utf16Width::parse, "fixed")?
    } else {
        ps.enum_or("utf16Width", Utf16Width::parse, Utf16Width::Fixed)?
    };
    let fill_byte = if has_rep { lower_fill_byte(ps, encoding.as_ref())? } else { Err(NoFillByte::NotDefined) };
    Ok(TermCommon {
        loc: ps.loc.clone(),
        description,
        alignment_bits,
        manual_alignment,
        leading_skip_bits,
        trailing_skip_bits,
        markup,
        encoding,
        utf16_variable: utf16_width == Utf16Width::Variable,
        encoding_error_policy,
        bit_order,
        fill_byte,
        statements,
    })
}

/// dfdl:fillByte: a byte entity, or a character whose encoding is one byte.
fn lower_fill_byte(ps: &PropSet, encoding: Option<&Prop<Charset>>) -> Result<FillByte, Diagnostic> {
    let Some(v) = ps.get("fillByte") else { return Ok(Err(NoFillByte::NotDefined)) };
    let lit =
        parse_literal(v.value.trim(), EntityRules::PLAIN).map_err(|m| ps.sde(format!("Property fillByte: {m}")))?;
    match lit.parts.as_slice() {
        [LiteralPart::Byte(b)] => Ok(Ok(*b)),
        [LiteralPart::Char(c)] => Ok(match encoding {
            Some(Prop::Const(charset)) => dfdl_ir::fill_character(*c, *charset),
            Some(Prop::Expr(_)) => Err(NoFillByte::EncodingNotKnown(*c)),
            None => dfdl_ir::fill_character(*c, Charset::Iso8859_1),
        }),
        _ => Err(ps.sde(format!("Property fillByte '{}' must be a byte entity or 1 character", v.value.trim()))),
    }
}

/// Common properties of an element; text content needs an encoding.
pub fn lower(
    l: &mut Lowerer,
    ps: &PropSet,
    description: String,
    statements: Statements,
    has_rep: bool,
    simple: Option<&dfdl_ir::SimpleType>,
) -> Result<TermCommon, Diagnostic> {
    let text_content = simple.is_some_and(|s| s.text.is_some());
    let char_units = ps.get("lengthUnits").is_some_and(|v| v.value.trim() == "characters")
        && ps.get("lengthKind").is_some_and(|v| matches!(v.value.trim(), "explicit" | "prefixed"));
    let delimited = ps.get("lengthKind").is_some_and(|v| v.value.trim() == "delimited") && simple.is_some();
    let mut c = lower_term_common(l, ps, description, statements, has_rep, text_content || char_units || delimited)?;
    if !c.manual_alignment
        && ps.get("alignment").is_some_and(|v| v.value.trim() == "implicit")
        && let Some(b) = simple.and_then(|s| s.binary.as_ref().map(|b| (s.prim, b)))
    {
        c.alignment_bits = implicit_binary_alignment(b.0, b.1);
    }
    // The terminator ends the region that dfdl:trailingSkip follows (spec 12.1, Table 14).
    if c.trailing_skip_bits > 0
        && c.markup.terminator.is_none()
        && ps.get("lengthKind").is_some_and(|v| v.value.trim() == "delimited")
    {
        return Err(ps.sde(
            "dfdl:trailingSkip is not 0 and dfdl:lengthKind is 'delimited', so a dfdl:terminator must be defined",
        ));
    }
    if text_content
        && !c.manual_alignment
        && let Some(Prop::Const(cs)) = &c.encoding
    {
        check_text_alignment(ps, &c, *cs)?;
    }
    Ok(c)
}

/// The alignment of text content must be a multiple of the alignment that its encoding
/// requires (spec 12.1.2).
fn check_text_alignment(ps: &PropSet, c: &TermCommon, cs: Charset) -> Result<(), Diagnostic> {
    let declared = ps.get("alignment").is_some_and(|v| v.value.trim() != "implicit");
    let mandatory = if cs.is_bit_packed() { 1 } else { 8 };
    if declared && !c.alignment_bits.is_multiple_of(mandatory) {
        return Err(ps.sde(format!(
            "The alignment ({} bits) must be a multiple of the alignment that encoding {} requires ({mandatory} bits) for textual data",
            c.alignment_bits,
            cs.name()
        )));
    }
    Ok(())
}

/// The implicit alignment of binary data (spec 12.1.1, Table 15).
fn implicit_binary_alignment(prim: PrimType, b: &dfdl_ir::BinaryRep) -> u64 {
    use dfdl_core::props::{BinaryCalendarRep, BinaryNumberRep};
    match prim {
        PrimType::Float | PrimType::Boolean => 32,
        PrimType::Double => 64,
        p if p.is_calendar() => match b.calendar_rep {
            Some(BinaryCalendarRep::BinarySeconds) => 32,
            Some(BinaryCalendarRep::BinaryMilliseconds) => 64,
            _ => 8,
        },
        p if b.number_rep == BinaryNumberRep::Binary => p.fixed_bits().map(u64::from).unwrap_or(8),
        _ => 8,
    }
}

pub fn lower_encoding(ps: &PropSet) -> Result<Prop<Charset>, Diagnostic> {
    let v = ps.req("encoding")?;
    ps.prop(v, |s| ps.charsets.lookup(s).ok_or_else(|| format!("Unsupported encoding '{}'", s.trim())))
}

/// Parses a delimiter property: empty means none.
pub fn delimiters(ps: &PropSet, name: &str) -> Result<Option<Prop<DelimList>>, Diagnostic> {
    let v = ps.req(name)?;
    if v.value.trim().is_empty() {
        return Ok(None);
    }
    let p = ps.prop(v, |s| parse_literal_list(s, EntityRules::DELIMITER))?;
    if let Prop::Const(list) = &p {
        if list.is_empty() {
            return Ok(None);
        }
        // Separators cannot be empty (spec 14.2).
        if name == "separator" && list.iter().any(|l| l.is_es()) {
            return Err(ps.sde("dfdl:separator contains disallowed %ES;"));
        }
    }
    Ok(Some(p))
}

fn lower_markup(ps: &PropSet) -> Result<Markup, Diagnostic> {
    let initiator = delimiters(ps, "initiator")?;
    let terminator = delimiters(ps, "terminator")?;
    let ignore_case = if initiator.is_some() || terminator.is_some() {
        ps.req_yes_no("ignoreCase")?
    } else {
        ps.yes_no("ignoreCase", false)?
    };
    let output_new_line = match ps.get("outputNewLine") {
        Some(v) => ps.prop(v, dfdl_ir::markup::new_line)?,
        None => {
            if ["initiator", "terminator"].iter().any(|p| uses_new_line(ps, p)) {
                ps.needed_to_unparse("outputNewLine", "%LF;");
            }
            Prop::Const("\n".to_string())
        }
    };
    let document_final_terminator_can_be_missing = if terminator.is_some() {
        ps.needed_yes_no("documentFinalTerminatorCanBeMissing", false)?
    } else {
        ps.yes_no("documentFinalTerminatorCanBeMissing", false)?
    };
    Ok(Markup { initiator, terminator, ignore_case, output_new_line, document_final_terminator_can_be_missing })
}

/// An element that has an initiator or a terminator cannot require the other one for its
/// empty or nil representation (spec 12.2, 13.16).
pub fn check_delimiter_policy(
    ps: &PropSet,
    property: &str,
    policy: DelimiterPolicy,
    markup: &Markup,
) -> Result<(), Diagnostic> {
    let missing = match (policy, &markup.initiator, &markup.terminator) {
        (DelimiterPolicy::Terminator, Some(_), None) => "terminator",
        (DelimiterPolicy::Initiator, None, Some(_)) => "initiator",
        _ => return Ok(()),
    };
    // The element has no empty representation if its length is fixed and not 0.
    let length = ps.get("length").map(|v| v.value.trim());
    let fixed = ps.get("lengthKind").is_some_and(|v| v.value.trim() == "explicit")
        && !ps.is_expression("length")
        && length != Some("0");
    if fixed && property == "emptyValueDelimiterPolicy" {
        return Ok(());
    }
    let m = format!("dfdl:{property} is '{missing}', but dfdl:{missing} is not defined");
    ps.report(Check::DelimiterPolicy, ps.sde(m))
}

/// True if the delimiters of the property contain %NL;, for which the unparser writes
/// dfdl:outputNewLine.
pub fn uses_new_line(ps: &PropSet, name: &str) -> bool {
    ps.get(name).is_some_and(|v| v.value.contains("%NL;"))
}
