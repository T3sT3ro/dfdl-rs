//! Simple types: representation, facets and the prefix length element.

use crate::features::{binary, text};
use crate::lower::{Ctx, ElemUse, Lowerer};
use crate::props::PropSet;
use crate::schema_set::Global;
use dfdl_core::props::Representation;
use dfdl_core::qname::ns;
use dfdl_core::xml::XmlElement;
use dfdl_core::{Diagnostic, PrimType, QName, Value};
use dfdl_ir::{ElementId, Facets, InvalidRestrictionPolicy, SimpleType};
use std::collections::BTreeMap;
use std::sync::Arc;

pub fn lower(
    l: &mut Lowerer,
    ps: &PropSet,
    prim: PrimType,
    facets: Facets,
    has_rep: bool,
) -> Result<SimpleType, Diagnostic> {
    let runtime_properties = runtime_properties(ps)?;
    if !has_rep {
        return Ok(SimpleType {
            prim,
            representation: Representation::Text,
            text: None,
            binary: None,
            facets,
            blob: false,
            runtime_properties,
        });
    }
    let blob = prim == PrimType::AnyUri && is_blob(ps)?;
    let representation = match prim {
        PrimType::HexBinary => Representation::Binary,
        PrimType::AnyUri if blob => Representation::Binary,
        PrimType::String => {
            if ps.get("representation").is_some_and(|v| v.value.trim() == "binary") {
                // Strings are always text; Daffodil accepts the property and ignores it.
            }
            Representation::Text
        }
        _ => ps.req_enum("representation", Representation::parse)?,
    };
    let binary = if representation == Representation::Binary { Some(binary::lower(l, ps, prim)?) } else { None };
    let text = if representation == Representation::Text {
        Some(text::lower(l, ps, prim)?)
    } else if let Some(rep) = binary.as_ref().and_then(|b| b.calendar_rep).filter(|r| r.is_decimal_digits()) {
        // Packed and BCD calendars are digits laid out by dfdl:calendarPattern.
        let calendar = text::lower_calendar(ps, prim, Some(rep))?;
        Some(dfdl_ir::TextRep { calendar: Some(calendar), ..Default::default() })
    } else {
        None
    };
    Ok(SimpleType { prim, representation, text, binary, facets, blob, runtime_properties })
}

/// Daffodil's dfdlx:runtimeProperties, a space-separated list of `key=value` pairs.
fn runtime_properties(ps: &PropSet) -> Result<BTreeMap<String, String>, Diagnostic> {
    let mut map = BTreeMap::new();
    let Some(list) = ps.get("dfdlx:runtimeProperties") else { return Ok(map) };
    for pair in list.value.split_whitespace() {
        match pair.split_once('=') {
            Some((k, v)) if !k.is_empty() && !v.is_empty() && !v.contains('=') => {
                map.insert(k.to_string(), v.to_string());
            }
            _ => {
                return Err(ps.sde(format!(
                    "dfdlx:runtimeProperties must be a space-separated list of \"key=value\" pairs: \"{pair}\" is invalid"
                )));
            }
        }
    }
    Ok(map)
}

/// Whether an xs:anyURI element is a large binary object (Daffodil's dfdlx:objectKind).
fn is_blob(ps: &PropSet) -> Result<bool, Diagnostic> {
    match ps.get("dfdlx:objectKind").map(|v| v.value.trim()) {
        None => Ok(false),
        Some("bytes") => {
            if ps.get("lengthKind").is_some_and(|v| v.value.trim() != "explicit") {
                return Err(ps.sde("Elements with dfdlx:objectKind='bytes' must have dfdl:lengthKind='explicit'"));
            }
            Ok(true)
        }
        Some("chars") => Err(ps.sde("dfdlx:objectKind='chars' is not supported.")),
        Some(v) => Err(ps.sde(format!("dfdlx:objectKind must be 'bytes' or 'chars', not '{v}'"))),
    }
}

/// Collects facets from restriction levels, outermost (most derived) first.
pub fn collect_facets(
    levels: &[XmlElement],
    prim: PrimType,
    pattern_policy: InvalidRestrictionPolicy,
) -> Result<Facets, Diagnostic> {
    let mut f = Facets::default();
    // Apply from the base outwards so that derived types override.
    for r in levels.iter().rev() {
        let mut enums = Vec::new();
        let mut step_patterns = Vec::new();
        let has = |name: &str| r.elements().any(|c| c.name.ns == ns::XSD && c.name.local == name);
        for (a, b) in [("max", "Max"), ("min", "Min")] {
            if has(&format!("{a}Inclusive")) && has(&format!("{a}Exclusive")) {
                return Err(Diagnostic::sde(format!(
                    "{b}Inclusive and {b}Exclusive cannot be specified for the same simple type"
                ))
                .with_loc(Some(r.loc.clone())));
            }
        }
        for other in ["minLength", "maxLength"] {
            if has("length") && has(other) {
                return Err(Diagnostic::sde(format!(
                    "A restriction that has the length facet cannot also have the {other} facet \
                     (XSD constraint length-minLength-maxLength)"
                ))
                .with_loc(Some(r.loc.clone())));
            }
        }
        if !matches!(prim, PrimType::String | PrimType::HexBinary | PrimType::AnyUri)
            && ["length", "minLength", "maxLength"].iter().any(|f| has(f))
        {
            return Err(Diagnostic::sde(format!(
                "Facets length, minLength and maxLength are not allowed on types derived from type {prim}"
            ))
            .with_loc(Some(r.loc.clone())));
        }
        for c in r.elements() {
            if c.name.ns != ns::XSD {
                continue;
            }
            let v = c.attr("value").unwrap_or("").to_string();
            let num = |s: &str| {
                s.trim()
                    .parse::<u64>()
                    .map_err(|_| Diagnostic::sde(format!("Invalid facet value '{s}'")).with_loc(Some(c.loc.clone())))
            };
            let val = |s: &str| {
                let ty = if prim.is_numeric() || prim.is_calendar() { prim } else { PrimType::Decimal };
                Value::parse_lexical(ty, s)
                    .map_err(|m| Diagnostic::sde(format!("Invalid facet value: {m}")).with_loc(Some(c.loc.clone())))
            };
            // A restriction can only narrow the lengths of its base type (XSD Part 2, 4.3.1.4,
            // 4.3.2.4 and 4.3.3.4).
            let narrow = |name: &str, n: u64, base: Option<u64>, ok: fn(u64, u64) -> bool, rel: &str| match base {
                Some(b) if !ok(n, b) => Err(Diagnostic::sde(format!(
                    "The value {n} of the {name} facet must be {rel} the value {b} for the base type \
                     (XSD constraint {name}-valid-restriction)"
                ))
                .with_loc(Some(c.loc.clone()))),
                _ => Ok(n),
            };
            match c.name.local.as_str() {
                "length" => f.length = Some(narrow("length", num(&v)?, f.length, |n, b| n == b, "equal to")?),
                "minLength" => {
                    f.min_length = Some(narrow("minLength", num(&v)?, f.min_length, |n, b| n >= b, "at least")?)
                }
                "maxLength" => {
                    f.max_length = Some(narrow("maxLength", num(&v)?, f.max_length, |n, b| n <= b, "at most")?)
                }
                // DFDL allows the pattern facet only on strings (spec 5.2).
                "pattern" if prim != PrimType::String => match pattern_policy {
                    InvalidRestrictionPolicy::Error => {
                        return Err(Diagnostic::sde(format!(
                            "Pattern restriction is allowed only on xs:string and types derived from it, not on {prim}"
                        ))
                        .with_loc(Some(c.loc.clone())));
                    }
                    InvalidRestrictionPolicy::Ignore => {}
                    InvalidRestrictionPolicy::Validate => step_patterns.push(v),
                },
                "pattern" => step_patterns.push(v),
                "enumeration" => enums.push(v),
                "minInclusive" => f.min_inclusive = Some(val(&v)?),
                "maxInclusive" => f.max_inclusive = Some(val(&v)?),
                "minExclusive" => f.min_exclusive = Some(val(&v)?),
                "maxExclusive" => f.max_exclusive = Some(val(&v)?),
                "totalDigits" => f.total_digits = Some(num(&v)? as u32),
                "fractionDigits" => f.fraction_digits = Some(num(&v)? as u32),
                "whiteSpace" | "simpleType" | "annotation" => {}
                other => {
                    return Err(
                        Diagnostic::sde(format!("Facet xs:{other} is not supported")).with_loc(Some(c.loc.clone()))
                    );
                }
            }
        }
        if !step_patterns.is_empty() {
            f.patterns.push(step_patterns);
        }
        if !enums.is_empty() {
            // A restriction can only remove values of its base type (XSD Part 2, 4.3.5.4).
            let same = |a: &str, b: &str| match (Value::parse_lexical(prim, a), Value::parse_lexical(prim, b)) {
                (Ok(x), Ok(y)) => x.compare(&y) == Some(std::cmp::Ordering::Equal),
                _ => a == b,
            };
            if let Some(v) =
                enums.iter().find(|v| !f.enumerations.is_empty() && !f.enumerations.iter().any(|b| same(v, b)))
            {
                return Err(Diagnostic::sde(format!(
                    "The enumeration values of a restriction must be a subset of those of its base type, but '{v}' \
                     is not one of {} (XSD constraint enumeration-valid-restriction)",
                    f.enumerations.join(", ")
                ))
                .with_loc(Some(r.loc.clone())));
            }
            f.enumerations = enums;
        }
    }
    check_facet_bounds(&f).map_err(|m| Diagnostic::sde(m).with_loc(levels.first().map(|r| r.loc.clone())))?;
    Ok(f)
}

/// The lower bounds of the facets must not be greater than the upper bounds (XSD Part 2,
/// 4.3).
fn check_facet_bounds(f: &Facets) -> Result<(), String> {
    let order = |lo: String, lo_name: &str, hi: String, hi_name: &str| {
        format!("The facet {lo_name} ({lo}) must be less than or equal to the facet {hi_name} ({hi})")
    };
    if let (Some(min), Some(max)) = (f.min_length, f.max_length)
        && min > max
    {
        return Err(order(min.to_string(), "minLength", max.to_string(), "maxLength"));
    }
    if let (Some(min), Some(len)) = (f.min_length, f.length)
        && min > len
    {
        return Err(order(min.to_string(), "minLength", len.to_string(), "length"));
    }
    if let (Some(len), Some(max)) = (f.length, f.max_length)
        && len > max
    {
        return Err(order(len.to_string(), "length", max.to_string(), "maxLength"));
    }
    if let (Some(fd), Some(td)) = (f.fraction_digits, f.total_digits)
        && fd > td
    {
        return Err(format!("The facet fractionDigits ({fd}) must not exceed the facet totalDigits ({td})"));
    }
    let lows = [(&f.min_inclusive, "minInclusive"), (&f.min_exclusive, "minExclusive")];
    let highs = [(&f.max_inclusive, "maxInclusive"), (&f.max_exclusive, "maxExclusive")];
    for (lo, lo_name) in lows {
        for (hi, hi_name) in highs {
            if let (Some(lo), Some(hi)) = (lo, hi)
                && lo.compare(hi) == Some(std::cmp::Ordering::Greater)
            {
                return Err(order(lo.to_canonical_string(), lo_name, hi.to_canonical_string(), hi_name));
            }
        }
    }
    Ok(())
}

/// Creates the hidden element that describes a length prefix (dfdl:prefixLengthType).
pub fn lower_prefix_element(l: &mut Lowerer, q: &QName, g: Global) -> Result<ElementId, Diagnostic> {
    // Spec 12.3.5.2: a prefix can have its own prefix of another type, but that prefix cannot
    // have one.
    if let Some(outer) = l.prefix_types.last() {
        let msg = if l.prefix_types.contains(q) {
            format!(
                "The dfdl:prefixLengthType {} of a length prefix must not be the type of the length prefix itself",
                l.display_name(q)
            )
        } else if l.prefix_types.len() > 1 {
            format!(
                "Length prefixes can be nested only one level deep, but the dfdl:prefixLengthType {} has the length \
                 prefix {}, which has the length prefix {}",
                l.display_name(&l.prefix_types[0]),
                l.display_name(outer),
                l.display_name(q)
            )
        } else {
            String::new()
        };
        if !msg.is_empty() {
            return Err(Diagnostic::sde(msg).with_loc(Some(g.xml.loc.clone())));
        }
    }
    l.prefix_types.push(q.clone());
    let id = lower_type_element(l, &format!("_prefix_{}", q.local), g, Ctx { hidden: true, prefix: true });
    l.prefix_types.pop();
    let id = id?;
    let q = l.display_name(q);
    let e = l.elements[id.0 as usize].as_ref().unwrap();
    // A prefix can have its own prefix (spec 12.3.5).
    if !matches!(
        e.length,
        dfdl_ir::Length::Explicit { length: dfdl_ir::Prop::Const(_), .. } | dfdl_ir::Length::Prefixed { .. }
    ) {
        return Err(Diagnostic::sde(format!("dfdl:prefixLengthType {q} must have a fixed length"))
            .with_loc(Some(e.common.loc.clone())));
    }
    Ok(id)
}

/// Creates a hidden element named `name` whose type is the global simple type `g`.
pub fn lower_type_element(l: &mut Lowerer, name: &str, g: Global, ctx: Ctx) -> Result<ElementId, Diagnostic> {
    // A synthetic local element declaration with a copy of the type as its anonymous type.
    let mut decl = (*g.xml).clone();
    decl.name = QName::new(ns::XSD, "element");
    decl.attrs = vec![dfdl_core::xml::XmlAttr { name: QName::local("name"), value: name.to_string() }];
    decl.children.clear();
    let mut st = (*g.xml).clone();
    st.attrs.retain(|a| a.name.local != "name");
    decl.children.push(dfdl_core::xml::XmlNode::Element(st));
    let u = ElemUse { decl: Arc::new(decl), decl_doc: g.doc, global: false, reference: None };
    l.lower_element(u, ctx)
}
