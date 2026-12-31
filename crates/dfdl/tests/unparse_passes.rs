//! Lengths and values that the unparser calculates from data that comes later.

use dfdl::{DiagKind, Options, ParseOptions, Processor, UnparseOptions, ValidationMode};

fn compile(name: &str, body: &str) -> Processor {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/"
    xmlns:fn="http://www.w3.org/2005/xpath-functions">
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
    p.unwrap()
}

/// Reads the data with the element `r`, writes it again and compares.
fn round_trip(name: &str, body: &str, data: &[u8]) {
    let p = compile(name, body);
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

/// The unparser validates the infoset with the calculated and the default values (spec 9.6).
/// The errors do not change the data.
#[test]
fn validation() {
    let body = r#"  <xs:element name="r"><xs:complexType><xs:sequence>
    <xs:element name="n" dfdl:outputValueCalc="{ fn:count(../a) }"><xs:simpleType>
      <xs:restriction base="xs:unsignedByte"><xs:maxInclusive value="2"/></xs:restriction>
    </xs:simpleType></xs:element>
    <xs:element name="a" type="xs:unsignedByte" minOccurs="0" maxOccurs="4"/>
  </xs:sequence></xs:complexType></xs:element>"#;
    let p = compile("validation", body);
    let errors = |xml: &str, validation| {
        let out = p.unparse(&dfdl::from_xml(xml).unwrap(), &UnparseOptions { validation, ..Default::default() });
        assert!(out.error.is_none(), "{:?}", out.error);
        assert_eq!(out.data[0] as usize, out.data.len() - 1);
        let of_kind = |k| out.diagnostics.iter().filter(|d| d.kind == k).map(|d| d.to_string()).collect::<Vec<_>>();
        of_kind(DiagKind::ValidationError)
    };
    assert!(errors("<r><a>7</a><a>8</a></r>", ValidationMode::Limited).is_empty());
    let three = "<r><a>7</a><a>8</a><a>9</a></r>";
    assert!(errors(three, ValidationMode::Off).is_empty());
    let found = errors(three, ValidationMode::Limited);
    assert!(found.len() == 1 && found[0].contains("maxInclusive (2)"), "{found:?}");
}
