//! Encodings of whole schemas that the Daffodil tests do not cover (spec 11).

use dfdl::{Options, ParseOptions, Processor, UnparseOptions};

fn compile(name: &str, format: &str, body: &str) -> Result<Processor, String> {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" lengthKind="delimited" {format}/>
  </xs:appinfo></xs:annotation>
  {body}
</xs:schema>"#
    );
    let path = std::env::temp_dir().join(format!("dfdl-encoding-{name}-{}.dfdl.xsd", std::process::id()));
    std::fs::write(&path, schema).unwrap();
    let p = Processor::compile_file(&path, &Options::default());
    std::fs::remove_file(&path).unwrap();
    p.map_err(|e| e.to_string())
}

/// Reads the data, checks that it is written again as it was, and returns the values.
fn round_trip(p: &Processor, data: &[u8]) -> Vec<String> {
    let out = p.parse(data, &ParseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    let xml = dfdl::to_xml(&out.infoset);
    let back = p.unparse(&dfdl::from_xml(&xml).unwrap(), &UnparseOptions::default());
    assert!(back.error.is_none(), "{:?}", back.error);
    assert_eq!(back.data, data);
    let mut values = Vec::new();
    for line in xml.lines() {
        if let Some((value, _)) = line.split_once('>').and_then(|(_, rest)| rest.split_once("</")) {
            values.push(value.to_string());
        }
    }
    values
}

fn fields(separator: &str) -> String {
    format!(
        r#"<xs:element name="r"><xs:complexType><xs:sequence dfdl:separator="{separator}">
             <xs:element name="a" type="xs:string"/><xs:element name="b" type="xs:string"/>
           </xs:sequence></xs:complexType></xs:element>"#
    )
}

/// The second byte of the characters ポ and 表 is that of the separators | and \.
#[test]
fn separator_in_the_bytes_of_a_character() {
    let p = compile("sjis", r#"encoding="Shift_JIS""#, &fields("|")).unwrap();
    assert_eq!(round_trip(&p, b"\x83\x7C\x83\x93|\x95\x5C"), ["ポン", "表"]);
    let p = compile("sjis2", r#"encoding="Shift_JIS""#, &fields("\\")).unwrap();
    assert_eq!(round_trip(&p, b"\x95\x5C\\\x83\x7C"), ["表", "ポ"]);
    let p = compile("gb18030", r#"encoding="GB18030""#, &fields("0")).unwrap();
    assert_eq!(round_trip(&p, b"\x81\x30\x89\x380\xD6\xD0"), ["ß", "中"]);
}

/// A length in characters counts characters, which have one to three bytes in EUC-JP.
#[test]
fn lengths_of_multi_byte_text() {
    let element = |length: u32, units: &str| {
        format!(
            r#"<xs:element name="r"><xs:complexType><xs:sequence>
                 <xs:element name="a" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="{length}"
                   dfdl:lengthUnits="{units}"/>
                 <xs:element name="b" type="xs:string"/>
               </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    let format = r#"encoding="EUC-JP" encodingErrorPolicy="replace""#;
    let p = compile("characters", format, &element(3, "characters")).unwrap();
    assert_eq!(round_trip(&p, b"\xC6\xFC\x8F\xB0\xA1x\xCB\xDC"), ["日丂x", "本"]);
    let p = compile("bytes", format, &element(5, "bytes")).unwrap();
    assert_eq!(round_trip(&p, b"\xC6\xFC\xCB\xDCx\xC6\xFC"), ["日本x", "日"]);
}

/// In zoned decimals, the characters of the bytes C0 to C9 and D0 to D9 hold the sign (spec
/// 13.6). They are not the same characters in all EBCDIC pages.
#[test]
fn zoned_decimals_in_ebcdic() {
    let element = r#"<xs:element name="r"><xs:complexType><xs:sequence dfdl:separator=",">
        <xs:element name="a" type="xs:int" dfdl:textNumberRep="zoned" dfdl:textNumberPattern="000+"/>
        <xs:element name="b" type="xs:int" dfdl:textNumberRep="zoned" dfdl:textNumberPattern="000+"/>
      </xs:sequence></xs:complexType></xs:element>"#;
    let data = b"\xF1\xF2\xD0\x6B\xF3\xF4\xC5";
    for encoding in ["IBM037", "IBM273", "ebcdic-cp-fr", "1141", "{ 'IBM273' }"] {
        let p = compile("zoned", &format!(r#"encoding="{encoding}""#), element).unwrap();
        assert_eq!(round_trip(&p, data), ["-120", "345"], "{encoding}");
    }
}

/// The value of dfdl:encoding is a name or a CCSID, which is a decimal number (spec 11).
#[test]
fn encoding_as_a_ccsid() {
    let text = |encoding: &str, data: &[u8]| {
        let p = compile("ccsid", &format!(r#"encoding="{encoding}""#), &fields(",")).unwrap();
        round_trip(&p, data)
    };
    assert_eq!(text("1208", "ż,ó".as_bytes()), ["ż", "ó"]);
    assert_eq!(text("37", b"\xC1\x6B\xC2"), ["A", "B"]);
    assert_eq!(text("850", b"\x81,\xE1"), ["ü", "ß"]);
    let error = compile("unknown", r#"encoding="ISO-2022-JP""#, &fields(",")).err().unwrap();
    assert!(error.contains("Unsupported encoding 'ISO-2022-JP'"), "{error}");
}

fn prefixed(length: u32, includes: &str) -> String {
    format!(
        r#"<xs:simpleType name="len" dfdl:lengthKind="explicit" dfdl:length="{length}"
               dfdl:textNumberPattern="{:0>1$}">
             <xs:restriction base="xs:unsignedInt"/>
           </xs:simpleType>
           <xs:element name="r"><xs:complexType><xs:sequence>
             <xs:element name="a" type="xs:string" dfdl:lengthKind="prefixed" dfdl:prefixLengthType="len"
               dfdl:prefixIncludesPrefixLength="{includes}"/>
           </xs:sequence></xs:complexType></xs:element>"#,
        0, length as usize
    )
}

/// A length prefix with dfdl:lengthUnits 'characters' does not count bytes (spec 12.3.4).
#[test]
fn length_prefix_in_characters() {
    let format = |encoding: &str| format!(r#"encoding="{encoding}" lengthUnits="characters""#);
    let p = compile("prefix", &format("UTF-8"), &prefixed(1, "no")).unwrap();
    assert_eq!(round_trip(&p, "4żółć".as_bytes()), ["żółć"]);
    let p = compile("includes", &format("UTF-8"), &prefixed(2, "yes")).unwrap();
    assert_eq!(round_trip(&p, "06żółć".as_bytes()), ["żółć"]);
    let p = compile("eucjp", &format("EUC-JP"), &prefixed(1, "no")).unwrap();
    assert_eq!(round_trip(&p, b"3\xC6\xFC\x8F\xB0\xA1x"), ["日丂x"]);
}

/// Text that is shorter than its constant length is an error if it is not padded (spec 13.2).
#[test]
fn text_shorter_than_its_length_in_characters() {
    let run = |pad: &str| {
        let element = format!(
            r#"<xs:element name="r" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="3"
                 dfdl:lengthUnits="characters" dfdl:textPadKind="{pad}" dfdl:textStringPadCharacter="."/>"#
        );
        let p = compile(pad, r#"encoding="UTF-8""#, &element).unwrap();
        p.unparse(&dfdl::from_xml("<r>ó</r>").unwrap(), &UnparseOptions::default())
    };
    assert_eq!(run("padChar").data, "ó..".as_bytes());
    let error = run("none").error.unwrap().to_string();
    assert!(error.contains("Unparse Error") && error.contains("has 1 characters"), "{error}");
}

/// dfdl:utf16Width says whether a surrogate pair is one character or two (spec 11).
#[test]
fn utf16_width() {
    let element = |length: &str| {
        format!(
            r#"<xs:element name="r"><xs:complexType><xs:sequence>
                 <xs:element name="n" type="xs:int" dfdl:lengthKind="explicit" dfdl:length="1"/>
                 <xs:element name="a" type="xs:string" dfdl:lengthKind="explicit" dfdl:length="{length}"/>
                 <xs:element name="b" type="xs:string"/>
               </xs:sequence></xs:complexType></xs:element>"#
        )
    };
    let utf16 = |text: &str| text.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<u8>>();
    let format =
        |encoding: &str, width: &str| format!(r#"encoding="{encoding}" utf16Width="{width}" lengthUnits="characters""#);
    // The length of a is a constant or an expression, and so is the encoding.
    for (length, encoding) in [("2", "UTF-16BE"), ("{ xs:unsignedInt(../n) }", "{ 'UTF-16' }")] {
        let p = compile("variable", &format(encoding, "variable"), &element(length)).unwrap();
        assert_eq!(round_trip(&p, &utf16("2😀ab")), ["2", "😀a", "b"]);
        let p = compile("fixed", &format(encoding, "fixed"), &element(length)).unwrap();
        assert_eq!(round_trip(&p, &utf16("2😀ab")), ["2", "😀", "ab"]);
    }
    let p = compile("prefix16", &format("UTF-16LE", "variable"), &prefixed(1, "no")).unwrap();
    let data: Vec<u8> = "2😀a".encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(round_trip(&p, &data), ["😀a"]);
}
