//! Lengths and values that the unparser calculates from data that comes later.

use dfdl::{Options, ParseOptions, Processor, UnparseOptions};

/// Reads the data with the element `r`, writes it again and compares.
fn round_trip(name: &str, body: &str, data: &[u8]) {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" representation="binary" lengthKind="implicit" occursCountKind="implicit"/>
    <dfdl:defineVariable name="n" type="xs:unsignedByte"/>
  </xs:appinfo></xs:annotation>
{body}
</xs:schema>"#
    );
    let path = std::env::temp_dir().join(format!("dfdl-passes-{name}-{}.dfdl.xsd", std::process::id()));
    std::fs::write(&path, schema).unwrap();
    let p = Processor::compile_file(&path, &Options::default());
    std::fs::remove_file(&path).unwrap();
    let p = p.unwrap();
    let out = p.parse(data, &ParseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    let back = p.unparse(&dfdl::from_xml(&dfdl::to_xml(&out.infoset)).unwrap(), &UnparseOptions::default());
    assert!(back.error.is_none(), "{:?}", back.error);
    assert_eq!(back.data, data);
}

/// Each variable gets a length that is not known in the first pass. The number of elements is
/// larger than the number of passes.
#[test]
fn set_variable_to_a_later_length() {
    let body = r#"  <xs:element name="r"><xs:complexType><xs:sequence>
    <xs:element name="field" maxOccurs="unbounded"><xs:complexType><xs:sequence>
      <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
        <dfdl:newVariableInstance ref="n"/>
      </xs:appinfo></xs:annotation>
      <xs:sequence dfdl:hiddenGroupRef="len"/>
      <xs:element name="data" type="xs:hexBinary" dfdl:lengthKind="explicit" dfdl:length="{ $n }"/>
    </xs:sequence></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
  <xs:group name="len"><xs:sequence>
    <xs:element name="len" type="xs:unsignedByte" dfdl:outputValueCalc="{ dfdl:valueLength(../data, 'bytes') }">
      <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
        <dfdl:setVariable ref="n" value="{ . }"/>
      </xs:appinfo></xs:annotation>
    </xs:element>
  </xs:sequence></xs:group>"#;
    round_trip("variable", body, &[2, 7, 8].repeat(40));
}

/// The outer length includes a pad byte that is there only if the inner length is odd, so the
/// first value of the outer length is too small.
#[test]
fn length_of_content_with_calculated_lengths() {
    let body = r#"  <xs:element name="r"><xs:complexType><xs:sequence>
    <xs:sequence dfdl:hiddenGroupRef="len"/>
    <xs:element name="data" dfdl:lengthKind="explicit" dfdl:length="{ ../len }"><xs:complexType><xs:sequence>
      <xs:element name="chunk" maxOccurs="unbounded"><xs:complexType><xs:sequence>
        <xs:sequence dfdl:hiddenGroupRef="len"/>
        <xs:element name="data" type="xs:hexBinary" dfdl:lengthKind="explicit" dfdl:length="{ ../len }"/>
        <xs:sequence dfdl:hiddenGroupRef="pad"/>
      </xs:sequence></xs:complexType></xs:element>
    </xs:sequence></xs:complexType></xs:element>
  </xs:sequence></xs:complexType></xs:element>
  <xs:group name="len"><xs:sequence>
    <xs:element name="len" type="xs:unsignedByte" dfdl:outputValueCalc="{ dfdl:valueLength(../data, 'bytes') }"/>
  </xs:sequence></xs:group>
  <xs:group name="pad"><xs:sequence>
    <xs:element name="pad" type="xs:hexBinary" dfdl:lengthKind="explicit" dfdl:length="{ ../len mod 2 }"
                dfdl:outputValueCalc="{ if (../len mod 2 eq 1) then xs:hexBinary('00') else xs:hexBinary('') }"/>
  </xs:sequence></xs:group>"#;
    round_trip("nested", body, &[9, 3, 1, 2, 3, 0, 1, 5, 0, 0]);
}
