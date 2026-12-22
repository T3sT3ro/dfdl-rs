//! Strings that XML infosets hold as XML: Daffodil's dfdlx:runtimeProperties="stringAsXml=true".

use dfdl::{CompileOptions, ParseOptions, Processor, UnparseOptions};
use std::sync::Arc;

fn compile(doc_element: &str) -> Result<Processor, String> {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/"
  xmlns:dfdlx="http://www.ogf.org/dfdl/dfdl-1.0/extensions">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" lengthKind="delimited"/>
  </xs:appinfo></xs:annotation>
  <xs:element name="r">
    <xs:complexType><xs:sequence dfdl:separator="|">
      <xs:element name="id" type="xs:int"/>
      {doc_element}
    </xs:sequence></xs:complexType>
  </xs:element>
</xs:schema>"#
    );
    let doc = dfdl_xml::read_document(&schema, "test.dfdl.xsd")?;
    Processor::compile(&dfdl::extension_schemas(), Arc::new(doc), CompileOptions::default()).map_err(|d| d.to_string())
}

const DOC: &str = r#"<xs:element name="doc" type="xs:string" dfdlx:runtimeProperties="stringAsXml=true"/>"#;

fn to_xml(p: &Processor, data: &str) -> Result<String, String> {
    let out = p.parse(data.as_bytes(), &ParseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    p.to_xml(&out.infoset)
}

#[test]
fn written_as_xml_and_read_back() {
    let p = compile(DOC).unwrap();
    let data = "1|<?xml version='1.0' encoding='UTF-8'?>\n<a x=\"1\"><!-- c --><b><![CDATA[<t>]]></b></a>";
    let xml = to_xml(&p, data).unwrap();
    let expected = r#"<r>
  <id>1</id>
  <doc>
    <stringAsXml xmlns="">
<a x="1"><!-- c --><b><![CDATA[<t>]]></b></a>
    </stringAsXml>
  </doc>
</r>"#;
    assert_eq!(xml, expected);
    let input = dfdl::from_xml(&xml).unwrap();
    let out = p.unparse(&input, &UnparseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    assert_eq!(String::from_utf8(out.data).unwrap(), data);
}

#[test]
fn json_and_plain_text_hold_the_string() {
    let p = compile(DOC).unwrap();
    let out = p.parse(b"1|<a/>", &ParseOptions::default());
    assert!(p.to_json(&out.infoset).contains(r#""doc": "<a/>""#));
    let input = dfdl::from_xml("<r><id>1</id><doc>&lt;a/></doc></r>").unwrap();
    let out = p.unparse(&input, &UnparseOptions::default());
    assert_eq!(out.data, b"1|<a/>");
}

#[test]
fn values_that_are_not_xml() {
    let p = compile(DOC).unwrap();
    let e = to_xml(&p, "1|<a><b></a>").unwrap_err();
    assert!(e.starts_with("Element doc has stringAsXml=true, but the value is not well-formed XML"), "{e}");
    let e = to_xml(&p, "1|<!DOCTYPE a [<!ENTITY e 'x'>]><a>&e;</a>").unwrap_err();
    assert!(e.ends_with("the value has a DTD, which an XML infoset cannot hold"), "{e}");
}

#[test]
fn runtime_properties_rules() {
    let e = compile(r#"<xs:element name="doc" type="xs:string" dfdlx:runtimeProperties="stringAsXml"/>"#).unwrap_err();
    assert!(e.contains("\"stringAsXml\" is invalid"), "{e}");
    let complex = r#"<xs:element name="doc" dfdlx:runtimeProperties="stringAsXml=true">
        <xs:complexType><xs:sequence><xs:element name="x" type="xs:string"/></xs:sequence></xs:complexType>
      </xs:element>"#;
    let e = compile(complex).unwrap_err();
    assert!(e.contains("dfdlx:runtimeProperties is only valid on simple types"), "{e}");
}
