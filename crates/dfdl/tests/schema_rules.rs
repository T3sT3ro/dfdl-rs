//! Schema rules of the spec that the Daffodil tests do not cover, checked on small schemas.

use dfdl::{CompileOptions, FileResolver, ParseOptions, Processor, Profile, Rules};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A schema with a complete default format and the given global declarations.
fn schema(body: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format representation="text" encoding="UTF-8" lengthUnits="bytes" lengthKind="explicit"
      textNumberPattern="0" textNumberRep="standard" textNumberCheckPolicy="strict" textStandardBase="10"
      textNumberRounding="pattern" textStandardDecimalSeparator="." textStandardGroupingSeparator=","
      textStandardExponentRep="E" textStandardZeroRep="" textStandardInfinityRep="Inf" textStandardNaNRep="NaN"
      textNumberJustification="right" textPadKind="none" textTrimKind="none" leadingSkip="0" trailingSkip="0"
      alignment="1" alignmentUnits="bytes" initiator="" terminator="" ignoreCase="no" encodingErrorPolicy="replace"
      fillByte="%SP;" bitOrder="mostSignificantBitFirst" truncateSpecifiedLengthString="no" escapeSchemeRef=""
      textBidi="no" floating="no" outputNewLine="%LF;" textStringJustification="left"
      prefixIncludesPrefixLength="no" occursCountKind="implicit" sequenceKind="ordered" separator=""
      initiatedContent="no" nilValueDelimiterPolicy="none" emptyValueDelimiterPolicy="none"
      textOutputMinLength="0" choiceLengthKind="implicit"/>
  </xs:appinfo></xs:annotation>
{body}
</xs:schema>"#
    )
}

fn compile(body: &str) -> Result<Processor, String> {
    compile_with(body, Profile::Default)
}

fn compile_with(body: &str, profile: Profile) -> Result<Processor, String> {
    let doc = dfdl_xml::read_document(&schema(body), "test.dfdl.xsd")?;
    let opts = CompileOptions { rules: Rules::profile(profile), ..Default::default() };
    Processor::compile(&FileResolver::new(vec![]), Arc::new(doc), opts).map_err(|d| d.to_string())
}

/// The error of the strict profile, which rejects every schema that the spec calls wrong.
fn compile_error(body: &str) -> String {
    match compile_with(body, Profile::Strict) {
        Ok(_) => panic!("the schema compiled"),
        Err(m) => m,
    }
}

fn parse(body: &str, data: &str) -> String {
    let p = compile(body).unwrap();
    let out = p.parse(data.as_bytes(), &ParseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    dfdl_xml::infoset_to_xml(&out.infoset, &BTreeMap::new())
}

/// The unparser needs dfdl:fillByte only for the first of these elements.
#[test]
fn fill_byte_that_the_encoding_does_not_have() {
    let element = |length: u32| {
        format!(
            r#"<xs:element name="r" type="xs:string" dfdl:encoding="X-DFDL-BITS-MSBF" dfdl:fillByte="%NUL;"
                 dfdl:lengthUnits="bits" dfdl:length="{length}" dfdl:alignmentUnits="bits"/>"#
        )
    };
    let unparse = |length| {
        let input = dfdl::from_xml("<r>101</r>").unwrap();
        compile(&element(length)).unwrap().unparse(&input, &dfdl::UnparseOptions::default()).error
    };
    assert!(unparse(4).unwrap().to_string().contains("fillByte"));
    assert_eq!(unparse(3), None);
}

/// The branches of two occurrences of a choice can differ.
#[test]
fn path_to_another_occurrence_of_a_choice() {
    let chunks = |path: &str| {
        format!(
            r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
                 <xs:element name="chunk" maxOccurs="2" dfdl:lengthKind="implicit"><xs:complexType>
                   <xs:choice dfdl:initiatedContent="yes">
                     <xs:element name="head" type="xs:int" dfdl:initiator="H" dfdl:emptyValueDelimiterPolicy="both" dfdl:length="1"/>
                     <xs:element name="body" type="xs:string" dfdl:initiator="B" dfdl:emptyValueDelimiterPolicy="both" dfdl:length="{{ {path} }}"/>
                   </xs:choice></xs:complexType></xs:element>
               </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    for path in ["../../chunk[1]/head", "/r/chunk[1]/head"] {
        assert!(parse(&chunks(path), "H2Bxy").contains("<body>xy</body>"), "{path}");
    }
    let e = compile_error(&chunks("../head"));
    assert!(e.contains("another branch of the same choice"), "{e}");
}

#[test]
fn path_to_another_branch_of_a_choice() {
    let e = compile_error(
        r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:choice>
             <xs:element name="a" type="xs:int" dfdl:length="1"/>
             <xs:sequence>
               <xs:element name="b" type="xs:int" dfdl:length="1"/>
               <xs:element name="c" type="xs:int" dfdl:inputValueCalc="{ ../a }"/>
             </xs:sequence>
           </xs:choice></xs:complexType></xs:element>"#,
    );
    assert!(e.contains("another branch of the same choice"), "{e}");
}

#[test]
fn branches_of_a_choice_start_with_different_elements() {
    let e = compile_error(
        r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:choice>
             <xs:sequence><xs:element name="a" type="xs:int" dfdl:length="1"/></xs:sequence>
             <xs:sequence>
               <xs:element name="x" type="xs:int" dfdl:length="1" minOccurs="0"/>
               <xs:element name="a" type="xs:int" dfdl:length="2"/>
             </xs:sequence>
           </xs:choice></xs:complexType></xs:element>"#,
    );
    assert!(e.contains("Unique Particle Attribution"), "{e}");
}

#[test]
fn length_prefixes_nest_one_level() {
    let types = r#"
        <xs:simpleType name="p2" dfdl:length="1"><xs:restriction base="xs:integer"/></xs:simpleType>
        <xs:simpleType name="p1" dfdl:lengthKind="prefixed" dfdl:prefixLengthType="p2">
          <xs:restriction base="xs:integer"/></xs:simpleType>
        <xs:simpleType name="p0" dfdl:lengthKind="prefixed" dfdl:prefixLengthType="p1">
          <xs:restriction base="xs:integer"/></xs:simpleType>"#;
    let one = format!(
        r#"{types}<xs:element name="s" type="xs:string" dfdl:lengthKind="prefixed" dfdl:prefixLengthType="p1"/>"#
    );
    assert!(parse(&one, "13abc").contains(">abc<"));
    let two = format!(
        r#"{types}<xs:element name="s" type="xs:string" dfdl:lengthKind="prefixed" dfdl:prefixLengthType="p0"/>"#
    );
    let e = compile_error(&two);
    assert!(e.contains("nested only one level deep"), "{e}");
}

#[test]
fn zero_rep_with_whitespace_classes() {
    let body = r#"<xs:element name="n" type="xs:int" dfdl:lengthKind="delimited"
                     dfdl:textStandardZeroRep="zero Z%WSP*;Z"/>"#;
    assert!(parse(body, "Z  Z").contains(">0<"));
    assert!(parse(body, "ZZ").contains(">0<"));
}

/// An unordered sequence is a repeating choice of its members (spec 14.3.2).
#[test]
fn path_to_another_member_of_an_unordered_sequence() {
    let e = compile_error(
        r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType>
             <xs:sequence dfdl:sequenceKind="unordered">
               <xs:element name="a" type="xs:int" dfdl:length="1" dfdl:initiator="a"/>
               <xs:element name="b" type="xs:string" dfdl:length="{ ../a }" dfdl:initiator="b"/>
             </xs:sequence>
           </xs:complexType></xs:element>"#,
    );
    assert!(e.contains("another member of the same sequence"), "{e}");
}

/// Spec 12.1.2.
#[test]
fn text_with_an_alignment_of_one_bit() {
    let element = |encoding: &str| {
        format!(r#"<xs:element name="r" type="xs:string" dfdl:length="1" dfdl:alignmentUnits="bits" {encoding}/>"#)
    };
    let e = compile_error(&element(""));
    assert!(e.contains("must be a multiple of the alignment that encoding UTF-8 requires"), "{e}");
    compile(&element(
        r#"dfdl:encoding="X-DFDL-US-ASCII-7-BIT-PACKED" dfdl:lengthUnits="characters" dfdl:fillByte="%#r20;""#,
    ))
    .unwrap();
}

/// The spec has no default values for properties (spec 10).
#[test]
fn properties_that_parsing_needs_are_required() {
    let compile_without = |property: &str, body: &str| {
        let text = schema(body);
        let start = text.find(&format!(" {property}=\"")).expect("the default format has the property");
        let end = start + text[start..].match_indices('"').nth(1).unwrap().0 + 1;
        let doc = dfdl_xml::read_document(&format!("{}{}", &text[..start], &text[end..]), "test.dfdl.xsd").unwrap();
        Processor::compile(&FileResolver::new(vec![]), Arc::new(doc), CompileOptions::default())
            .map(drop)
            .map_err(|d| d.to_string())
    };
    let int = r#"<xs:element name="r" type="xs:int" dfdl:length="1"/>"#;
    for p in ["alignment", "alignmentUnits", "leadingSkip", "trailingSkip", "textTrimKind", "textNumberCheckPolicy"] {
        let e = compile_without(p, int).unwrap_err();
        assert!(e.contains(&format!("Property {p} is not defined")), "{e}");
    }
    // Only unparsing uses these, or nothing in this schema does.
    for p in ["textPadKind", "textNumberRounding", "choiceLengthKind", "emptyValueDelimiterPolicy"] {
        compile_without(p, int).unwrap();
    }
}

#[test]
fn pattern_with_a_long_match() {
    let r = |pattern: &str| {
        format!(r#"<xs:element name="r" type="xs:string" dfdl:lengthKind="pattern" dfdl:lengthPattern="{pattern}"/>"#)
    };
    let data = "a".repeat(200_000);
    for pattern in ["a*?(?=;)", "a+"] {
        assert!(parse(&r(pattern), &format!("{data};")).contains(&format!("<r>{data}</r>")), "{pattern}");
    }
    // Shorter text also matches these patterns, with another result.
    let all_but_two = "a".repeat(200_000 - 2);
    for (pattern, value) in [(r"a*(?=a{2}\z)", all_but_two.as_str()), ("(?:a*;|a)", &format!("{data};"))] {
        let input = if value.ends_with(';') { value } else { &data };
        assert!(parse(&r(pattern), input).contains(&format!("<r>{value}</r>")), "{pattern}");
    }
}

#[test]
fn variable_default_that_needs_a_later_length() {
    let body = r#"<xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
          <dfdl:defineVariable xmlns:dfdlx="http://www.ogf.org/dfdl/dfdl-1.0/extensions" name="len" type="xs:int"
            dfdlx:direction="unparseOnly"/>
        </xs:appinfo></xs:annotation>
        <xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
          <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
            <dfdl:newVariableInstance ref="len" defaultValue="{ dfdl:valueLength(./text, 'bytes') }"/>
          </xs:appinfo></xs:annotation>
          <xs:element name="n" type="xs:int" dfdl:length="1" dfdl:outputValueCalc="{ $len }"/>
          <xs:element name="text" type="xs:string" dfdl:length="{ ../n }"/>
        </xs:sequence></xs:complexType></xs:element>"#;
    let input = dfdl::from_xml("<r><text>abc</text></r>").unwrap();
    let out = compile(body).unwrap().unparse(&input, &dfdl::UnparseOptions::default());
    assert_eq!((out.error, out.data.as_slice()), (None, b"3abc".as_slice()));
}

/// The default of `copy` reads `base` before the data is processed (spec 7.7.1).
#[test]
fn variable_default_that_reads_another_variable() {
    let body = |statement: &str| {
        format!(
            r#"<xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
                 <dfdl:defineVariable name="base" type="xs:int" defaultValue="{{ 5 }}"/>
                 <dfdl:defineVariable name="copy" type="xs:int" defaultValue="{{ $base }}"/>
               </xs:appinfo></xs:annotation>
               <xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
                 <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
                   {statement}
                 </xs:appinfo></xs:annotation>
                 <xs:element name="a" type="xs:int" dfdl:inputValueCalc="{{ $base }}"/>
                 <xs:element name="b" type="xs:int" dfdl:inputValueCalc="{{ $copy }}"/>
               </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    let set = body(r#"<dfdl:setVariable ref="base">1</dfdl:setVariable>"#);
    let error = compile(&set).unwrap().parse(b"", &ParseOptions::default()).error.unwrap().to_string();
    assert!(error.contains("Cannot set variable base after reading the default value"), "{error}");

    let daffodil = compile_with(&set, Profile::Daffodil).unwrap().parse(b"", &ParseOptions::default());
    let xml = dfdl_xml::infoset_to_xml(&daffodil.infoset, &BTreeMap::new());
    assert!(xml.contains("<a>1</a>") && xml.contains("<b>5</b>"), "{xml}");

    // A new instance without a default inherits the default that was calculated at the start.
    let new = r#"<dfdl:newVariableInstance ref="base" defaultValue="{ 7 }"/><dfdl:newVariableInstance ref="copy"/>"#;
    let xml = parse(&body(new), "");
    assert!(xml.contains("<a>7</a>") && xml.contains("<b>5</b>"), "{xml}");
}

#[test]
fn properties_without_an_element_form() {
    for name in ["ref", "escapeSchemeRef"] {
        let error = compile_error(&format!(
            r#"<xs:element name="r" type="xs:string" dfdl:length="1">
                 <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
                   <dfdl:element><dfdl:property name="{name}"></dfdl:property></dfdl:element>
                 </xs:appinfo></xs:annotation>
               </xs:element>"#
        ));
        assert!(
            error.contains(&format!("dfdl:{name} can only be specified in attribute form or short form")),
            "{error}"
        );
    }
}

/// The compiler reports the errors of all elements, in the order of the schema.
#[test]
fn several_errors_in_the_elements() {
    let error = compile_with(
        r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
             <xs:element name="a" type="xs:sting"/>
             <xs:sequence>
               <xs:element name="b" type="xs:string" dfdl:lenght="3"/>
               <xs:element name="c" type="xs:nope"/>
             </xs:sequence>
             <xs:element ref="d"/>
           </xs:sequence></xs:complexType></xs:element>"#,
        Profile::Default,
    )
    .unwrap_err();
    let lines = [
        "Schema Definition Error: No type definition was found for 'xs:sting'",
        "Schema Definition Error: Property length is not defined",
        "Schema Definition Error: No type definition was found for 'xs:nope'",
        "Schema Definition Error: Referenced element d was not found",
        "Schema Definition Warning: The property dfdl:lenght is not recognized",
    ];
    let places: Vec<Option<usize>> = lines.iter().map(|l| error.find(l)).collect();
    assert!(places.iter().all(|p| p.is_some()) && places.is_sorted(), "{error}");
    assert_eq!(error.matches("Schema Definition").count(), lines.len(), "{error}");
}

/// The rules of XML Schema apply to all components, also to those that are not used.
#[test]
fn several_errors_in_the_schema_document() {
    let error = compile_error(
        r#"<xs:element name="r" type="xs:string" size="3"/>
           <xs:element name="x:unused" type="xs:string"/>
           <xs:complexType name="t"><xs:sequenze/></xs:complexType>"#,
    );
    for m in [
        "The attribute 'size' is not allowed on xs:element",
        "The name 'x:unused' of xs:element is not an NCName",
        "There is no element xs:sequenze in XML Schema",
    ] {
        assert!(error.contains(m), "{error}");
    }
}

#[test]
fn number_of_errors_is_limited() {
    let elements: String = (0..50).map(|i| format!(r#"<xs:element name="e{i}" type="xs:nope"/>"#)).collect();
    let error = compile_error(&format!(
        r#"<xs:element name="r"><xs:complexType><xs:sequence>{elements}</xs:sequence></xs:complexType></xs:element>"#
    ));
    assert_eq!(error.matches("Schema Definition Error").count(), 20, "{error}");
}

/// A path to several elements is a mistake in the schema, not a sign that a branch of a choice
/// is wrong (spec appendix B).
#[test]
fn discriminator_with_a_path_to_several_elements() {
    let body = r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:choice>
          <xs:sequence>
            <xs:element name="a" type="xs:string" dfdl:length="1"/>
            <xs:element name="b" type="xs:string" dfdl:length="1"/>
            <xs:element name="a" type="xs:string" dfdl:length="1" minOccurs="0"/>
            <xs:sequence><xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
              <dfdl:discriminator>{ ./a eq '1' }</dfdl:discriminator>
            </xs:appinfo></xs:annotation></xs:sequence>
          </xs:sequence>
          <xs:element name="other" type="xs:string" dfdl:length="3"/>
        </xs:choice></xs:complexType></xs:element>"#;
    let error = compile(body).unwrap().parse(b"123", &ParseOptions::default()).error.unwrap().to_string();
    assert!(error.contains("Schema Definition Error: './a' returned 2 values"), "{error}");
    assert!(parse(body, "12").contains("<a>1</a>"));
}

/// A length that is out of range is a mistake in the schema if it is constant, and in the data
/// if it is not (spec 12.3.7.2).
#[test]
fn length_of_a_binary_number_out_of_range() {
    let body = |ty: &str, length: &str| {
        format!(
            r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
                 <xs:element name="n" type="xs:int" dfdl:length="2"/>
                 <xs:element name="v" type="xs:{ty}" dfdl:length="{length}" dfdl:lengthUnits="bits"
                   dfdl:representation="binary" dfdl:binaryNumberRep="binary" dfdl:byteOrder="bigEndian"/>
               </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    for (ty, length) in [("unsignedByte", "09"), ("unsignedByte", "00"), ("int", "40")] {
        let error = compile(&body(ty, length)).err().unwrap_or_else(|| panic!("xs:{ty} with {length} bits compiled"));
        assert!(error.contains("Schema Definition Error") && error.contains("out of range"), "{error}");
        let p = compile(&body(ty, "{ ../n }")).unwrap();
        let error = p.parse(format!("{length}abcdef").as_bytes(), &ParseOptions::default()).error.unwrap().to_string();
        assert!(error.contains("Parse Error") && error.contains("out of range"), "{error}");
    }
    assert!(parse(&body("unsignedByte", "{ ../n }"), "08a").contains("<v>97</v>"));
}

/// With dfdlx:alignmentKind 'manual', a Daffodil extension, nothing is aligned. Text that
/// starts inside a byte is an error.
#[test]
fn manual_alignment() {
    let element = |kind: &str, rep: &str| {
        format!(
            r#"<xs:element name="r" xmlns:dfdlx="http://www.ogf.org/dfdl/dfdl-1.0/extensions"
                 dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
                 <xs:element name="a" type="xs:string" dfdl:encoding="X-DFDL-HEX-MSBF" dfdl:length="1"
                   dfdl:lengthUnits="characters"/>
                 <xs:element name="b" type="xs:string" dfdl:length="1" dfdl:lengthUnits="characters"
                   dfdl:alignment="8" dfdl:alignmentUnits="bits" dfdl:fillByte="%#r00;" {rep}
                   dfdlx:alignmentKind="{kind}"/>
               </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    let hex = r#"dfdl:encoding="X-DFDL-HEX-MSBF""#;
    assert!(parse(&element("manual", hex), "A").contains("<b>1</b>"));
    assert!(parse(&element("automatic", ""), "AB").contains("<b>B</b>"));
    let p = compile(&element("manual", "")).unwrap();
    let error = p.parse(b"AB", &ParseOptions::default()).error.unwrap().to_string();
    assert!(error.contains("must be aligned to 8 bits, but it starts at bit 4"), "{error}");
    let input = dfdl::from_xml("<r><a>4</a><b>B</b></r>").unwrap();
    let error = p.unparse(&input, &dfdl::UnparseOptions::default()).error.unwrap().to_string();
    assert!(error.starts_with("Unparse Error") && error.contains("must be aligned to 8 bits"), "{error}");
}
