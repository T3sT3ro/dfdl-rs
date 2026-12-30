//! dfdl:fillByte, which fills unused space when unparsing.

use dfdl::{Options, Processor, Profile, Rules, UnparseOptions};

/// Unparses the infoset with a schema whose root is the element `r`.
fn unparse(name: &str, profile: Profile, format: &str, root: &str, xml: &str) -> Result<Vec<u8>, String> {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" representation="binary" alignmentUnits="bits" occursCountKind="implicit" {format}/>
  </xs:appinfo></xs:annotation>
  {root}
</xs:schema>"#
    );
    let path = std::env::temp_dir().join(format!("dfdl-fill-{name}-{}.dfdl.xsd", std::process::id()));
    std::fs::write(&path, schema).unwrap();
    let mut options = Options::default();
    options.compile.rules = Rules::profile(profile);
    let p = Processor::compile_file(&path, &options);
    std::fs::remove_file(&path).unwrap();
    let out = p.unwrap().unparse(&dfdl::from_xml(xml).unwrap(), &UnparseOptions::default());
    out.error.map_or(Ok(out.data), |e| Err(e.to_string()))
}

/// Spec 13.7.1.2: bit K of a byte comes from bit K of the fill byte. Daffodil takes the low bits.
#[test]
fn fill_inside_a_byte() {
    let root = r#"<xs:element name="r" type="xs:unsignedInt" dfdl:lengthKind="explicit" dfdl:lengthUnits="bits"
        dfdl:length="4" dfdl:leadingSkip="4"/>"#;
    for (order, spec, daffodil) in [("mostSignificantBitFirst", 0xA1, 0xB1), ("leastSignificantBitFirst", 0x1B, 0x1B)] {
        let format = format!(r#"fillByte="%#rAB;" bitOrder="{order}" byteOrder="littleEndian""#);
        let run = |profile| unparse(order, profile, &format, root, "<r>1</r>").unwrap();
        assert_eq!(run(Profile::Default), [spec], "{order}");
        assert_eq!(run(Profile::Strict), [spec], "{order}");
        assert_eq!(run(Profile::Daffodil), [daffodil], "{order}");
    }
}

/// Fill that starts and ends inside a byte takes the bits between them.
#[test]
fn fill_between_two_fields_of_a_byte() {
    let field = |name: &str, skip: u32| {
        format!(
            r#"<xs:element name="{name}" type="xs:unsignedInt" dfdl:lengthKind="explicit" dfdl:lengthUnits="bits"
                 dfdl:length="2" dfdl:leadingSkip="{skip}"/>"#
        )
    };
    let root = format!(
        r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>{}{}</xs:sequence></xs:complexType></xs:element>"#,
        field("a", 0),
        field("b", 4)
    );
    let run =
        |name: &str, format: &str| unparse(name, Profile::Default, format, &root, "<r><a>0</a><b>0</b></r>").unwrap();
    assert_eq!(run("between-msbf", r#"fillByte="%#rFC;""#), [0x3C]);
    let lsbf = r#"fillByte="%#r3F;" bitOrder="leastSignificantBitFirst" byteOrder="littleEndian""#;
    assert_eq!(run("between-lsbf", lsbf), [0x3C]);
}

/// Text in 7-bit characters is filled with characters, so that it can be decoded again.
#[test]
fn fill_of_characters_that_are_narrower_than_a_byte() {
    let format = r#"fillByte="%#r2A;" bitOrder="leastSignificantBitFirst" byteOrder="littleEndian"
        encoding="X-DFDL-US-ASCII-7-BIT-PACKED" lengthUnits="characters" textPadKind="none""#;
    let root = r#"<xs:element name="r" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="8"/>"#;
    // "A*******" with 7 bits for each character
    let stars = (1..8).fold(0x41u64, |bits, i| bits | 0x2A << (7 * i));
    let data = unparse("narrow", Profile::Default, format, root, "<r>A</r>").unwrap();
    assert_eq!(data, stars.to_le_bytes()[..7]);
}

/// A character as dfdl:fillByte must be one byte in the encoding, which can be an expression.
#[test]
fn fill_character_in_a_calculated_encoding() {
    let format = r#"fillByte="é" lengthUnits="bytes" alignment="8""#;
    let root = r#"<xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
        <xs:element name="encoding" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="6"
          dfdl:encoding="US-ASCII" dfdl:fillByte="%SP;"/>
        <xs:element name="data" type="xs:hexBinary" dfdl:lengthKind="explicit" dfdl:length="2"
          dfdl:encoding="{ ../encoding }"/>
      </xs:sequence></xs:complexType></xs:element>"#;
    let run = |name: &str, encoding: &str| {
        let xml = format!("<r><encoding>{encoding}</encoding><data>01</data></r>");
        unparse(name, Profile::Default, format, root, &xml)
    };
    assert_eq!(run("ibm037", "IBM037"), Ok(b"IBM037\x01\x51".to_vec()));
    let error = run("utf8", "UTF-8").unwrap_err();
    assert!(error.contains("fillByte") && error.contains("UTF-8"), "{error}");
}
