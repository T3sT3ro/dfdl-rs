//! Layers (dfdlx:layer) through the layer port, with a small layer of the test.

use dfdl::{CompileOptions, Layers, MemoryResolver, ParseOptions, Processor, UnparseOptions};
use dfdl_core::ports::{Decoded, Encoded, Layer, LayerError};
use dfdl_core::{PrimType, QName, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

const NS: &str = "urn:test:xor";

/// XORs each byte with the parameter `key`, and returns the number of bytes as `count`.
struct Xor;

impl Xor {
    fn apply(params: &[Value], data: &[u8]) -> Result<(Vec<u8>, Vec<Value>), LayerError> {
        let key = params[0].as_i64().unwrap() as u8;
        if key == 0 {
            return Err(LayerError::Processing("The key is 0".into()));
        }
        Ok((data.iter().map(|b| b ^ key).collect(), vec![Value::int(data.len() as u64)]))
    }
}

impl Layer for Xor {
    fn name(&self) -> QName {
        QName::new(NS, "xor")
    }

    fn parameters(&self) -> &[(&str, PrimType)] {
        &[("key", PrimType::UnsignedByte)]
    }

    fn results(&self) -> &[(&str, PrimType)] {
        &[("count", PrimType::UnsignedInt)]
    }

    fn decode(&self, params: &[Value], data: &[u8]) -> Result<Decoded, LayerError> {
        let (data, results) = Self::apply(params, data)?;
        Ok(Decoded { consumed: data.len(), data, results })
    }

    fn encode(&self, params: &[Value], data: &[u8]) -> Result<Encoded, LayerError> {
        let (data, results) = Self::apply(params, data)?;
        Ok(Encoded { data, results })
    }
}

/// The schema that defines the variables of the layer.
fn layer_schema(variables: &str) -> String {
    format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/"
             targetNamespace="{NS}">
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">{variables}</xs:appinfo></xs:annotation>
</xs:schema>"#
    )
}

const VARIABLES: &str = r#"<dfdl:defineVariable name="key" type="xs:unsignedByte"/>
  <dfdl:defineVariable name="count" type="xs:unsignedInt"/>"#;

/// A text schema whose root `r` holds `layered`, a sequence with a layer, and then the
/// element `n` with the result of the layer.
fn schema(layered: &str) -> String {
    format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/"
             xmlns:dfdlx="http://www.ogf.org/dfdl/dfdl-1.0/extensions" xmlns:x="{NS}">
  <xs:import namespace="{NS}" schemaLocation="xor.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format representation="text" encoding="ISO-8859-1" lengthUnits="bytes" lengthKind="delimited"
      leadingSkip="0" trailingSkip="0" alignment="1" alignmentUnits="bytes" initiator="" terminator=""
      ignoreCase="no" encodingErrorPolicy="replace" fillByte="%SP;" bitOrder="mostSignificantBitFirst"
      textBidi="no" floating="no" outputNewLine="%LF;" textPadKind="none" textTrimKind="none"
      textStringJustification="left" truncateSpecifiedLengthString="no" escapeSchemeRef=""
      occursCountKind="implicit" sequenceKind="ordered" separator="" initiatedContent="no"
      nilValueDelimiterPolicy="none" emptyValueDelimiterPolicy="none" textOutputMinLength="0"
      textNumberRep="standard" textNumberPattern="0" textNumberCheckPolicy="strict" textStandardBase="10"
      textNumberRounding="pattern" textStandardDecimalSeparator="." textStandardGroupingSeparator=","
      textStandardExponentRep="E" textStandardZeroRep="" textStandardInfinityRep="Inf" textStandardNaNRep="NaN"
      textNumberJustification="right"/>
  </xs:appinfo></xs:annotation>
  <xs:element name="r" dfdl:lengthKind="implicit"><xs:complexType><xs:sequence>
    <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
      <dfdl:newVariableInstance ref="x:count"/>
    </xs:appinfo></xs:annotation>
    {layered}
    <xs:element name="n" type="xs:unsignedInt" dfdl:inputValueCalc="{{ $x:count }}"/>
  </xs:sequence></xs:complexType></xs:element>
</xs:schema>"#
    )
}

const LAYERED: &str = r#"<xs:sequence dfdlx:layer="x:xor">
      <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
        <dfdl:newVariableInstance ref="x:key" defaultValue="32"/>
      </xs:appinfo></xs:annotation>
      <xs:element name="text" type="xs:string"/>
    </xs:sequence>"#;

fn compile_with(main: &str, variables: &str) -> Result<Processor, String> {
    let mut r = MemoryResolver::new();
    r.add(dfdl_xml::read_document(&layer_schema(variables), "xor.dfdl.xsd")?);
    let doc = dfdl_xml::read_document(main, "main.dfdl.xsd")?;
    let mut layers = Layers::new();
    layers.add(Arc::new(Xor));
    let opts = CompileOptions { layers, ..Default::default() };
    Processor::compile(&r, Arc::new(doc), opts).map_err(|d| d.to_string())
}

fn compile_error(main: &str, variables: &str) -> String {
    match compile_with(main, variables) {
        Ok(_) => panic!("the schema compiled"),
        Err(m) => m,
    }
}

#[test]
fn parses_and_unparses_through_a_layer() {
    let p = compile_with(&schema(LAYERED), VARIABLES).unwrap();
    let out = p.parse(b"HELLO", &ParseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    let xml = dfdl_xml::infoset_to_xml(&out.infoset, &BTreeMap::new());
    assert!(xml.contains("<text>hello</text>") && xml.contains("<n>5</n>"), "{xml}");

    let input = dfdl::from_xml(&xml).unwrap();
    let out = p.unparse(&input, &UnparseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    assert_eq!(out.data, b"HELLO");
}

#[test]
fn layer_errors_are_processing_errors() {
    let p = compile_with(&schema(&LAYERED.replace("defaultValue=\"32\"", "defaultValue=\"0\"")), VARIABLES).unwrap();
    let e = p.parse(b"HELLO", &ParseOptions::default()).error.expect("an error");
    assert_eq!(e.kind, dfdl::DiagKind::ParseError);
    assert!(e.message.contains("The key is 0"), "{e}");
}

#[test]
fn unknown_layer() {
    let e = compile_error(&schema(&LAYERED.replace("x:xor", "x:nope")), VARIABLES);
    assert!(e.contains("{urn:test:xor}nope") && e.contains("not found"), "{e}");
}

#[test]
fn layered_sequence_without_separator() {
    let sep = r#"<xs:sequence dfdl:separator="," dfdl:separatorPosition="infix"
      dfdl:separatorSuppressionPolicy="never" "#;
    let e = compile_error(&schema(&LAYERED.replace("<xs:sequence ", sep)), VARIABLES);
    assert!(e.contains("cannot have a separator"), "{e}");
}

#[test]
fn layer_variables_must_be_defined_with_their_types() {
    let e = compile_error(
        &schema(LAYERED),
        &VARIABLES.replace("name=\"key\" type=\"xs:unsignedByte\"", "name=\"key\" type=\"xs:string\""),
    );
    assert!(e.contains("differing types"), "{e}");
    let without_key = r#"<xs:sequence dfdlx:layer="x:xor"><xs:element name="text" type="xs:string"/></xs:sequence>"#;
    let e = compile_error(&schema(without_key), r#"<dfdl:defineVariable name="count" type="xs:unsignedInt"/>"#);
    assert!(e.contains("has no such variable"), "{e}");
    let extra = format!(r#"{VARIABLES}<dfdl:defineVariable name="other" type="xs:int"/>"#);
    let e = compile_error(&schema(LAYERED), &extra);
    assert!(e.contains("does not use it"), "{e}");
}
