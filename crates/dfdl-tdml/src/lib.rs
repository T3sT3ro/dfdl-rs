//! A runner for TDML (Test Data Markup Language) files, the test format of Apache Daffodil.
//!
//! Parser and unparser test cases run, with the round trips that they ask for. Expected
//! errors match as case-insensitive substrings of the diagnostics, as in Daffodil. When
//! only the kind of error matches, the result is [`Status::Wording`].

pub mod blobs;
pub mod compare;
pub mod document;
pub mod run;
pub mod suite;

use dfdl::{
    ChainResolver, CompileOptions, Diagnostic, EmbeddedResolver, FileResolver, Functions, Infoset, InputElement,
    Layers, ParseOptions, Processor, SchemaResolver, UnparseOptions, UnparseOutcome, ValidationMode,
};
pub use dfdl::{Profile, Rules};
use dfdl_core::DiagKind;
use dfdl_core::xml::XmlDocument;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use suite::{Config, ENode, RoundTrip, Suite, TestCase, TestKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Status {
    Pass,
    /// The test case expects an error, and an error of the same kind occurred, which shares
    /// most of the words of the expected text, but not the text itself. It counts as passing:
    /// error messages are not part of the spec.
    Wording,
    Fail,
    Skip,
}

impl Status {
    pub fn passed(self) -> bool {
        matches!(self, Status::Pass | Status::Wording)
    }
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
    /// The schemas of the extensions, after the files.
    extensions: EmbeddedResolver,
    layers: Layers,
    functions: Functions,
    charsets: dfdl::Charsets,
    rules: dfdl::Rules,
    blobs: Arc<blobs::TestBlobs>,
}

type Compiled = Result<Arc<Processor>, Vec<Diagnostic>>;

/// Compiled schemas by model, root and configuration.
type Cache = HashMap<(Option<String>, Option<String>, Option<String>), Compiled>;

impl Runner {
    /// `resource_roots` are the directories that absolute and classpath-like schema
    /// locations resolve against.
    pub fn new(resource_roots: Vec<PathBuf>) -> Self {
        Runner {
            blobs: Arc::new(blobs::TestBlobs::new(resource_roots.clone())),
            resolver: FileResolver::new(resource_roots),
            extensions: dfdl::extension_schemas(),
            layers: dfdl::extension_layers(),
            functions: Functions::new(),
            charsets: dfdl::Charsets::default(),
            rules: dfdl::Rules::default(),
        }
    }

    /// Sets the rules that the schemas are compiled with.
    pub fn with_rules(mut self, rules: dfdl::Rules) -> Self {
        self.rules = rules;
        self
    }

    /// Adds layers that the schemas of the tests can use, besides those of the extensions.
    pub fn with_layers(mut self, layers: Layers) -> Self {
        self.layers.extend(layers);
        self
    }

    /// Adds functions that expressions in the schemas of the tests can call.
    pub fn with_functions(mut self, functions: &Functions) -> Self {
        self.functions.extend(functions);
        self
    }

    /// Sets the character sets that the schemas of the tests can use, besides the predefined
    /// ones.
    pub fn with_charsets(mut self, charsets: dfdl::Charsets) -> Self {
        self.charsets = charsets;
        self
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

    /// Calls `visit` with the name, the compiled schema and the data of each parser test case
    /// whose schema compiles, for tests that compare another parser with [`Processor::parse`].
    pub fn parser_inputs(&self, suite: &Suite, visit: &mut dyn FnMut(&str, &Arc<Processor>, &document::Data)) {
        let mut cache = Cache::new();
        for t in suite.tests.iter().filter(|t| t.kind == TestKind::Parser) {
            let Ok(config) = self.config(suite, t) else { continue };
            let key = (t.model.clone(), t.root.clone(), t.config.clone());
            let compile = || self.compile(suite, t, &config).unwrap_or_else(|m| Err(vec![Diagnostic::sde(m)]));
            let Ok(processor) = cache.entry(key).or_insert_with(compile) else { continue };
            let base = suite.path.to_string_lossy();
            let locate = |f: &str| self.resolver.locate(f, Some(&base));
            if let Some(Ok(data)) = t.document.as_deref().map(|p| document::build(p, &locate)) {
                visit(&t.name, processor, &data);
            }
        }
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
        let mut opts = CompileOptions {
            root: t.root.clone().map(|r| (t.root_ns.clone(), r)),
            layers: self.layers.clone(),
            functions: self.functions.clone(),
            charsets: self.charsets.clone(),
            ..Default::default()
        };
        opts.tunables = config.tunables.clone();
        opts.rules = self.rules;
        opts.rules.deny_warnings |= config.deny_warnings;
        if let Some(p) = config.unqualified_path_step_policy {
            opts.unqualified_path_step_policy = p;
        }
        let resolver = ChainResolver(vec![&self.resolver, &self.extensions]);
        Ok(Processor::compile(&resolver, doc, opts).map(Arc::new).map_err(|d| d.0))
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
                // A schema document that cannot be read or is not well-formed XML is a
                // Schema Definition Error.
                Err(m) => return expect_errors(t, &[Diagnostic::sde(m)], "cannot load the schema"),
            }
        }
        let processor = match &cache[&key] {
            Ok(p) => p.clone(),
            Err(diags) => return expect_errors(t, diags, "schema compilation failed"),
        };
        // Daffodil looks for a document file next to the TDML file first and then on the
        // classpath, which the resource roots stand for.
        let base = suite.path.to_string_lossy().to_string();
        let locate = |f: &str| self.resolver.locate(f, Some(&base));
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
            "off" => ValidationMode::Off,
            // Without the validator, the expected validation errors cannot be checked.
            v if !t.validation_errors.is_empty() => {
                return (Status::Skip, format!("the validator '{v}' is not available"));
            }
            _ => ValidationMode::Off,
        };
        let opts =
            ParseOptions { validation, variables, blobs: dfdl::Blobs(Some(self.blobs.clone())), ..Default::default() };
        if t.kind == TestKind::Unparser {
            return unparse_test(t, &processor, &opts, &locate);
        }
        let data = match t.document.as_deref().map(|p| document::build(p, &locate)) {
            Some(Ok(d)) => d,
            Some(Err(m)) if !t.errors.is_empty() => {
                return expect_errors(t, &[Diagnostic::sde(m)], "bad test document");
            }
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
        // The XML infoset cannot be written if a string that it holds as XML is not XML.
        let xml = match processor.to_xml(&out.infoset) {
            Ok(x) => x,
            Err(m) => {
                diags.push(Diagnostic::parse_error(m));
                return expect_errors(t, &diags, "the XML infoset cannot be written");
            }
        };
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
        let mut status = (Status::Pass, String::new());
        if !t.validation_errors.is_empty() {
            let invalid: Vec<Diagnostic> =
                diags.iter().filter(|d| d.kind == DiagKind::ValidationError).cloned().collect();
            match match_strings(&t.validation_errors, &diags) {
                Ok(()) => {}
                Err(m) if similar(&t.validation_errors, &invalid) => status = (Status::Wording, m),
                Err(m) => return (Status::Fail, format!("validation errors do not match: {m}")),
            }
        }
        let as_xml = |decl| processor.is_string_as_xml(decl);
        let expected = match &t.infoset {
            Some(Ok(e)) => {
                // With three passes, the infoset is the one of the second parse.
                if t.round_trip != RoundTrip::ThreePass
                    && let Err(m) = compare::compare(&out.infoset, e, &opts.blobs, &as_xml)
                {
                    return (Status::Fail, m);
                }
                Some(e)
            }
            Some(Err(m)) => return (Status::Fail, format!("bad expected infoset: {m}")),
            None => None,
        };
        if let Err(m) = check_json(&processor, &out.infoset, &xml) {
            return (Status::Fail, format!("JSON infoset: {m}"));
        }
        match round_trip_parsed(t.round_trip, &processor, &out.infoset, &data, expected, &opts) {
            Ok(()) => status,
            Err(m) => (Status::Fail, format!("round trip: {m}")),
        }
    }
}

/// Checks that the JSON infoset holds what the XML infoset holds, as Daffodil's runner checks
/// all of its infoset outputters: read back, both give the same elements, apart from their
/// namespaces.
fn check_json(processor: &Processor, infoset: &Infoset, xml: &str) -> Result<(), String> {
    let json = dfdl::from_json(&processor.to_json(infoset))?;
    let xml = dfdl::from_xml(xml).map_err(|m| format!("the XML infoset: {m}"))?;
    same_elements(&json, &xml, "")
}

fn same_elements(json: &InputElement, xml: &InputElement, path: &str) -> Result<(), String> {
    let path = format!("{path}/{}", xml.name.local);
    if json.name.local != xml.name.local {
        return Err(format!("{path}: the JSON infoset has {}", json.name.local));
    }
    if json.nil.is_some() != xml.nil.is_some() {
        return Err(format!("{path}: nilled in only one of the infosets"));
    }
    // The JSON infoset holds a string that the XML infoset holds as XML as a plain string.
    if let Some(x) = &xml.xml
        && json.children.is_empty()
    {
        return dfdl_xml::string_as_xml::same_xml(x, &json.text).map_err(|m| format!("{path}: {m}"));
    }
    if json.children.len() != xml.children.len() {
        return Err(format!("{path}: {} children in JSON, {} in XML", json.children.len(), xml.children.len()));
    }
    if xml.children.is_empty() && json.text != xml.text {
        return Err(format!("{path}: '{}' in JSON, '{}' in XML", json.text, xml.text));
    }
    json.children.iter().zip(&xml.children).try_for_each(|(j, x)| same_elements(j, x, &path))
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
        let as_xml = |decl| processor.is_string_as_xml(decl);
        compare::compare(&again, e, &opts.blobs, &as_xml).map_err(|m| format!("reparse: {m}"))?;
    }
    if rt == RoundTrip::ThreePass {
        let second = unparse(processor, &again, opts)?;
        if let Some(m) = data_mismatch(&second.data, second.bit_len, &first.data, first.bit_len) {
            return Err(format!("second unparse: {m}"));
        }
    }
    Ok(())
}

/// The options of the unparser that match the options of the parser.
fn unparse_options(opts: &ParseOptions) -> UnparseOptions {
    UnparseOptions { variables: opts.variables.clone(), blobs: opts.blobs.clone(), ..Default::default() }
}

/// Unparses the visible part of a parsed infoset.
fn unparse(processor: &Processor, infoset: &Infoset, opts: &ParseOptions) -> Result<UnparseOutcome, String> {
    let root = infoset.root().ok_or("the parse produced no infoset")?;
    let out = processor.unparse(&infoset.to_input(root), &unparse_options(opts));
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
fn unparse_test(
    t: &TestCase,
    processor: &Processor,
    opts: &ParseOptions,
    locate: document::Locate,
) -> (Status, String) {
    let infoset = match &t.infoset {
        Some(Ok(e)) => e,
        Some(Err(m)) => return (Status::Fail, format!("bad infoset: {m}")),
        None => return (Status::Fail, "the test case has no infoset".into()),
    };
    let out = processor.unparse(&infoset.to_input(), &unparse_options(opts));
    let mut diags: Vec<Diagnostic> = processor.warnings().to_vec();
    diags.extend(out.diagnostics.iter().cloned());
    if let Some(e) = &out.error {
        diags.push(e.clone());
        return expect_errors(t, &diags, "unparse failed");
    }
    let expected = match t.document.as_deref().map(|p| document::build(p, locate)) {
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
            let as_xml = |decl| processor.is_string_as_xml(decl);
            match reparse(processor, &out.data, out.bit_len, opts)
                .and_then(|i| compare::compare(&i, infoset, &opts.blobs, &as_xml).map_err(|m| format!("reparse: {m}")))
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
    // Control characters are escaped, so that the message does not change the terminal.
    let text = |d: &[u8]| {
        String::from_utf8_lossy(d)
            .chars()
            .map(|c| if c.is_control() { c.escape_debug().to_string() } else { c.to_string() })
            .collect::<String>()
    };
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
    let all: Vec<String> = diags.iter().map(|d| d.to_string()).collect();
    let lower: Vec<String> = all.iter().map(|d| d.to_lowercase()).collect();
    match expected.iter().map(|e| e.trim()).find(|e| !lower.iter().any(|d| d.contains(&e.to_lowercase()))) {
        Some(e) => Err(format!("'{e}' not found in: {}", all.join(" | "))),
        None => Ok(()),
    }
}

/// Checks that no expected string occurs in any diagnostic, ignoring case.
fn no_strings(expected: &[String], diags: &[Diagnostic]) -> Result<(), String> {
    let all: Vec<String> = diags.iter().map(|d| d.to_string()).collect();
    let lower: Vec<String> = all.iter().map(|d| d.to_lowercase()).collect();
    match expected.iter().map(|e| e.trim()).find(|e| lower.iter().any(|d| d.contains(&e.to_lowercase()))) {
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
        Err(m) if similar(&t.errors, &errs) => (Status::Wording, m),
        Err(m) => (Status::Fail, format!("wrong error: {m}")),
    }
}

/// The kinds of error that TDML test cases name, most specific first. Daffodil reports a
/// failed expression as an expression evaluation error inside a processing error or a
/// schema definition error.
const KINDS: [(&str, &[DiagKind]); 6] = [
    ("validation error", &[DiagKind::ValidationError]),
    (
        "expression evaluation error",
        &[
            DiagKind::ParseError,
            DiagKind::UnparseError,
            DiagKind::RuntimeSchemaDefinitionError,
            DiagKind::SchemaDefinitionError,
        ],
    ),
    ("runtime schema definition error", &[DiagKind::RuntimeSchemaDefinitionError, DiagKind::SchemaDefinitionError]),
    ("schema definition error", &[DiagKind::SchemaDefinitionError, DiagKind::RuntimeSchemaDefinitionError]),
    ("unparse error", &[DiagKind::UnparseError]),
    ("parse error", &[DiagKind::ParseError]),
];

/// Words that do not say much about the meaning of an error message.
const COMMON_WORDS: [&str; 24] = [
    "the", "and", "for", "not", "was", "with", "are", "has", "have", "but", "this", "that", "from", "into", "than",
    "must", "may", "can", "cannot", "only", "its", "when", "which", "does",
];

/// True if the errors mean the same as the expected strings: an error has the kind that the
/// strings name, if they name one, and the text is similar. When the strings name no kind,
/// they must have a significant word or a number to compare.
fn similar(expected: &[String], errors: &[Diagnostic]) -> bool {
    match same_kind(expected, errors) {
        Some(false) => false,
        Some(true) => similar_text(expected, errors, true),
        None => similar_text(expected, errors, false),
    }
}

/// True if the errors say much the same as the expected strings: at least half of the
/// significant words of the expected strings occur in the messages or schema components of
/// the errors, apart from their endings, and so does every number. Words of three characters or more count, except
/// common ones. Strings that name a kind of error, a file or a position in the data, such as
/// "byte 14", do not count, and neither do the file names and locations in the errors.
fn similar_text(expected: &[String], errors: &[Diagnostic], allow_no_words: bool) -> bool {
    let all = errors
        .iter()
        .map(|d| format!("{} {}", d.message, d.component.as_deref().unwrap_or("")).to_lowercase())
        .flat_map(|s| s.split_whitespace().map(str::to_string).collect::<Vec<_>>())
        .filter(|w| !(w.contains(".xsd") || w.contains(".tdml")))
        .collect::<Vec<_>>()
        .join(" ");
    let numbers: Vec<&str> = all.split(|c: char| !c.is_ascii_digit()).filter(|n| !n.is_empty()).collect();
    let words: Vec<String> = expected
        .iter()
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !KINDS.iter().any(|(name, _)| e == name))
        .filter(|e| !(e.ends_with(".xsd") || e.ends_with(".tdml")))
        .filter(|e| !is_data_position(e))
        .flat_map(|e| {
            e.split(|c: char| !(c.is_alphanumeric() || c == ':' || c == '_'))
                .map(|w| w.trim_matches(':').to_string())
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
        })
        .collect();
    let is_number = |w: &String| w.chars().all(|c| c.is_ascii_digit());
    if words.iter().any(|w| is_number(w) && !numbers.contains(&w.as_str())) {
        return false;
    }
    let significant: Vec<&String> =
        words.iter().filter(|w| w.chars().count() >= 3 && !COMMON_WORDS.contains(&w.as_str())).collect();
    if significant.is_empty() && !words.iter().any(is_number) {
        return allow_no_words;
    }
    let found = significant.iter().filter(|w| all.contains(stem(w))).count();
    2 * found >= significant.len()
}

/// True for a position in the data, such as "byte 14" or "bit 112".
fn is_data_position(s: &str) -> bool {
    let mut words = s.split_whitespace();
    matches!(
        (words.next(), words.next(), words.next()),
        (Some("byte" | "bit"), Some(n), None) if n.chars().all(|c| c.is_ascii_digit())
    )
}

/// A word without the ending of a plural, a past tense or a gerund, so that "elements"
/// matches "element" and "failed" matches "fails".
fn stem(w: &str) -> &str {
    for end in ["ing", "ed", "es", "s"] {
        if let Some(s) = w.strip_suffix(end)
            && s.chars().count() >= 4
        {
            return s;
        }
    }
    w
}

/// Whether an error is of each kind that the expected strings name, or `None` if they name
/// no kind. A schema definition error that is found while processing data counts as one that
/// is found while compiling the schema, and the other way round.
fn same_kind(expected: &[String], errors: &[Diagnostic]) -> Option<bool> {
    let kinds: Vec<&[DiagKind]> = expected
        .iter()
        .filter_map(|e| {
            let e = e.trim().to_lowercase();
            KINDS.iter().find(|(name, _)| e.contains(name)).map(|(_, k)| *k)
        })
        .collect();
    (!kinds.is_empty()).then(|| kinds.iter().all(|k| errors.iter().any(|d| k.contains(&d.kind))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn same_kind_with_other_text_is_wording() {
        let errs =
            [Diagnostic::new(DiagKind::RuntimeSchemaDefinitionError, "a binary xs:float must be 32 bits long, not 64")];
        let expected = strings(&["Schema Definition Error", "binary xs:float must be 32 bits. Length in bits was 64"]);
        assert!(match_strings(&expected, &errs).is_err());
        assert!(similar(&expected, &errs));
        assert!(similar(&strings(&["Binary xs:float must be 32 bits"]), &errs));
    }

    #[test]
    fn data_positions_are_not_wording() {
        let errs = [Diagnostic::new(DiagKind::ValidationError, "Element e is not valid: value '5' is too large")];
        assert!(similar(&strings(&["5", "e", "not valid", "byte 14"]), &errs));
        assert!(!similar(&strings(&["6", "e", "not valid", "byte 14"]), &errs));
    }

    #[test]
    fn other_kind_or_meaning_is_not_wording() {
        let errs = [Diagnostic::new(DiagKind::ParseError, "insufficient bits in data. needed 16 bit(s)")];
        assert!(!similar(&strings(&["Schema Definition Error"]), &errs));
        assert!(!similar(&strings(&["Parse Error", "Insufficient data", "20"]), &errs));
        assert!(!similar(&strings(&["Parse Error", "Invalid dfdl annotation", "xs:format"]), &errs));
        assert!(!similar(&strings(&["%%"]), &errs));
    }

    #[test]
    fn match_none_rejects_any_expected_string() {
        let errs = [Diagnostic::new(DiagKind::ParseError, "Assertion failed: value was 3")];
        assert!(no_strings(&strings(&["discriminator"]), &errs).is_ok());
        assert!(no_strings(&strings(&["discriminator", "ASSERTION"]), &errs).is_err());
    }
}
