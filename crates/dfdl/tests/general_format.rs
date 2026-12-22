//! Schemas that include Daffodil's DFDLGeneralFormat compile without resource directories.

use dfdl::{Options, ParseOptions, Processor};

const SCHEMA: &str = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" lengthKind="delimited"/>
  </xs:appinfo></xs:annotation>
  <xs:element name="r">
    <xs:complexType><xs:sequence dfdl:separator=",">
      <xs:element name="a" type="xs:int"/>
      <xs:element name="b" type="xs:string"/>
    </xs:sequence></xs:complexType>
  </xs:element>
</xs:schema>"#;

#[test]
fn general_format_is_built_in() {
    let dir = std::env::temp_dir().join(format!("dfdl-general-format-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("r.dfdl.xsd");
    std::fs::write(&path, SCHEMA).unwrap();
    let p = Processor::compile_file(&path, &Options::default());
    std::fs::remove_dir_all(&dir).unwrap();
    let out = p.unwrap().parse(b"1,abc", &ParseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    assert_eq!(out.bits_consumed, 40);
}
