//! Nillable elements (spec 13.15, 13.16).

use crate::literals::Literal;
use dfdl_core::props::{DelimiterPolicy, NilKind};

#[derive(Clone, Debug)]
pub struct NilSpec {
    pub kind: NilKind,
    /// The nil representations for 'literalValue' and 'literalCharacter'.
    pub literals: Vec<Literal>,
    /// The nil logical values for 'logicalValue', in lexical form.
    pub logical_values: Vec<String>,
    pub delimiter_policy: DelimiterPolicy,
    pub use_nil_for_default: bool,
}
