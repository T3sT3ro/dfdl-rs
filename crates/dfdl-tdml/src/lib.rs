//! A runner for TDML (Test Data Markup Language) files, the test format of Apache Daffodil.
//!
//! Parser and unparser test cases run, with the round trips that they ask for. Expected
//! errors match as case-insensitive substrings of the diagnostics, as in Daffodil.

pub mod compare;
pub mod document;
pub mod suite;

use dfdl::{
    CompileOptions, Diagnostic, FileResolver, Infoset, ParseOptions, Processor, SchemaResolver, UnparseOptions,
    UnparseOutcome, ValidationMode,
};
use dfdl_core::xml::XmlDocument;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use suite::{Config, ENode, RoundTrip, Suite, TestCase, TestKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Status {
    Pass,
    Fail,
    Skip,
}

#[derive(Clone, Debug)]
pub struct TestResult {
    pub name: String,
    pub status: Status,
    /// Why the test failed or was skipped.
    pub message: String,
}

pub struct Runner {
    resolver: FileResolver,
}

type Compiled = Result<Arc<Processor>, Vec<Diagnostic>>;

/// Compiled schemas by model, root and configuration.
type Cache = HashMap<(Option<String>, Option<String>, Option<String>), Compiled>;

impl Runner {
    /// `resource_roots` are the directories that absolute and classpath-like schema
    /// locations resolve against.
    pub fn new(resource_roots: Vec<PathBuf>) -> Self {
        Runner { resolver: FileResolver::new(resource_roots) }
    }

    /// Runs the test cases of a suite whose names `filter` accepts.
    pub fn run(&self, suite: &Suite, filter: &dyn Fn(&str) -> bool) -> Vec<TestResult> {
        let mut cache = Cache::new();
        let mut out = Vec::new();
        for t in suite.tests.iter().filter(|t| filter(&t.name)) {
            let r = catch_unwind(AssertUnwindSafe(|| self.run_test(suite, t, &mut cache)));
            let (status, message) = match r {
                Ok(r) => r,
                Err(p) => {
                    let m =
                        p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()));
                    (Status::Fail, format!("panic: {}", m.unwrap_or_default()))
                }
            };
            out.push(TestResult { name: t.name.clone(), status, message });
        }
        out
    }

    fn config(&self, suite: &Suite, t: &TestCase) -> Result<Config, String> {
        let Some(name) = &t.config else { return Ok(Config::default()) };
        if let Some(c) = suite.configs.get(name) {
            return Ok(c.clone());
        }
        let base = suite.path.to_string_lossy();
        let path = self.resolver.locate(name, Some(&base)).ok_or_else(|| format!("Config '{name}' was not found"))?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let doc = roxmltree::Document::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(suite::read_config(doc.root_element()))
    }

    fn compile(&self, suite: &Suite, t: &TestCase, config: &Config) -> Result<Compiled, String> {
        let model = t
            .model
            .as_deref()
            .or_else(|| (suite.schemas.len() == 1).then(|| suite.schemas.keys().next().unwrap().as_str()));
        let model = model.ok_or("The test case has no model")?;
        let doc: Arc<XmlDocument> = match suite.schemas.get(model) {
            Some(s) => Arc::new(dfdl_xml::read_document(&s.text, &s.uri)?),
            None => {
                let base = suite.path.to_string_lossy();
                self.resolver.resolve(model, Some(&base))?
            }
        };
        let mut opts = CompileOptions { root: t.root.clone().map(|r| (t.root_ns.clone(), r)), ..Default::default() };
        opts.tunables = config.tunables.clone();
        if let Some(p) = config.unqualified_path_step_policy {
            opts.unqualified_path_step_policy = p;
        }
        Ok(Processor::compile(&self.resolver, doc, opts).map(Arc::new).map_err(|d| d.0))
    }

    fn run_test(&self, suite: &Suite, t: &TestCase, cache: &mut Cache) -> (Status, String) {
        if !t.implementations.iter().any(|i| i == "daffodil") {
            return (Status::Skip, "the test case is not for Daffodil".into());
        }
        let config = match self.config(suite, t) {
            Ok(c) => c,
            Err(m) => return (Status::Fail, m),
        };
        let key = (t.model.clone(), t.root.clone(), t.config.clone());
        if !cache.contains_key(&key) {
            match self.compile(suite, t, &config) {
                Ok(c) => {
                    cache.insert(key.clone(), c);
                }
                Err(m) => return (Status::Fail, format!("cannot load the schema: {m}")),
            }
        }
        let processor = match &cache[&key] {
            Ok(p) => p.clone(),
            Err(diags) => return expect_errors(t, diags, "schema compilation failed"),
        };
        let dir = suite.path.parent().unwrap_or(Path::new("."));
        let variables: Vec<dfdl_runtime::ExternalVariable> = config
            .variables
            .iter()
            .map(|(ns, local, value)| dfdl_runtime::ExternalVariable {
                ns: ns.clone(),
                local: local.clone(),
                value: value.clone(),
            })
            .collect();
        let validation = match t.validation.as_str() {
            "on" => ValidationMode::Full,
            "limited" => ValidationMode::Limited,
            _ => ValidationMode::Off,
        };
        let opts = ParseOptions { validation, variables };
        if t.kind == TestKind::Unparser {
            return unparse_test(t, &processor, &opts, dir);
        }
        let data = match t.document.as_deref().map(|p| document::build(p, dir)) {
            Some(Ok(d)) => d,
            Some(Err(m)) => return (Status::Fail, format!("bad test document: {m}")),
            None => return (Status::Fail, "the test case has no document".into()),
        };
        let out = processor.parse_bits(&data.bytes, data.bit_len, &opts);
        let mut diags: Vec<Diagnostic> = processor.warnings().to_vec();
        diags.extend(out.diagnostics.iter().cloned());
        if let Some(e) = &out.error {
            diags.push(e.clone());
            return expect_errors(t, &diags, "parse failed");
        }
        if out.bits_consumed < data.bit_len {
            let left = data.bit_len - out.bits_consumed;
            diags.push(Diagnostic::parse_error(format!(
                "Left over data. Consumed {} bit(s) with at least {left} bit(s) remaining.",
                out.bits_consumed
            )));
            return expect_errors(t, &diags, "parse left data over");
        }
        if !t.errors.is_empty() {
            return (Status::Fail, format!("expected errors {:?}, but the parse succeeded", t.errors));
        }
        if !t.validation_errors.is_empty() {
            let r = match_strings(&t.validation_errors, &diags);
            if let Err(m) = r {
                return (Status::Fail, format!("validation errors do not match: {m}"));
            }
        }
        let expected = match &t.infoset {
            Some(Ok(e)) => {
                if let Err(m) = compare::compare(&out.infoset, e) {
                    return (Status::Fail, m);
                }
                Some(e)
            }
            Some(Err(m)) => return (Status::Fail, format!("bad expected infoset: {m}")),
            None => None,
        };
        match round_trip_parsed(t.round_trip, &processor, &out.infoset, &data, expected, &opts) {
            Ok(()) => (Status::Pass, String::new()),
            Err(m) => (Status::Fail, format!("round trip: {m}")),
        }
    }
}

/// The round trip of a parser test case whose parse passed.
fn round_trip_parsed(
    rt: RoundTrip,
    processor: &Processor,
    infoset: &Infoset,
    data: &document::Data,
    expected: Option<&ENode>,
    opts: &ParseOptions,
) -> Result<(), String> {
    if rt == RoundTrip::None {
        return Ok(());
    }
    let first = unparse(processor, infoset, opts)?;
    if rt == RoundTrip::OnePass {
        return data_mismatch(&first.data, first.bit_len, &data.bytes, data.bit_len).map_or(Ok(()), Err);
    }
    let again = reparse(processor, &first.data, first.bit_len, opts)?;
    if let Some(e) = expected {
        compare::compare(&again, e).map_err(|m| format!("reparse: {m}"))?;
    }
    if rt == RoundTrip::ThreePass {
        let second = unparse(processor, &again, opts)?;
        if let Some(m) = data_mismatch(&second.data, second.bit_len, &first.data, first.bit_len) {
            return Err(format!("second unparse: {m}"));
        }
    }
    Ok(())
}

/// Unparses the visible part of a parsed infoset.
fn unparse(processor: &Processor, infoset: &Infoset, opts: &ParseOptions) -> Result<UnparseOutcome, String> {
    let root = infoset.root().ok_or("the parse produced no infoset")?;
    let out = processor.unparse(&infoset.to_input(root), &UnparseOptions { variables: opts.variables.clone() });
    match &out.error {
        Some(e) => Err(format!("unparse failed: {e}")),
        None => Ok(out),
    }
}

/// Parses data of a round trip, which must be used to the end.
fn reparse(processor: &Processor, data: &[u8], bit_len: u64, opts: &ParseOptions) -> Result<Infoset, String> {
    let out = processor.parse_bits(data, bit_len, opts);
    if let Some(e) = &out.error {
        return Err(format!("reparse failed: {e}"));
    }
    if out.bits_consumed < bit_len {
        return Err(format!("reparse left {} of {bit_len} bits over", bit_len - out.bits_consumed));
    }
    Ok(out.infoset)
}

/// Unparses the infoset of an unparser test case and compares the data with its document.
fn unparse_test(t: &TestCase, processor: &Processor, opts: &ParseOptions, dir: &Path) -> (Status, String) {
    let infoset = match &t.infoset {
        Some(Ok(e)) => e,
        Some(Err(m)) => return (Status::Fail, format!("bad infoset: {m}")),
        None => return (Status::Fail, "the test case has no infoset".into()),
    };
    let out = processor.unparse(&infoset.to_input(), &UnparseOptions { variables: opts.variables.clone() });
    let mut diags: Vec<Diagnostic> = processor.warnings().to_vec();
    diags.extend(out.diagnostics.iter().cloned());
    if let Some(e) = &out.error {
        diags.push(e.clone());
        return expect_errors(t, &diags, "unparse failed");
    }
    let expected = match t.document.as_deref().map(|p| document::build(p, dir)) {
        Some(Ok(d)) => d,
        Some(Err(m)) => return (Status::Fail, format!("bad test document: {m}")),
        None if !t.errors.is_empty() => {
            return (Status::Fail, format!("expected errors {:?}, but the unparse succeeded", t.errors));
        }
        None => return (Status::Fail, "the test case has no document".into()),
    };
    let mismatch = data_mismatch(&out.data, out.bit_len, &expected.bytes, expected.bit_len);
    // Tests of the TDML runner itself expect the error that a data mismatch reports.
    match (mismatch, t.errors.is_empty()) {
        // The round trip parses the unparsed data, which may end inside a byte, and compares
        // the infoset with the original.
        (None, true) if t.round_trip != RoundTrip::None => {
            match reparse(processor, &out.data, out.bit_len, opts)
                .and_then(|i| compare::compare(&i, infoset).map_err(|m| format!("reparse: {m}")))
            {
                Ok(()) => (Status::Pass, String::new()),
                Err(m) => (Status::Fail, format!("round trip: {m}")),
            }
        }
        (None, true) => (Status::Pass, String::new()),
        (None, false) => (Status::Fail, format!("expected errors {:?}, but the unparse succeeded", t.errors)),
        (Some(m), true) => (Status::Fail, m),
        (Some(m), false) => {
            let d = Diagnostic::new(dfdl_core::DiagKind::UnparseError, m);
            match match_strings(&t.errors, &[d]) {
                Ok(()) => (Status::Pass, String::new()),
                Err(m) => (Status::Fail, format!("wrong error: {m}")),
            }
        }
    }
}

/// Describes how unparsed data differs from the expected data, in the words of Daffodil's
/// TDML runner. Like Daffodil, compares whole bytes unless the expected data ends inside a
/// byte.
fn data_mismatch(data: &[u8], bit_len: u64, expected: &[u8], expected_bits: u64) -> Option<String> {
    let bits = if expected_bits.is_multiple_of(8) { bit_len.div_ceil(8) * 8 } else { bit_len };
    if bits == expected_bits && data == expected {
        return None;
    }
    let text = |d: &[u8]| String::from_utf8_lossy(d).into_owned();
    if data.len() != expected.len() {
        return Some(format!(
            "TDML Error: output data length {} for '{}' doesn't match expected length {} for '{}' \
             (expected {} bits {}, got {} bits {})",
            data.len(),
            text(data),
            expected.len(),
            text(expected),
            expected_bits,
            hex(expected),
            bit_len,
            hex(data)
        ));
    }
    let at = data.iter().zip(expected).position(|(a, b)| a != b).unwrap_or(data.len());
    Some(format!(
        "TDML Error: data differs at byte {at}. Expected '{}' Actual was '{}' (expected {} bits {}, got {} bits {})",
        text(expected),
        text(data),
        expected_bits,
        hex(expected),
        bit_len,
        hex(data)
    ))
}

/// The first bytes of data in hexadecimal, for messages.
fn hex(data: &[u8]) -> String {
    let mut s: String = data.iter().take(64).map(|b| format!("{b:02X}")).collect();
    if data.len() > 64 {
        s.push_str("...");
    }
    s
}

/// Checks that each expected string occurs in some diagnostic, ignoring case.
fn match_strings(expected: &[String], diags: &[Diagnostic]) -> Result<(), String> {
    let all: Vec<String> = diags.iter().map(|d| d.to_string().to_lowercase()).collect();
    for e in expected {
        let e = e.trim().to_lowercase();
        if !all.iter().any(|d| d.contains(&e)) {
            return Err(format!("'{e}' not found in: {}", all.join(" | ")));
        }
    }
    Ok(())
}

/// Checks that no expected string occurs in any diagnostic, ignoring case.
fn no_strings(expected: &[String], diags: &[Diagnostic]) -> Result<(), String> {
    let all: Vec<String> = diags.iter().map(|d| d.to_string().to_lowercase()).collect();
    match expected.iter().map(|e| e.trim().to_lowercase()).find(|e| all.iter().any(|d| d.contains(e))) {
        Some(e) => Err(format!("'{e}' must not occur in: {}", all.join(" | "))),
        None => Ok(()),
    }
}

fn expect_errors(t: &TestCase, diags: &[Diagnostic], what: &str) -> (Status, String) {
    let errors: Vec<&Diagnostic> = diags.iter().filter(|d| d.kind.is_error()).collect();
    if t.errors.is_empty() {
        let msg = errors.first().map(|d| d.to_string()).unwrap_or_default();
        return (Status::Fail, format!("{what}: {msg}"));
    }
    let errs: Vec<Diagnostic> = errors.into_iter().cloned().collect();
    if t.errors_match_none {
        return match no_strings(&t.errors, &errs) {
            Ok(()) => (Status::Pass, String::new()),
            Err(m) => (Status::Fail, format!("wrong error: {m}")),
        };
    }
    match match_strings(&t.errors, &errs) {
        Ok(()) => (Status::Pass, String::new()),
        Err(m) => (Status::Fail, format!("wrong error: {m}")),
    }
}
