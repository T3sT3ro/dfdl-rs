//! Compares a parsed infoset with the expected infoset of a test case.

use crate::suite::ENode;
use dfdl_core::infoset::{Infoset, NodeId};
use dfdl_core::value::parse_xsd_double;
use dfdl_core::{Calendar, PrimType, Value};
use std::cmp::Ordering;

/// Returns a description of the first difference.
pub fn compare(actual: &Infoset, expected: &ENode) -> Result<(), String> {
    let root = actual.root().ok_or("The parse produced no infoset")?;
    node(actual, root, expected, &format!("/{}", expected.local))
}

fn visible_children(a: &Infoset, id: NodeId) -> Vec<NodeId> {
    a.node(id).children.iter().copied().filter(|c| !a.node(*c).hidden).collect()
}

fn node(a: &Infoset, id: NodeId, e: &ENode, path: &str) -> Result<(), String> {
    let n = a.node(id);
    if n.name.local != e.local {
        return Err(format!("{path}: expected element {}, found {}", e.local, n.name.local));
    }
    if n.nilled != e.nil {
        return Err(format!("{path}: expected nilled={}, found nilled={}", e.nil, n.nilled));
    }
    let kids = visible_children(a, id);
    if !e.children.is_empty() || !kids.is_empty() {
        if n.prim.is_some() {
            return Err(format!("{path}: expected a complex element, found a simple one"));
        }
        for (i, (k, ek)) in kids.iter().zip(&e.children).enumerate() {
            node(a, *k, ek, &format!("{path}/{}[{}]", ek.local, i + 1))?;
        }
        if kids.len() != e.children.len() {
            let names = |v: Vec<String>| v.join(", ");
            return Err(format!(
                "{path}: expected {} children ({}), found {} ({})",
                e.children.len(),
                names(e.children.iter().map(|c| c.local.clone()).collect()),
                kids.len(),
                names(kids.iter().map(|k| a.node(*k).name.local.clone()).collect())
            ));
        }
        return Ok(());
    }
    if n.nilled {
        return Ok(());
    }
    let Some(prim) = n.prim else {
        return if e.text.trim().is_empty() {
            Ok(())
        } else {
            Err(format!("{path}: expected value '{}', found a complex element", e.text))
        };
    };
    let actual: String = match &n.value {
        Some(v) => v.to_canonical_string().chars().map(dfdl_xml::to_xml_char).collect(),
        None => String::new(),
    };
    // An XML reader turns CR and CRLF into LF, so an infoset that is written as XML and read
    // back has LF where the data had CR.
    let read_back = actual.replace("\r\n", "\n").replace('\r', "\n");
    if actual == e.text || read_back == e.text || values_equal(prim, n.value.as_ref(), &e.text) {
        return Ok(());
    }
    Err(format!("{path}: expected '{}', found '{actual}'", e.text))
}

fn values_equal(prim: PrimType, v: Option<&Value>, text: &str) -> bool {
    let Some(v) = v else { return false };
    match prim {
        PrimType::String | PrimType::AnyUri => false,
        PrimType::Float | PrimType::Double => match (v.as_f64(), parse_xsd_double(text.trim())) {
            (Some(a), Some(b)) => {
                a == b || (a.is_nan() && b.is_nan()) || (prim == PrimType::Float && (a as f32) == (b as f32))
            }
            _ => false,
        },
        PrimType::HexBinary => v.to_canonical_string().eq_ignore_ascii_case(text.trim()),
        // Like Daffodil's runner, times are compared to the millisecond.
        PrimType::DateTime | PrimType::Time => {
            let millis = |v: &Value| match v {
                Value::DateTime(c) | Value::Time(c) => {
                    let c = Calendar { nanos: c.nanos / 1_000_000 * 1_000_000, ..c.clone() };
                    Some(if prim == PrimType::Time { Value::Time(c) } else { Value::DateTime(c) })
                }
                _ => None,
            };
            let expected = Value::parse_lexical(prim, text.trim()).ok();
            match (expected.as_ref().and_then(millis), millis(v)) {
                (Some(a), Some(b)) => a.compare(&b) == Some(Ordering::Equal),
                _ => false,
            }
        }
        _ => Value::parse_lexical(prim, text.trim()).is_ok_and(|x| x.compare(v) == Some(Ordering::Equal)),
    }
}
