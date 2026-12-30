//! dfdl:calendarTimeZone and dfdl:calendarObserveDST (spec 13.11).

use dfdl::{Options, ParseOptions, Processor, UnparseOptions};

fn compile(name: &str, format: &str) -> Result<Processor, String> {
    let schema = format!(
        r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
  <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
  <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
    <dfdl:format ref="GeneralFormat" lengthKind="delimited" calendarPatternKind="implicit" {format}/>
  </xs:appinfo></xs:annotation>
  <xs:element name="r" type="xs:dateTime"/>
</xs:schema>"#
    );
    let path = std::env::temp_dir().join(format!("dfdl-zone-{name}-{}.dfdl.xsd", std::process::id()));
    std::fs::write(&path, schema).unwrap();
    let p = Processor::compile_file(&path, &Options::default());
    std::fs::remove_file(&path).unwrap();
    p.map_err(|e| e.to_string())
}

/// Reads the data, checks that it is written again as it was, and returns the value.
fn round_trip(p: &Processor, data: &str) -> String {
    let out = p.parse(data.as_bytes(), &ParseOptions::default());
    assert!(out.error.is_none(), "{:?}", out.error);
    let xml = dfdl::to_xml(&out.infoset);
    let back = p.unparse(&dfdl::from_xml(&xml).unwrap(), &UnparseOptions::default());
    assert!(back.error.is_none(), "{:?}", back.error);
    assert_eq!(String::from_utf8(back.data).unwrap(), data);
    xml.split(['>', '<']).nth(2).unwrap().to_string()
}

#[test]
fn iana_time_zone_with_and_without_daylight_saving_time() {
    let zone = r#"calendarTimeZone="America/New_York""#;
    let yes = compile("yes", &format!(r#"{zone} calendarObserveDST="yes""#)).unwrap();
    assert_eq!(round_trip(&yes, "2026-01-15T12:00:00"), "2026-01-15T12:00:00-05:00");
    assert_eq!(round_trip(&yes, "2026-07-15T12:00:00"), "2026-07-15T12:00:00-04:00");
    let no = compile("no", &format!(r#"{zone} calendarObserveDST="no""#)).unwrap();
    assert_eq!(round_trip(&no, "2026-07-15T12:00:00"), "2026-07-15T12:00:00-05:00");
}

#[test]
fn unknown_time_zone() {
    let e = compile("unknown", r#"calendarTimeZone="America/New_Yrok""#).err().unwrap();
    assert!(e.contains("Invalid dfdl:calendarTimeZone 'America/New_Yrok'"), "{e}");
}
