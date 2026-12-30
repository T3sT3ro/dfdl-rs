//! The byte order of numbers with binary representation (spec 13.7).

use dfdl::{Options, ParseOptions, Processor, UnparseOptions};

/// Reads the hexadecimal digits as `ty` with a length in bits, checks the value and writes it.
fn round_trip(name: &str, ty: &str, bits: u32, props: &str, hex: &str, value: &str) {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" representation="binary" lengthKind="explicit" lengthUnits="bits"
                 calendarPatternKind="explicit" calendarPattern="yyyyMMdd"/>
  </xs:appinfo></xs:annotation>
  <xs:element name="r" type="xs:{ty}" dfdl:length="{bits}" {props}/>
</xs:schema>"#
    );
    let path = std::env::temp_dir().join(format!("dfdl-byte-order-{name}-{}.dfdl.xsd", std::process::id()));
    std::fs::write(&path, schema).unwrap();
    let p = Processor::compile_file(&path, &Options::default());
    std::fs::remove_file(&path).unwrap();
    let p = p.unwrap();
    let data: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    let out = p.parse(&data, &ParseOptions::default());
    assert!(out.error.is_none(), "{name}: {:?}", out.error);
    let xml = dfdl::to_xml(&out.infoset);
    assert!(xml.contains(&format!(">{value}<")), "{name}: {xml}");
    let back = p.unparse(&dfdl::from_xml(&xml).unwrap(), &UnparseOptions::default());
    assert!(back.error.is_none(), "{name}: {:?}", back.error);
    assert_eq!(back.data, data, "{name}");
}

#[test]
fn packed_numbers_follow_the_byte_order() {
    let le = r#"dfdl:byteOrder="littleEndian""#;
    let bcd = r#"dfdl:binaryNumberRep="bcd""#;
    round_trip("bcd-be", "integer", 32, bcd, "12345678", "12345678");
    round_trip("bcd-le", "integer", 32, &format!("{bcd} {le}"), "78563412", "12345678");
    let packed = r#"dfdl:binaryNumberRep="packed" dfdl:binaryPackedSignCodes="C D F C""#;
    round_trip("packed-le", "integer", 32, &format!("{packed} {le}"), "7D563412", "-1234567");
    let ibm = r#"dfdl:binaryNumberRep="ibm4690Packed""#;
    round_trip("ibm-le", "integer", 32, &format!("{ibm} {le}"), "563412FD", "-123456");
    let date = r#"dfdl:binaryCalendarRep="bcd""#;
    round_trip("date-le", "date", 32, &format!("{date} {le}"), "30122620", "2026-12-30");
}

/// The bits that do not fill a byte are the most significant ones in little endian, and the
/// least significant ones in big endian (spec 13.7.1.4).
#[test]
fn long_integers_that_end_inside_a_byte() {
    let le = r#"dfdl:byteOrder="littleEndian""#;
    // 2^68 + 2 and 2^72 + 2
    round_trip("be-76", "nonNegativeInteger", 76, "", "01000000000000000020", "295147905179352825858");
    round_trip("le-76", "nonNegativeInteger", 76, le, "02000000000000000010", "4722366482869645213698");
}
