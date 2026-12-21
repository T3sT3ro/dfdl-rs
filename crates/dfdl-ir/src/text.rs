//! Text representation of simple types (spec 13.2 to 13.6, 13.9, 13.12).

use crate::Prop;
use dfdl_core::props::{
    CalendarPatternKind, CheckPolicy, EscapeKind, GenerateEscape, Justification, RoundingMode, TextNumberRep,
    ZonedSignStyle,
};

#[derive(Clone, Debug, Default)]
pub struct TextRep {
    pub padding: Padding,
    /// dfdl:truncateSpecifiedLengthString (unparsing).
    pub truncate: bool,
    pub escape_scheme: Option<EscapeScheme>,
    pub number: Option<TextNumber>,
    pub boolean: Option<TextBoolean>,
    pub calendar: Option<TextCalendar>,
}

/// Padding and trimming (spec 13.2): textPadKind, textTrimKind and the justification and
/// pad character of the type.
#[derive(Clone, Debug, Default)]
pub struct Padding {
    /// The pad character, when trimming or padding applies.
    pub pad_char: Option<char>,
    pub justification: Option<Justification>,
    /// textTrimKind 'padChar': remove pad characters when parsing.
    pub trim: bool,
    /// textPadKind 'padChar': add pad characters when unparsing.
    pub pad: bool,
    pub output_min_length: u64,
}

#[derive(Clone, Debug)]
pub struct EscapeScheme {
    pub kind: EscapeKind,
    pub escape_char: Option<Prop<String>>,
    pub escape_escape_char: Option<Prop<String>>,
    pub block_start: String,
    pub block_end: String,
    pub extra_escaped: Vec<char>,
    pub generate: GenerateEscape,
}

/// Properties of numbers with text representation (spec 13.6).
#[derive(Clone, Debug)]
pub struct TextNumber {
    pub rep: TextNumberRep,
    pub pattern: String,
    pub check: CheckPolicy,
    pub base: u32,
    pub decimal_separators: Vec<String>,
    pub grouping_separator: Option<String>,
    pub exponent_rep: String,
    pub infinity_rep: String,
    pub nan_rep: String,
    pub zero_reps: Vec<String>,
    /// textNumberRounding 'explicit' with this mode and increment.
    pub rounding: Option<(RoundingMode, f64)>,
    pub zoned_sign_style: ZonedSignStyle,
}

/// textBooleanTrueRep and textBooleanFalseRep.
#[derive(Clone, Debug)]
pub struct TextBoolean {
    pub true_reps: Vec<String>,
    pub false_reps: Vec<String>,
}

/// Properties of calendars with text representation (spec 13.11, 13.12).
#[derive(Clone, Debug)]
pub struct TextCalendar {
    pub pattern_kind: CalendarPatternKind,
    pub pattern: String,
    pub check: CheckPolicy,
    pub time_zone: String,
}
