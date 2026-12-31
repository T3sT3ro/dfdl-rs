//! Runs the parsers of generated Wireshark dissectors, without Wireshark, and compares their
//! trees with the infosets of `dfdl parse`.

use dfdl::{Infoset, ParseOptions, Processor};
use dfdl_codegen::wireshark::{Options, generate};
use dfdl_core::Value;
use dfdl_core::infoset::NodeId;
use dfdl_tdml::Runner;
use dfdl_tdml::run::find_files;
use dfdl_tdml::suite::Suite;
use mlua::{Function, Lua, Table};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The results of the comparisons.
#[derive(Default)]
struct Totals {
    /// Data for which the dissector and the interpreter agree: the tree, or an error of both.
    trees: usize,
    errors: usize,
    /// Data that needs a calculation that the dissector says that it cannot do.
    declined: Vec<String>,
    /// How many test cases have a schema with each unsupported feature.
    refused: BTreeMap<String, usize>,
    refused_cases: usize,
    different: Vec<String>,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

/// Compares a node of the dissector with an element of the infoset.
fn compare(node: &Table, infoset: &Infoset, id: NodeId, path: &str) -> Result<(), String> {
    let lua = |e: mlua::Error| e.to_string();
    let expected = infoset.node(id);
    let path = format!("{path}/{}", expected.name.local);
    let name: String = node.get::<Table>("e").and_then(|e| e.get("name")).map_err(lua)?;
    if name != expected.name.local {
        return Err(format!("{path}: the dissector has {name}"));
    }
    let nilled = node.get::<Option<bool>>("nilled").map_err(lua)?.unwrap_or(false);
    if nilled != expected.nilled {
        return Err(format!("{path}: nil is {nilled} in the dissector"));
    }
    let value: Option<Table> = node.get("value").map_err(lua)?;
    match (&expected.value, value) {
        (None, None) => {}
        (Some(v), Some(found)) => {
            if !same_value(v, &found).map_err(lua)? {
                let found: mlua::Value = found.get("v").map_err(lua)?;
                return Err(format!("{path}: expected {v}, but the dissector has {found:?}"));
            }
        }
        (v, found) => return Err(format!("{path}: expected the value {v:?}, but the dissector has {found:?}")),
    }
    if let Some((from, to)) = expected.data_range {
        let found: (f64, f64) = (node.get("from").map_err(lua)?, node.get("to").map_err(lua)?);
        if found != (from as f64, to as f64) {
            return Err(format!("{path}: expected bits {from} to {to}, but the dissector has {found:?}"));
        }
    }
    let kids: Vec<Table> = node.get("kids").map_err(lua)?;
    if kids.len() != expected.children.len() {
        return Err(format!("{path}: {} children, but {} in the dissector", expected.children.len(), kids.len()));
    }
    kids.iter().zip(&expected.children).try_for_each(|(k, c)| compare(k, infoset, *c, &path))
}

fn same_value(expected: &Value, found: &Table) -> mlua::Result<bool> {
    let kind: String = found.get("k")?;
    let text = || -> mlua::Result<Vec<u8>> { Ok(found.get::<mlua::LuaString>("v")?.as_bytes().to_vec()) };
    let number = || found.get::<f64>("v");
    Ok(match expected {
        // The interpreter writes these bytes to a file.
        Value::AnyUri(uri) if kind == "hex" => {
            let path = uri.strip_prefix("file://").expect("the URI of a file");
            std::fs::read(path).map_err(mlua::Error::external)? == text()?
        }
        Value::String(s) | Value::AnyUri(s) => kind == "str" && text()? == s.as_bytes(),
        Value::Boolean(b) => kind == "bool" && found.get::<bool>("v")? == *b,
        Value::HexBinary(b) => kind == "hex" && text()? == *b,
        Value::Integer(i) => {
            kind == "int"
                && match found.get::<mlua::Value>("v")? {
                    mlua::Value::String(s) => s.as_bytes() == i.to_string().as_bytes(),
                    _ => format!("{:.0}", number()?) == i.to_string(),
                }
        }
        Value::Decimal(_) => {
            let digits = expected.to_canonical_string();
            kind == "dec"
                && match found.get::<Option<String>>("s")? {
                    Some(s) => s == digits,
                    None => digits.parse::<f64>().ok() == Some(number()?),
                }
        }
        Value::Float(f) => kind == "flt" && (number()? == f64::from(*f) || f.is_nan() && number()?.is_nan()),
        Value::Double(d) => kind == "dbl" && (number()? == *d || d.is_nan() && number()?.is_nan()),
        Value::Date(_) | Value::Time(_) | Value::DateTime(_) => false,
    })
}

/// What the interpreter and the dissector agree on.
enum Outcome {
    Tree,
    Error,
    /// The dissector says that it cannot calculate a value.
    Declined(String),
}

/// Parses data with both parsers. The error is a difference between them.
fn check(p: &Processor, parser: &Function, lua: &Lua, data: &[u8]) -> Result<Outcome, String> {
    let blobs = Path::new(env!("CARGO_TARGET_TMPDIR")).join("blobs");
    let blobs = dfdl::Blobs(Some(Arc::new(dfdl::FileBlobs::new(blobs))));
    let expected = p.parse(data, &ParseOptions { blobs, ..Default::default() });
    let data = lua.create_string(data).map_err(|e| e.to_string())?;
    let (state, error): (Table, Option<Table>) = parser.call(data).map_err(|e| e.to_string())?;
    let message = error.map(|e| e.get::<String>("message").unwrap_or_else(|e| e.to_string()));
    match (&expected.error, message) {
        (_, Some(m)) if m.starts_with("This dissector ") => Ok(Outcome::Declined(m)),
        (Some(_), Some(m)) if !m.starts_with("Error in the dissector") => Ok(Outcome::Error),
        (None, None) => {
            let end: f64 = state.get("pos").map_err(|e| e.to_string())?;
            if end != expected.bits_consumed as f64 {
                return Err(format!("the parse ends at bit {}, but in the dissector at {end}", expected.bits_consumed));
            }
            let root: Table = state.get("root").map_err(|e| e.to_string())?;
            compare(&root, &expected.infoset, expected.infoset.root().expect("a root"), "").map(|()| Outcome::Tree)
        }
        (None, Some(m)) => Err(format!("the dissector has the error: {m}")),
        (Some(e), None) => Err(format!("the dissector has no error: {}", e.message)),
        (_, Some(m)) => Err(m),
    }
}

/// Compares the dissectors with the interpreter for all parser test cases in `dir`.
fn compare_suites(runner: &Runner, dir: &Path) -> Totals {
    let files = find_files(dir).unwrap();
    let queue = Mutex::new(files.iter());
    let totals = Mutex::new(Totals::default());
    let work = || {
        loop {
            let Some(path) = queue.lock().unwrap().next() else { break };
            let Ok(suite) = Suite::load(path) else { continue };
            compare_suite(runner, &suite, &totals);
        }
    };
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).unwrap();
        }
    });
    totals.into_inner().unwrap()
}

fn compare_suite(runner: &Runner, suite: &Suite, totals: &Mutex<Totals>) {
    let lua = Lua::new();
    // The parser of each schema, or the features that the generator does not support.
    let mut parsers: HashMap<*const Processor, Result<Function, Vec<String>>> = HashMap::new();
    // The processors stay in memory, so that each has its own address.
    let mut processors = Vec::new();
    runner.parser_inputs(suite, &mut |name, p, data| {
        let parser = parsers.entry(Arc::as_ptr(p)).or_insert_with(|| {
            processors.push(p.clone());
            let source = generate(p.schema(), p.root(), &Options::default());
            let source = source.map_err(|d| d.0.iter().map(|d| d.message.clone()).collect::<Vec<_>>())?;
            Ok(lua.load(source).eval().unwrap_or_else(|e| panic!("{name}: {e}")))
        });
        let result = parser.as_ref().map(|f| check(p, f, &lua, &data.bytes));
        let case = || format!("{} {name}", suite.path.file_name().unwrap().to_string_lossy());
        let mut t = totals.lock().unwrap();
        match result {
            Ok(Ok(Outcome::Tree)) => t.trees += 1,
            Ok(Ok(Outcome::Error)) => t.errors += 1,
            Ok(Ok(Outcome::Declined(m))) => t.declined.push(format!("{}: {m}", case())),
            Ok(Err(m)) => t.different.push(format!("{}: {m}", case())),
            Err(features) => {
                t.refused_cases += 1;
                for f in features {
                    let f = f.split(" in the expression '").next().unwrap_or_default();
                    *t.refused.entry(f.to_string()).or_default() += 1;
                }
            }
        }
    });
}

fn report(t: &Totals) -> String {
    let mut refused: Vec<_> = t.refused.iter().collect();
    refused.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
    let refused: Vec<String> = refused.iter().map(|(f, n)| format!("{n:5} {f}")).collect();
    format!(
        "{} equal trees, {} equal errors, {} declined, {} refused\n{}\ndeclined:\n{}\ndifferent ({}):\n{}",
        t.trees,
        t.errors,
        t.declined.len(),
        t.refused_cases,
        refused.join("\n"),
        t.declined.join("\n"),
        t.different.len(),
        t.different.join("\n")
    )
}

/// Fails if there are differences, or if fewer data give the same tree than before.
fn check_totals(t: &Totals, trees: usize) {
    println!("{}", report(t));
    assert!(t.different.is_empty() && t.trees >= trees, "at least {trees} equal trees expected, but: {}", report(t));
}

#[test]
fn daffodil_suites() {
    let resources = root().join("conformance/daffodil/resources");
    check_totals(&compare_suites(&Runner::new(vec![resources.clone()]), &resources), 963);
}

#[test]
fn formats() {
    check_totals(&compare_suites(&Runner::new(vec![]), &root().join("formats")), 39);
}

#[test]
fn every_field_type() {
    let t = compare_suites(&Runner::new(vec![]), &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/types"));
    check_totals(&t, 1);
    assert_eq!((t.errors, t.refused_cases), (1, 0), "{}", report(&t));
}
