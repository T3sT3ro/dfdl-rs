//! JSON infosets: parse, write JSON, read it back and unparse; and parsing a stream of
//! records from a start position.

use dfdl::{Options, ParseOptions, Processor, UnparseOptions};
use std::path::Path;

fn example(name: &str) -> (Processor, Vec<u8>) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples").join(name);
    let p = Processor::compile_file(&dir.join(format!("{name}.dfdl.xsd")), &Options::default()).unwrap();
    let data = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .find(|e| !e.file_name().to_string_lossy().ends_with(".xsd"))
        .map(|e| std::fs::read(e.path()).unwrap())
        .unwrap();
    (p, data)
}

#[test]
fn json_round_trip() {
    for name in ["points", "readings"] {
        let (p, data) = example(name);
        let out = p.parse(&data, &ParseOptions::default());
        assert!(out.error.is_none(), "{name}: {:?}", out.error);
        let json = p.to_json(&out.infoset);
        let input = dfdl::from_json(&json).unwrap();
        let back = p.unparse(&input, &UnparseOptions { match_local_names: true, ..Default::default() });
        assert!(back.error.is_none(), "{name}: {:?}\n{json}", back.error);
        assert_eq!(back.data, data, "{name}");
        // Without matching local names, the namespace of the root does not match.
        assert!(p.unparse(&input, &UnparseOptions::default()).error.is_some());
    }
}

#[test]
fn json_of_points() {
    let (p, data) = example("points");
    let json = p.to_json(&p.parse(&data, &ParseOptions::default()).infoset);
    assert!(
        json.starts_with(
            "{\n  \"points\": {\n    \"point\": [\n      {\n        \"name\": \"origin\",\n        \"x\": 0,"
        ),
        "{json}"
    );
}

#[test]
fn parse_from_a_start_position() {
    let (p, data) = example("points");
    let first = p.parse(&data, &ParseOptions::default());
    let twice = [data.clone(), data.clone()].concat();
    let second = p.parse(&twice, &ParseOptions { start_bit: first.bits_consumed, ..Default::default() });
    assert!(second.error.is_none(), "{:?}", second.error);
    assert_eq!(second.bits_consumed, twice.len() as u64 * 8);
    assert_eq!(p.to_xml(&second.infoset).unwrap(), p.to_xml(&first.infoset).unwrap());
}
