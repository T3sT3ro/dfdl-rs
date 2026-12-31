//! What the spec calls a Schema Definition Error, with one small schema for each rule.

use dfdl::{Options, Processor, Profile, Rules};

/// The warnings, or the error.
fn compile(name: &str, profile: Profile, body: &str) -> Result<String, String> {
    compile_schema(name, profile, "", body)
}

fn compile_schema(name: &str, profile: Profile, attributes: &str, body: &str) -> Result<String, String> {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/"
             xmlns:fn="http://www.w3.org/2005/xpath-functions" {attributes}>
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  {body}
</xs:schema>"#
    );
    let path = std::env::temp_dir().join(format!("dfdl-errors-{name}-{}.dfdl.xsd", std::process::id()));
    std::fs::write(&path, schema).unwrap();
    let mut options = Options::default();
    options.compile.rules = Rules::profile(profile);
    let p = Processor::compile_file(&path, &options);
    std::fs::remove_file(&path).unwrap();
    match p {
        Ok(p) => Ok(p.warnings().iter().map(|w| w.message.clone()).collect::<Vec<_>>().join("; ")),
        Err(e) => Err(e.to_string()),
    }
}

fn format(props: &str, definitions: &str) -> String {
    format!(
        r#"<xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">{definitions}
             <dfdl:format ref="GeneralFormat" lengthKind="delimited" {props}/></xs:appinfo></xs:annotation>"#
    )
}

fn simple(ty: &str, props: &str) -> String {
    format!(r#"{}<xs:element name="r" type="xs:{ty}" {props}/>"#, format("", ""))
}

fn restricted(base: &str, facets: &str, props: &str) -> String {
    format!(
        r#"{}<xs:element name="r" {props}><xs:simpleType><xs:restriction base="xs:{base}">{facets}</xs:restriction>
           </xs:simpleType></xs:element>"#,
        format("", "")
    )
}

fn complex(props: &str, content: &str) -> String {
    format!(r#"{}<xs:element name="r" {props}><xs:complexType>{content}</xs:complexType></xs:element>"#, format("", ""))
}

fn sequence(props: &str, content: &str) -> String {
    complex("", &format!("<xs:sequence {props}>{content}</xs:sequence>"))
}

fn annotated(ty: &str, statements: &str, props: &str) -> String {
    format!(
        r#"{}<xs:element name="r" type="xs:{ty}" {props}><xs:annotation>
             <xs:appinfo source="http://www.ogf.org/dfdl/">{statements}</xs:appinfo></xs:annotation></xs:element>"#,
        format("", "")
    )
}

fn defined(definitions: &str, element: &str) -> String {
    format!("{}{element}", format("", definitions))
}

const R: &str = r#"<xs:element name="r" type="xs:string"/>"#;
const A: &str = r#"<xs:element name="a" type="xs:string"/>"#;
const B: &str = r#"<xs:element name="b" type="xs:string"/>"#;

/// The section and the rule, a part of the message, and the schema.
#[rustfmt::skip]
fn cases() -> Vec<(&'static str, &'static str, String)> {
    let scheme = |props: &str| {
        defined(
            &format!(r#"<dfdl:defineEscapeScheme name="s"><dfdl:escapeScheme {props}/></dfdl:defineEscapeScheme>"#),
            r#"<xs:element name="r" type="xs:string" dfdl:escapeSchemeRef="s"/>"#,
        )
    };
    let escape_char = |c: &str| {
        scheme(&format!(
            r#"escapeKind="escapeCharacter" escapeCharacter="{c}" escapeEscapeCharacter="" extraEscapedCharacters="" generateEscapeBlock="whenNeeded""#
        ))
    };
    let escape_block = |s: &str, e: &str| {
        scheme(&format!(
            r#"escapeKind="escapeBlock" escapeBlockStart="{s}" escapeBlockEnd="{e}" escapeEscapeCharacter="" extraEscapedCharacters="" generateEscapeBlock="whenNeeded""#
        ))
    };
    let prefixed = |props: &str, more: &str| {
        format!(
            r#"{}<xs:simpleType name="p" {props}><xs:restriction base="xs:unsignedInt"/></xs:simpleType>{more}
               <xs:element name="r" type="xs:string" dfdl:lengthKind="prefixed" dfdl:prefixLengthType="p"
                 dfdl:prefixIncludesPrefixLength="no"/>"#,
            format("", "")
        )
    };
    let on_group = |statements: &str| {
        defined(
            r#"<dfdl:defineVariable name="v" type="xs:int"/><dfdl:defineVariable name="w" type="xs:int"/>"#,
            &format!(
                r#"<xs:element name="r"><xs:complexType><xs:sequence><xs:annotation>
                     <xs:appinfo source="http://www.ogf.org/dfdl/">{statements}</xs:appinfo></xs:annotation>{A}
                   </xs:sequence></xs:complexType></xs:element>"#
            ),
        )
    };
    let variables = |v: &str| defined(v, R);
    let hidden = |content: &str| {
        format!(
            r#"{}<xs:group name="h"><xs:sequence><xs:element name="i" type="xs:string" dfdl:outputValueCalc="{{ '' }}"/>
             </xs:sequence></xs:group><xs:element name="r"><xs:complexType>{content}</xs:complexType></xs:element>"#,
            format("", "")
        )
    };
    let bin = r#"dfdl:representation="binary" dfdl:lengthKind="explicit""#;
    let text = r#"dfdl:lengthKind="explicit" dfdl:length="4""#;
    vec![
        ("6.2.2 enum value", "The value 'Delimited' is not valid for dfdl:lengthKind:",
            simple("string", r#"dfdl:lengthKind="Delimited""#)),
        ("6.3 empty encoding", "Unsupported encoding ''", simple("string", r#"dfdl:encoding="""#)),
        ("6.3.2 relative path in the default format", "dfdl:terminator in the default dfdl:format has the relative path",
            format!("{}{}", format(r#"terminator="{ ../a }""#, ""), r#"<xs:element name="r" dfdl:terminator=""><xs:complexType>
              <xs:sequence dfdl:terminator=""><xs:element name="a" type="xs:string" dfdl:terminator=";"/><xs:element name="b" type="xs:string"/></xs:sequence>
            </xs:complexType></xs:element>"#)),
        ("7.1.3 two forms", "Property encoding is specified more than once on the",
            annotated("string", r#"<dfdl:element encoding="UTF-8"/>"#, r#"dfdl:encoding="US-ASCII""#)),
        ("7.1.3 element form twice", "Property encoding is specified more than once on the",
            annotated("string", r#"<dfdl:element encoding="UTF-8"><dfdl:property name="encoding">US-ASCII</dfdl:property></dfdl:element>"#, "")),
        ("7.1.3 ref in element form", "The value 'ref' is not allowed for the name of",
            annotated("string", r#"<dfdl:element><dfdl:property name="ref">GeneralFormat</dfdl:property></dfdl:element>"#, "")),
        ("7.1.3 escapeSchemeRef in element form", "The value 'escapeSchemeRef' is not allowed for the name",
            annotated("string", r#"<dfdl:element><dfdl:property name="escapeSchemeRef"></dfdl:property></dfdl:element>"#, "")),
        ("7.2 format name twice", "More than one format definition has the name f",
            defined(r#"<dfdl:defineFormat name="f"><dfdl:format/></dfdl:defineFormat><dfdl:defineFormat name="f"><dfdl:format/></dfdl:defineFormat>"#, R)),
        ("7.2.2 circular ref", "The dfdl:ref references form a cycle through the format",
            defined(r#"<dfdl:defineFormat name="f"><dfdl:format ref="g"/></dfdl:defineFormat><dfdl:defineFormat name="g"><dfdl:format ref="f"/></dfdl:defineFormat>"#, r#"<xs:element name="r" type="xs:string" dfdl:ref="f"/>"#)),
        ("7.2.2 circular ref, not used", "The dfdl:ref references form a cycle through the format",
            defined(r#"<dfdl:defineFormat name="f"><dfdl:format ref="g"/></dfdl:defineFormat><dfdl:defineFormat name="g"><dfdl:format ref="f"/></dfdl:defineFormat>"#, R)),
        ("7.4 escape scheme name twice", "More than one escape scheme definition has the name s",
            defined(r#"<dfdl:defineEscapeScheme name="s"><dfdl:escapeScheme/></dfdl:defineEscapeScheme><dfdl:defineEscapeScheme name="s"><dfdl:escapeScheme/></dfdl:defineEscapeScheme>"#, R)),
        ("7.5 assert: test twice", "dfdl:assert has both the test attribute and a body;",
            annotated("string", r#"<dfdl:assert test="{ true() }">{ true() }</dfdl:assert>"#, "")),
        ("7.5 assert: test and pattern", "dfdl:assert cannot have both a test expression and a",
            annotated("string", r#"<dfdl:assert test="{ true() }" testPattern="a"/>"#, "")),
        ("7.5 assert: pattern with test", "dfdl:assert cannot have both a test expression and a",
            annotated("string", r#"<dfdl:assert testKind="pattern" test="{ true() }" testPattern="a"/>"#, "")),
        ("7.5 assert: no test", "dfdl:assert needs a test expression", annotated("string", r#"<dfdl:assert/>"#, "")),
        ("7.5 assert: no pattern", "The attribute testPattern must not be empty for",
            annotated("string", r#"<dfdl:assert testKind="pattern"/>"#, "")),
        ("7.5 assert: pattern with leadingSkip", "A component with a test pattern must have",
            annotated("string", r#"<dfdl:assert testKind="pattern" testPattern="a"/>"#, r#"dfdl:leadingSkip="1""#)),
        ("7.5 assert: pattern with alignment", "A component with a test pattern must have",
            annotated("string", r#"<dfdl:assert testKind="pattern" testPattern="a"/>"#, r#"dfdl:alignment="2""#)),
        ("7.6 discriminator: test twice", "dfdl:discriminator has both the test attribute and a",
            annotated("string", r#"<dfdl:discriminator test="{ true() }">{ true() }</dfdl:discriminator>"#, "")),
        ("7.6 discriminator: test and pattern", "dfdl:discriminator cannot have both a test expression",
            annotated("string", r#"<dfdl:discriminator test="{ true() }" testPattern="a"/>"#, "")),
        ("7.6 discriminator: no test", "dfdl:discriminator needs a test expression",
            annotated("string", r#"<dfdl:discriminator/>"#, "")),
        ("7.6 discriminator: no pattern", "The attribute testPattern must not be empty for",
            annotated("string", r#"<dfdl:discriminator testKind="pattern"/>"#, "")),
        ("7.6 discriminator: pattern with leadingSkip", "A component with a test pattern must have",
            annotated("string", r#"<dfdl:discriminator testKind="pattern" testPattern="a"/>"#, r#"dfdl:leadingSkip="1""#)),
        ("7.6 discriminator: pattern with alignment", "A component with a test pattern must have",
            annotated("string", r#"<dfdl:discriminator testKind="pattern" testPattern="a"/>"#, r#"dfdl:alignment="2""#)),
        ("7.6 two discriminators", "Only one dfdl:discriminator is allowed on a component",
            annotated("string", r#"<dfdl:discriminator test="{ true() }"/><dfdl:discriminator test="{ true() }"/>"#, "")),
        ("7.6 discriminator with assert", "A component cannot have both a dfdl:discriminator and a",
            annotated("string", r#"<dfdl:discriminator test="{ true() }"/><dfdl:assert test="{ true() }"/>"#, "")),
        ("7.7 default of wrong type", "Invalid default value of variable v: Cannot convert",
            variables(r#"<dfdl:defineVariable name="v" type="xs:int" defaultValue="abc"/>"#)),
        ("7.7 default with a path", "The default value of variable v must not have a path",
            variables(r#"<dfdl:defineVariable name="v" type="xs:int" defaultValue="{ ../a }"/>"#)),
        ("7.7 default with an absolute path", "The default value of variable v must not have a path",
            variables(r#"<dfdl:defineVariable name="v" type="xs:string" defaultValue="{ /r }"/>"#)),
        ("7.7 default twice", "dfdl:defineVariable v cannot have both a defaultValue",
            variables(r#"<dfdl:defineVariable name="v" type="xs:int" defaultValue="1">2</dfdl:defineVariable>"#)),
        ("7.7 variable name twice", "More than one variable definition has the name v",
            variables(r#"<dfdl:defineVariable name="v" type="xs:int"/><dfdl:defineVariable name="v" type="xs:int"/>"#)),
        ("7.7 default of an undefined variable", "The default value of variable v refers to variable w,",
            variables(r#"<dfdl:defineVariable name="v" type="xs:int" defaultValue="{ $w }"/><dfdl:defineVariable name="w" type="xs:int"/>"#)),
        ("7.7 circular default", "Variable v is part of a circular definition: its",
            variables(r#"<dfdl:defineVariable name="v" type="xs:int" defaultValue="{ $w }"/><dfdl:defineVariable name="w" type="xs:int" defaultValue="{ $v }"/>"#)),
        ("7.7 user-defined type", "Variable type t must be a built-in type",
            defined(r#"<dfdl:defineVariable name="v" type="t"/>"#, &format!(r#"<xs:simpleType name="t"><xs:restriction base="xs:int"/></xs:simpleType>{R}"#))),
        ("7.8 newVariableInstance on element", "dfdl:newVariableInstance can be used only on a group",
            defined(r#"<dfdl:defineVariable name="v" type="xs:int"/>"#, r#"<xs:element name="r" type="xs:string"><xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/"><dfdl:newVariableInstance ref="v"/></xs:appinfo></xs:annotation></xs:element>"#)),
        ("7.8 newVariableInstance twice", "The dfdl:newVariableInstances must all be distinct",
            on_group(r#"<dfdl:newVariableInstance ref="v"/><dfdl:newVariableInstance ref="v"/>"#)),
        ("7.8 newVariableInstance: default twice", "dfdl:newVariableInstance cannot have both a",
            on_group(r#"<dfdl:newVariableInstance ref="v" defaultValue="1">2</dfdl:newVariableInstance>"#)),
        ("7.8 newVariableInstance: unknown variable", "Variable x is not defined",
            on_group(r#"<dfdl:newVariableInstance ref="x"/>"#)),
        ("7.9 setVariable on complex element", "dfdl:setVariable cannot be used on an element of",
            defined(r#"<dfdl:defineVariable name="v" type="xs:int"/>"#, &format!(r#"<xs:element name="r"><xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/"><dfdl:setVariable ref="v" value="1"/></xs:appinfo></xs:annotation><xs:complexType><xs:sequence>{A}</xs:sequence></xs:complexType></xs:element>"#))),
        ("7.9 setVariable twice", "Variables set with dfdl:setVariable at the same",
            on_group(r#"<dfdl:setVariable ref="v" value="1"/><dfdl:setVariable ref="v" value="2"/>"#)),
        ("7.9 setVariable: value twice", "dfdl:setVariable cannot have both a value attribute and",
            on_group(r#"<dfdl:setVariable ref="v" value="1">2</dfdl:setVariable>"#)),
        ("7.9 setVariable: no value", "dfdl:setVariable needs a value", on_group(r#"<dfdl:setVariable ref="v"/>"#)),
        ("8.2 property of another component", "The property dfdl:lengthKind does not apply to",
            sequence(r#"dfdl:lengthKind="explicit""#, A)),
        ("8.2 separator on element", "The property dfdl:separator does not apply to",
            simple("string", r#"dfdl:separator=",""#)),
        ("8.2 occursCount on sequence", "The property dfdl:occursCountKind does not apply to",
            sequence(r#"dfdl:occursCountKind="fixed""#, A)),
        ("9.4 nillable complex, implicit", "A nillable complex element must not have",
            complex(r#"nillable="true" dfdl:nilKind="literalValue" dfdl:nilValue="%ES;" dfdl:lengthKind="implicit""#, &format!("<xs:sequence>{A}</xs:sequence>"))),
        ("11 undefined encodingErrorPolicy value", "The value 'ignore' is not valid for",
            simple("string", r#"dfdl:encodingErrorPolicy="ignore""#)),
        ("11.3 bigEndian with leastSignificantBitFirst", "dfdl:byteOrder 'bigEndian' cannot be used with",
            simple("int", &format!(r#"{bin} dfdl:length="4" dfdl:byteOrder="bigEndian" dfdl:bitOrder="leastSignificantBitFirst""#))),
        ("12.1 alignment of text", "The alignment (4 bits) must be a multiple of the",
            simple("string", r#"dfdl:alignmentUnits="bits" dfdl:alignment="4""#)),
        ("12.1 alignment of UTF-16", "The alignment (4 bits) must be a multiple of the",
            simple("string", r#"dfdl:encoding="UTF-16BE" dfdl:alignmentUnits="bits" dfdl:alignment="4""#)),
        ("12.1 alignment of packed decimal", "The given alignment (2 bits) must be a multiple of 4",
            simple("nonNegativeInteger", &format!(r#"{bin} dfdl:lengthUnits="bits" dfdl:length="8" dfdl:alignmentUnits="bits" dfdl:alignment="2" dfdl:binaryNumberRep="bcd""#))),
        ("12.2 terminator %ES;", "In dfdl:terminator, the ES entity cannot appear on its",
            simple("string", r#"dfdl:terminator="%ES;""#)),
        ("12.2 emptyValueDelimiterPolicy without terminator", "dfdl:emptyValueDelimiterPolicy is 'terminator', but",
            simple("string", r#"dfdl:initiator="[" dfdl:emptyValueDelimiterPolicy="terminator""#)),
        ("12.2 emptyValueDelimiterPolicy without initiator", "dfdl:emptyValueDelimiterPolicy is 'initiator', but",
            simple("string", r#"dfdl:terminator="]" dfdl:emptyValueDelimiterPolicy="initiator""#)),
        ("12.2 initiatedContent with emptyValueDelimiterPolicy none", "dfdl:initiatedContent is 'yes', but",
            sequence(r#"dfdl:initiatedContent="yes""#, r#"<xs:element name="a" type="xs:string" dfdl:initiator="a" dfdl:emptyValueDelimiterPolicy="none"/>"#)),
        ("12.2 initiatedContent with emptyValueDelimiterPolicy terminator", "dfdl:initiatedContent is 'yes', but",
            sequence(r#"dfdl:initiatedContent="yes""#, r#"<xs:element name="a" type="xs:string" dfdl:initiator="a" dfdl:terminator="b" dfdl:emptyValueDelimiterPolicy="terminator"/>"#)),
        ("12.2 outputNewLine %NL;", "Invalid dfdl:outputNewLine: Character class entity",
            simple("string", r#"dfdl:terminator="%NL;" dfdl:outputNewLine="%NL;""#)),
        ("12.2 outputNewLine of other characters", "Invalid dfdl:outputNewLine 'ab': only %LF;, %CR;, %NEL;",
            simple("string", r#"dfdl:terminator="%NL;" dfdl:outputNewLine="ab""#)),
        ("12.3.3 implicit text number", "lengthKind='implicit' is not allowed for type xs:int",
            simple("int", r#"dfdl:lengthKind="implicit""#)),
        ("12.3.3 implicit text date", "lengthKind='implicit' is not allowed for type xs:date",
            simple("date", r#"dfdl:lengthKind="implicit""#)),
        ("12.3.3 implicit packed number", "lengthKind='implicit' is not allowed with packed binary",
            simple("nonNegativeInteger", r#"dfdl:representation="binary" dfdl:binaryNumberRep="bcd" dfdl:lengthKind="implicit""#)),
        ("12.3.3 implicit binary decimal", "Length of binary data 'decimal' cannot be determined",
            simple("decimal", r#"dfdl:representation="binary" dfdl:binaryDecimalVirtualPoint="0" dfdl:lengthKind="implicit""#)),
        ("12.3.3 implicit string without maxLength", "dfdl:lengthKind 'implicit' for xs:string requires the",
            simple("string", r#"dfdl:lengthKind="implicit""#)),
        ("5.2.1 implicit string with another minLength", "minLength and maxLength must be equal for type string",
            restricted("string", r#"<xs:minLength value="1"/><xs:maxLength value="4"/>"#, r#"dfdl:lengthKind="implicit""#)),
        ("12.3.3 implicit string in bytes with UTF-8", "dfdl:lengthKind 'implicit' for xs:string with",
            restricted("string", r#"<xs:minLength value="4"/><xs:maxLength value="4"/>"#, r#"dfdl:lengthKind="implicit" dfdl:encoding="UTF-8" dfdl:lengthUnits="bytes""#)),
        ("12.3.4 prefix delimited", "dfdl:prefixLengthType p must have a fixed length",
            prefixed(r#"dfdl:lengthKind="delimited""#, "")),
        ("12.3.4 prefix endOfParent", "dfdl:prefixLengthType p must have a fixed length",
            prefixed(r#"dfdl:lengthKind="endOfParent""#, "")),
        ("12.3.4 prefix pattern", "dfdl:prefixLengthType p must have a fixed length",
            prefixed(r#"dfdl:lengthKind="pattern" dfdl:lengthPattern="[0-9]""#, "")),
        ("12.3.4 prefix with length expression", "dfdl:prefixLengthType p must not have a dfdl:length",
            prefixed(r#"dfdl:lengthKind="explicit" dfdl:length="{ 1 + 1 }""#, "")),
        ("12.3.4 prefix with outputValueCalc", "dfdl:outputValueCalc",
            prefixed(r#"dfdl:lengthKind="explicit" dfdl:length="1" dfdl:outputValueCalc="{ 1 }""#, "")),
        ("12.3.4 prefix with initiator", "dfdl:prefixLengthType p must not have a dfdl:initiator",
            prefixed(r#"dfdl:lengthKind="explicit" dfdl:length="1" dfdl:initiator="a""#, "")),
        ("12.3.4 prefix with terminator", "dfdl:prefixLengthType p must not have a dfdl:terminator",
            prefixed(r#"dfdl:lengthKind="explicit" dfdl:length="1" dfdl:terminator="a""#, "")),
        ("12.3.4 prefix with alignment", "dfdl:prefixLengthType p must not have a dfdl:alignment",
            prefixed(r#"dfdl:lengthKind="explicit" dfdl:length="1" dfdl:alignment="2""#, "")),
        ("12.3.4 prefix with leadingSkip", "dfdl:prefixLengthType p must not have a",
            prefixed(r#"dfdl:lengthKind="explicit" dfdl:length="1" dfdl:leadingSkip="1""#, "")),
        ("12.3.4 prefix with trailingSkip", "dfdl:prefixLengthType p must not have a",
            prefixed(r#"dfdl:lengthKind="explicit" dfdl:length="1" dfdl:trailingSkip="1""#, "")),
        ("12.3.4 prefix of its own type", "The dfdl:prefixLengthType p of a length prefix must not",
            prefixed(r#"dfdl:lengthKind="prefixed" dfdl:prefixLengthType="p" dfdl:prefixIncludesPrefixLength="no""#, "")),
        ("12.3.4 prefix nested twice", "Length prefixes can be nested only one level deep, but",
            prefixed(r#"dfdl:lengthKind="prefixed" dfdl:prefixLengthType="q" dfdl:prefixIncludesPrefixLength="no""#, r#"<xs:simpleType name="q" dfdl:lengthKind="prefixed" dfdl:prefixLengthType="s" dfdl:prefixIncludesPrefixLength="no"><xs:restriction base="xs:int"/></xs:simpleType><xs:simpleType name="s" dfdl:lengthKind="explicit" dfdl:length="1"><xs:restriction base="xs:int"/></xs:simpleType>"#)),
        ("12.3.7 characters for a binary number", "lengthUnits 'characters' is not allowed for binary",
            simple("int", &format!(r#"{bin} dfdl:length="4" dfdl:lengthUnits="characters""#))),
        ("12.3.7 characters for hexBinary", "lengthUnits 'characters' is not allowed for binary",
            simple("hexBinary", &format!(r#"{bin} dfdl:length="4" dfdl:lengthUnits="characters""#))),
        ("12.3.7 bits for a string in UTF-8", "dfdl:lengthUnits 'bits' cannot be used for an element",
            simple("string", r#"dfdl:encoding="UTF-8" dfdl:lengthKind="explicit" dfdl:length="8" dfdl:lengthUnits="bits""#)),
        ("12.3.7.1 padding in bytes with UTF-8", "The minLength facet is in characters, but padding is in",
            restricted("string", r#"<xs:minLength value="2"/>"#, r#"dfdl:encoding="UTF-8" dfdl:lengthKind="explicit" dfdl:length="5" dfdl:textPadKind="padChar""#)),
        ("12.3.7.2 int of 5 bytes", "Number of bits 40 out of range, must be between 1 and",
            simple("int", &format!(r#"{bin} dfdl:length="5""#))),
        ("12.3.7.2 byte of 9 bits", "Number of bits 9 out of range, must be between 1 and 8",
            simple("byte", &format!(r#"{bin} dfdl:length="9" dfdl:lengthUnits="bits""#))),
        ("12.3.7.2 int of 0 bits", "Minimum length for signed binary integer is 2 bit(s),",
            simple("int", &format!(r#"{bin} dfdl:length="0" dfdl:lengthUnits="bits""#))),
        ("12.3.7.2 float of 3 bytes", "The length of a binary xs:float must be 32 bits. Length",
            simple("float", &format!(r#"{bin} dfdl:length="3""#))),
        ("12.3.7.2 float in bits", "dfdl:lengthUnits 'bits' cannot be used for binary",
            simple("float", &format!(r#"{bin} dfdl:length="32" dfdl:lengthUnits="bits""#))),
        ("12.3.7.2 double of 4 bytes", "The length of a binary xs:double must be 64 bits.",
            simple("double", &format!(r#"{bin} dfdl:length="4""#))),
        ("12.3.7.2 packed of 6 bits", "The given length (6 bits) must be a multiple of 4 when",
            simple("nonNegativeInteger", &format!(r#"{bin} dfdl:length="6" dfdl:lengthUnits="bits" dfdl:binaryNumberRep="bcd""#))),
        ("12.3.7.2 packed date of 6 bits", "The given length (6 bits) must be a multiple of 4 when",
            simple("date", &format!(r#"{bin} dfdl:length="6" dfdl:lengthUnits="bits" dfdl:binaryCalendarRep="bcd" dfdl:calendarPatternKind="explicit" dfdl:calendarPattern="yyyyMMdd""#))),
        ("12.3.7.2 binarySeconds of 8 bytes", "A binary xs:dateTime with",
            simple("dateTime", &format!(r#"{bin} dfdl:length="8" dfdl:binaryCalendarRep="binarySeconds""#))),
        ("12.3.7.2 binarySeconds in bits", "dfdl:lengthUnits 'bits' cannot be used for a calendar",
            simple("dateTime", &format!(r#"{bin} dfdl:length="32" dfdl:lengthUnits="bits" dfdl:binaryCalendarRep="binarySeconds""#))),
        ("12.3.7.2 binaryMilliseconds of 4 bytes", "A binary xs:dateTime with",
            simple("dateTime", &format!(r#"{bin} dfdl:length="4" dfdl:binaryCalendarRep="binaryMilliseconds""#))),
        ("12.3.7.2 boolean of 33 bits", "A binary xs:boolean must have a length from 1 to 32",
            simple("boolean", &format!(r#"{bin} dfdl:length="33" dfdl:lengthUnits="bits" dfdl:binaryBooleanTrueRep="1" dfdl:binaryBooleanFalseRep="0""#))),
        ("12.3.7.2 hexBinary in bits", "dfdl:lengthUnits 'bits' cannot be used for binary",
            simple("hexBinary", &format!(r#"{bin} dfdl:length="8" dfdl:lengthUnits="bits""#))),
        ("12.3.7.3 complex in bits", "dfdl:lengthUnits 'bits' cannot be used for a complex",
            complex(r#"dfdl:lengthKind="explicit" dfdl:length="8" dfdl:lengthUnits="bits""#, &format!("<xs:sequence>{A}</xs:sequence>"))),
        ("13.2 empty escapeCharacter", "escapeKind 'escapeCharacter' requires", escape_char("")),
        ("13.2 escapeCharacter of two characters", "dfdl:escapeCharacter: An escape character must be 1",
            escape_char("ab")),
        ("13.2 escapeCharacter of a byte", "dfdl:escapeCharacter: DFDL Byte Entity (%#r41;) is not",
            escape_char("%#r41;")),
        ("13.2 escapeCharacter of a class", "dfdl:escapeCharacter: Character class entity '%WSP;' is",
            escape_char("%WSP;")),
        ("13.2 empty escapeBlockStart", "dfdl:escapeBlockStart: A DFDL string literal must not", escape_block("", "e")),
        ("13.2 empty escapeBlockEnd", "dfdl:escapeBlockEnd: A DFDL string literal must not be", escape_block("s", "")),
        ("13.2 escapeBlockStart of a class", "dfdl:escapeBlockStart: Character class entity '%NL;' is",
            escape_block("%NL;", "e")),
        ("13.2 escapeBlockEnd of a byte", "dfdl:escapeBlockEnd: DFDL Byte Entity (%#r41;) is not",
            escape_block("s", "%#r41;")),
        ("13.2 unknown escape scheme", "dfdl:defineEscapeScheme nothing was not found",
            simple("string", r#"dfdl:escapeSchemeRef="nothing""#)),
        ("13.4 empty pad character", "Invalid dfdl:textStringPadCharacter: A DFDL string",
            simple("string", &format!(r#"{text} dfdl:textPadKind="padChar" dfdl:textStringPadCharacter="""#))),
        ("13.4 pad character of two characters", "A pad character must be a string of exactly 1",
            simple("string", &format!(r#"{text} dfdl:textPadKind="padChar" dfdl:textStringPadCharacter="ab""#))),
        ("13.4 pad character of a class", "textStringPadCharacter contains disallowed character",
            simple("string", &format!(r#"{text} dfdl:textPadKind="padChar" dfdl:textStringPadCharacter="%WSP;""#))),
        ("13.4 pad character of two bytes", "With dfdl:lengthUnits 'bytes', the pad character must",
            simple("string", &format!(r#"{text} dfdl:encoding="UTF-8" dfdl:lengthUnits="bytes" dfdl:textPadKind="padChar" dfdl:textStringPadCharacter="&#xE9;""#))),
        ("13.6 zoned float", "dfdl:textNumberRep 'zoned' cannot be used with",
            simple("float", r#"dfdl:textNumberRep="zoned" dfdl:textNumberPattern="+000""#)),
        ("13.6 zoned in UTF-16", "dfdl:textNumberRep 'zoned' needs an encoding that is",
            simple("int", r#"dfdl:textNumberRep="zoned" dfdl:textNumberPattern="+000" dfdl:encoding="UTF-16BE" dfdl:textZonedSignStyle="asciiStandard""#)),
        ("13.6 negative rounding increment", "dfdl:textNumberRoundingIncrement must be a number that",
            simple("decimal", r#"dfdl:textNumberPattern="0.0" dfdl:textNumberRounding="explicit" dfdl:textNumberRoundingIncrement="-1" dfdl:textNumberRoundingMode="roundUp""#)),
        ("13.6 digit as decimal separator", "textStandardDecimalSeparator cannot be the digit '5'",
            simple("decimal", r#"dfdl:textNumberPattern="0.0" dfdl:textStandardDecimalSeparator="5""#)),
        ("13.6 class as decimal separator", "textStandardDecimalSeparator contains disallowed",
            simple("decimal", r#"dfdl:textNumberPattern="0.0" dfdl:textStandardDecimalSeparator="%WSP;""#)),
        ("13.6 empty decimal separator", "textStandardDecimalSeparator cannot be empty; it must",
            simple("decimal", r#"dfdl:textNumberPattern="0.0" dfdl:textStandardDecimalSeparator="""#)),
        ("13.6 empty grouping separator", "textStandardGroupingSeparator cannot be empty; it must",
            simple("decimal", r##"dfdl:textNumberPattern="#,##0" dfdl:textStandardGroupingSeparator="""##)),
        ("13.6 byte as grouping separator", "DFDL Byte Entity (%#r41;) is not allowed in",
            simple("decimal", r##"dfdl:textNumberPattern="#,##0" dfdl:textStandardGroupingSeparator="%#r41;""##)),
        ("13.6 equal separators", "Non-distinct property values:",
            simple("decimal", r##"dfdl:textNumberPattern="#,##0.0" dfdl:textStandardGroupingSeparator="." dfdl:textStandardDecimalSeparator=".""##)),
        ("13.6 empty infinity", "textStandardInfinityRep cannot be empty",
            simple("double", r#"dfdl:textNumberPattern="0.0" dfdl:textStandardInfinityRep="""#)),
        ("13.6 empty NaN", "textStandardNaNRep cannot be empty",
            simple("double", r#"dfdl:textNumberPattern="0.0" dfdl:textStandardNaNRep="""#)),
        ("13.6 equal infinity and NaN", "Non-distinct property values: textStandardInfinityRep,",
            simple("double", r#"dfdl:textNumberPattern="0.0" dfdl:textStandardNaNRep="x" dfdl:textStandardInfinityRep="x""#)),
        ("13.6 zero that is a class for nothing", "textStandardZeroRep contains '%WSP*;', which can match",
            simple("double", r#"dfdl:textNumberPattern="0.0" dfdl:textStandardZeroRep="%WSP*;""#)),
        ("13.6 textStandardBase 7", "textStandardBase must be 2, 8, 10 or 16, not 7",
            simple("int", r#"dfdl:textStandardBase="7""#)),
        ("13.6 text decimal with base 16", r#"dfdl:textStandardBase="16" is only allowed for integer"#,
            simple("decimal", r#"dfdl:textStandardBase="16""#)),
        ("13.6.1 P in the middle", "'P' must be at the start or the end of the digits",
            simple("decimal", r#"dfdl:textNumberPattern="0P0""#)),
        ("13.6.1 P with a decimal separator", "'P' cannot be used with 'V' or a decimal point",
            simple("decimal", r#"dfdl:textNumberPattern="PP0.0""#)),
        ("13.6.1 V with a decimal separator", "Unquoted special character '.' at position 3",
            simple("decimal", r#"dfdl:textNumberPattern="0V0.0""#)),
        ("13.6.1 @ with V", "A pattern with '@' cannot have '0'",
            simple("decimal", r#"dfdl:textNumberPattern="@@V0""#)),
        ("13.6.1 @ with P", "A pattern with '@' cannot have 'P'",
            simple("decimal", r#"dfdl:textNumberPattern="PP@@""#)),
        ("13.6.1.1 @ in zoned", "The '@' symbol may not be used in",
            simple("int", r#"dfdl:textNumberRep="zoned" dfdl:textZonedSignStyle="asciiStandard" dfdl:textNumberPattern="+@@""#)),
        ("13.6.1.2 zoned with a negative pattern", "dfdl:textNumberPattern '+000;-000' has a negative",
            simple("int", r#"dfdl:textNumberRep="zoned" dfdl:textZonedSignStyle="asciiStandard" dfdl:textNumberPattern="+000;-000""#)),
        ("13.6.1.2 signed zoned without +", "With dfdl:textNumberRep 'zoned', the textNumberPattern",
            simple("int", r#"dfdl:textNumberRep="zoned" dfdl:textZonedSignStyle="asciiStandard" dfdl:textNumberPattern="000""#)),
        ("13.6.1.2 lax unsigned zoned without +", "With dfdl:textNumberRep 'zoned', the textNumberPattern",
            simple("unsignedInt", r#"dfdl:textNumberRep="zoned" dfdl:textZonedSignStyle="asciiStandard" dfdl:textNumberPattern="000" dfdl:textNumberCheckPolicy="lax""#)),
        ("13.7 undefined virtual point", "Property binaryDecimalVirtualPoint is not defined.",
            simple("decimal", &format!(r#"{bin} dfdl:length="4""#))),
        ("13.7 packed sign codes", "Invalid sign code '1'",
            simple("int", &format!(r#"{bin} dfdl:length="4" dfdl:binaryNumberRep="packed" dfdl:binaryPackedSignCodes="1 D F C""#))),
        ("13.9 text boolean of different lengths", "dfdl:textBooleanTrueRep and dfdl:textBooleanFalseRep",
            simple("boolean", &format!(r#"{text} dfdl:textBooleanTrueRep="true" dfdl:textBooleanFalseRep="false" dfdl:textPadKind="none" dfdl:textTrimKind="none""#))),
        ("13.9 empty text boolean", "Property textBooleanTrueRep must not be empty",
            simple("boolean", r#"dfdl:textBooleanTrueRep="" dfdl:textBooleanFalseRep="n""#)),
        ("13.9 text boolean of a class", "Property textBooleanTrueRep: Character class entity",
            simple("boolean", r#"dfdl:textBooleanTrueRep="%WSP;" dfdl:textBooleanFalseRep="n""#)),
        ("13.10 binaryBooleanTrueRep too large", "dfdl:binaryBooleanTrueRep '256' does not fit in the",
            simple("boolean", &format!(r#"{bin} dfdl:length="1" dfdl:binaryBooleanTrueRep="256" dfdl:binaryBooleanFalseRep="0""#))),
        ("13.10 binaryBooleanFalseRep too large", "dfdl:binaryBooleanFalseRep '2' does not fit in the",
            simple("boolean", &format!(r#"{bin} dfdl:length="1" dfdl:lengthUnits="bits" dfdl:binaryBooleanTrueRep="" dfdl:binaryBooleanFalseRep="2""#))),
        ("13.11 calendarLanguage", "Syntax error in the dfdl:calendarLanguage property: 'e",
            simple("date", r#"dfdl:calendarPatternKind="explicit" dfdl:calendarPattern="yyyy" dfdl:calendarLanguage="e n""#)),
        ("13.11 calendarTimeZone", "Invalid dfdl:calendarTimeZone 'XYZ+99': expected UTC,",
            simple("dateTime", r#"dfdl:calendarTimeZone="XYZ+99""#)),
        ("13.11 calendarPattern of another type", "Character 'H' not allowed in dfdl:calendarPattern for",
            simple("date", r#"dfdl:calendarPatternKind="explicit" dfdl:calendarPattern="HH:mm""#)),
        ("13.13 packed date with names", "dfdl:calendarPattern must only contain characters that",
            simple("date", &format!(r#"{bin} dfdl:length="4" dfdl:binaryCalendarRep="bcd" dfdl:calendarPatternKind="explicit" dfdl:calendarPattern="yyyyMMM""#))),
        ("13.13 packed date with the implicit pattern", "calendarPatternKind must be 'explicit' when",
            simple("date", &format!(r#"{bin} dfdl:length="4" dfdl:binaryCalendarRep="bcd" dfdl:calendarPatternKind="implicit""#))),
        ("13.13 binarySeconds for a date", "binaryCalendarRep='binarySeconds' is not allowed for",
            simple("date", &format!(r#"{bin} dfdl:length="4" dfdl:binaryCalendarRep="binarySeconds""#))),
        ("13.13 binaryCalendarEpoch", "Failed to parse binaryCalendarEpoch 'today': missing",
            simple("dateTime", &format!(r#"{bin} dfdl:length="4" dfdl:binaryCalendarRep="binarySeconds" dfdl:binaryCalendarEpoch="today""#))),
        ("13.16 literalCharacter with a variable length", "dfdl:nilKind 'literalCharacter' can only be used for an",
            simple("string", r#"nillable="true" dfdl:useNilForDefault="no" dfdl:nilKind="literalCharacter" dfdl:nilValue="-""#)),
        ("13.16 literalCharacter with a length expression", "dfdl:nilKind 'literalCharacter' can only be used for an",
            sequence("", r#"<xs:element name="n" type="xs:int"/><xs:element name="a" type="xs:string" nillable="true" dfdl:useNilForDefault="no" dfdl:lengthKind="explicit" dfdl:length="{ ../n }" dfdl:nilKind="literalCharacter" dfdl:nilValue="-"/>"#)),
        ("13.16 literalCharacter of two characters", "dfdl:nilValue for nilKind 'literalCharacter' must be a",
            simple("string", &format!(r#"{text} nillable="true" dfdl:nilKind="literalCharacter" dfdl:nilValue="ab""#))),
        ("13.16 nilValueDelimiterPolicy not defined", "Property nilValueDelimiterPolicy is not defined",
            simple("string", r#"nillable="true" dfdl:useNilForDefault="no" dfdl:initiator="[" dfdl:nilKind="literalValue" dfdl:nilValue="nil""#)),
        ("13.16 nilValueDelimiterPolicy without terminator", "dfdl:nilValueDelimiterPolicy is 'terminator', but",
            simple("string", r#"nillable="true" dfdl:useNilForDefault="no" dfdl:initiator="[" dfdl:nilKind="literalValue" dfdl:nilValue="nil" dfdl:nilValueDelimiterPolicy="terminator""#)),
        ("13.16 nilValueDelimiterPolicy without initiator", "dfdl:nilValueDelimiterPolicy is 'initiator', but",
            simple("string", r#"nillable="true" dfdl:useNilForDefault="no" dfdl:terminator="[" dfdl:nilKind="literalValue" dfdl:nilValue="nil" dfdl:nilValueDelimiterPolicy="initiator""#)),
        ("13.16 initiatedContent with nilValueDelimiterPolicy none", "dfdl:initiatedContent is 'yes', but",
            sequence(r#"dfdl:initiatedContent="yes""#, r#"<xs:element name="a" type="xs:string" nillable="true" dfdl:useNilForDefault="no" dfdl:initiator="a" dfdl:nilKind="literalValue" dfdl:nilValue="nil" dfdl:nilValueDelimiterPolicy="none"/>"#)),
        ("13.16 logical nil of a wrong type", "Invalid dfdl:nilValue: Cannot convert 'abc' to xs:int:",
            simple("int", r#"nillable="true" dfdl:nilKind="logicalValue" dfdl:nilValue="abc""#)),
        ("13.16 complex nil other than %ES;", "A nillable complex element must have dfdl:nilValue",
            complex(r#"nillable="true" dfdl:nilKind="literalValue" dfdl:nilValue="nil" dfdl:lengthKind="explicit" dfdl:length="3""#, &format!("<xs:sequence>{A}</xs:sequence>"))),
        ("13.16 useNilForDefault without nilValue", "dfdl:nilValue must not be empty",
            simple("string", r#"nillable="true" dfdl:useNilForDefault="yes" dfdl:nilKind="literalValue" dfdl:nilValue="""#)),
        ("14.1 empty sequence as content", "The content model of a complex type is an empty",
            complex("", "<xs:sequence/>")),
        ("14.1 no content", "A complex type must contain a sequence, choice or group", complex("", "")),
        ("14.1 initiatedContent without initiator", "dfdl:initiatedContent is 'yes', but the initiator of",
            sequence(r#"dfdl:initiatedContent="yes""#, A)),
        ("14.2 separator %ES;", "dfdl:separator contains disallowed %ES;", sequence(r#"dfdl:separator="%ES;""#, A)),
        ("14.2 separator %WSP*;", "dfdl:separator '%WSP*;' can match zero characters, so",
            sequence(r#"dfdl:separator="%WSP*;""#, A)),
        ("14.2.2 parsed without anyEmpty", "The separatorSuppressionPolicy of the sequence must be",
            sequence(r#"dfdl:separator="," dfdl:separatorSuppressionPolicy="never""#, r#"<xs:element name="a" type="xs:string" minOccurs="0" dfdl:occursCountKind="parsed"/>"#)),
        ("14.2.2 never with unbounded", "occursCountKind='implicit' with unbounded maxOccurs is",
            sequence(r#"dfdl:separator="," dfdl:separatorSuppressionPolicy="never""#, r#"<xs:element name="a" type="xs:string" minOccurs="0" maxOccurs="unbounded"/>"#)),
        ("14.2.2 trailingEmpty with unbounded", "occursCountKind='implicit' with unbounded maxOccurs",
            sequence(r#"dfdl:separator="," dfdl:separatorSuppressionPolicy="trailingEmpty""#, &format!(r#"<xs:element name="a" type="xs:string" minOccurs="0" maxOccurs="unbounded"/>{B}"#))),
        ("14.3 unordered with a sequence", "Members of an unordered sequence must be an element",
            sequence(r#"dfdl:sequenceKind="unordered""#, &format!("<xs:sequence>{A}</xs:sequence>"))),
        ("14.3 unordered with an optional element", "Member a of an unordered sequence is an optional or",
            sequence(r#"dfdl:sequenceKind="unordered""#, r#"<xs:element name="a" type="xs:string" minOccurs="0"/>"#)),
        ("14.3 unordered with two elements of one name", "Two members of an unordered sequence have the same name",
            sequence(r#"dfdl:sequenceKind="unordered""#, &format!("{A}{A}"))),
        ("14.3 unordered without members", "Unordered sequences must not be empty",
            sequence("", r#"<xs:sequence dfdl:sequenceKind="unordered"/>"#)),
        ("14.5 hidden group with other properties", "A sequence with dfdl:hiddenGroupRef cannot have other",
            hidden(&format!(r#"<xs:sequence>{A}<xs:sequence dfdl:hiddenGroupRef="h" dfdl:separator=","/></xs:sequence>"#))),
        ("14.5 hidden group with content", "A sequence with dfdl:hiddenGroupRef must be empty",
            hidden(&format!(r#"<xs:sequence>{A}<xs:sequence dfdl:hiddenGroupRef="h">{B}</xs:sequence></xs:sequence>"#))),
        ("14.5 hidden group as content", "A sequence with dfdl:hiddenGroupRef cannot be the",
            hidden(r#"<xs:sequence dfdl:hiddenGroupRef="h"/>"#)),
        ("14.5 hiddenGroupRef on a group reference", "The property dfdl:hiddenGroupRef does not apply to",
            hidden(&format!(r#"<xs:sequence>{A}<xs:group ref="h" dfdl:hiddenGroupRef="h"/></xs:sequence>"#))),
        ("14.5 empty hiddenGroupRef", "The value '' is not a valid QName",
            hidden(&format!(r#"<xs:sequence>{A}<xs:sequence dfdl:hiddenGroupRef=""/></xs:sequence>"#))),
        ("14.5 hiddenGroupRef in a format", "dfdl:hiddenGroupRef is not allowed on dfdl:format,",
            format!("{}{R}", format(r#"hiddenGroupRef="h""#, ""))),
        ("15 choice without branches", "A choice must have at least one branch", complex("", "<xs:choice/>")),
        ("15 optional branch", "Branch of choice a has minOccurs 0, but the root of a",
            complex("", r#"<xs:choice><xs:element name="a" type="xs:string" minOccurs="0"/></xs:choice>"#)),
        ("15 initiatedContent without initiator", "dfdl:initiatedContent is 'yes', but the initiator of",
            complex("", &format!(r#"<xs:choice dfdl:initiatedContent="yes">{A}</xs:choice>"#))),
        ("15 path to another branch", "The path '../b' leads from a branch of a choice to the",
            complex("", &format!(r#"<xs:choice><xs:element name="a" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="{{ fn:string-length(../b) }}"/>{B}</xs:choice>"#))),
        ("15.1 branch without choiceBranchKey", "Every branch of a choice with dfdl:choiceDispatchKey",
            complex("", &format!(r#"<xs:choice dfdl:choiceDispatchKey="{{ 'a' }}">{A}</xs:choice>"#))),
        ("15.1 choiceBranchKey twice", "dfdl:choiceBranchKey 'a' is not unique: more than one",
            complex("", r#"<xs:choice dfdl:choiceDispatchKey="{ 'a' }"><xs:element name="a" type="xs:string" dfdl:choiceBranchKey="a"/><xs:element name="b" type="xs:string" dfdl:choiceBranchKey="a"/></xs:choice>"#)),
        ("15.1 choiceBranchKey on a global element", "dfdl:choiceBranchKey cannot be specified on a global",
            format!(r#"{}<xs:element name="r" type="xs:string" dfdl:choiceBranchKey="a"/>"#, format("", ""))),
        ("15.1 choiceBranchKey in a global group", "dfdl:choiceBranchKey cannot be specified on a sequence",
            format!(r#"{}<xs:group name="g"><xs:sequence dfdl:choiceBranchKey="a">{A}</xs:sequence></xs:group><xs:element name="r"><xs:complexType><xs:sequence><xs:group ref="g"/></xs:sequence></xs:complexType></xs:element>"#, format("", ""))),
        ("15.1 choiceBranchKey of a class", "Invalid dfdl:choiceBranchKey '%WSP;': Character class",
            complex("", r#"<xs:choice dfdl:choiceDispatchKey="{ 'a' }"><xs:element name="a" type="xs:string" dfdl:choiceBranchKey="%WSP;"/></xs:choice>"#)),
        ("15.1 choiceBranchKey of a byte", "Invalid dfdl:choiceBranchKey '%#r41;': DFDL Byte Entity",
            complex("", r#"<xs:choice dfdl:choiceDispatchKey="{ 'a' }"><xs:element name="a" type="xs:string" dfdl:choiceBranchKey="%#r41;"/></xs:choice>"#)),
        ("15.1 choiceDispatchKey with initiatedContent", "dfdl:initiatedContent 'yes' and dfdl:choiceDispatchKey",
            complex("", r#"<xs:choice dfdl:choiceDispatchKey="{ 'a' }" dfdl:initiatedContent="yes"><xs:element name="a" type="xs:string" dfdl:initiator="a" dfdl:choiceBranchKey="a"/></xs:choice>"#)),
        ("15.1 choiceLengthKind explicit without length", "Property choiceLength is not defined.",
            complex("", &format!(r#"<xs:choice dfdl:choiceLengthKind="explicit">{A}</xs:choice>"#))),
        ("16 fixed with other bounds", "occursCountKind 'fixed' requires minOccurs equal to",
            sequence("", r#"<xs:element name="a" type="xs:string" minOccurs="0" dfdl:occursCountKind="fixed"/>"#)),
        ("16 stopValue of a complex element", "occursCountKind 'stopValue' is not allowed on a complex",
            sequence("", &format!(r#"<xs:element name="a" minOccurs="0" dfdl:occursCountKind="stopValue" dfdl:occursStopValue="0"><xs:complexType><xs:sequence>{B}</xs:sequence></xs:complexType></xs:element>"#))),
        ("16 expression without occursCount", "Property occursCount is not defined.",
            sequence("", r#"<xs:element name="a" type="xs:string" minOccurs="0" dfdl:occursCountKind="expression"/>"#)),
        ("17 inputValueCalc on a global element", "dfdl:inputValueCalc is not allowed on a global element",
            simple("string", r#"dfdl:inputValueCalc="{ 'a' }""#)),
        ("17 inputValueCalc on an optional element", "dfdl:inputValueCalc is not allowed on an optional or",
            sequence("", &format!(r#"{B}<xs:element name="a" type="xs:string" minOccurs="0" dfdl:inputValueCalc="{{ 'a' }}"/>"#))),
        ("17 inputValueCalc on a complex element", "dfdl:inputValueCalc is only allowed on simple elements",
            sequence("", &format!(r#"{B}<xs:element name="a" dfdl:inputValueCalc="{{ 'a' }}"><xs:complexType><xs:sequence>{A}</xs:sequence></xs:complexType></xs:element>"#))),
        ("17 inputValueCalc with other properties", "An element with dfdl:inputValueCalc cannot have other",
            sequence("", &format!(r#"{B}<xs:element name="a" type="xs:string" dfdl:inputValueCalc="{{ 'a' }}" dfdl:initiator="a"/>"#))),
        ("17 inputValueCalc with outputValueCalc", "dfdl:inputValueCalc and dfdl:outputValueCalc cannot",
            sequence("", &format!(r#"{B}<xs:element name="a" type="xs:string" dfdl:inputValueCalc="{{ 'a' }}" dfdl:outputValueCalc="{{ 'a' }}"/>"#))),
        ("17 inputValueCalc with a default", "An element with dfdl:inputValueCalc cannot have a",
            sequence("", &format!(r#"{B}<xs:element name="a" type="xs:string" default="x" dfdl:inputValueCalc="{{ 'a' }}"/>"#))),
        ("17 inputValueCalc that is a constant", "Invalid expression 'a' in dfdl:inputValueCalc:",
            sequence("", &format!(r#"{B}<xs:element name="a" type="xs:string" dfdl:inputValueCalc="a"/>"#))),
        ("17 outputValueCalc on an array", "dfdl:outputValueCalc cannot be defined on array elements",
            sequence("", r#"<xs:element name="a" type="xs:string" minOccurs="0" maxOccurs="2" dfdl:outputValueCalc="{ 'a' }"/>"#)),
        ("17 outputValueCalc on a complex element", "dfdl:outputValueCalc cannot be defined on complexType",
            sequence("", &format!(r#"<xs:element name="a" dfdl:outputValueCalc="{{ 'a' }}"><xs:complexType><xs:sequence>{A}</xs:sequence></xs:complexType></xs:element>"#))),
        ("17 outputValueCalc with a default", "An element with dfdl:outputValueCalc cannot have a",
            sequence("", r#"<xs:element name="a" type="xs:string" default="x" dfdl:outputValueCalc="{ 'a' }"/>"#)),
    ]
}

/// Every rule is an error in the strict profile. Other profiles report at least a warning.
#[test]
fn schema_definition_errors() {
    let mut failures = Vec::new();
    for (name, expected, body) in cases() {
        let file: String = name.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let strict = compile(&file, Profile::Strict, &body);
        if !strict.as_ref().is_err_and(|e| e.contains("Schema Definition Error: ") && e.contains(expected)) {
            failures.push(format!("{name}, strict: {strict:?}"));
        }
        let default = compile(&file, Profile::Default, &body);
        if default.as_ref().is_ok_and(String::is_empty) {
            failures.push(format!("{name}, default: {default:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn property_on_the_schema_element() {
    let result = |profile| compile_schema("schema", profile, r#"dfdl:encoding="UTF-8""#, &simple("string", ""));
    let m = "The property dfdl:encoding has no effect on xs:schema";
    assert!(result(Profile::Default).unwrap().contains(m));
    assert!(result(Profile::Strict).unwrap_err().contains(m));
}
