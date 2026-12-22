//! The character sets that the tests of Daffodil define in Scala.

use dfdl::{CharTable, Charset, Charsets};
use dfdl_io::BitOrder;

/// The character sets, by name.
pub fn charsets() -> Charsets {
    let mut c = Charsets::default();
    // ISO-8859-1 with the codes in reverse order: code 0 is U+00FF.
    let chars: Vec<char> = (0..=255u8).rev().map(char::from).collect();
    let reverse = CharTable::define(
        "X-DFDL-ISO-8859-1-8-BIT-PACKED-LSB-FIRST-REVERSE",
        8,
        chars,
        BitOrder::MostSignificantBitFirst,
        true,
        Some('\u{FF}'),
    );
    c.add(Charset::Table(reverse)).expect("the names differ from the predefined ones");
    c
}
