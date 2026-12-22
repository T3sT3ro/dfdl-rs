//! Lengths of elements (spec 12.3).

use crate::{ElementId, Prop};
use dfdl_core::props::LengthUnits;

/// How the length of an element's content is found.
#[derive(Clone, Debug)]
pub enum Length {
    /// A number of units, from a literal or an expression. The compiler also turns
    /// lengthKind 'implicit' of simple types into this form (for example 32 bits for a
    /// binary xs:int, or the maxLength facet for a text string).
    Explicit { length: Prop<u64>, units: LengthUnits },
    /// The length of a complex element's content (lengthKind 'implicit').
    Implicit,
    /// Ends at the next in-scope terminating markup or the end of an enclosing length.
    Delimited,
    /// A length prefix precedes the content. `prefix` is a synthetic element of the
    /// dfdl:prefixLengthType type; it is not part of the infoset.
    Prefixed { prefix: ElementId, includes_prefix_length: bool, units: LengthUnits },
    /// The longest match of a regular expression at the current position.
    Pattern { regex: crate::regex::DfdlRegex },
    /// Ends where the enclosing element's content ends.
    EndOfParent,
}
