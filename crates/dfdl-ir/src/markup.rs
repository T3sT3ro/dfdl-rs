//! Initiators, terminators and separators (spec 12.2, 14.2).

use crate::Prop;
use crate::literals::Literal;
use dfdl_core::props::{SeparatorPosition, SeparatorSuppressionPolicy};

/// A list of alternative delimiters. When parsing, the longest match wins.
pub type DelimList = Vec<Literal>;

/// The markup that surrounds a term.
#[derive(Clone, Debug)]
pub struct Markup {
    pub initiator: Option<Prop<DelimList>>,
    pub terminator: Option<Prop<DelimList>>,
    pub ignore_case: bool,
    /// dfdl:outputNewLine, used for %NL; when unparsing.
    pub output_new_line: Prop<String>,
    pub document_final_terminator_can_be_missing: bool,
}

impl Default for Markup {
    fn default() -> Self {
        Self {
            initiator: None,
            terminator: None,
            ignore_case: false,
            output_new_line: Prop::Const("\n".to_string()),
            document_final_terminator_can_be_missing: false,
        }
    }
}

/// The error for an initiator that can match zero-length data in a group with
/// dfdl:initiatedContent 'yes' (spec 12.2), if the list has such a literal.
pub fn zero_length_initiator(list: &[Literal]) -> Option<String> {
    list.iter().find(|l| l.can_match_empty()).map(|l| {
        format!(
            "dfdl:initiatedContent is 'yes', but initiator '{l}' can match zero-length data; \
             it must have a non-zero length"
        )
    })
}

/// The separator of a sequence.
#[derive(Clone, Debug)]
pub struct Separator {
    pub delims: Prop<DelimList>,
    pub position: SeparatorPosition,
    pub suppression: SeparatorSuppressionPolicy,
}
