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

/// Spec 14.4: a floating element can be anywhere in its sequence. In the infoset, it is at its
/// place in the schema, and the unparser writes it there.
#[test]
fn floating_elements() {
    let format = r#"representation="text" lengthKind="delimited" occursCountKind="implicit""#;
    let sequence = |props: &str, elements: &str| {
        format!(
            r#"<xs:element name="r"><xs:complexType><xs:sequence {props}>{elements}</xs:sequence></xs:complexType>
               </xs:element>"#
        )
    };
    let element = |name: &str, props: &str| {
        let tag = name.to_uppercase();
        format!(r#"<xs:element name="{name}" type="xs:string" dfdl:initiator="{tag}:" dfdl:terminator=";" {props}/>"#)
    };
    let array = r#"minOccurs="0" maxOccurs="unbounded""#;
    let notes = r#"minOccurs="0" maxOccurs="unbounded" dfdl:floating="yes" dfdl:occursCountKind="parsed""#;

    // A note can be anywhere, except between the occurrences of b.
    let body = sequence("", &[element("a", ""), element("n", notes), element("b", array), element("c", "")].concat());
    let p = compile("floating", format, &body);
    let xml = "<r><a>1</a><n>x</n><n>y</n><b>2</b><b>3</b><c>4</c></r>";
    round_trip(&p, b"A:1;N:x;N:y;B:2;B:3;C:4;", xml);
    for data in ["N:x;A:1;N:y;B:2;B:3;C:4;", "A:1;B:2;B:3;N:x;C:4;N:y;", "N:x;N:y;A:1;B:2;B:3;C:4;"] {
        assert_eq!(parse(&p, data.as_bytes()).as_deref(), Ok(xml), "{data}");
    }
    round_trip(&p, b"A:1;C:4;", "<r><a>1</a><c>4</c></r>");
    for (data, error) in [
        ("A:1;B:2;N:x;B:3;C:4;", "was looking for the initiator 'C:' but found 'B:3;C:4;'"),
        ("N:x;B:2;A:1;C:4;", "was looking for the initiator 'A:'"),
        ("A:1;N:x;", "was looking for the initiator 'C:'"),
    ] {
        let e = parse(&p, data.as_bytes()).unwrap_err();
        assert!(e.contains("Parse Error") && e.contains(error), "{data}: {e}");
    }

    // A floating element that is not optional occurs once.
    let once = r#"dfdl:floating="yes""#;
    let p = compile("floating-one", format, &sequence("", &[element("a", ""), element("f", once)].concat()));
    round_trip(&p, b"A:1;F:x;", "<r><a>1</a><f>x</f></r>");
    assert_eq!(parse(&p, b"F:x;A:1;").unwrap(), "<r><a>1</a><f>x</f></r>");
    assert!(parse(&p, b"A:1;").unwrap_err().contains("Required element f was not found"));
    assert!(parse(&p, b"F:x;A:1;F:y;").unwrap_err().contains("Multiple instances detected for scalar element f"));

    // With separators. The sequence is not positional, whatever separatorSuppressionPolicy is.
    let element = |name: &str, props: &str| {
        let tag = name.to_uppercase();
        format!(r#"<xs:element name="{name}" type="xs:string" dfdl:initiator="{tag}:" {props}/>"#)
    };
    let optional = r#"minOccurs="0""#;
    let elements = [element("a", optional), element("b", ""), element("f", once)].concat();
    let props = r#"dfdl:separator="," dfdl:separatorSuppressionPolicy="trailingEmpty""#;
    let p = compile("floating-separator", format, &sequence(props, &elements));
    round_trip(&p, b"A:1,B:2,F:x", "<r><a>1</a><b>2</b><f>x</f></r>");
    for data in ["F:x,A:1,B:2", "A:1,F:x,B:2"] {
        assert_eq!(parse(&p, data.as_bytes()).unwrap(), "<r><a>1</a><b>2</b><f>x</f></r>", "{data}");
    }
    for data in ["F:x,B:2", "B:2,F:x"] {
        assert_eq!(parse(&p, data.as_bytes()).unwrap(), "<r><b>2</b><f>x</f></r>", "{data}");
    }

    // The initiator of an array of a known length shows that the array is there.
    let two = r#"minOccurs="2" maxOccurs="2" dfdl:occursCountKind="fixed""#;
    let props = r#"dfdl:separator="," dfdl:initiatedContent="yes""#;
    let p = compile("floating-fixed", format, &sequence(props, &[element("a", two), element("f", once)].concat()));
    assert_eq!(parse(&p, b"F:x,A:1,A:2").unwrap(), "<r><a>1</a><a>2</a><f>x</f></r>");
    assert!(parse(&p, b"A:1,F:x,A:2").unwrap_err().contains("Failed to populate a[2]"));
}

/// Spec 14.4: a parser tries the element at the current position first, and then the floating
/// elements in the order of the schema. A sequence of floating elements is like an unordered one.
#[test]
fn order_of_floating_elements() {
    let byte = |name: &str, props: &str| {
        format!(
            r#"<xs:element name="{name}" type="xs:unsignedByte" dfdl:lengthKind="implicit" {props}>
                 <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
                   <dfdl:discriminator test="{{ . lt 100 }}"/></xs:appinfo></xs:annotation></xs:element>"#
        )
    };
    let once = r#"dfdl:floating="yes""#;
    let body = |elements: &[String]| {
        format!(
            r#"<xs:element name="r"><xs:complexType><xs:sequence>{}</xs:sequence></xs:complexType></xs:element>"#,
            elements.concat()
        )
    };
    let p = compile("floating-order", r#"representation="binary""#, &body(&[byte("a", once), byte("b", once)]));
    round_trip(&p, &[1, 2], "<r><a>1</a><b>2</b></r>");

    // A discriminator of the element at the position says that it exists, so its error is final.
    let a = byte("a", "").replace(". lt 100", "true()");
    let a = format!(
        r#"<xs:element name="a"><xs:complexType><xs:sequence>{a}{}</xs:sequence></xs:complexType>
                       </xs:element>"#,
        byte("z", "").replace("discriminator", "assert")
    );
    let p = compile("floating-final", r#"representation="binary""#, &body(&[a, byte("f", once)]));
    let e = parse(&p, &[1, 200, 3]).unwrap_err();
    assert!(e.contains("Assertion failed"), "{e}");
}

#[test]
fn rules_for_floating_elements() {
    let element =
        |name: &str, props: &str| format!(r#"<xs:element name="{name}" type="xs:string" dfdl:length="1" {props}/>"#);
    let floating = r#"dfdl:floating="yes""#;
    let (a, f) = (element("a", ""), element("f", floating));
    let group = |kind: &str, content: &str| format!("<xs:{kind}>{content}</xs:{kind}>");
    let cases = [
        (
            "unordered",
            format!(r#"<xs:sequence dfdl:sequenceKind="unordered">{a}{f}</xs:sequence>"#),
            "An unordered sequence must not contain an element with dfdl:floating 'yes', such as f",
        ),
        (
            "choice",
            group("choice", &[a.clone(), f.clone()].concat()),
            "A choice must not contain an element with dfdl:floating 'yes', such as f",
        ),
        ("group", group("sequence", &[f.clone(), group("sequence", &a)].concat()), "must contain only elements"),
        (
            "kind",
            group("sequence", &element("f", &format!(r#"{floating} minOccurs="0" dfdl:occursCountKind="implicit""#))),
            "must have dfdl:occursCountKind='parsed'",
        ),
        ("names", group("sequence", &[f.clone(), a, f].concat()), "have the same name and the same namespace: f"),
    ];
    for (name, content, error) in cases {
        let body = format!(r#"<xs:element name="r"><xs:complexType>{content}</xs:complexType></xs:element>"#);
        let format = r#"representation="text" lengthKind="explicit""#;
        let e = compile_with(&format!("floating-{name}"), format, &body, &Options::default()).unwrap_err();
        assert!(e.contains("Schema Definition Error") && e.contains(error), "{name}: {e}");
    }
}

/// Spec 12.3.6: an element with dfdl:lengthKind 'endOfParent' must be the last component of its
/// parent.
#[test]
fn rules_for_end_of_parent() {
    let check = |name: &str, content: &str, options: &Options| {
        let body = format!(
            r#"<xs:element name="r" dfdl:lengthKind="explicit" dfdl:length="4"><xs:complexType>{content}
               </xs:complexType></xs:element>"#
        );
        compile_with(&format!("end-{name}"), r#"representation="text" lengthKind="endOfParent""#, &body, options)
            .map(drop)
    };
    let a = r#"<xs:element name="a" type="xs:string"/>"#;
    let calculated = r#"<xs:element name="c" type="xs:int" dfdl:inputValueCalc="{ 1 }"/>"#;
    let sequence = |props: &str, content: &str| format!("<xs:sequence {props}>{content}</xs:sequence>");
    let with = |props: &str| sequence("", &a.replace("/>", &format!(" {props}/>")));
    for (name, content) in [
        ("nested", sequence("", &sequence("", &format!("{a}{calculated}")))),
        ("choice", sequence("", &format!("<xs:choice>{a}</xs:choice>"))),
        ("length", format!(r#"<xs:choice dfdl:choiceLengthKind="explicit" dfdl:choiceLength="2">{a}</xs:choice>"#)),
    ] {
        assert_eq!(check(name, &content, &Options::default()), Ok(()), "{name}");
    }
    for (name, content, error) in [
        ("array", with(r#"maxOccurs="2" dfdl:occursCountKind="implicit""#), "it can occur more than once"),
        ("terminator", with(r#"dfdl:terminator=";""#), "it has a terminator"),
        ("skip", with(r#"dfdl:trailingSkip="1""#), "its dfdl:trailingSkip is not 0"),
        (
            "binary",
            with("").replace("string", "int").replace("/>", r#" dfdl:representation="binary"/>"#),
            "a binary xs:int",
        ),
        (
            "last",
            sequence("", &format!(r#"{a}<xs:element name="b" type="xs:string"/>"#)),
            "it is followed by the element b",
        ),
        ("group", sequence("", &format!("{}{}", sequence("", a), sequence("", ""))), "it is followed by the sequence"),
        ("end", sequence(r#"dfdl:terminator=";""#, a), "the sequence around it has a terminator"),
        (
            "branch",
            format!(r#"<xs:choice dfdl:trailingSkip="1">{a}</xs:choice>"#),
            "the dfdl:trailingSkip of the choice around it is not 0",
        ),
        ("unordered", sequence(r#"dfdl:sequenceKind="unordered""#, a), "the sequence is unordered"),
        (
            "postfix",
            sequence(r#"dfdl:separator="," dfdl:separatorPosition="postfix""#, a),
            "the sequence has a postfix separator",
        ),
        (
            "floating",
            sequence(
                "",
                &format!(
                    r#"{}{a}"#,
                    r#"<xs:element name="f" type="xs:string" dfdl:floating="yes" dfdl:lengthKind="delimited"/>"#
                ),
            ),
            "the sequence has floating elements",
        ),
    ] {
        let e = check(name, &content, &Options::default()).unwrap_err();
        assert!(e.contains("Schema Definition Error") && e.contains(error), "{name}: {e}");
    }

    // dfdl-rs can read the data in these cases.
    let mut strict = Options::default();
    strict.compile.rules = dfdl::Rules::profile(dfdl::Profile::Strict);
    let inner = format!(
        r#"<xs:element name="e" dfdl:lengthKind="implicit"><xs:complexType>{}</xs:complexType></xs:element>"#,
        sequence("", a)
    );
    for (name, content, error) in [
        ("implicit", sequence("", &inner), "the length of its parent is not known"),
        ("encoding", with(r#"dfdl:encoding="UTF-8""#), "its encoding is not a single-byte encoding"),
    ] {
        assert_eq!(check(name, &content, &Options::default()), Ok(()), "{name}");
        let e = check(name, &content, &strict).unwrap_err();
        assert!(e.contains(error) && e.contains("[end-of-parent]"), "{name}: {e}");
    }
}

/// Spec 13.2.1: with 'delimiters', the escape character only has an effect directly before a
/// delimiter, and dfdl:extraEscapedCharacters does not apply.
#[test]
fn escape_character_policy() {
    let body = |policy: &str| {
        format!(
            r##"<xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
                 <dfdl:defineEscapeScheme name="s"><dfdl:escapeScheme escapeKind="escapeCharacter"
                   escapeCharacter="\" escapeEscapeCharacter="#" extraEscapedCharacters="?" {policy}/>
                 </dfdl:defineEscapeScheme>
               </xs:appinfo></xs:annotation>
               <xs:element name="r"><xs:complexType><xs:sequence dfdl:separator=",">
                 <xs:element name="a" type="xs:string" dfdl:escapeSchemeRef="s"/>
                 <xs:element name="b" type="xs:string" dfdl:escapeSchemeRef="s"/>
               </xs:sequence></xs:complexType></xs:element>"##
        )
    };
    let format = r#"representation="text" lengthKind="delimited""#;
    let data = br"a\,b?,c\d#\e";
    let all = compile("escape-all", format, &body(r#"escapeCharacterPolicy="all""#));
    assert_eq!(parse(&all, data).unwrap(), r"<r><a>a,b?</a><b>cd\e</b></r>");
    assert_eq!(unparse(&all, r"<r><a>a,b?</a><b>c\d</b></r>").unwrap(), br"a\,b\?,c#\d");
    let default = compile("escape-default", format, &body(""));
    assert_eq!(parse(&default, data).unwrap(), r"<r><a>a,b?</a><b>cd\e</b></r>");
    let p = compile("escape-delimiters", format, &body(r#"escapeCharacterPolicy="delimiters""#));
    assert_eq!(parse(&p, data).unwrap(), r"<r><a>a,b?</a><b>c\d\e</b></r>");
    assert_eq!(unparse(&p, r"<r><a>a,b?</a><b>c\d</b></r>").unwrap(), br"a\,b?,c#\d");
}

/// Spec 13.6: the decimal separator is a list. The first one is written.
#[test]
fn several_decimal_separators() {
    let body = r##"<xs:element name="r" type="xs:decimal" dfdl:lengthKind="delimited" dfdl:textNumberPattern="0.0#"
                     dfdl:textStandardDecimalSeparator=", ."/>"##;
    let p = compile("decimal", r#"representation="text" textNumberRep="standard""#, body);
    round_trip(&p, b"1,25", "<r>1.25</r>");
    assert_eq!(parse(&p, b"1.25").unwrap(), "<r>1.25</r>");
    assert!(parse(&p, b"1.2,5").is_err());
}

/// Spec 13.2: a pad byte is the byte of the data, not the character with that code. A
/// character of several bytes consists of the same byte.
#[test]
fn pad_bytes() {
    let body = |encoding: &str, units: &str, length: u8, pad: &str| {
        format!(
            r#"<xs:element name="r" type="xs:string" dfdl:encoding="{encoding}" dfdl:lengthKind="explicit"
                 dfdl:lengthUnits="{units}" dfdl:length="{length}" dfdl:textPadKind="padChar"
                 dfdl:textTrimKind="padChar" dfdl:textStringPadCharacter="{pad}"
                 dfdl:textStringJustification="left"/>"#
        )
    };
    let format = r#"representation="text""#;
    let p = compile("pad-ebcdic", format, &body("ebcdic-cp-us", "bytes", 4, "%#r40;"));
    round_trip(&p, b"\xc1\xc2\x40\x40", "<r>AB</r>");
    let p = compile("pad-utf16", format, &body("UTF-16BE", "characters", 3, "%#r20;"));
    round_trip(&p, b"\0A\x20\x20\x20\x20", "<r>A</r>");
    let options = Options::default();
    let e = compile_with("pad-utf8", format, &body("UTF-8", "characters", 3, "%#r20;"), &options).unwrap_err();
    assert!(e.contains("needs an encoding with a fixed width"), "{e}");
}

/// Spec 15.1.2: dfdl:choiceBranchKey is a list of string literals.
#[test]
fn entities_in_branch_keys() {
    let body = |key: &str| {
        format!(
            r#"<xs:element name="r"><xs:complexType><xs:sequence>
                 <xs:element name="k" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="3"/>
                 <xs:choice dfdl:choiceDispatchKey="{{ ./k }}">
                   <xs:element name="a" type="xs:string" dfdl:choiceBranchKey="{key}"/>
                   <xs:element name="b" type="xs:string" dfdl:choiceBranchKey="x%%y"/>
                 </xs:choice>
               </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    let format = r#"representation="text" lengthKind="delimited""#;
    let p = compile("branch-key", format, &body("p%SP;q"));
    assert_eq!(parse(&p, b"p q1").unwrap(), "<r><k>p q</k><a>1</a></r>");
    assert_eq!(parse(&p, b"x%y2").unwrap(), "<r><k>x%y</k><b>2</b></r>");
    let e = compile_with("branch-key-class", format, &body("p%WSP;q"), &Options::default()).unwrap_err();
    assert!(e.contains("Invalid dfdl:choiceBranchKey 'p%WSP;q'"), "{e}");
}
