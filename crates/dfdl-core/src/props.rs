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
        "generateEscapeBlock" => all(GenerateEscape::ALL, GenerateEscape::as_str),
        "escapeCharacterPolicy" => Some(vec!["all", "delimiters"]),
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
