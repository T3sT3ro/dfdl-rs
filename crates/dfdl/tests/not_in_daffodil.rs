//! Features of the spec that Apache Daffodil does not support, so its tests do not cover
//! them. Most tests read data and write it back.

use dfdl::{Options, ParseOptions, Processor, UnparseOptions};

fn compile_with(name: &str, format: &str, body: &str, options: &Options) -> Result<Processor, String> {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/"
             xmlns:fn="http://www.w3.org/2005/xpath-functions">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" lengthUnits="bytes" useNilForDefault="no" {format}/>
  </xs:appinfo></xs:annotation>
  {body}
</xs:schema>"#
    );
    let path = std::env::temp_dir().join(format!("dfdl-spec-{name}-{}.dfdl.xsd", std::process::id()));
    std::fs::write(&path, schema).unwrap();
    let p = Processor::compile_file(&path, options);
    std::fs::remove_file(&path).unwrap();
    p.map_err(|e| e.to_string())
}

fn compile(name: &str, format: &str, body: &str) -> Processor {
    compile_with(name, format, body, &Options::default()).unwrap()
}

/// The infoset as XML on one line, without the namespace of xsi.
fn parse(p: &Processor, data: &[u8]) -> Result<String, String> {
    let out = p.parse(data, &ParseOptions::default());
    match out.error {
        Some(e) => Err(e.to_string()),
        None => {
            let xml =
                dfdl::to_xml(&out.infoset).replace(" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"", "");
            Ok(xml.lines().map(str::trim).collect())
        }
    }
}

fn unparse(p: &Processor, xml: &str) -> Result<Vec<u8>, String> {
    let xml = xml.replace(" xsi:nil", " xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:nil");
    let out = p.unparse(&dfdl::from_xml(&xml).unwrap(), &UnparseOptions::default());
    out.error.map_or(Ok(out.data), |e| Err(e.to_string()))
}

/// Checks that the data has the given infoset, and that the infoset gives the same data.
fn round_trip(p: &Processor, data: &[u8], xml: &str) {
    assert_eq!(parse(p, data).as_deref(), Ok(xml));
    assert_eq!(unparse(p, xml).as_deref(), Ok(data));
}

/// Spec 16.1: a stop value ends the array. It is not in the infoset.
#[test]
fn stop_value() {
    let array = r#"<xs:element name="a" type="xs:unsignedByte" minOccurs="0" maxOccurs="unbounded"
        dfdl:lengthKind="explicit" dfdl:length="1" dfdl:occursCountKind="stopValue" dfdl:occursStopValue="0 255"/>"#;
    let body = format!(
        r#"<xs:element name="r"><xs:complexType><xs:sequence>{array}
             <xs:element name="b" type="xs:unsignedByte" dfdl:lengthKind="explicit" dfdl:length="1"/>
           </xs:sequence></xs:complexType></xs:element>"#
    );
    let p = compile("stop", r#"representation="binary""#, &body);
    round_trip(&p, &[5, 6, 0, 7], "<r><a>5</a><a>6</a><b>7</b></r>");
    round_trip(&p, &[0, 7], "<r><b>7</b></r>");
    assert_eq!(parse(&p, &[5, 255, 7]).unwrap(), "<r><a>5</a><b>7</b></r>");

    let e = unparse(&p, "<r><a>5</a><a>0</a><b>7</b></r>").unwrap_err();
    assert!(e.contains("Unparse Error: Occurrence 2 of a has the stop value '0'"), "{e}");
    let wrong = body.replace("0 255", "0 256");
    let e = compile_with("stop-type", r#"representation="binary""#, &wrong, &Options::default()).unwrap_err();
    assert!(e.contains("Invalid dfdl:occursStopValue"), "{e}");
}

/// Spec 14.2.3: the stop value has a separator too. Where the data says how many
/// occurrences there are, there are no separators of absent occurrences.
#[test]
fn separators_of_counted_arrays() {
    let body = |a: &str| {
        format!(
            r#"<xs:element name="r"><xs:complexType>
                 <xs:sequence dfdl:separator="," dfdl:separatorSuppressionPolicy="never">
                   <xs:element name="n" type="xs:int"/>
                   <xs:element name="a" type="xs:int" minOccurs="0" maxOccurs="4" {a}/>
                   <xs:element name="b" type="xs:string"/>
                 </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    let format = r#"representation="text" lengthKind="delimited""#;
    let p = compile("sep-stop", format, &body(r#"dfdl:occursCountKind="stopValue" dfdl:occursStopValue="-1""#));
    round_trip(&p, b"9,5,6,-1,x", "<r><n>9</n><a>5</a><a>6</a><b>x</b></r>");
    let p = compile("sep-count", format, &body(r#"dfdl:occursCountKind="expression" dfdl:occursCount="{ ../n }""#));
    round_trip(&p, b"2,5,6,x", "<r><n>2</n><a>5</a><a>6</a><b>x</b></r>");
}

/// Spec 13.15: a logical nil value is written like any other value.
#[test]
fn logical_nil() {
    let element = |ty: &str, props: &str| {
        format!(
            r#"<xs:element name="r" type="xs:{ty}" nillable="true" dfdl:nilKind="logicalValue"
                 dfdl:lengthKind="explicit" {props}/>"#
        )
    };
    let nil = r#"<r xsi:nil="true"></r>"#;
    let body = element("unsignedByte", r#"dfdl:representation="binary" dfdl:length="1" dfdl:nilValue="255""#);
    round_trip(&compile("nil-binary", "", &body), b"\xff", nil);
    let packed = r#"dfdl:representation="binary" dfdl:length="2" dfdl:nilValue="999" dfdl:binaryNumberRep="packed"
        dfdl:binaryPackedSignCodes="C D F C""#;
    round_trip(&compile("nil-packed", "", &element("int", packed)), b"\x99\x9c", nil);
    let date = r#"dfdl:representation="text" dfdl:length="8" dfdl:nilValue="1900-01-01"
        dfdl:calendarPatternKind="explicit" dfdl:calendarPattern="yyyyMMdd""#;
    round_trip(&compile("nil-date", "", &element("date", date)), b"19000101", nil);
}

/// Spec 6.3.1.3: `%#r` stands for a raw byte, which need not be a character of the encoding.
#[test]
fn nil_of_raw_bytes() {
    let element = |kind: &str, props: &str| {
        format!(
            r#"<xs:element name="r" type="xs:int" nillable="true" dfdl:lengthKind="explicit" dfdl:length="2"
                 dfdl:nilKind="{kind}" {props}/>"#
        )
    };
    let nil = r#"<r xsi:nil="true"></r>"#;
    let format = r#"representation="binary" encoding="US-ASCII""#;
    let value = element("literalValue", r#"dfdl:nilValue="%#rFF;%#rFE;""#);
    round_trip(&compile("nil-bytes", format, &value), b"\xff\xfe", nil);
    let character = element("literalCharacter", r#"dfdl:nilValue="%#rFF;""#);
    round_trip(&compile("nil-byte", format, &character), b"\xff\xff", nil);
    let text = element("literalValue", r#"dfdl:nilValue="%#r2D;" dfdl:textNumberPadCharacter="0""#);
    let p = compile("nil-text", r#"representation="text" textPadKind="padChar" textTrimKind="padChar""#, &text);
    round_trip(&p, b"0-", nil);
}

/// Spec 13.8: IBM 390 floats, and dfdl:binaryFloatRep as an expression.
#[test]
fn ibm_floats() {
    let body = r#"<xs:element name="r"><xs:complexType><xs:sequence>
        <xs:element name="rep" type="xs:string" dfdl:representation="text" dfdl:lengthKind="delimited"
          dfdl:terminator=";"/>
        <xs:element name="f" type="xs:float" dfdl:binaryFloatRep="{ ../rep }"/>
        <xs:element name="d" type="xs:double" dfdl:binaryFloatRep="{ ../rep }"/>
      </xs:sequence></xs:complexType></xs:element>"#;
    let p = compile("ibm", r#"representation="binary" lengthKind="implicit""#, body);
    let ibm = b"ibm390Hex;\x42\x76\xa0\x00\xc2\x76\xa0\0\0\0\0\0";
    round_trip(&p, ibm, "<r><rep>ibm390Hex</rep><f>118.625</f><d>-118.625</d></r>");
    let ieee = b"ieee;\x3f\xc0\0\0\x3f\xf8\0\0\0\0\0\0";
    round_trip(&p, ieee, "<r><rep>ieee</rep><f>1.5</f><d>1.5</d></r>");
    for value in ["INF", "NaN", "1.0E300", "1.0E-300"] {
        let e = unparse(&p, &format!("<r><rep>ibm390Hex</rep><f>0</f><d>{value}</d></r>")).unwrap_err();
        assert!(e.contains("no representation with binaryFloatRep 'ibm390Hex'"), "{e}");
    }
}

/// Spec 11.2.1.
#[test]
fn encoding_error_policy() {
    let body = r#"<xs:element name="r"><xs:complexType><xs:sequence>
        <xs:element name="a" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="2"/>
        <xs:element name="b" type="xs:string" dfdl:lengthKind="delimited" dfdl:terminator=";"/>
      </xs:sequence></xs:complexType></xs:element>"#;
    let format = |policy: &str| format!(r#"representation="text" encoding="UTF-8" encodingErrorPolicy="{policy}""#);
    let error = compile("error", &format("error"), body);
    let replace = compile("replace", &format("replace"), body);
    round_trip(&error, "é\u{FFFD};".as_bytes(), "<r><a>é</a><b>\u{FFFD}</b></r>");
    for data in [b"\xffab;", b"ab\xff;"] {
        let e = parse(&error, data).unwrap_err();
        assert!(e.contains("is not a character in UTF-8, and encodingErrorPolicy is 'error'"), "{e}");
        assert!(parse(&replace, data).unwrap().contains('\u{FFFD}'));
    }
    // Part of a character at the end of a length in bytes is skipped with both policies. The
    // next byte is not part of the field, so it does not matter that it does not fit.
    let cut = b"a\xc3b;";
    for p in [&error, &replace] {
        assert_eq!(parse(p, cut).unwrap(), "<r><a>a</a><b>b</b></r>");
    }

    let mut options = Options::default();
    options.compile.rules.set("decoding-errors", "daffodil").unwrap();
    let daffodil = compile_with("daffodil", &format("error"), body, &options).unwrap();
    assert_eq!(parse(&daffodil, cut).unwrap(), "<r><a>a\u{FFFD}</a><b>b</b></r>");
    assert_eq!(parse(&daffodil, b"ab\xff;").unwrap(), "<r><a>ab</a><b>\u{FFFD}</b></r>");
}

/// Spec 12.3.6, 11.2 and 6.3.1.
#[test]
fn other_features() {
    let body = r#"<xs:element name="r" dfdl:lengthKind="explicit" dfdl:length="4"><xs:complexType><xs:sequence>
        <xs:element name="a" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="1"/>
        <xs:element name="b" type="xs:string" dfdl:lengthKind="endOfParent"/>
      </xs:sequence></xs:complexType></xs:element>"#;
    round_trip(&compile("end", r#"representation="text""#, body), b"abcd", "<r><a>a</a><b>bcd</b></r>");
    let body = r#"<xs:element name="r" type="xs:string" dfdl:encoding="US-ASCII" dfdl:lengthKind="delimited"
        dfdl:initiator="%#r01;" dfdl:terminator="%#rFF;"/>"#;
    round_trip(&compile("bytes", r#"representation="text""#, body), b"\x01ab\xff", "<r>ab</r>");
}

/// Spec 9.4.2: a required occurrence with the empty representation takes the default value,
/// which can be the XSD fixed value or nil.
#[test]
fn default_values() {
    let body = |attrs: &str| {
        format!(
            r#"<xs:element name="r"><xs:complexType>
                 <xs:sequence dfdl:separator="," dfdl:separatorSuppressionPolicy="never">
                   <xs:element name="a" dfdl:lengthKind="delimited" {attrs}/>
                   <xs:element name="b" type="xs:string" dfdl:lengthKind="delimited"/>
                 </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    let nil = r#"nillable="true" dfdl:nilKind="literalValue" dfdl:nilValue="-" dfdl:useNilForDefault="yes""#;
    for (name, attrs, a, data) in [
        ("string", r#"type="xs:string" default="dd""#, "<a>dd</a>", "dd,x"),
        ("int", r#"type="xs:int" default="7""#, "<a>7</a>", "7,x"),
        ("fixed", r#"type="xs:int" fixed="7""#, "<a>7</a>", "7,x"),
        ("nil", &format!(r#"type="xs:int" default="7" {nil}"#), r#"<a xsi:nil="true"></a>"#, "-,x"),
        ("array", r#"type="xs:int" default="7" minOccurs="1" maxOccurs="1""#, "<a>7</a>", "7,x"),
    ] {
        let p = compile(&format!("default-{name}"), "", &body(attrs));
        let xml = format!("<r>{a}<b>x</b></r>");
        assert_eq!(parse(&p, b",x").as_deref(), Ok(xml.as_str()), "{name}");
        assert_eq!(unparse(&p, "<r><b>x</b></r>").as_deref(), Ok(data.as_bytes()), "{name}");
    }

    let absent = r#"type="xs:int" default="7" dfdl:emptyElementParsePolicy="treatAsAbsent""#;
    assert!(parse(&compile("default-absent", "", &body(absent)), b",x").is_err());
    let e = compile_with("default-wrong", "", &body(r#"type="xs:int" fixed="z""#), &Options::default()).unwrap_err();
    assert!(e.contains("Invalid fixed value"), "{e}");
}

/// Spec 9.2.2: content of length zero is the empty representation only with the delimiters
/// that dfdl:emptyValueDelimiterPolicy asks for. Optional occurrences have no default.
#[test]
fn default_values_and_delimiters() {
    let p = |name: &str, policy: &str, attrs: &str| {
        let body = format!(
            r#"<xs:element name="r"><xs:complexType><xs:sequence>
                 <xs:element name="a" dfdl:lengthKind="delimited" dfdl:initiator="[" dfdl:terminator="]"
                   dfdl:emptyValueDelimiterPolicy="{policy}" {attrs}/>
                 <xs:element name="b" type="xs:string" dfdl:lengthKind="delimited"/>
               </xs:sequence></xs:complexType></xs:element>"#
        );
        compile(&format!("default-delimiters-{name}"), "", &body)
    };
    let string = r#"type="xs:string" default="dd""#;
    assert_eq!(parse(&p("both", "both", string), b"[]x").unwrap(), "<r><a>dd</a><b>x</b></r>");
    assert_eq!(parse(&p("none", "none", string), b"").unwrap(), "<r><a>dd</a><b></b></r>");
    assert_eq!(parse(&p("normal", "none", string), b"[]x").unwrap(), "<r><a></a><b>x</b></r>");
    let optional = r#"type="xs:string" default="dd" minOccurs="0""#;
    assert_eq!(parse(&p("optional", "both", optional), b"[]x").unwrap(), "<r><a></a><b>x</b></r>");
    let array = r#"type="xs:int" default="7" minOccurs="2" maxOccurs="3""#;
    assert_eq!(parse(&p("array", "both", array), b"[1][]x").unwrap(), "<r><a>1</a><a>7</a><b>x</b></r>");
    assert_eq!(parse(&p("array", "both", array), b"[1][2][]x").unwrap(), "<r><a>1</a><a>2</a><b>x</b></r>");
    let optional = r#"type="xs:int" minOccurs="0""#;
    assert_eq!(parse(&p("optional-int", "both", optional), b"[]x").unwrap(), "<r><b>x</b></r>");
}

/// Spec 13.16 and 9.4.2: `%ES;` and default values in binary data.
#[test]
fn empty_binary_values() {
    let p = |name: &str, attrs: &str| {
        let body = format!(
            r#"<xs:element name="r"><xs:complexType>
                 <xs:sequence dfdl:separator=";" dfdl:separatorSuppressionPolicy="never">
                   <xs:element name="a" type="xs:hexBinary" dfdl:lengthKind="delimited" {attrs}/>
                   <xs:element name="b" type="xs:hexBinary" dfdl:lengthKind="delimited"/>
                 </xs:sequence></xs:complexType></xs:element>"#
        );
        compile(&format!("empty-binary-{name}"), r#"representation="binary" encoding="ISO-8859-1""#, &body)
    };
    let nil = r#"nillable="true" dfdl:nilKind="literalValue" dfdl:nilValue="%ES; %#rFF;""#;
    round_trip(&p("nil", nil), b";x", r#"<r><a xsi:nil="true"></a><b>78</b></r>"#);
    assert_eq!(parse(&p("nil", nil), b"\xFF;x").unwrap(), r#"<r><a xsi:nil="true"></a><b>78</b></r>"#);
    assert_eq!(parse(&p("default", r#"default="4142""#), b";x").unwrap(), "<r><a>4142</a><b>78</b></r>");
    assert_eq!(parse(&p("empty", ""), b";x").unwrap(), "<r><a></a><b>78</b></r>");
}

/// Spec 5.3.7: validation checks the fixed value.
#[test]
fn fixed_value_is_validated() {
    let p = compile("fixed", "", r#"<xs:element name="r" type="xs:int" fixed="7" dfdl:lengthKind="delimited"/>"#);
    let options = ParseOptions { validation: dfdl::ValidationMode::Limited, ..Default::default() };
    assert!(p.parse(b"7", &options).diagnostics.is_empty());
    let errors = p.parse(b"8", &options).diagnostics;
    assert!(errors[0].to_string().contains("value '8' is not the fixed value '7'"), "{errors:?}");
}
