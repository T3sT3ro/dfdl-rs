//! Enumerations of DFDL representation properties (spec sections 11 to 16).

use std::fmt;

/// Declares a property enumeration with its DFDL spelling.
macro_rules! dfdl_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            /// All values in the order of declaration.
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            /// Parses the DFDL spelling of the value.
            pub fn parse(s: &str) -> Option<$name> {
                match s.trim() {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }

            /// The DFDL spelling of the value.
            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

dfdl_enum!(
    /// dfdl:representation (spec 11)
    Representation { Text = "text", Binary = "binary" }
);
dfdl_enum!(
    /// dfdl:byteOrder (spec 11)
    ByteOrder { BigEndian = "bigEndian", LittleEndian = "littleEndian" }
);
dfdl_enum!(
    /// dfdl:bitOrder (spec 11)
    BitOrder { MostSignificantBitFirst = "mostSignificantBitFirst", LeastSignificantBitFirst = "leastSignificantBitFirst" }
);
dfdl_enum!(
    /// dfdl:encodingErrorPolicy (spec 11.2)
    EncodingErrorPolicy { Error = "error", Replace = "replace" }
);
dfdl_enum!(
    /// dfdl:utf16Width (spec 11)
    Utf16Width { Fixed = "fixed", Variable = "variable" }
);
dfdl_enum!(
    /// dfdl:alignmentUnits (spec 12.1)
    AlignmentUnits { Bits = "bits", Bytes = "bytes" }
);
dfdl_enum!(
    /// dfdl:lengthKind (spec 12.3)
    LengthKind {
        Explicit = "explicit",
        Delimited = "delimited",
        Implicit = "implicit",
        Prefixed = "prefixed",
        Pattern = "pattern",
        EndOfParent = "endOfParent",
    }
);
dfdl_enum!(
    /// dfdl:lengthUnits (spec 12.3)
    LengthUnits { Bits = "bits", Bytes = "bytes", Characters = "characters" }
);
dfdl_enum!(
    /// dfdl:emptyValueDelimiterPolicy and dfdl:nilValueDelimiterPolicy (spec 12.2, 13.16)
    DelimiterPolicy { None = "none", Initiator = "initiator", Terminator = "terminator", Both = "both" }
);
dfdl_enum!(
    /// dfdl:textPadKind (spec 13.2)
    TextPadKind { None = "none", PadChar = "padChar" }
);
dfdl_enum!(
    /// dfdl:textTrimKind (spec 13.2)
    TextTrimKind { None = "none", PadChar = "padChar" }
);
dfdl_enum!(
    /// dfdl:textStringJustification and the other justification properties (spec 13.2)
    Justification { Left = "left", Right = "right", Center = "center" }
);
dfdl_enum!(
    /// dfdl:escapeKind (spec 13.2.1)
    EscapeKind { EscapeCharacter = "escapeCharacter", EscapeBlock = "escapeBlock" }
);
dfdl_enum!(
    /// dfdl:escapeCharacterPolicy (spec 13.2.1)
    EscapeCharacterPolicy { All = "all", Delimiters = "delimiters" }
);
dfdl_enum!(
    /// dfdl:generateEscapeBlock (spec 13.2.1)
    GenerateEscape { Always = "always", WhenNeeded = "whenNeeded" }
);
dfdl_enum!(
    /// dfdl:textNumberRep (spec 13.6)
    TextNumberRep { Standard = "standard", Zoned = "zoned" }
);
dfdl_enum!(
    /// dfdl:textNumberCheckPolicy, dfdl:binaryNumberCheckPolicy and dfdl:calendarCheckPolicy
    CheckPolicy { Strict = "strict", Lax = "lax" }
);
dfdl_enum!(
    /// dfdl:textNumberRounding (spec 13.6)
    TextNumberRounding { Explicit = "explicit", Pattern = "pattern" }
);
dfdl_enum!(
    /// dfdl:textNumberRoundingMode (spec 13.6)
    RoundingMode {
        Ceiling = "roundCeiling",
        Floor = "roundFloor",
        Down = "roundDown",
        Up = "roundUp",
        HalfEven = "roundHalfEven",
        HalfDown = "roundHalfDown",
        HalfUp = "roundHalfUp",
        Unnecessary = "roundUnnecessary",
    }
);
dfdl_enum!(
    /// dfdl:textZonedSignStyle (spec 13.6)
    ZonedSignStyle {
        AsciiStandard = "asciiStandard",
        AsciiTranslatedEbcdic = "asciiTranslatedEBCDIC",
        AsciiCarealia = "asciiCARealiaModified",
        AsciiTandem = "asciiTandemModified",
    }
);
dfdl_enum!(
    /// dfdl:binaryNumberRep (spec 13.7)
    BinaryNumberRep { Binary = "binary", Packed = "packed", Bcd = "bcd", Ibm4690Packed = "ibm4690Packed" }
);
dfdl_enum!(
    /// dfdl:binaryFloatRep (spec 13.8)
    BinaryFloatRep { Ieee = "ieee", Ibm390Hex = "ibm390Hex" }
);
dfdl_enum!(
    /// dfdl:calendarPatternKind (spec 13.11)
    CalendarPatternKind { Explicit = "explicit", Implicit = "implicit" }
);
dfdl_enum!(
    /// dfdl:binaryCalendarRep (spec 13.13)
    BinaryCalendarRep {
        Packed = "packed",
        Bcd = "bcd",
        Ibm4690Packed = "ibm4690Packed",
        BinarySeconds = "binarySeconds",
        BinaryMilliseconds = "binaryMilliseconds",
    }
);
dfdl_enum!(
    /// dfdl:nilKind (spec 13.16)
    NilKind { LiteralValue = "literalValue", LogicalValue = "logicalValue", LiteralCharacter = "literalCharacter" }
);
dfdl_enum!(
    /// dfdl:sequenceKind (spec 14)
    SequenceKind { Ordered = "ordered", Unordered = "unordered" }
);
dfdl_enum!(
    /// dfdl:separatorPosition (spec 14.2)
    SeparatorPosition { Infix = "infix", Prefix = "prefix", Postfix = "postfix" }
);
dfdl_enum!(
    /// dfdl:separatorSuppressionPolicy (spec 14.2)
    SeparatorSuppressionPolicy {
        Never = "never",
        TrailingEmpty = "trailingEmpty",
        TrailingEmptyStrict = "trailingEmptyStrict",
        AnyEmpty = "anyEmpty",
    }
);
dfdl_enum!(
    /// dfdl:choiceLengthKind (spec 15)
    ChoiceLengthKind { Implicit = "implicit", Explicit = "explicit" }
);
dfdl_enum!(
    /// dfdl:occursCountKind (spec 16)
    OccursCountKind {
        Fixed = "fixed",
        Implicit = "implicit",
        Parsed = "parsed",
        Expression = "expression",
        StopValue = "stopValue",
    }
);
dfdl_enum!(
    /// dfdl:emptyElementParsePolicy (spec 9.4, Daffodil extension made standard)
    EmptyElementParsePolicy { TreatAsEmpty = "treatAsEmpty", TreatAsAbsent = "treatAsAbsent" }
);
dfdl_enum!(
    /// dfdl:testKind of asserts and discriminators (spec 7.5)
    TestKind { Expression = "expression", Pattern = "pattern" }
);
dfdl_enum!(
    /// dfdl:failureType of asserts (spec 7.5)
    FailureType { ProcessingError = "processingError", RecoverableError = "recoverableError" }
);
dfdl_enum!(
    /// dfdlx:parseUnparsePolicy, a Daffodil extension: whether a schema is compiled for
    /// parsing, unparsing or both.
    ParseUnparsePolicy { Both = "both", ParseOnly = "parseOnly", UnparseOnly = "unparseOnly" }
);
dfdl_enum!(
    /// dfdlx:alignmentKind, a Daffodil extension: 'manual' turns dfdl:alignment off.
    AlignmentKind { Automatic = "automatic", Manual = "manual" }
);
dfdl_enum!(
    /// yes/no valued properties
    YesNo { Yes = "yes", No = "no" }
);

// The macro cannot mark a default variant for a derived `Default`.
#[allow(clippy::derivable_impls)]
impl Default for ParseUnparsePolicy {
    fn default() -> Self {
        ParseUnparsePolicy::Both
    }
}

impl YesNo {
    pub fn is_yes(self) -> bool {
        self == YesNo::Yes
    }
}

impl BinaryCalendarRep {
    /// True for the representations that store decimal digits (packed, BCD).
    pub fn is_decimal_digits(self) -> bool {
        !matches!(self, BinaryCalendarRep::BinarySeconds | BinaryCalendarRep::BinaryMilliseconds)
    }
}

dfdl_enum!(
    /// dfdl:calendarFirstDayOfWeek (spec 13.11)
    Weekday {
        Sunday = "Sunday",
        Monday = "Monday",
        Tuesday = "Tuesday",
        Wednesday = "Wednesday",
        Thursday = "Thursday",
        Friday = "Friday",
        Saturday = "Saturday",
    }
);

impl Weekday {
    /// 1 for Sunday to 7 for Saturday.
    pub fn number(self) -> u8 {
        self as u8 + 1
    }
}

/// The values of an enumerated property, keyed as in a property map (Daffodil extensions
/// as `dfdlx:name`), or `None` if the property is not enumerated.
pub fn property_values(name: &str) -> Option<Vec<&'static str>> {
    fn all<T: Copy>(values: &[T], text: fn(T) -> &'static str) -> Option<Vec<&'static str>> {
        Some(values.iter().map(|v| text(*v)).collect())
    }
    match name {
        "representation" => all(Representation::ALL, Representation::as_str),
        "byteOrder" => all(ByteOrder::ALL, ByteOrder::as_str),
        "bitOrder" => all(BitOrder::ALL, BitOrder::as_str),
        "encodingErrorPolicy" => all(EncodingErrorPolicy::ALL, EncodingErrorPolicy::as_str),
        "utf16Width" => all(Utf16Width::ALL, Utf16Width::as_str),
        "alignmentUnits" => all(AlignmentUnits::ALL, AlignmentUnits::as_str),
        "lengthKind" => all(LengthKind::ALL, LengthKind::as_str),
        "lengthUnits" => all(LengthUnits::ALL, LengthUnits::as_str),
        "emptyValueDelimiterPolicy" | "nilValueDelimiterPolicy" => all(DelimiterPolicy::ALL, DelimiterPolicy::as_str),
        "textPadKind" => all(TextPadKind::ALL, TextPadKind::as_str),
        "textTrimKind" => all(TextTrimKind::ALL, TextTrimKind::as_str),
        "textStringJustification"
        | "textNumberJustification"
        | "textBooleanJustification"
        | "textCalendarJustification" => all(Justification::ALL, Justification::as_str),
        "escapeKind" => all(EscapeKind::ALL, EscapeKind::as_str),
        "escapeCharacterPolicy" => all(EscapeCharacterPolicy::ALL, EscapeCharacterPolicy::as_str),
        "generateEscapeBlock" => all(GenerateEscape::ALL, GenerateEscape::as_str),
        "textNumberRep" => all(TextNumberRep::ALL, TextNumberRep::as_str),
        "textNumberCheckPolicy" | "binaryNumberCheckPolicy" | "calendarCheckPolicy" => {
            all(CheckPolicy::ALL, CheckPolicy::as_str)
        }
        "textNumberRounding" => all(TextNumberRounding::ALL, TextNumberRounding::as_str),
        "textNumberRoundingMode" => all(RoundingMode::ALL, RoundingMode::as_str),
        "textZonedSignStyle" => all(ZonedSignStyle::ALL, ZonedSignStyle::as_str),
        "binaryNumberRep" => all(BinaryNumberRep::ALL, BinaryNumberRep::as_str),
        "binaryFloatRep" => all(BinaryFloatRep::ALL, BinaryFloatRep::as_str),
        "calendarPatternKind" => all(CalendarPatternKind::ALL, CalendarPatternKind::as_str),
        "calendarFirstDayOfWeek" => all(Weekday::ALL, Weekday::as_str),
        "binaryCalendarRep" => all(BinaryCalendarRep::ALL, BinaryCalendarRep::as_str),
        "nilKind" => all(NilKind::ALL, NilKind::as_str),
        "sequenceKind" => all(SequenceKind::ALL, SequenceKind::as_str),
        "separatorPosition" => all(SeparatorPosition::ALL, SeparatorPosition::as_str),
        "separatorSuppressionPolicy" => all(SeparatorSuppressionPolicy::ALL, SeparatorSuppressionPolicy::as_str),
        "choiceLengthKind" => all(ChoiceLengthKind::ALL, ChoiceLengthKind::as_str),
        "occursCountKind" => all(OccursCountKind::ALL, OccursCountKind::as_str),
        "emptyElementParsePolicy" | "dfdlx:emptyElementParsePolicy" => {
            all(EmptyElementParsePolicy::ALL, EmptyElementParsePolicy::as_str)
        }
        "dfdlx:alignmentKind" => all(AlignmentKind::ALL, AlignmentKind::as_str),
        "dfdlx:parseUnparsePolicy" => all(ParseUnparsePolicy::ALL, ParseUnparsePolicy::as_str),
        "ignoreCase"
        | "documentFinalTerminatorCanBeMissing"
        | "prefixIncludesPrefixLength"
        | "textBidi"
        | "truncateSpecifiedLengthString"
        | "decimalSigned"
        | "calendarObserveDST"
        | "useNilForDefault"
        | "initiatedContent"
        | "floating" => all(YesNo::ALL, YesNo::as_str),
        _ => None,
    }
}

/// The names of the properties that dfdl-rs knows, sorted, keyed as in a property map: those of
/// the spec (appendix G), dfdl:separatorPolicy of its drafts, and the extensions of Daffodil
/// that dfdl-rs supports.
const PROPERTIES: &[&str] = &[
    "alignment",
    "alignmentUnits",
    "binaryBooleanFalseRep",
    "binaryBooleanTrueRep",
    "binaryCalendarEpoch",
    "binaryCalendarRep",
    "binaryDecimalVirtualPoint",
    "binaryFloatRep",
    "binaryNumberCheckPolicy",
    "binaryNumberRep",
    "binaryPackedSignCodes",
    "bitOrder",
    "byteOrder",
    "calendarCenturyStart",
    "calendarCheckPolicy",
    "calendarDaysInFirstWeek",
    "calendarFirstDayOfWeek",
    "calendarLanguage",
    "calendarObserveDST",
    "calendarPattern",
    "calendarPatternKind",
    "calendarTimeZone",
    "choiceBranchKey",
    "choiceDispatchKey",
    "choiceLength",
    "choiceLengthKind",
    "decimalSigned",
    "dfdlx:alignmentKind",
    "dfdlx:choiceBranchKeyRanges",
    "dfdlx:emptyElementParsePolicy",
    "dfdlx:layer",
    "dfdlx:objectKind",
    "dfdlx:parseUnparsePolicy",
    "dfdlx:repType",
    "dfdlx:repValueRanges",
    "dfdlx:repValues",
    "dfdlx:runtimeProperties",
    "dfdlx:suppressSchemaDefinitionWarnings",
    "documentFinalTerminatorCanBeMissing",
    "emptyElementParsePolicy",
    "emptyValueDelimiterPolicy",
    "encoding",
    "encodingErrorPolicy",
    "escapeSchemeRef",
    "fillByte",
    "floating",
    "hiddenGroupRef",
    "ignoreCase",
    "initiatedContent",
    "initiator",
    "inputValueCalc",
    "leadingSkip",
    "length",
    "lengthKind",
    "lengthPattern",
    "lengthUnits",
    "nilKind",
    "nilValue",
    "nilValueDelimiterPolicy",
    "occursCount",
    "occursCountKind",
    "occursStopValue",
    "outputNewLine",
    "outputValueCalc",
    "prefixIncludesPrefixLength",
    "prefixLengthType",
    "ref",
    "representation",
    "separator",
    "separatorPolicy",
    "separatorPosition",
    "separatorSuppressionPolicy",
    "sequenceKind",
    "terminator",
    "textBidi",
    "textBooleanFalseRep",
    "textBooleanJustification",
    "textBooleanPadCharacter",
    "textBooleanTrueRep",
    "textCalendarJustification",
    "textCalendarPadCharacter",
    "textNumberCheckPolicy",
    "textNumberJustification",
    "textNumberPadCharacter",
    "textNumberPattern",
    "textNumberRep",
    "textNumberRounding",
    "textNumberRoundingIncrement",
    "textNumberRoundingMode",
    "textOutputMinLength",
    "textPadKind",
    "textStandardBase",
    "textStandardDecimalSeparator",
    "textStandardExponentRep",
    "textStandardGroupingSeparator",
    "textStandardInfinityRep",
    "textStandardNaNRep",
    "textStandardZeroRep",
    "textStringJustification",
    "textStringPadCharacter",
    "textTrimKind",
    "textZonedSignStyle",
    "trailingSkip",
    "truncateSpecifiedLengthString",
    "useNilForDefault",
    "utf16Width",
];

/// The properties of dfdl:escapeScheme (spec 13.2.1).
const ESCAPE_SCHEME_PROPERTIES: &[&str] = &[
    "escapeKind",
    "escapeCharacter",
    "escapeBlockStart",
    "escapeBlockEnd",
    "escapeEscapeCharacter",
    "extraEscapedCharacters",
    "generateEscapeBlock",
    "escapeCharacterPolicy",
];

/// The attributes in no namespace that the DFDL annotation element `name` can have, or `None`
/// if there is no such annotation. The attributes of a format annotation, such as
/// dfdl:element, are properties, and are not checked here.
pub fn annotation_attributes(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "assert" => &["test", "testKind", "testPattern", "message", "failureType"],
        "discriminator" => &["test", "testKind", "testPattern", "message"],
        "setVariable" => &["ref", "value"],
        "newVariableInstance" => &["ref", "defaultValue"],
        "defineVariable" => &["name", "type", "defaultValue", "external"],
        "defineFormat" | "defineEscapeScheme" | "property" => &["name"],
        "escapeScheme" => ESCAPE_SCHEME_PROPERTIES,
        _ => return None,
    })
}

/// True if dfdl-rs knows the property `name`, which is keyed as in a property map.
pub fn is_property(name: &str) -> bool {
    PROPERTIES.binary_search(&name).is_ok()
}

/// True if the spec allows the property on the annotation `kind`: element, simpleType,
/// sequence, choice or group. Extension properties are always allowed.
pub fn is_allowed_on(name: &str, kind: &str) -> bool {
    match name {
        "ref"
        | "alignment"
        | "alignmentUnits"
        | "bitOrder"
        | "encoding"
        | "encodingErrorPolicy"
        | "fillByte"
        | "ignoreCase"
        | "initiator"
        | "leadingSkip"
        | "outputNewLine"
        | "terminator"
        | "trailingSkip"
        | "utf16Width" => true,
        "sequenceKind" | "separator" | "separatorPolicy" | "separatorPosition" | "separatorSuppressionPolicy" => {
            matches!(kind, "sequence" | "group")
        }
        "initiatedContent" => matches!(kind, "sequence" | "choice" | "group"),
        "hiddenGroupRef" => kind == "sequence",
        "choiceLength" | "choiceLengthKind" => matches!(kind, "choice" | "group"),
        "choiceDispatchKey" => kind == "choice",
        "choiceBranchKey" => kind != "simpleType",
        "floating"
        | "inputValueCalc"
        | "nilKind"
        | "nilValue"
        | "nilValueDelimiterPolicy"
        | "occursCount"
        | "occursCountKind"
        | "occursStopValue"
        | "outputValueCalc"
        | "useNilForDefault" => kind == "element",
        // Only a dfdl:format can have it (spec 12.2).
        "documentFinalTerminatorCanBeMissing" => false,
        _ => name.contains(':') || matches!(kind, "element" | "simpleType"),
    }
}

/// The property that `name` is most likely a misspelling of: the one with the fewest changed
/// characters, if there are at most two of them.
pub fn similar_property(name: &str) -> Option<&'static str> {
    similar(name, PROPERTIES)
}

/// The most similar of the `names`; see [`similar_property`].
pub fn similar(name: &str, names: &[&'static str]) -> Option<&'static str> {
    let near = names.iter().map(|p| (edits(&name.to_lowercase(), &p.to_lowercase()), *p));
    near.filter(|(n, p)| *n <= 2 && *n < p.len() / 2).min().map(|(_, p)| p)
}

/// The number of characters to insert, remove or replace to turn `a` into `b`.
fn edits(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let replaced = corner + usize::from(x != *y);
            corner = row[j + 1];
            row[j + 1] = replaced.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_properties() {
        assert!(PROPERTIES.is_sorted());
        assert!(is_property("lengthKind") && is_property("dfdlx:layer"));
        assert!(!is_property("lengthkind") && !is_property("layer"));
    }

    #[test]
    fn similar_names() {
        assert_eq!(similar_property("lengthKnd"), Some("lengthKind"));
        assert_eq!(similar_property("lengthkind"), Some("lengthKind"));
        assert_eq!(similar_property("seperator"), Some("separator"));
        assert_eq!(similar_property("ref2"), None);
        assert_eq!(similar_property("colour"), None);
        assert_eq!(similar("mesage", annotation_attributes("assert").unwrap()), Some("message"));
    }
}
