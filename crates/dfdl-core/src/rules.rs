//! Rules: the places where the spec, Apache Daffodil and real schemas differ.
//!
//! There are two kinds of rules:
//!
//! * A [`Check`] finds a problem in a schema and reports it with a [`Level`]: not at all, as a
//!   warning or as an error.
//! * A [`Behavior`] is a case where the spec and Daffodil accept the same schema, but give
//!   other results. It follows one of the two.
//!
//! A [`Profile`] gives every rule a value, and [`Rules::set`] changes single rules or all
//! checks of a [`Category`]. Problems that make a schema impossible to process are not rules:
//! they are always errors.

use crate::diag::{DiagKind, Diagnostic};
use std::fmt;
use std::str::FromStr;

/// How a [`Check`] reports a problem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Off,
    Warn,
    Error,
}

/// Which side a [`Behavior`] follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follows {
    Spec,
    Daffodil,
}

/// Values for all rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    /// Follows the spec, but only warns about problems that do not change the result.
    #[default]
    Default,
    /// Follows the spec, and rejects every schema that the spec calls wrong.
    Strict,
    /// Accepts, rejects and processes schemas like Apache Daffodil, as far as the rules go.
    Daffodil,
}

/// The kind of problem that a [`Check`] finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    /// The spec calls it a Schema Definition Error, but the schema can be processed.
    Spec,
    /// Daffodil rejects it, but the spec allows it.
    Daffodil,
    /// It is allowed, but it is probably a mistake.
    Suspicious,
}

/// Defines an enum whose variants have names for users.
macro_rules! named {
    ($t:ident, $what:literal, $($v:ident = $name:literal),+ $(,)?) => {
        impl $t {
            pub const ALL: &'static [$t] = &[$($t::$v),+];

            /// The name that users write.
            pub fn name(self) -> &'static str {
                match self { $($t::$v => $name),+ }
            }
        }

        impl fmt::Display for $t {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.pad(self.name())
            }
        }

        impl FromStr for $t {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, String> {
                let s = s.trim();
                Self::ALL.iter().copied().find(|v| v.name() == s).ok_or_else(|| {
                    let all: Vec<&str> = Self::ALL.iter().map(|v| v.name()).collect();
                    format!("'{s}' is not {}: use {}", $what, all.join(", "))
                })
            }
        }
    };
}

named!(Level, "a level", Off = "off", Warn = "warn", Error = "error");
named!(Follows, "a side", Spec = "spec", Daffodil = "daffodil");
named!(Profile, "a profile", Default = "default", Strict = "strict", Daffodil = "daffodil");
named!(Category, "a category", Spec = "spec", Daffodil = "daffodil", Suspicious = "suspicious");

impl Category {
    pub fn about(self) -> &'static str {
        match self {
            Category::Spec => "the spec calls it an error, but dfdl-rs can process the schema",
            Category::Daffodil => "Apache Daffodil rejects it, but the spec allows it",
            Category::Suspicious => "it is allowed, but it is probably a mistake",
        }
    }
}

/// Defines the checks: name, category, the levels in the profiles default, strict and
/// daffodil, and a description.
macro_rules! checks {
    ($($v:ident = $name:literal, $cat:ident, [$d:ident, $s:ident, $daf:ident], $about:literal;)+) => {
        /// A problem in a schema whose level can be set.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Check {
            $(#[doc = $about] $v),+
        }

        named!(Check, "a check", $($v = $name),+);

        impl Check {
            const COUNT: usize = Check::ALL.len();

            pub fn category(self) -> Category {
                match self { $(Check::$v => Category::$cat),+ }
            }

            pub fn about(self) -> &'static str {
                match self { $(Check::$v => $about),+ }
            }

            pub fn level_in(self, p: Profile) -> Level {
                match (self, p) {
                    $(
                        (Check::$v, Profile::Default) => Level::$d,
                        (Check::$v, Profile::Strict) => Level::$s,
                        (Check::$v, Profile::Daffodil) => Level::$daf,
                    )+
                }
            }
        }
    };
}

checks! {
    UndefinedProperty = "undefined-property", Spec, [Warn, Error, Off],
        "A property that the data needs is not defined, and dfdl-rs uses a common value (spec 10)";
    InputValueCalcProperties = "input-value-calc-properties", Spec, [Warn, Error, Off],
        "An element with dfdl:inputValueCalc has other DFDL properties, which have no effect (spec 17)";
    HiddenGroupProperties = "hidden-group-properties", Spec, [Warn, Error, Off],
        "A sequence with dfdl:hiddenGroupRef has other DFDL properties, which have no effect (spec 14.5)";
    EscapeStartsTerminator = "escape-starts-terminator", Spec, [Error, Error, Off],
        "The terminator of an element starts with its escape character (spec 13.2.1)";
    CountOfAncestor = "count-of-ancestor", Spec, [Error, Error, Off],
        "The argument of fn:count, fn:exists or fn:empty is the current element or an ancestor (spec 18.5)";
    PathToOtherBranch = "path-to-other-branch", Spec, [Warn, Error, Off],
        "A path in a branch of a choice refers to another branch, which never exists there (spec 15)";
    VariableSetAfterRead = "variable-set-after-read", Spec, [Error, Error, Warn],
        "A dfdl:setVariable sets a variable whose default value was already used (spec 18.2)";
    UnknownProperty = "unknown-property", Spec, [Warn, Error, Warn],
        "A DFDL property, or an attribute of a DFDL annotation, has a name that dfdl-rs does not know (spec 8.2.2)";
    EndOfParent = "end-of-parent", Spec, [Warn, Error, Off],
        "The parent of an element with lengthKind 'endOfParent' has no length of its own, or a length in other units than the element needs (spec 12.3.6)";
    ByteOrderWithBitOrder = "byte-order-with-bit-order", Spec, [Error, Error, Error],
        "byteOrder 'bigEndian' is used with bitOrder 'leastSignificantBitFirst' (spec 11.3)";
    MisplacedProperty = "misplaced-property", Spec, [Warn, Error, Off],
        "A DFDL property is on a kind of component that it does not apply to (spec 7.1, 8.2.2)";
    RelativePathInFormat = "relative-path-in-format", Spec, [Warn, Error, Off],
        "An expression in the default format has a relative path, which depends on where it is used (spec 6.3.2)";
    DelimiterPolicy = "delimiter-policy", Spec, [Warn, Error, Off],
        "The emptyValueDelimiterPolicy or nilValueDelimiterPolicy asks for a delimiter that the element does not have, or not for the initiator that initiatedContent needs (spec 12.2, 13.16)";
    LengthUnits = "length-units", Spec, [Warn, Error, Off],
        "The lengthUnits cannot be used with the type or the encoding of the element (spec 12.3)";
    PatternTestPosition = "pattern-test-position", Spec, [Warn, Error, Off],
        "A component whose assert or discriminator tests a pattern has a leadingSkip or an alignment (spec 7.5, 7.6)";
    NillableImplicitLength = "nillable-implicit-length", Spec, [Warn, Error, Off],
        "A nillable complex element has lengthKind 'implicit' (spec 9.4.1)";
    CalculatedElement = "calculated-element", Spec, [Warn, Error, Off],
        "An element with inputValueCalc or outputValueCalc is global, or has a default or fixed value (spec 17)";
    EmptyContentModel = "empty-content-model", Spec, [Warn, Error, Off],
        "The content model of a complex type is an empty sequence (spec 14.1)";
    UnsupportedByDaffodil = "unsupported-by-daffodil", Daffodil, [Off, Off, Error],
        "The schema uses a feature of the spec that Daffodil does not support";
    AmbiguousPathStep = "ambiguous-path-step", Daffodil, [Off, Off, Error],
        "A step of a path matches several required elements";
    DelimitedHexBinaryEncoding = "delimited-hexbinary-encoding", Daffodil, [Off, Off, Error],
        "A delimited xs:hexBinary has another encoding than ISO-8859-1";
    ParsedSeparatorPolicy = "parsed-separator-policy", Spec, [Warn, Error, Off],
        "A sequence has an array with occursCountKind 'parsed', and its separatorSuppressionPolicy is not 'anyEmpty' (spec 14.2.2)";
    PatternWithBinaryChild = "pattern-with-binary-child", Daffodil, [Off, Off, Error],
        "A complex element with lengthKind 'pattern' has binary children";
    CalculatedChoiceBranch = "calculated-choice-branch", Daffodil, [Off, Off, Error],
        "A branch of a choice is an element with dfdl:inputValueCalc";
    InclusiveWithExclusive = "inclusive-with-exclusive", Daffodil, [Off, Off, Error],
        "A type and its base type have an inclusive and an exclusive bound on the same side";
    AppinfoSource = "appinfo-source", Suspicious, [Warn, Warn, Warn],
        "The source of an xs:appinfo is almost the one of DFDL, so its annotations can be ignored";
}

/// Defines the behaviors: name, what the spec says and what Daffodil does.
macro_rules! behaviors {
    ($($v:ident = $name:literal, $spec:literal, $daffodil:literal;)+) => {
        /// A case where the spec and Daffodil give other results.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Behavior {
            $(#[doc = $spec] $v),+
        }

        named!(Behavior, "a behavior", $($v = $name),+);

        impl Behavior {
            const COUNT: usize = Behavior::ALL.len();

            /// What the spec says.
            pub fn spec(self) -> &'static str {
                match self { $(Behavior::$v => $spec),+ }
            }

            /// What Daffodil does.
            pub fn daffodil(self) -> &'static str {
                match self { $(Behavior::$v => $daffodil),+ }
            }
        }
    };
}

behaviors! {
    EmptyOptionalComplex = "empty-optional-complex",
        "An optional complex element that is empty is not added to the infoset (spec 9.4)",
        "It is added if it contains a simple element, and has neither an initiator nor a terminator";
    EmptyRequiredSeparator = "empty-required-separator",
        "The unparser writes the separator of a required occurrence that is empty (spec 14.2)",
        "With separatorSuppressionPolicy 'anyEmpty' it does not, if the occurrence is complex";
    EmptyContentDelimiters = "empty-content-delimiters",
        "The unparser follows dfdl:emptyValueDelimiterPolicy if the content is empty (spec 12.2)",
        "It always writes the initiator and the terminator";
    FillBits = "fill-bits",
        "Where fill ends inside a byte, each bit comes from the same bit of dfdl:fillByte (spec 13.7.1.2)",
        "The low bits of dfdl:fillByte are written";
    MissingOccurrences = "missing-occurrences",
        "With occursCountKind 'expression', the unparser accepts fewer occurrences than xs:minOccurs (spec 16.1)",
        "It is an Unparse Error";
    DecodingErrors = "decoding-errors",
        "Text that cannot be decoded is a Parse Error if encodingErrorPolicy is 'error', and part of a character at the end of a length in bytes is skipped (spec 11.2.1)",
        "Both are read as U+FFFD";
}

/// The value of every rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    levels: [Level; Check::COUNT],
    follows: [Follows; Behavior::COUNT],
    /// Reports warnings of checks as errors.
    pub deny_warnings: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Rules::profile(Profile::Default)
    }
}

impl Rules {
    pub fn profile(p: Profile) -> Rules {
        let mut levels = [Level::Off; Check::COUNT];
        for c in Check::ALL {
            levels[*c as usize] = c.level_in(p);
        }
        let side = if p == Profile::Daffodil { Follows::Daffodil } else { Follows::Spec };
        Rules { levels, follows: [side; Behavior::COUNT], deny_warnings: false }
    }

    /// Sets the rule `name` to `value`. `name` is a check or a category, whose value is a
    /// level, or a behavior, whose value is `spec` or `daffodil`.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), String> {
        let context = |m: String| format!("rule {name}: {m}");
        if let Ok(c) = name.parse::<Check>() {
            self.levels[c as usize] = value.parse().map_err(context)?;
        } else if let Ok(b) = name.parse::<Behavior>() {
            self.follows[b as usize] = value.parse().map_err(context)?;
        } else if let Ok(category) = name.parse::<Category>() {
            let level = value.parse().map_err(context)?;
            for c in Check::ALL.iter().filter(|c| c.category() == category) {
                self.levels[*c as usize] = level;
            }
        } else {
            return Err(format!("There is no rule or category with the name '{name}'"));
        }
        Ok(())
    }

    pub fn level(&self, c: Check) -> Level {
        match self.levels[c as usize] {
            Level::Warn if self.deny_warnings => Level::Error,
            l => l,
        }
    }

    pub fn follows(&self, b: Behavior) -> Follows {
        self.follows[b as usize]
    }

    pub fn like_daffodil(&self, b: Behavior) -> bool {
        self.follows(b) == Follows::Daffodil
    }

    /// Reports the problem `d` that the check `c` found: as an error, as a warning that is
    /// added to `warnings`, or not at all. A warning that `warnings` has already, apart from
    /// its place in the schema, is not repeated.
    pub fn report(&self, c: Check, d: Diagnostic, warnings: &mut Vec<Diagnostic>) -> Result<(), Diagnostic> {
        let d = Diagnostic { rule: Some(c.name()), ..d };
        match self.level(c) {
            Level::Off => {}
            Level::Error => return Err(d),
            Level::Warn => {
                if !warnings.iter().any(|w| w.rule == d.rule && w.message == d.message) {
                    warnings.push(Diagnostic { kind: DiagKind::SchemaDefinitionWarning, ..d });
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        let mut names: Vec<&str> = Check::ALL.iter().map(|c| c.name()).collect();
        names.extend(Behavior::ALL.iter().map(|b| b.name()));
        names.extend(Category::ALL.iter().map(|c| c.name()));
        let n = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), n);
    }

    #[test]
    fn categories_and_single_rules() {
        let mut r = Rules::profile(Profile::Strict);
        r.set("spec", "warn").unwrap();
        r.set("undefined-property", "off").unwrap();
        r.set("empty-optional-complex", "daffodil").unwrap();
        assert_eq!(r.level(Check::UndefinedProperty), Level::Off);
        assert_eq!(r.level(Check::EscapeStartsTerminator), Level::Warn);
        assert_eq!(r.level(Check::AmbiguousPathStep), Level::Off);
        assert!(r.like_daffodil(Behavior::EmptyOptionalComplex));
        assert!(!r.like_daffodil(Behavior::MissingOccurrences));

        assert!(r.set("spec", "fatal").unwrap_err().contains("use off, warn, error"));
        assert!(r.set("empty-optional-complex", "warn").unwrap_err().contains("use spec, daffodil"));
        assert!(r.set("no-such-rule", "warn").is_err());
    }

    #[test]
    fn levels() {
        let d = || Diagnostic::sde("a problem");
        let mut r = Rules::default();
        let mut warnings = Vec::new();
        r.report(Check::UndefinedProperty, d(), &mut warnings).unwrap();
        r.report(Check::UndefinedProperty, d(), &mut warnings).unwrap();
        r.report(Check::AmbiguousPathStep, d(), &mut warnings).unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].to_string(), "Schema Definition Warning: a problem [undefined-property]");
        r.deny_warnings = true;
        let e = r.report(Check::UndefinedProperty, d(), &mut warnings).unwrap_err();
        assert_eq!(e.to_string(), "Schema Definition Error: a problem [undefined-property]");
    }
}
