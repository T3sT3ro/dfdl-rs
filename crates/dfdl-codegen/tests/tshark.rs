//! Dissects captures with `tshark` and generated dissectors, and compares the fields with the
//! infosets of `dfdl parse`. These tests need `tshark`, so run them with `-- --ignored`.

use dfdl::{Blobs, FileBlobs, Infoset, Options as CompileOptions, ParseOptions, Processor};
use dfdl_codegen::wireshark::{Options, generate};
use dfdl_core::infoset::{Node, NodeId};
use dfdl_core::{PrimType, Value};
use dfdl_ir::{ElementId, Length};
use dfdl_tdml::Runner;
use dfdl_tdml::run::find_files;
use dfdl_tdml::suite::Suite;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

const NAME: &str = "dfdl-test";
/// The link types LINKTYPE_USER0 and LINKTYPE_IPV4.
const USER0: u32 = 147;
const IPV4: u32 = 228;
/// The ports of the client and of the server. If a dissector that is part of Wireshark uses one of
/// them, Wireshark can call that dissector instead.
const CLIENT: u16 = 61234;
const PORT: u16 = 47000;

/// A test case: its name and its data.
type Case = (String, Vec<u8>);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// An item of the tree in Wireshark.
#[derive(Debug)]
struct Field {
    name: String,
    /// The value as Wireshark shows it, and the text of the item in the tree.
    show: String,
    label: String,
    /// The bytes of the item.
    from: u64,
    size: u64,
}

/// A capture file with one packet for each item of `packets`.
fn capture(link_type: u32, packets: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut words = |list: &[u32]| list.iter().for_each(|w| out.extend(w.to_be_bytes()));
    words(&[0xA1B2_C3D4, 0x0002_0004, 0, 0, 262_144, link_type]);
    for (i, p) in packets.iter().enumerate() {
        for w in [i as u32, 0, p.len() as u32, p.len() as u32] {
            out.extend(w.to_be_bytes());
        }
        out.extend(p);
    }
    out
}

fn ip_packet(protocol: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x45, 0];
    out.extend((20 + payload.len() as u16).to_be_bytes());
    out.extend([0, 0, 0, 0, 64, protocol, 0, 0, 10, 0, 0, 1, 10, 0, 0, 2]);
    out.extend(payload);
    out
}

fn udp_packet(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for w in [CLIENT, PORT, 8 + data.len() as u16, 0] {
        out.extend(w.to_be_bytes());
    }
    out.extend(data);
    ip_packet(17, &out)
}

fn tcp_packet(sequence: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(CLIENT.to_be_bytes());
    out.extend(PORT.to_be_bytes());
    out.extend(sequence.to_be_bytes());
    // The acknowledgement, the length of the header, the flags PSH and ACK, and the window.
    out.extend([0, 0, 0, 1, 0x50, 0x18, 0x20, 0, 0, 0, 0, 0]);
    out.extend(data);
    ip_packet(6, &out)
}

/// Runs tshark. Returns the fields of each message of the protocol, in the order of the tree.
fn dissect(name: &str, lua: &str, capture: &[u8]) -> Result<Vec<Vec<Field>>, String> {
    // On new versions of Ubuntu, AppArmor does not let tshark read files in the home folder.
    let dir = std::env::temp_dir().join("dfdl-tshark").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let (script, packets) = (dir.join("dissector.lua"), dir.join("packets.pcap"));
    std::fs::write(&script, lua).unwrap();
    std::fs::write(&packets, capture).unwrap();
    let out = Command::new("tshark")
        .env("HOME", &dir)
        .arg("-X")
        .arg(format!("lua_script:{}", script.display()))
        .args(["-T", "pdml", "-r"])
        .arg(&packets)
        .output()
        .expect("tshark can run");
    let (xml, messages) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !out.status.success() || messages.contains("Lua") {
        return Err(format!("{name}: {messages}"));
    }
    if let Some(i) = xml.find("Lua Error") {
        return Err(format!("{name}: {}", xml[i..].lines().next().unwrap_or_default()));
    }
    let doc = roxmltree::Document::parse(&xml).map_err(|e| format!("{name}: {e}"))?;
    let protocols = doc.descendants().filter(|n| n.has_tag_name("proto") && n.attribute("name") == Some(NAME));
    let messages = protocols
        .map(|p| {
            let mut fields = Vec::new();
            for f in p.descendants().filter(|n| n.has_tag_name("field")) {
                let text = |a: &str| f.attribute(a).unwrap_or_default().to_string();
                let number = |a: &str| text(a).parse().unwrap_or(0);
                fields.push(Field {
                    name: text("name"),
                    show: text("show"),
                    label: text("showname"),
                    from: number("pos"),
                    size: number("size"),
                });
            }
            fields
        })
        .collect();
    Ok(messages)
}

/// The elements of an infoset below the root, with the length prefixes that only the dissector
/// shows, in the order of the tree.
fn elements<'a>(p: &Processor, infoset: &'a Infoset, id: NodeId, out: &mut Vec<Option<&'a Node>>) {
    let node = infoset.node(id);
    if infoset.root() != Some(id) || node.prim.is_some() {
        out.push(Some(node));
    }
    if matches!(p.schema().element(ElementId(node.decl)).length, Length::Prefixed { .. }) {
        out.push(None);
    }
    node.children.iter().for_each(|c| elements(p, infoset, *c, out));
}

fn compare(p: &Processor, infoset: &Infoset, fields: &[Field], with_ranges: bool) -> Result<(), String> {
    let mut expected = Vec::new();
    elements(p, infoset, infoset.root().unwrap(), &mut expected);
    let is_expert = |f: &Field| f.name.starts_with("_ws.expert") || f.name.contains(".expert.");
    let found: Vec<&Field> = fields.iter().filter(|f| !is_expert(f)).collect();
    if found.len() != expected.len() {
        return Err(format!("{} elements, but the fields are {found:#?}", expected.len()));
    }
    for (node, field) in expected.iter().zip(found) {
        let Some(node) = node else { continue };
        let difference = |what: &str| Err(format!("{}: {what} in {field:?}, expected {node:?}", node.name.local));
        if node.nilled {
            if ![&field.show, &field.label].contains(&&format!("{}: nil", node.name.local)) {
                return difference("no nil");
            }
            continue;
        }
        let last = field.name.rsplit('.').next().unwrap_or_default();
        if !last.starts_with(&node.name.local) {
            return difference("another name");
        }
        if node.value.as_ref().is_some_and(|v| !shows(v, &field.show)) {
            return difference("another value");
        }
        let range = if node.prim == Some(PrimType::HexBinary) { node.content_range } else { node.data_range };
        let is_calculated = p.schema().element(ElementId(node.decl)).input_value_calc.is_some();
        if let Some((from, to)) = range
            && with_ranges
            && !is_calculated
        {
            // The bytes of a value that does not start and end at a byte are in another buffer.
            let is_copy = node.prim == Some(PrimType::HexBinary) && (from % 8 != 0 || to % 8 != 0);
            let bytes = (from / 8, to.div_ceil(8) - from / 8);
            if !is_copy && bytes.1 > 0 && (field.from, field.size) != bytes {
                return difference("other bytes");
            }
        }
    }
    Ok(())
}

/// True if Wireshark shows the value as `show`.
fn shows(value: &Value, show: &str) -> bool {
    let close =
        |v: f64, e: f64| show.parse::<f64>().is_ok_and(|s| (s - v).abs() <= v.abs() * e || s == v || v.is_nan());
    match value {
        Value::Boolean(b) => matches!((b, show), (true, "1" | "True") | (false, "0" | "False")),
        Value::Float(f) => close(f64::from(*f), 1e-5),
        Value::Double(d) => close(*d, 1e-5),
        Value::HexBinary(b) => {
            let digits: String = b.iter().map(|b| format!("{b:02x}")).collect();
            let shown = show.replace(':', "").to_lowercase();
            // Wireshark shortens long values.
            match shown.find(['…', '.']) {
                Some(end) => digits.starts_with(&shown[..end]),
                None => digits == shown,
            }
        }
        // Wireshark writes special characters as escape sequences.
        Value::String(s) if s.contains(|c: char| c.is_control() || "\\\"\u{FFFD}".contains(c)) => true,
        // The bytes of a blob are not in the infoset.
        Value::AnyUri(_) => true,
        v => v.to_canonical_string() == show,
    }
}

/// Dissects the data of test cases as captures that contain only the protocol.
fn compare_packets(name: &str, p: &Processor, cases: &[Case]) -> Vec<String> {
    let options = Options { name: Some(NAME.into()), user_link: Some(0), ..Default::default() };
    // The generator does not support every schema.
    let Ok(lua) = generate(p.schema(), p.root(), &options) else { return Vec::new() };
    let data: Vec<Vec<u8>> = cases.iter().map(|(_, d)| d.clone()).collect();
    let messages = match dissect(name, &lua, &capture(USER0, &data)) {
        Ok(m) => m,
        Err(e) => return vec![e],
    };
    if messages.len() != cases.len() {
        return vec![format!("{name}: {} messages in {} packets", messages.len(), cases.len())];
    }
    let blobs = Path::new(env!("CARGO_TARGET_TMPDIR")).join("blobs");
    let options = ParseOptions { blobs: Blobs(Some(Arc::new(FileBlobs::new(blobs)))), ..Default::default() };
    let mut differences = Vec::new();
    for ((case, data), fields) in cases.iter().zip(messages) {
        let expected = p.parse(data, &options);
        let is_malformed = fields.iter().any(|f| f.name.ends_with(".expert.malformed"));
        let result = match &expected.error {
            Some(e) if !is_malformed => Err(format!("no error in Wireshark, expected {e}")),
            Some(_) => Ok(()),
            None if is_malformed => Err(format!("an error in Wireshark: {fields:#?}")),
            None => compare(p, &expected.infoset, &fields, true),
        };
        differences.extend(result.err().map(|m| format!("{name}, {case}: {m}")));
    }
    differences
}

fn compile(schema: &Path) -> Processor {
    Processor::compile_file(schema, &CompileOptions::default()).unwrap_or_else(|e| panic!("{e:?}"))
}

#[test]
#[ignore = "needs tshark"]
fn types_and_formats() {
    let runner = Runner::new(vec![]);
    let mut files = find_files(&root().join("formats")).unwrap();
    files.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/types/types.tdml"));
    let queue = Mutex::new(files.iter());
    let differences = Mutex::new(Vec::new());
    let work = || {
        loop {
            let Some(path) = queue.lock().unwrap().next() else { break };
            let suite = Suite::load(path).unwrap();
            let mut schemas: Vec<(Arc<Processor>, Vec<Case>)> = Vec::new();
            runner.parser_inputs(&suite, &mut |case, p, data| {
                // A packet has at most 256 KiB.
                if data.bytes.is_empty() || data.bytes.len() > 262_144 {
                    return;
                }
                let case = (case.to_string(), data.bytes.clone());
                match schemas.iter_mut().find(|(q, _)| Arc::ptr_eq(p, q)) {
                    Some((_, cases)) => cases.push(case),
                    None => schemas.push((p.clone(), vec![case])),
                }
            });
            let format = path.file_stem().unwrap().to_string_lossy();
            for (i, (p, cases)) in schemas.iter().enumerate() {
                differences.lock().unwrap().extend(compare_packets(&format!("{format}-{i}"), p, cases));
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()) {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).unwrap();
        }
    });
    let differences = differences.into_inner().unwrap();
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

/// Messages in UDP datagrams, and in a TCP stream whose segments do not end where the messages
/// end.
#[test]
#[ignore = "needs tshark"]
fn udp_and_tcp() {
    let p = compile(&root().join("examples/readings/readings.dfdl.xsd"));
    let options =
        Options { name: Some(NAME.into()), udp_ports: vec![PORT], tcp_ports: vec![PORT], ..Default::default() };
    let lua = generate(p.schema(), p.root(), &options).unwrap_or_else(|e| panic!("{e:?}"));
    let messages: [&[u8]; 4] =
        [&[1, 0, 3, 0, 21, 0xFF, 0xF9, 1, 0], &[2, 0, 0], &[3, 0, 1, 0x7F, 0xFF], &[4, 0, 2, 0x80, 0, 0, 1]];
    let check = |name: &str, packets: &[Vec<u8>]| {
        let dissected = dissect(name, &lua, &capture(IPV4, packets)).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(dissected.len(), messages.len(), "{name}: {dissected:#?}");
        for (m, fields) in messages.iter().zip(&dissected) {
            let expected = p.parse(m, &ParseOptions::default());
            compare(&p, &expected.infoset, fields, false).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    };
    check("udp", &messages.map(udp_packet));
    let stream = messages.concat();
    let mut packets = Vec::new();
    // The second segment has the end of the first message, the second one, and the start of the
    // third one.
    for (from, to) in [(0, 2), (2, 14), (14, 15), (15, stream.len())] {
        packets.push(tcp_packet(1 + from as u32, &stream[from..to]));
    }
    check("tcp", &packets);
}
