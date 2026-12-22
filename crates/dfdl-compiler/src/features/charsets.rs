//! Character sets that a schema defines with Daffodil's dfdlx:defineCharacterSet.

use crate::schema_set::SchemaSet;
use dfdl_core::Diagnostic;
use dfdl_core::props::BitOrder;
use dfdl_io::{CharTable, Charset, Charsets};
use dfdl_ir::literals::{EntityRules, decode_text_with};

/// The widest code unit of a defined character set, in bits.
const MAX_WIDTH: u32 = 8;

/// Checks the definitions of the schema set and adds their character sets to those that
/// the application provides.
pub fn define(set: &SchemaSet, provided: &Charsets) -> Result<Charsets, Diagnostic> {
    let mut charsets = provided.clone();
    let mut seen: Vec<&dfdl_core::SchemaLoc> = Vec::new();
    for g in &set.charset_defs {
        let e = &g.xml;
        // A document that is loaded twice defines the same character set again.
        if seen.contains(&&e.loc) {
            continue;
        }
        seen.push(&e.loc);
        let sde = |m: String| Diagnostic::sde(m).with_loc(Some(e.loc.clone()));
        let attr = |name: &str| {
            e.attr(name)
                .map(str::trim)
                .ok_or_else(|| sde(format!("The attribute '{name}' must appear on dfdlx:defineCharacterSet")))
        };
        let name = attr("name")?;
        if provided.lookup(name).is_some() {
            return Err(sde(format!(
                "The dfdlx:defineCharacterSet name '{name}' is already a defined/registered charset name, \
                 and a schema cannot define a predefined character set again"
            )));
        }
        let width = attr("width")?;
        let bits = match width.parse::<u32>() {
            Ok(n) if (1..=MAX_WIDTH).contains(&n) => n,
            _ => {
                return Err(sde(format!(
                    "The width attribute must be an integer from 1 to {MAX_WIDTH}, but it is '{width}'"
                )));
            }
        };
        let chars: Vec<char> = decode_text_with(attr("codePoints")?, EntityRules::ESCAPE)
            .map_err(|m| sde(format!("The codePoints attribute is not valid: {m}")))?
            .chars()
            .collect();
        if chars.len() != 1 << bits {
            return Err(sde(format!(
                "The codePoints attribute of dfdlx:defineCharacterSet must contain exactly {} characters, \
                 but it contains {} after DFDL entities are replaced",
                1 << bits,
                chars.len()
            )));
        }
        let replacement = attr("replacement")?;
        let replacement = match replacement.parse::<usize>() {
            Ok(n) if n < chars.len() => chars[n],
            _ => {
                return Err(sde(format!(
                    "The replacement attribute must be a code from 0 to {}, but it is '{replacement}'",
                    chars.len() - 1
                )));
            }
        };
        let bit_order = attr("bitOrder")?;
        let bit_order = BitOrder::parse(bit_order).ok_or_else(|| {
            sde(format!(
                "The bitOrder attribute must be 'mostSignificantBitFirst' or 'leastSignificantBitFirst', \
                 but it is '{bit_order}'"
            ))
        })?;
        let packed = match attr("alignment")? {
            "1" => true,
            "8" => false,
            a => return Err(sde(format!("The alignment attribute must be 1 or 8 bits, but it is '{a}'"))),
        };
        let replacement = (replacement != char::REPLACEMENT_CHARACTER).then_some(replacement);
        let bit_order = match bit_order {
            BitOrder::MostSignificantBitFirst => dfdl_io::BitOrder::MostSignificantBitFirst,
            BitOrder::LeastSignificantBitFirst => dfdl_io::BitOrder::LeastSignificantBitFirst,
        };
        let table = CharTable::define(name, bits as u8, chars, bit_order, packed, replacement);
        charsets.add(Charset::Table(table)).map_err(|_| {
            sde(format!("The character set {name} is defined more than once by dfdlx:defineCharacterSet"))
        })?;
    }
    Ok(charsets)
}
