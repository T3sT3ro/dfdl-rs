//! The rules and profiles: which problems in a schema are errors or warnings, and where the
//! processor follows Daffodil instead of the spec.

use dfdl::{CompileOptions, FileResolver, ParseOptions, Processor, Profile, Rules, UnparseOptions};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// Properties that every test needs.
const FORMAT: &str = r#"representation="text" encoding="UTF-8" encodingErrorPolicy="replace" textBidi="no"
    bitOrder="mostSignificantBitFirst" byteOrder="bigEndian" floating="no" ignoreCase="no" escapeSchemeRef=""
    lengthKind="delimited" lengthUnits="bytes" alignment="1" alignmentUnits="bytes" leadingSkip="0" trailingSkip="0"
    initiator="" terminator="" separator="" separatorPosition="infix" separatorSuppressionPolicy="anyEmpty"
    documentFinalTerminatorCanBeMissing="no" emptyValueDelimiterPolicy="none" outputNewLine="%LF;"
    occursCountKind="implicit" sequenceKind="ordered" initiatedContent="no" choiceLengthKind="implicit"
    textTrimKind="none" textPadKind="none" textStringJustification="left" truncateSpecifiedLengthString="no""#;

/// Text numbers, without dfdl:textStandardZeroRep, which parsing needs, and
/// dfdl:textNumberRounding, which only unparsing needs.
const NUMBERS: &str = r##"textNumberRep="standard" textNumberPattern="#0" textNumberCheckPolicy="lax"
    textStandardBase="10" textStandardGroupingSeparator="," textStandardDecimalSeparator="." textOutputMinLength="0""##;

fn rules(profile: Profile, changes: &[(&str, &str)]) -> Rules {
    let mut r = Rules::profile(profile);
    for (name, value) in changes {
        r.set(name, value).unwrap();
    }
    r
}

fn compile(format: &str, body: &str, rules: Rules) -> Result<Processor, String> {
    let text = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/"
                      xmlns:fn="http://www.w3.org/2005/xpath-functions">
             <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
               <dfdl:format {FORMAT} {format}/>
               <dfdl:defineEscapeScheme name="slash"><dfdl:escapeScheme escapeKind="escapeCharacter"
                 escapeCharacter="/" escapeEscapeCharacter="" extraEscapedCharacters=""/></dfdl:defineEscapeScheme>
             </xs:appinfo></xs:annotation>
             {body}
           </xs:schema>"#
    );
    let doc = dfdl_xml::read_document(&text, "test.dfdl.xsd")?;
    let opts = CompileOptions { rules, ..Default::default() };
    Processor::compile(&FileResolver::new(vec![]), Arc::new(doc), opts).map_err(|d| d.to_string())
}

/// The warnings of the schema, or the error.
fn outcome(format: &str, body: &str, rules: Rules) -> Result<String, String> {
    compile(format, body, rules).map(|p| p.warnings().iter().map(|w| w.to_string()).collect::<Vec<_>>().join("\n"))
}

/// Parses `data` and returns the infoset as XML, or the error.
fn parse(p: &Processor, data: &str) -> Result<String, String> {
    let out = p.parse(data.as_bytes(), &ParseOptions::default());
    match out.error {
        Some(e) => Err(e.to_string()),
        None => Ok(dfdl_xml::infoset_to_xml(&out.infoset, &BTreeMap::new()).split_whitespace().collect()),
    }
}

/// Unparses the infoset and returns the data, or the error.
fn unparse(p: &Processor, xml: &str) -> Result<String, String> {
    let out = p.unparse(&dfdl::from_xml(xml).unwrap(), &UnparseOptions::default());
    match out.error {
        Some(e) => Err(e.to_string()),
        None => Ok(String::from_utf8(out.data).unwrap()),
    }
}

/// Checks that the schema has a problem that is a warning by default, an error in the strict
/// profile, and not reported in the daffodil profile.
fn check_spec_problem(format: &str, body: &str, rule: &str, message: &str) {
    let warnings = outcome(format, body, rules(Profile::Default, &[])).unwrap();
    assert!(warnings.contains(message) && warnings.contains(&format!("[{rule}]")), "{warnings}");
    let error = outcome(format, body, rules(Profile::Strict, &[])).unwrap_err();
    assert!(error.contains(message) && error.contains(&format!("[{rule}]")), "{error}");
    assert_eq!(outcome(format, body, rules(Profile::Daffodil, &[])).unwrap(), "");
    assert_eq!(outcome(format, body, rules(Profile::Default, &[(rule, "off")])).unwrap(), "");
    assert!(outcome(format, body, rules(Profile::Default, &[("spec", "error")])).is_err());
}

/// Checks that only the daffodil profile rejects the schema.
fn check_daffodil_limit(format: &str, body: &str, rule: &str) {
    for profile in [Profile::Default, Profile::Strict] {
        assert_eq!(outcome(format, body, rules(profile, &[])).unwrap(), "");
    }
    let error = outcome(format, body, rules(Profile::Daffodil, &[])).unwrap_err();
    assert!(error.contains(&format!("[{rule}]")), "{error}");
    let warnings = outcome(format, body, rules(Profile::Daffodil, &[(rule, "warn")])).unwrap();
    assert!(warnings.contains(&format!("[{rule}]")), "{warnings}");
}

fn complex(attrs: &str, content: &str) -> String {
    format!(r#"<xs:element name="r" {attrs}><xs:complexType>{content}</xs:complexType></xs:element>"#)
}

#[test]
fn undefined_property() {
    let body = r#"<xs:element name="r" type="xs:int"/>"#;
    check_spec_problem(NUMBERS, body, "undefined-property", "Property textStandardZeroRep is not defined");
}

#[test]
fn property_that_only_unparsing_needs() {
    let format = format!(r#"{NUMBERS} textStandardZeroRep="""#);
    let body = r#"<xs:element name="r" type="xs:int"/>"#;
    let compiled = |p| compile(&format, body, rules(p, &[])).unwrap();

    let strict = compiled(Profile::Strict);
    assert_eq!(strict.warnings().len(), 0);
    assert_eq!(parse(&strict, "5").unwrap(), "<r>5</r>");
    let e = unparse(&strict, "<r>5</r>").unwrap_err();
    assert!(e.contains("Property textNumberRounding is not defined"), "{e}");

    let out = compiled(Profile::Default).unparse(&dfdl::from_xml("<r>5</r>").unwrap(), &UnparseOptions::default());
    assert_eq!((out.data.as_slice(), out.diagnostics.len()), (b"5".as_slice(), 1));
    let out = compiled(Profile::Daffodil).unparse(&dfdl::from_xml("<r>5</r>").unwrap(), &UnparseOptions::default());
    assert_eq!((out.data.as_slice(), out.diagnostics.len()), (b"5".as_slice(), 0));
}

#[test]
fn properties_that_have_no_effect() {
    let body = complex(
        "",
        r#"<xs:sequence dfdl:separator=",">
             <xs:element name="a" type="xs:string"/>
             <xs:element name="b" type="xs:string" dfdl:inputValueCalc="{ ../a }" dfdl:initiator="x"/>
           </xs:sequence>"#,
    );
    check_spec_problem("", &body, "input-value-calc-properties", "cannot have other DFDL properties");

    let body = format!(
        r#"{}<xs:group name="g"><xs:sequence>
             <xs:element name="a" type="xs:string" dfdl:outputValueCalc="{{ 'x' }}"/></xs:sequence></xs:group>"#,
        complex("", r#"<xs:sequence><xs:sequence dfdl:hiddenGroupRef="g" dfdl:initiator="("/></xs:sequence>"#)
    );
    check_spec_problem("", &body, "hidden-group-properties", "but it has dfdl:initiator");
    let p = compile("", &body, rules(Profile::Default, &[])).unwrap();
    assert_eq!(parse(&p, "x").unwrap(), "<r></r>");
}

#[test]
fn escape_character_at_the_start_of_a_terminator() {
    let body = r#"<xs:element name="r" type="xs:string" dfdl:terminator="/;" dfdl:escapeSchemeRef="slash"/>"#;
    for profile in [Profile::Default, Profile::Strict] {
        let e = parse(&compile("", body, rules(profile, &[])).unwrap(), "a/;").unwrap_err();
        assert!(e.contains("[escape-starts-terminator]"), "{e}");
    }
    assert_eq!(parse(&compile("", body, rules(Profile::Daffodil, &[])).unwrap(), "a/;").unwrap(), "<r>a</r>");
}

#[test]
fn count_of_an_ancestor() {
    let body = complex(
        "",
        r#"<xs:sequence><xs:element name="a" type="xs:boolean" dfdl:inputValueCalc="{ fn:exists(..) }"/></xs:sequence>"#,
    );
    let e = outcome("", &body, rules(Profile::Default, &[])).unwrap_err();
    assert!(e.contains("[count-of-ancestor]"), "{e}");
    let p = compile("", &body, rules(Profile::Daffodil, &[])).unwrap();
    assert_eq!(parse(&p, "").unwrap(), "<r><a>true</a></r>");
}

#[test]
fn path_to_another_branch() {
    let member = r#"<xs:element name="a" type="xs:string" dfdl:initiator="a"/>
        <xs:sequence>
          <xs:element name="b" type="xs:string" dfdl:initiator="b"/>
          <xs:element name="c" type="xs:boolean" dfdl:inputValueCalc="{ fn:exists(../a) }"/>
        </xs:sequence>"#;
    let body = complex("", &format!("<xs:choice>{member}</xs:choice>"));
    check_spec_problem("", &body, "path-to-other-branch", "which is in another branch of the same choice");
    let p = compile("", &body, rules(Profile::Default, &[])).unwrap();
    assert_eq!(parse(&p, "bx").unwrap(), "<r><b>x</b><c>false</c></r>");
}

#[test]
fn variable_set_after_it_was_read() {
    let body = format!(
        r#"<xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
             <dfdl:defineVariable name="v" type="xs:string" defaultValue="x"/>
           </xs:appinfo></xs:annotation>{}"#,
        complex(
            "",
            r#"<xs:sequence>
                 <xs:element name="a" type="xs:string" dfdl:inputValueCalc="{ $v }"/>
                 <xs:sequence><xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
                   <dfdl:setVariable ref="v" value="y"/>
                 </xs:appinfo></xs:annotation></xs:sequence>
                 <xs:element name="b" type="xs:string" dfdl:inputValueCalc="{ $v }"/>
               </xs:sequence>"#
        )
    );
    let e = parse(&compile("", &body, rules(Profile::Default, &[])).unwrap(), "").unwrap_err();
    assert!(e.contains("[variable-set-after-read]"), "{e}");
    let p = compile("", &body, rules(Profile::Daffodil, &[])).unwrap();
    assert_eq!(parse(&p, "").unwrap(), "<r><a>x</a><b>y</b></r>");
    assert_eq!(p.parse(b"", &ParseOptions::default()).diagnostics.len(), 1);
}

#[test]
fn limits_of_daffodil() {
    let two_as = r#"<xs:sequence dfdl:separator=",">
        <xs:element name="a" type="xs:string"/><xs:element name="a" type="xs:string"/>
        <xs:element name="b" type="xs:boolean" dfdl:inputValueCalc="{ fn:exists(../a) }"/></xs:sequence>"#;
    check_daffodil_limit("", &complex("", two_as), "ambiguous-path-step");

    let hex = r#"<xs:element name="r" type="xs:hexBinary" dfdl:representation="binary"/>"#;
    check_daffodil_limit("", hex, "delimited-hexbinary-encoding");

    let decimals = r#"<xs:element name="r" type="xs:decimal" dfdl:textStandardDecimalSeparator=". ,"/>"#;
    check_daffodil_limit(&format!(r#"{NUMBERS} textStandardZeroRep="""#), decimals, "unsupported-by-daffodil");

    let binary_child = r#"<xs:sequence><xs:element name="a" type="xs:hexBinary" dfdl:representation="binary"
        dfdl:lengthKind="explicit" dfdl:length="1"/></xs:sequence>"#;
    let body = complex(r#"dfdl:lengthKind="pattern" dfdl:lengthPattern=".""#, binary_child);
    check_daffodil_limit("", &body, "pattern-with-binary-child");

    let branch = r#"<xs:choice><xs:element name="a" type="xs:string" dfdl:inputValueCalc="{ 'x' }"/></xs:choice>"#;
    check_daffodil_limit("", &complex("", branch), "calculated-choice-branch");

    let types = r#"<xs:simpleType name="t"><xs:restriction base="xs:int"><xs:maxInclusive value="9"/></xs:restriction>
        </xs:simpleType>
        <xs:element name="r"><xs:simpleType><xs:restriction base="t"><xs:maxExclusive value="5"/></xs:restriction>
        </xs:simpleType></xs:element>"#;
    check_daffodil_limit(&format!(r#"{NUMBERS} textStandardZeroRep="""#), types, "inclusive-with-exclusive");
}

/// Spec 11.3 allows only three of the four combinations of byte order and bit order.
#[test]
fn byte_order_with_bit_order() {
    let int = r#"<xs:element name="r" type="xs:int" dfdl:lengthKind="implicit"/>"#;
    let format = r#"representation="binary" binaryNumberRep="binary" bitOrder="leastSignificantBitFirst""#;
    let text = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
             <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/"><dfdl:format {}/></xs:appinfo></xs:annotation>
             {int}</xs:schema>"#,
        FORMAT.replace(r#"representation="text""#, "").replace(r#"bitOrder="mostSignificantBitFirst""#, format)
    );
    let doc = Arc::new(dfdl_xml::read_document(&text, "test.dfdl.xsd").unwrap());
    let compile = |rules| {
        let opts = CompileOptions { rules, ..Default::default() };
        Processor::compile(&FileResolver::new(vec![]), doc.clone(), opts)
    };
    let rule = "byte-order-with-bit-order";
    for profile in Profile::ALL {
        let e = compile(rules(*profile, &[])).map(|_| ()).unwrap_err().to_string();
        assert!(e.contains(&format!("[{rule}]")), "{e}");
    }
    assert!(compile(rules(Profile::Default, &[(rule, "off")])).is_ok());
}

#[test]
fn source_of_an_appinfo() {
    let body = r#"<xs:element name="r" type="xs:string">
        <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl"><dfdl:element initiator="x"/></xs:appinfo>
        </xs:annotation></xs:element>"#;
    for profile in Profile::ALL {
        let warnings = outcome("", body, rules(*profile, &[])).unwrap();
        assert!(warnings.contains("dfdl-rs ignores the annotations in it [appinfo-source]"), "{warnings}");
    }
    let mut opts = CompileOptions::default();
    opts.set_tunable("escalateWarningsToErrors", "true").unwrap();
    assert!(outcome("", body, opts.rules).unwrap_err().contains("[appinfo-source]"));
}

/// Compiles the schema with the profiles strict and daffodil.
fn both(format: &str, body: &str) -> [Processor; 2] {
    [Profile::Strict, Profile::Daffodil].map(|p| compile(format, body, rules(p, &[])).unwrap())
}

#[test]
fn empty_optional_complex_element() {
    let body = complex(
        r#"dfdl:terminator=";""#,
        r#"<xs:sequence><xs:element name="a" minOccurs="0"><xs:complexType><xs:sequence>
             <xs:element name="b" type="xs:string"/></xs:sequence></xs:complexType></xs:element></xs:sequence>"#,
    );
    let [spec, daffodil] = both("", &body);
    assert_eq!(parse(&spec, ";").unwrap(), "<r></r>");
    assert_eq!(parse(&daffodil, ";").unwrap(), "<r><a><b></b></a></r>");
}

#[test]
fn separator_of_an_empty_required_occurrence() {
    let body = complex(
        "",
        r#"<xs:sequence dfdl:separator=";"><xs:element name="a" maxOccurs="5"><xs:complexType><xs:sequence>
             <xs:element name="b" type="xs:string"/></xs:sequence></xs:complexType></xs:element></xs:sequence>"#,
    );
    let [spec, daffodil] = both("", &body);
    let xml = "<r><a><b></b></a><a><b>x</b></a></r>";
    assert_eq!(unparse(&spec, xml).unwrap(), ";x");
    assert_eq!(unparse(&daffodil, xml).unwrap(), "x");
}

#[test]
fn delimiters_of_empty_content() {
    let [spec, daffodil] =
        both("", r#"<xs:element name="r" type="xs:string" dfdl:initiator="[" dfdl:terminator="]"/>"#);
    assert_eq!(unparse(&spec, "<r></r>").unwrap(), "");
    assert_eq!(unparse(&daffodil, "<r></r>").unwrap(), "[]");
}

#[test]
fn missing_occurrences() {
    let body = complex(
        "",
        r#"<xs:sequence dfdl:separator=",">
             <xs:element name="a" type="xs:string" maxOccurs="5" dfdl:occursCountKind="expression" dfdl:occursCount="{ 0 }"/>
             <xs:element name="b" type="xs:string"/>
           </xs:sequence>"#,
    );
    let [spec, daffodil] = both("", &body);
    assert_eq!(unparse(&spec, "<r><b>x</b></r>").unwrap(), "x");
    let e = unparse(&daffodil, "<r><b>x</b></r>").unwrap_err();
    assert!(e.contains("Expected 1 additional a"), "{e}");
}

#[test]
fn examples_have_no_problems() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for name in ["points", "readings"] {
        let mut opts = dfdl::Options::default();
        opts.compile.rules = Rules::profile(Profile::Strict);
        let p = Processor::compile_file(&examples.join(name).join(format!("{name}.dfdl.xsd")), &opts).unwrap();
        assert_eq!(p.warnings().len(), 0);
        assert_eq!(p.schema().unparse_problems.len(), 0);
    }
}

#[test]
fn policy_of_a_sequence_with_a_parsed_array() {
    // The sequence of the array is not positional, so the empty item is a field of the outer
    // sequence.
    let body = complex(
        "",
        r#"<xs:sequence dfdl:separator="/">
             <xs:sequence dfdl:separator="/" dfdl:separatorSuppressionPolicy="trailingEmptyStrict">
               <xs:element name="n" type="xs:string" minOccurs="0" maxOccurs="5" dfdl:occursCountKind="parsed">
                 <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
                   <dfdl:assert testKind="pattern" testPattern="[0-9]+"/>
                 </xs:appinfo></xs:annotation>
               </xs:element>
             </xs:sequence>
             <xs:element name="a" type="xs:string"/>
             <xs:element name="b" type="xs:string"/>
           </xs:sequence>"#,
    );
    check_spec_problem("", &body, "parsed-separator-policy", "must be 'anyEmpty', not 'trailingEmptyStrict'");
    for profile in [Profile::Default, Profile::Daffodil] {
        let p = compile("", &body, rules(profile, &[])).unwrap();
        assert_eq!(parse(&p, "1/2//x").unwrap(), "<r><n>1</n><n>2</n><a></a><b>x</b></r>");
    }
}

#[test]
fn unknown_names() {
    let annotated = |a: &str| {
        format!(
            r#"<xs:element name="r" type="xs:string"><xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">{a}
               </xs:appinfo></xs:annotation></xs:element>"#
        )
    };
    let cases = [
        (
            r#"<xs:element name="r" type="xs:string" dfdl:lengthKnd="explicit"/>"#.to_string(),
            "The property dfdl:lengthKnd is not recognized, so dfdl-rs ignores it. Did you mean dfdl:lengthKind?",
        ),
        (
            annotated(r#"<dfdl:element><dfdl:property name="colour">x</dfdl:property></dfdl:element>"#),
            "The property dfdl:colour is not recognized, so dfdl-rs ignores it [",
        ),
        (
            annotated(r#"<dfdl:assert mesage="empty" testKind="pattern" testPattern="."/>"#),
            "The attribute mesage of dfdl:assert is not recognized, so dfdl-rs ignores it. Did you mean message?",
        ),
        (
            annotated(r#"<dfdl:element dfdl:initiator="x"/>"#),
            "of dfdl:element is not recognized, so dfdl-rs ignores it. Did you mean initiator?",
        ),
    ];
    for (body, message) in &cases {
        for profile in [Profile::Default, Profile::Daffodil] {
            let warnings = outcome("", body, rules(profile, &[])).unwrap();
            assert!(warnings.contains(message) && warnings.contains("[unknown-property]"), "{warnings}");
        }
        assert!(outcome("", body, rules(Profile::Strict, &[])).unwrap_err().contains(message));
        assert_eq!(outcome("", body, rules(Profile::Default, &[("unknown-property", "off")])).unwrap(), "");
    }

    let top_level = |a: &str| {
        let body = format!(
            r#"<xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">{a}</xs:appinfo></xs:annotation>
               <xs:element name="r" type="xs:string"/>"#
        );
        outcome("", &body, rules(Profile::Default, &[])).unwrap_err()
    };
    let error = top_level(r#"<dfdl:defineFromat name="f"/>"#);
    assert!(error.contains("Unknown DFDL annotation dfdl:defineFromat. Did you mean dfdl:defineFormat?"), "{error}");
    let error = top_level(r#"<dfdl:element/>"#);
    assert!(error.contains("dfdl:element is not allowed at the top level of a schema"), "{error}");
}
