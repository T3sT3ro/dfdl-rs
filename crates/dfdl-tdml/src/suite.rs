//! Reading TDML files: test cases, embedded schemas and configurations.

use dfdl_core::QName;
use dfdl_core::infoset::InputElement;
use dfdl_expr::UnqualifiedPathStepPolicy;
use dfdl_io::BitOrder;
use roxmltree::Node;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const TDML_NS: &str = "http://www.ibm.com/xmlns/dfdl/testData";
const DAF_NS: &str = "urn:ogf:dfdl:2013:imp:daffodil.apache.org:2018:ext";
const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TestKind {
    Parser,
    Unparser,
}

/// How a test case checks that parsing and unparsing agree: the TDML roundTrip attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoundTrip {
    None,
    /// Parser test cases unparse the infoset and compare the data with the original data.
    /// Unparser test cases parse the data and compare the infoset with the original
    /// infoset; the other kinds of round trip do the same for them.
    OnePass,
    /// Parser test cases unparse the infoset, parse that data again and compare the
    /// infoset with the expected infoset.
    TwoPass,
    /// Like `TwoPass`, then unparse again and compare the data with the first unparse.
    ThreePass,
}

impl RoundTrip {
    /// Reads an attribute value; unknown values mean no round trip.
    pub fn parse(s: &str) -> RoundTrip {
        match s.trim() {
            "true" | "onePass" => RoundTrip::OnePass,
            "twoPass" => RoundTrip::TwoPass,
            "threePass" => RoundTrip::ThreePass,
            _ => RoundTrip::None,
        }
    }
}

/// A schema defined inside the TDML file (`tdml:defineSchema`).
#[derive(Clone, Debug)]
pub struct EmbeddedSchema {
    /// A made-up location next to the TDML file, so that relative includes resolve.
    pub uri: String,
    pub text: String,
}

/// Settings from `tdml:defineConfig` or a configuration file.
#[derive(Clone, Debug, Default)]
pub struct Config {
    pub unqualified_path_step_policy: Option<UnqualifiedPathStepPolicy>,
    /// External variable bindings: namespace (if known), local name and value.
    pub variables: Vec<(Option<String>, String, String)>,
    pub tunables: dfdl::Tunables,
}

#[derive(Clone, Debug)]
pub enum PartKind {
    Text { encoding: String, replace_entities: bool },
    Byte,
    Bits,
    File,
}

#[derive(Clone, Debug)]
pub struct Part {
    pub kind: PartKind,
    pub bit_order: BitOrder,
    /// byteOrder 'RTL': the part is written right to left.
    pub rtl: bool,
    pub content: String,
}

/// An element of an expected infoset.
#[derive(Clone, Debug, PartialEq)]
pub struct ENode {
    pub ns: String,
    pub local: String,
    pub nil: bool,
    /// The value of the `xsi:nil` attribute, if any.
    pub nil_attr: Option<String>,
    pub text: String,
    pub children: Vec<ENode>,
}

impl ENode {
    /// The element as input for the unparser.
    pub fn to_input(&self) -> InputElement {
        InputElement {
            name: QName::new(self.ns.clone(), self.local.clone()),
            nil: self.nil_attr.clone(),
            text: self.text.chars().map(dfdl_xml::from_xml_char).collect(),
            children: self.children.iter().map(ENode::to_input).collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TestCase {
    pub name: String,
    pub kind: TestKind,
    pub root: Option<String>,
    pub root_ns: Option<String>,
    pub model: Option<String>,
    pub config: Option<String>,
    pub validation: String,
    pub round_trip: RoundTrip,
    pub implementations: Vec<String>,
    pub document: Option<Vec<Part>>,
    pub infoset: Option<Result<ENode, String>>,
    pub errors: Vec<String>,
    /// `<tdml:errors match="none">`: none of the error strings may occur.
    pub errors_match_none: bool,
    pub warnings: Vec<String>,
    pub validation_errors: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Suite {
    pub path: PathBuf,
    pub schemas: HashMap<String, EmbeddedSchema>,
    pub configs: HashMap<String, Config>,
    pub tests: Vec<TestCase>,
}

fn tdml<'a>(n: Node<'a, 'a>, local: &str) -> Option<Node<'a, 'a>> {
    n.children().find(|c| c.is_element() && c.tag_name().namespace() == Some(TDML_NS) && c.tag_name().name() == local)
}

fn tdml_all<'a>(n: Node<'a, 'a>, local: &'a str) -> impl Iterator<Item = Node<'a, 'a>> + 'a {
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().namespace() == Some(TDML_NS) && c.tag_name().name() == local)
}

fn text_of(n: Node<'_, '_>) -> String {
    n.children().filter(|c| c.is_text()).map(|c| c.text().unwrap_or("")).collect()
}

fn bit_order(s: Option<&str>) -> Option<BitOrder> {
    match s.map(str::trim) {
        Some("LSBFirst") => Some(BitOrder::LeastSignificantBitFirst),
        Some("MSBFirst") => Some(BitOrder::MostSignificantBitFirst),
        _ => None,
    }
}

impl Suite {
    pub fn load(path: &Path) -> Result<Suite, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let opts = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
        let doc =
            roxmltree::Document::parse_with_options(&text, opts).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = doc.root_element();
        let default_validation = root.attribute("defaultValidation").unwrap_or("off").to_string();
        // Like Daffodil's runner, no round trip unless the suite or the test case asks.
        let default_round_trip = root.attribute("defaultRoundTrip").map_or(RoundTrip::None, RoundTrip::parse);
        let default_impls: Vec<String> = root
            .attribute("defaultImplementations")
            .unwrap_or("daffodil ibm")
            .split_whitespace()
            .map(str::to_string)
            .collect();
        let mut suite =
            Suite { path: path.to_path_buf(), schemas: HashMap::new(), configs: HashMap::new(), tests: Vec::new() };
        for n in root.children().filter(|c| c.is_element() && c.tag_name().namespace() == Some(TDML_NS)) {
            match n.tag_name().name() {
                "defineSchema" => {
                    let name = n.attribute("name").unwrap_or("").to_string();
                    let s = embedded_schema(&text, n, path, &name);
                    suite.schemas.insert(name, s);
                }
                "defineConfig" => {
                    let name = n.attribute("name").unwrap_or("").to_string();
                    suite.configs.insert(name, read_config(n));
                }
                "parserTestCase" | "unparserTestCase" => {
                    suite.tests.push(test_case(n, path, &default_validation, default_round_trip, &default_impls));
                }
                _ => {}
            }
        }
        Ok(suite)
    }
}

/// Sets a tunable to the text of `n`, if the text is a valid value.
fn set<T: std::str::FromStr>(tunable: &mut T, n: Node<'_, '_>) {
    if let Ok(v) = text_of(n).trim().parse() {
        *tunable = v;
    }
}

/// Reads tunables and external variable bindings below `n`.
pub fn read_config(n: Node<'_, '_>) -> Config {
    let mut c = Config::default();
    for d in n.descendants().filter(|d| d.is_element()) {
        match d.tag_name().name() {
            "unqualifiedPathStepPolicy" => {
                c.unqualified_path_step_policy = match text_of(d).trim() {
                    "noNamespace" => Some(UnqualifiedPathStepPolicy::NoNamespace),
                    "defaultNamespace" => Some(UnqualifiedPathStepPolicy::DefaultNamespace),
                    "preferDefaultNamespace" => Some(UnqualifiedPathStepPolicy::PreferDefaultNamespace),
                    _ => None,
                }
            }
            "allowSignedIntegerLength1Bit" => {
                c.tunables.allow_signed_integer_length_1_bit = text_of(d).trim() != "false";
            }
            "maxBinaryNumberLengthInBits" => {
                c.tunables.max_binary_number_length_in_bits = text_of(d).trim().parse().ok();
            }
            "maxOccursBounds" => set(&mut c.tunables.max_occurs_bounds, d),
            "maxHexBinaryLengthInBytes" => set(&mut c.tunables.max_hex_binary_length_in_bytes, d),
            "minBinaryDecimalVirtualPoint" => set(&mut c.tunables.min_binary_decimal_virtual_point, d),
            "maxBinaryDecimalVirtualPoint" => set(&mut c.tunables.max_binary_decimal_virtual_point, d),
            "requireTextBidiProperty" => set(&mut c.tunables.require_text_bidi_property, d),
            "requireFloatingProperty" => set(&mut c.tunables.require_floating_property, d),
            "requireEncodingErrorPolicyProperty" => set(&mut c.tunables.require_encoding_error_policy_property, d),
            "invalidRestrictionPolicy" => {
                use dfdl::InvalidRestrictionPolicy as P;
                match text_of(d).trim() {
                    "error" => c.tunables.invalid_restriction_policy = P::Error,
                    "ignore" => c.tunables.invalid_restriction_policy = P::Ignore,
                    "validate" => c.tunables.invalid_restriction_policy = P::Validate,
                    _ => {}
                }
            }
            "bind" if d.tag_name().namespace() == Some(DAF_NS) => {
                let name = d.attribute("name").unwrap_or("").trim();
                let (ns, local) = if let Some(rest) = name.strip_prefix('{') {
                    let (ns, local) = rest.split_once('}').unwrap_or(("", rest));
                    (Some(ns.to_string()), local.to_string())
                } else if let Some((p, local)) = name.split_once(':') {
                    (d.lookup_namespace_uri(Some(p)).map(str::to_string), local.to_string())
                } else {
                    (None, name.to_string())
                };
                c.variables.push((ns, local, text_of(d)));
            }
            _ => {}
        }
    }
    c
}

/// Builds the text of a schema from `tdml:defineSchema`, as Daffodil does: the children
/// are wrapped in an `xs:schema` with the namespaces in scope, and DFDL top-level
/// annotations are wrapped in `xs:annotation/xs:appinfo`.
fn embedded_schema(text: &str, n: Node<'_, '_>, tdml_path: &Path, name: &str) -> EmbeddedSchema {
    let tns = "http://example.com";
    let efd = n.attribute("elementFormDefault").unwrap_or("qualified");
    let use_default = n.attribute("useDefaultNamespace").is_none_or(|v| v.trim() != "false");
    let mut decls: Vec<(String, String)> = Vec::new();
    let mut add = |p: &str, u: &str| {
        if !decls.iter().any(|(q, _)| q == p) {
            decls.push((p.to_string(), u.to_string()));
        }
    };
    // A default namespace that the schema text itself has in scope, such as XSD for
    // unprefixed xs:element, applies to the copied elements, so it wins over the target
    // namespace.
    let own_default = n.namespaces().any(|ns| ns.name().is_none() && ns.uri() != TDML_NS);
    if use_default && !own_default {
        add("", tns);
    }
    for ns in n.namespaces() {
        let p = ns.name().unwrap_or("");
        if p == "xml" || (p.is_empty() && ns.uri() == TDML_NS) {
            continue;
        }
        add(p, ns.uri());
    }
    add("xs", XSD_NS);
    add("dfdl", "http://www.ogf.org/dfdl/dfdl-1.0/");
    add("xsi", "http://www.w3.org/2001/XMLSchema-instance");
    add("fn", "http://www.w3.org/2005/xpath-functions");
    add("ex", tns);
    add("tns", tns);
    let mut includes = String::new();
    let mut dfdl_tops = String::new();
    let mut rest = String::new();
    for c in n.children().filter(|c| c.is_element()) {
        let src = &text[c.range()];
        // Daffodil also wraps its extensions, such as dfdlx:defineCharacterSet.
        let is_dfdl = matches!(
            c.tag_name().namespace(),
            Some("http://www.ogf.org/dfdl/dfdl-1.0/" | "http://www.ogf.org/dfdl/dfdl-1.0/extensions")
        );
        let buf = match (c.tag_name().namespace(), c.tag_name().name()) {
            (Some(XSD_NS), "include" | "import") => &mut includes,
            _ if is_dfdl => &mut dfdl_tops,
            _ => &mut rest,
        };
        buf.push_str(src);
        buf.push('\n');
    }
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<xs:schema");
    for (p, u) in &decls {
        let u = u.replace('&', "&amp;").replace('"', "&quot;");
        if p.is_empty() {
            out.push_str(&format!(" xmlns=\"{u}\""));
        } else {
            out.push_str(&format!(" xmlns:{p}=\"{u}\""));
        }
    }
    out.push_str(&format!(" targetNamespace=\"{tns}\" elementFormDefault=\"{efd}\">\n"));
    out.push_str(&includes);
    if !dfdl_tops.is_empty() {
        out.push_str("<xs:annotation><xs:appinfo source=\"http://www.ogf.org/dfdl/\">\n");
        out.push_str(&dfdl_tops);
        out.push_str("\n</xs:appinfo></xs:annotation>\n");
    }
    out.push_str(&rest);
    out.push_str("\n</xs:schema>\n");
    let file = tdml_path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let uri = tdml_path.with_file_name(format!("{file}.{name}.xsd")).to_string_lossy().to_string();
    EmbeddedSchema { uri, text: out }
}

fn test_case(
    n: Node<'_, '_>,
    tdml_path: &Path,
    default_validation: &str,
    default_round_trip: RoundTrip,
    default_impls: &[String],
) -> TestCase {
    let kind = if n.tag_name().name() == "parserTestCase" { TestKind::Parser } else { TestKind::Unparser };
    let document = tdml(n, "document").map(|d| document(d));
    let infoset = tdml(n, "infoset").and_then(|i| tdml(i, "dfdlInfoset")).map(|d| expected_infoset(d, tdml_path));
    let strings = |outer: &str| -> Vec<String> {
        tdml_all(n, outer).flat_map(|e| tdml_all(e, "error").chain(tdml_all(e, "warning"))).map(text_of).collect()
    };
    // Without a root attribute, Daffodil's runner takes the root from the expected infoset.
    let infoset_root = infoset.as_ref().and_then(|i| i.as_ref().ok());
    TestCase {
        name: n.attribute("name").unwrap_or("").to_string(),
        kind,
        root: n.attribute("root").map(str::to_string).or_else(|| infoset_root.map(|r| r.local.clone())),
        root_ns: n.attribute("rootNS").map(str::to_string),
        model: n.attribute("model").map(str::to_string),
        config: n.attribute("config").map(str::to_string),
        validation: n.attribute("validation").unwrap_or(default_validation).to_string(),
        round_trip: n.attribute("roundTrip").map_or(default_round_trip, RoundTrip::parse),
        implementations: n
            .attribute("implementations")
            .map(|s| s.split_whitespace().map(str::to_string).collect())
            .unwrap_or_else(|| default_impls.to_vec()),
        document,
        infoset,
        errors: strings("errors"),
        errors_match_none: tdml(n, "errors").is_some_and(|e| e.attribute("match") == Some("none")),
        warnings: strings("warnings"),
        validation_errors: strings("validationErrors"),
    }
}

fn document(d: Node<'_, '_>) -> Vec<Part> {
    let doc_order = bit_order(d.attribute("bitOrder")).unwrap_or(BitOrder::MostSignificantBitFirst);
    let parts: Vec<Part> = tdml_all(d, "documentPart")
        .map(|p| {
            let kind = match p.attribute("type").unwrap_or("text") {
                "byte" => PartKind::Byte,
                "bits" => PartKind::Bits,
                "file" => PartKind::File,
                _ => PartKind::Text {
                    encoding: p.attribute("encoding").unwrap_or("utf-8").to_string(),
                    replace_entities: p.attribute("replaceDFDLEntities").is_some_and(|v| v.trim() == "true"),
                },
            };
            Part {
                kind,
                bit_order: bit_order(p.attribute("bitOrder")).unwrap_or(doc_order),
                rtl: p.attribute("byteOrder").is_some_and(|v| v.trim() == "RTL"),
                content: text_of(p),
            }
        })
        .collect();
    if parts.is_empty() {
        return vec![Part {
            kind: PartKind::Text { encoding: "utf-8".into(), replace_entities: false },
            bit_order: doc_order,
            rtl: false,
            content: text_of(d),
        }];
    }
    parts
}

fn expected_infoset(d: Node<'_, '_>, tdml_path: &Path) -> Result<ENode, String> {
    if d.attribute("type") == Some("file") {
        let rel = text_of(d);
        let p = tdml_path.parent().unwrap_or(Path::new(".")).join(rel.trim());
        let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        let doc = roxmltree::Document::parse(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        return Ok(enode(doc.root_element()));
    }
    d.children().find(|c| c.is_element()).map(enode).ok_or_else(|| "The expected infoset is empty".to_string())
}

fn enode(n: Node<'_, '_>) -> ENode {
    let nil_attr = n
        .attributes()
        .find(|a| a.namespace() == Some("http://www.w3.org/2001/XMLSchema-instance") && a.name() == "nil")
        .map(|a| a.value().to_string());
    let nil = nil_attr.as_deref().is_some_and(|v| matches!(v.trim(), "true" | "1"));
    let children: Vec<ENode> = n.children().filter(|c| c.is_element()).map(enode).collect();
    ENode {
        ns: n.tag_name().namespace().unwrap_or("").to_string(),
        local: n.tag_name().name().to_string(),
        nil,
        nil_attr,
        text: if children.is_empty() { text_of(n) } else { String::new() },
        children,
    }
}
