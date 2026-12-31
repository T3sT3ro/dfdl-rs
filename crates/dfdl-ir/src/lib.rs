//! The compiled form of a DFDL schema.
//!
//! The schema compiler produces a [`Schema`]; the runtime interprets it, and code generators
//! translate it. All DFDL properties are resolved here: a value is either a constant or a
//! compiled expression ([`Prop`]), so consumers never look at XML or property scoping.
//!
//! Modules follow the feature slices of the roadmap: [`length`], [`markup`] (initiators,
//! terminators, separators), [`text`], [`binary`], [`group`] (sequences and choices),
//! [`occurs`], [`nil`] and [`statements`].

pub mod binary;
pub mod calendar_pattern;
pub mod group;
pub mod length;
pub mod literals;
pub mod markup;
pub mod nil;
pub mod number_pattern;
pub mod occurs;
pub mod regex;
pub mod statements;
pub mod text;
pub mod time_zone;

use dfdl_core::props::{EncodingErrorPolicy, Representation};
use dfdl_core::{PrimType, QName, SchemaLoc, Value};
use dfdl_expr::CompiledExpr;
use dfdl_io::{BitOrder, Charset};
use std::sync::Arc;

pub use binary::BinaryRep;
pub use group::{Choice, Sequence, Term};
pub use length::Length;
pub use markup::Markup;
pub use nil::NilSpec;
pub use occurs::Occurs;
pub use statements::{Statements, VarDirection, VariableDef};
use std::collections::BTreeMap;
pub use text::TextRep;

/// A property value that is either known when compiling or computed by an expression.
#[derive(Clone, Debug)]
pub enum Prop<T> {
    Const(T),
    Expr(Arc<CompiledExpr>),
}

impl<T> Prop<T> {
    pub fn as_const(&self) -> Option<&T> {
        match self {
            Prop::Const(t) => Some(t),
            Prop::Expr(_) => None,
        }
    }
}

/// Index of an element in [`Schema::elements`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ElementId(pub u32);

/// Index of a variable in [`Schema::variables`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VariableId(pub u32);

/// A compiled schema.
///
/// Every use of an element (each local declaration or element reference, under each
/// global element that is used as a root) is a separate [`Element`], because the properties
/// of a use depend on where it appears.
#[derive(Clone, Debug, Default)]
pub struct Schema {
    pub elements: Vec<Element>,
    /// The global elements, which can be document roots.
    pub roots: Vec<ElementId>,
    pub variables: Vec<VariableDef>,
    pub tunables: Tunables,
    pub rules: dfdl_core::Rules,
    /// Problems in the schema that only matter for unparsing: errors and warnings.
    pub unparse_problems: Vec<dfdl_core::Diagnostic>,
    /// The character sets that the schema defines (dfdlx:defineCharacterSet).
    pub charsets: dfdl_io::Charsets,
    /// The prefixes that the schema documents bind to their target namespaces, by namespace.
    pub prefixes: BTreeMap<String, String>,
    /// dfdlx:parseUnparsePolicy of the root: whether the schema can parse, unparse or both.
    pub parse_unparse_policy: dfdl_core::props::ParseUnparsePolicy,
}

/// Daffodil tunables that change how schemas are compiled and data is processed. The
/// defaults are those of Daffodil.
#[derive(Clone, Debug)]
pub struct Tunables {
    /// The result of dfdl:inputValueCalc and dfdl:outputValueCalc can be of a type that is
    /// promoted to the type of the element, such as xs:decimal for xs:double. If not, the
    /// types must be the same, except for integer types.
    pub allow_expression_result_coercion: bool,
    /// A signed binary number of 1 bit is read as unsigned instead of being an error.
    pub allow_signed_integer_length_1_bit: bool,
    /// The largest length in bits of binary xs:integer and xs:decimal values, and of packed
    /// numbers.
    pub max_binary_number_length_in_bits: Option<u64>,
    /// The largest number of occurrences of an array.
    pub max_occurs_bounds: u64,
    /// The range of the years of the era of parsed xs:date and xs:dateTime values.
    pub min_valid_year: i64,
    pub max_valid_year: i64,
    /// The largest dfdl:leadingSkip and dfdl:trailingSkip in bytes.
    pub max_skip_length_in_bytes: u64,
    /// The largest length of an xs:hexBinary value in bytes.
    pub max_hex_binary_length_in_bytes: u64,
    /// The most characters that a pattern (dfdl:lengthPattern, dfdl:testPattern) sees.
    pub maximum_regex_match_length_in_characters: usize,
    /// The range of dfdl:binaryDecimalVirtualPoint.
    pub min_binary_decimal_virtual_point: i32,
    pub max_binary_decimal_virtual_point: i32,
    /// Whether dfdl:textBidi, dfdl:floating and dfdl:encodingErrorPolicy must be defined.
    /// If they are not required, a missing property means 'no', 'no' and 'replace'.
    pub require_text_bidi_property: bool,
    pub require_floating_property: bool,
    pub require_encoding_error_policy_property: bool,
    /// What to do with a pattern facet on a type that is not a string, which DFDL does not
    /// allow (spec 5.2).
    pub invalid_restriction_policy: InvalidRestrictionPolicy,
}

impl Default for Tunables {
    fn default() -> Self {
        Tunables {
            allow_expression_result_coercion: true,
            allow_signed_integer_length_1_bit: true,
            max_binary_number_length_in_bits: None,
            max_occurs_bounds: i32::MAX as u64,
            min_valid_year: 0,
            max_valid_year: 9999,
            max_skip_length_in_bytes: 1024,
            max_hex_binary_length_in_bytes: (1 << 30) - 1,
            maximum_regex_match_length_in_characters: 1 << 20,
            min_binary_decimal_virtual_point: -200,
            max_binary_decimal_virtual_point: 200,
            require_text_bidi_property: false,
            require_floating_property: false,
            require_encoding_error_policy_property: false,
            invalid_restriction_policy: InvalidRestrictionPolicy::Error,
        }
    }
}

impl Tunables {
    /// Sets the tunable that Daffodil calls `name`, such as `maxOccursBounds`, to `value`.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        fn parse<T: std::str::FromStr>(name: &str, value: &str) -> Result<T, String> {
            value.trim().parse().map_err(|_| format!("'{value}' is not a valid value for the tunable {name}"))
        }
        match name {
            "allowExpressionResultCoercion" => self.allow_expression_result_coercion = parse(name, value)?,
            "allowSignedIntegerLength1Bit" => self.allow_signed_integer_length_1_bit = parse(name, value)?,
            "maxBinaryNumberLengthInBits" => self.max_binary_number_length_in_bits = Some(parse(name, value)?),
            "maxOccursBounds" => self.max_occurs_bounds = parse(name, value)?,
            "minValidYear" => self.min_valid_year = parse(name, value)?,
            "maxValidYear" => self.max_valid_year = parse(name, value)?,
            "maxSkipLengthInBytes" => self.max_skip_length_in_bytes = parse(name, value)?,
            "maxHexBinaryLengthInBytes" => self.max_hex_binary_length_in_bytes = parse(name, value)?,
            "maximumRegexMatchLengthInCharacters" => {
                self.maximum_regex_match_length_in_characters = parse(name, value)?
            }
            "minBinaryDecimalVirtualPoint" => self.min_binary_decimal_virtual_point = parse(name, value)?,
            "maxBinaryDecimalVirtualPoint" => self.max_binary_decimal_virtual_point = parse(name, value)?,
            "requireTextBidiProperty" => self.require_text_bidi_property = parse(name, value)?,
            "requireFloatingProperty" => self.require_floating_property = parse(name, value)?,
            "requireEncodingErrorPolicyProperty" => self.require_encoding_error_policy_property = parse(name, value)?,
            "invalidRestrictionPolicy" => {
                self.invalid_restriction_policy = match value.trim() {
                    "error" => InvalidRestrictionPolicy::Error,
                    "ignore" => InvalidRestrictionPolicy::Ignore,
                    "validate" => InvalidRestrictionPolicy::Validate,
                    _ => return Err(format!("'{value}' is not a valid value for the tunable {name}")),
                }
            }
            _ => return Err(format!("Unknown tunable '{name}'")),
        }
        Ok(())
    }
}

/// Daffodil's tunable `invalidRestrictionPolicy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidRestrictionPolicy {
    /// The restriction is a schema definition error, as the spec says.
    Error,
    /// The restriction is not used.
    Ignore,
    /// The restriction is used for validation.
    Validate,
}

impl Schema {
    pub fn element(&self, id: ElementId) -> &Element {
        &self.elements[id.0 as usize]
    }

    /// Finds a root by name. If `ns` is `None`, only the local name must match.
    pub fn find_root(&self, local: &str, ns: Option<&str>) -> Option<ElementId> {
        self.roots.iter().copied().find(|id| {
            let n = &self.element(*id).name;
            n.local == local && ns.is_none_or(|ns| n.ns == ns)
        })
    }

    pub fn variable(&self, name: &QName) -> Option<VariableId> {
        self.variables.iter().position(|v| &v.name == name).map(|i| VariableId(i as u32))
    }
}

/// The value of dfdl:fillByte, or why there is none. This is an error only when the unparser
/// needs the byte, because formats define one dfdl:fillByte for terms with other encodings.
pub type FillByte = Result<u8, NoFillByte>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoFillByte {
    NotDefined,
    /// The character is not one byte in the encoding.
    NotOneByte(Charset),
    /// The character is known, but its encoding is the value of an expression.
    EncodingNotKnown(char),
}

/// The fill byte for a character: its code, if that is one byte in the encoding.
pub fn fill_character(c: char, charset: Charset) -> FillByte {
    let mut units = Vec::new();
    let ok = charset.encode(c, |u, w| units.push((u, w)));
    match units.as_slice() {
        [(u, 8)] if ok => Ok(*u as u8),
        _ => Err(NoFillByte::NotOneByte(charset)),
    }
}

/// Properties that every term (element, sequence or choice) has.
#[derive(Clone, Debug)]
pub struct TermCommon {
    /// Where the term is declared.
    pub loc: SchemaLoc,
    /// A readable description for diagnostics, such as `element ex:rec/ex:len`.
    pub description: String,
    /// Required alignment in bits; 1 means none.
    pub alignment_bits: u64,
    /// dfdlx:alignmentKind is 'manual': nothing is aligned, not even text.
    pub manual_alignment: bool,
    pub leading_skip_bits: u64,
    pub trailing_skip_bits: u64,
    pub markup: Markup,
    /// The text encoding of markup and text content, if the term needs one.
    pub encoding: Option<Prop<Charset>>,
    /// dfdl:utf16Width is 'variable': in UTF-16, a surrogate pair is one character.
    pub utf16_variable: bool,
    pub encoding_error_policy: EncodingErrorPolicy,
    pub bit_order: BitOrder,
    /// dfdl:fillByte: fills alignment, skips and unused space when unparsing.
    pub fill_byte: FillByte,
    pub statements: Statements,
}

/// An element declaration as used at one place in the schema.
#[derive(Clone, Debug)]
pub struct Element {
    pub id: ElementId,
    pub name: QName,
    pub common: TermCommon,
    pub occurs: Occurs,
    pub nillable: bool,
    pub nil: Option<NilSpec>,
    pub length: Length,
    pub content: Content,
    /// The XSD default value, in its lexical form.
    pub default: Option<String>,
    /// The XSD fixed value, in its lexical form.
    pub fixed: Option<String>,
    /// dfdl:inputValueCalc: the element has no representation and takes this value.
    pub input_value_calc: Option<Arc<CompiledExpr>>,
    /// dfdl:outputValueCalc (used when unparsing).
    pub output_value_calc: Option<Arc<CompiledExpr>>,
    /// dfdl:emptyValueDelimiterPolicy.
    pub empty_value_delimiter_policy: dfdl_core::props::DelimiterPolicy,
    /// dfdl:emptyElementParsePolicy is treatAsAbsent.
    pub empty_is_absent: bool,
    /// dfdl:floating: in an ordered sequence, the occurrences can be at any position.
    pub floating: bool,
    /// The element is inside a hidden group and is not part of the visible infoset.
    pub hidden: bool,
    /// dfdlx:repType: the data holds a value of another type, which selects the value of
    /// this element.
    pub rep_type: Option<RepType>,
}

/// The default value of a simple element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementDefault<'a> {
    /// The element is nilled (dfdl:useNilForDefault).
    Nil,
    /// The XSD default or fixed value, in its lexical form.
    Value(&'a str),
}

/// dfdlx:repType, a Daffodil extension. The data holds a value of the representation type,
/// and that value selects one of the enumerations of the element's type.
#[derive(Clone, Debug)]
pub struct RepType {
    /// The hidden element that describes the representation.
    pub element: ElementId,
    pub enums: Vec<RepEnum>,
}

/// An enumeration of an element with dfdlx:repType.
#[derive(Clone, Debug)]
pub struct RepEnum {
    /// The value of the enumeration, in the type of the element.
    pub value: Value,
    /// dfdlx:repValues, in the representation type.
    pub rep_values: Vec<Value>,
    /// dfdlx:repValueRanges, as pairs of inclusive bounds.
    pub rep_ranges: Vec<(Value, Value)>,
}

impl RepType {
    /// The value of the element that the representation value `rep` selects.
    pub fn logical(&self, rep: &Value) -> Option<&Value> {
        use std::cmp::Ordering::*;
        let eq = |v: &Value| rep.compare(v) == Some(Equal);
        let within = |(lo, hi): &(Value, Value)| {
            matches!(rep.compare(lo), Some(Greater | Equal)) && matches!(rep.compare(hi), Some(Less | Equal))
        };
        let found = self.enums.iter().find(|e| e.rep_values.iter().any(eq) || e.rep_ranges.iter().any(within));
        found.map(|e| &e.value)
    }

    /// The enumeration of the element value `value`, if there is one.
    pub fn enumeration(&self, value: &Value) -> Option<&RepEnum> {
        self.enums.iter().find(|e| value.compare(&e.value) == Some(std::cmp::Ordering::Equal))
    }
}

impl RepEnum {
    /// The value that represents this enumeration when unparsing: the first of
    /// dfdlx:repValues, or else the low bound of the first range.
    pub fn canonical(&self) -> Option<&Value> {
        self.rep_values.first().or(self.rep_ranges.first().map(|(lo, _)| lo))
    }
}

impl Element {
    pub fn simple(&self) -> Option<&SimpleType> {
        match &self.content {
            Content::Simple(s) => Some(s),
            Content::Complex(_) => None,
        }
    }

    pub fn is_simple(&self) -> bool {
        matches!(self.content, Content::Simple(_))
    }

    /// The default value of a simple element (spec 9.4.1). Nil has precedence over the XSD
    /// properties (spec 13.16).
    pub fn default_value(&self) -> Option<ElementDefault<'_>> {
        self.simple()?;
        if self.nil.as_ref().is_some_and(|n| n.use_nil_for_default) {
            return Some(ElementDefault::Nil);
        }
        self.default.as_deref().or(self.fixed.as_deref()).map(ElementDefault::Value)
    }

    /// True if this element can occur more than once.
    pub fn is_array(&self) -> bool {
        self.occurs.max != Some(0) && self.occurs.max != Some(1)
    }

    /// True if this element is an array or an optional element.
    pub fn is_array_or_optional(&self) -> bool {
        self.occurs.min != 1 || self.occurs.max != Some(1)
    }
}

/// The content of an element.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // built once per element; boxing would only add indirection
pub enum Content {
    Simple(SimpleType),
    /// The model group of a complex type.
    Complex(Term),
}

/// A simple type with its representation.
#[derive(Clone, Debug)]
pub struct SimpleType {
    pub prim: PrimType,
    pub representation: Representation,
    /// Present for text representation.
    pub text: Option<TextRep>,
    /// Present for binary representation.
    pub binary: Option<BinaryRep>,
    pub facets: Facets,
    /// An xs:anyURI element whose data is a large binary object (Daffodil's
    /// `dfdlx:objectKind="bytes"`). The data is read and written like xs:hexBinary, and the
    /// infoset holds the URI where a blob store keeps it.
    pub blob: bool,
    /// Daffodil's `dfdlx:runtimeProperties`: key-value pairs for the infoset adapters.
    pub runtime_properties: BTreeMap<String, String>,
}

impl SimpleType {
    /// An XML infoset holds the value of this string as XML: Daffodil's
    /// `dfdlx:runtimeProperties="stringAsXml=true"`.
    pub fn string_as_xml(&self) -> bool {
        self.prim == PrimType::String && self.runtime_properties.get("stringAsXml").is_some_and(|v| v == "true")
    }

    /// True for numbers and calendars with a packed decimal representation: packed, BCD or
    /// IBM 4690 packed.
    pub fn is_packed(&self) -> bool {
        use dfdl_core::props::{BinaryCalendarRep, BinaryNumberRep};
        let Some(b) = self.binary.as_ref() else { return false };
        if self.prim.is_calendar() {
            matches!(
                b.calendar_rep,
                Some(BinaryCalendarRep::Bcd | BinaryCalendarRep::Packed | BinaryCalendarRep::Ibm4690Packed)
            )
        } else {
            self.prim.is_numeric()
                && matches!(
                    b.number_rep,
                    BinaryNumberRep::Bcd | BinaryNumberRep::Packed | BinaryNumberRep::Ibm4690Packed
                )
        }
    }
}

/// XSD facets of a simple type (spec 5.3).
#[derive(Clone, Debug, Default)]
pub struct Facets {
    pub length: Option<u64>,
    pub min_length: Option<u64>,
    pub max_length: Option<u64>,
    /// The patterns of each restriction step. A value must match one pattern of every step
    /// (XSD Part 2, 4.3.4).
    pub patterns: Vec<Vec<String>>,
    pub enumerations: Vec<String>,
    pub min_inclusive: Option<Value>,
    pub max_inclusive: Option<Value>,
    pub min_exclusive: Option<Value>,
    pub max_exclusive: Option<Value>,
    pub total_digits: Option<u32>,
    pub fraction_digits: Option<u32>,
    /// For a type derived from an xs:union: the facets of each member type. A value must
    /// satisfy those of at least one member.
    pub union_members: Vec<Facets>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunables_by_name() {
        let mut t = Tunables::default();
        t.set("maxOccursBounds", "10").unwrap();
        t.set("requireFloatingProperty", "true").unwrap();
        t.set("invalidRestrictionPolicy", "ignore").unwrap();
        assert_eq!(t.max_occurs_bounds, 10);
        assert!(t.require_floating_property);
        assert_eq!(t.invalid_restriction_policy, InvalidRestrictionPolicy::Ignore);
        assert!(t.set("maxOccursBounds", "many").is_err());
        assert!(t.set("noSuchTunable", "1").is_err());
    }
}
