//! The bit order of a term after the parser goes back (spec 9.3.3, 11.2).

use dfdl::{Options, ParseOptions, Processor};

/// The first branch of the choice changes the bit order and fails. The second branch starts
/// inside a byte, where the bit order cannot change.
#[test]
fn a_failed_branch_does_not_change_the_bit_order() {
    let lsbf = r#"dfdl:bitOrder="leastSignificantBitFirst" dfdl:byteOrder="littleEndian""#;
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" representation="binary" lengthKind="explicit" lengthUnits="bits"
                 alignmentUnits="bits"/>
  </xs:appinfo></xs:annotation>
  <xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
    <xs:element name="a" type="xs:unsignedByte" dfdl:length="4"/>
    <xs:choice>
      <xs:sequence>
        <xs:element name="b" type="xs:unsignedByte" dfdl:length="4"/>
        <xs:element name="c" type="xs:unsignedByte" dfdl:length="8" {lsbf}>
          <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
            <dfdl:assert test="{{ . eq 0 }}"/>
          </xs:appinfo></xs:annotation>
        </xs:element>
      </xs:sequence>
      <xs:element name="d" type="xs:unsignedShort" dfdl:length="12"/>
    </xs:choice>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#
    );
    let path = std::env::temp_dir().join(format!("dfdl-bit-order-{}.dfdl.xsd", std::process::id()));
    std::fs::write(&path, schema).unwrap();
    let p = Processor::compile_file(&path, &Options::default());
    std::fs::remove_file(&path).unwrap();
    let out = p.unwrap().parse(&[0x12, 0x34], &ParseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    let xml = dfdl::to_xml(&out.infoset);
    assert!(xml.contains("<a>1</a>") && xml.contains("<d>564</d>"), "{xml}");
}
