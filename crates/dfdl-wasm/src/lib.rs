//! dfdl-rs for the web visualizer: compiles a schema from files in memory, parses data
//! with it, and describes the schema and the infoset as JSON.
//!
//! [`run`] does the work and also runs on the host, for tests. The module `exports` is
//! the WebAssembly interface that the visualizer in `web/` calls.

mod exports;
mod json;

use dfdl::{CompileOptions, Diagnostic, Infoset, ParseOptions, Processor, SchemaResolver};
use dfdl_core::Diagnostics;
use dfdl_core::infoset::NodeId;
use dfdl_core::xml::XmlDocument;
use dfdl_ir::{Content, ElementId, Length, Occurs, Prop, Schema, Term};
use json::Json;
use std::collections::HashMap;
use std::sync::Arc;

/// Daffodil's format definitions, which many schemas include.
const BUILT_IN: &[(&str, &str)] = &[
    (
        "DFDLGeneralFormat.dfdl.xsd",
        include_str!("../../../conformance/daffodil/resources/org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"),
    ),
    (
        "DFDLGeneralFormatBase.dfdl.xsd",
        include_str!("../../../conformance/daffodil/resources/org/apache/daffodil/xsd/DFDLGeneralFormatBase.dfdl.xsd"),
    ),
    (
        "DFDLGeneralFormatPortable.dfdl.xsd",
        include_str!(
            "../../../conformance/daffodil/resources/org/apache/daffodil/xsd/DFDLGeneralFormatPortable.dfdl.xsd"
        ),
    ),
];

/// What to parse, and with which schema.
#[derive(Debug, Default, PartialEq)]
pub struct Request {
    /// The name of the main schema file.
    pub main: String,
    /// The local name of the root element; empty for the first global element.
    pub root: String,
    pub data: Vec<u8>,
    /// The schema files, by name.
    pub files: Vec<(String, String)>,
}

impl Request {
    /// Reads a request: fields with a 4-byte little-endian length before each. The fields
    /// are the main file, the root, the data, and then the name and the text of each file.
    pub fn decode(bytes: &[u8]) -> Result<Request, String> {
        let mut fields = Vec::new();
        let mut rest = bytes;
        while let Some((len, tail)) = rest.split_first_chunk::<4>() {
            let len = u32::from_le_bytes(*len) as usize;
            let field = tail.get(..len).ok_or("The request is truncated")?;
            fields.push(field);
            rest = &tail[len..];
        }
        if !rest.is_empty() || fields.len() < 3 || fields.len() % 2 == 0 {
            return Err("The request is malformed".into());
        }
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).map_err(|_| "A file is not UTF-8 text".to_string());
        let files = fields[3..].chunks(2).map(|f| Ok((text(f[0])?, text(f[1])?))).collect::<Result<_, String>>()?;
        Ok(Request { main: text(fields[0])?, root: text(fields[1])?, data: fields[2].to_vec(), files })
    }
}

/// Schema files in memory. A location finds the file with that name, or else the file
/// with its last path segment as name, because a browser gives file names without
/// directories.
struct Files {
    docs: HashMap<String, Result<Arc<XmlDocument>, String>>,
}

impl Files {
    fn new(files: &[(String, String)]) -> Files {
        let built_in = BUILT_IN.iter().map(|(n, t)| (n.to_string(), t.to_string()));
        let docs = built_in
            .chain(files.iter().cloned())
            .map(|(name, text)| {
                let doc = dfdl_xml::read_document(&text, &name).map(Arc::new);
                (name, doc)
            })
            .collect();
        Files { docs }
    }
}

impl SchemaResolver for Files {
    fn resolve(&self, location: &str, _base: Option<&str>) -> Result<Arc<XmlDocument>, String> {
        let file_name = location.rsplit(['/', '\\']).next().unwrap_or(location);
        let doc = self.docs.get(location).or_else(|| self.docs.get(file_name));
        doc.ok_or_else(|| format!("No schema file '{location}'; add a file named '{file_name}'"))?.clone()
    }
}

/// The result for a request that could not be read.
pub fn error_json(message: &str) -> String {
    Json::Obj(vec![("errors", Json::Arr(vec![Json::Obj(vec![("text", message.into())])]))]).to_string()
}

/// Compiles the schema and parses the data. The JSON result has these fields:
///
/// - `errors`: schema definition errors; the fields after `warnings` are absent if there are any
/// - `warnings`: schema definition warnings
/// - `roots`: the names of the global elements
/// - `schema`: the root element and its terms
/// - `infoset`: the root element of the infoset, with bit ranges in the data
/// - `xml`: the infoset as XML, or why it cannot be written as XML
/// - `json`: the infoset as JSON
/// - `bitsConsumed`, `bitLength`: how much of the data the root used, and the data's length
/// - `diagnostics`: validation errors and warnings while parsing
/// - `parseError`: the error that ended the parse, or null
pub fn run(req: &Request) -> String {
    let files = Files::new(&req.files);
    let root = (!req.root.is_empty()).then(|| (None, req.root.clone()));
    let opts = CompileOptions { root, layers: dfdl::extension_layers(), ..Default::default() };
    let extensions = dfdl::extension_schemas();
    let resolver = dfdl::ChainResolver(vec![&files, &extensions]);
    let compiled = files
        .resolve(&req.main, None)
        .map_err(|m| Diagnostics(vec![Diagnostic::sde(m)]))
        .and_then(|main| Processor::compile(&resolver, main, opts));
    let p = match compiled {
        Ok(p) => p,
        Err(d) => {
            let errors = d.errors().map(diagnostic).collect();
            let warnings = d.warnings().map(diagnostic).collect();
            return Json::Obj(vec![("errors", errors), ("warnings", warnings)]).to_string();
        }
    };
    let s = p.schema();
    let out = p.parse(&req.data, &ParseOptions::default());
    let infoset = out.infoset.root().map(|r| node(&out.infoset, r));
    Json::Obj(vec![
        ("errors", Json::Arr(vec![])),
        ("warnings", p.warnings().iter().map(diagnostic).collect()),
        ("roots", s.roots.iter().map(|r| s.element(*r).name.local.as_str()).collect()),
        ("schema", element(s, p.root())),
        ("infoset", infoset.into()),
        // If the infoset cannot be written as XML, the XML pane shows why.
        ("xml", p.to_xml(&out.infoset).unwrap_or_else(|m| m).into()),
        ("json", p.to_json(&out.infoset).into()),
        ("bitsConsumed", out.bits_consumed.into()),
        ("bitLength", (req.data.len() as u64 * 8).into()),
        ("diagnostics", out.diagnostics.iter().map(diagnostic).collect()),
        ("parseError", out.error.as_ref().map(diagnostic).into()),
    ])
    .to_string()
}

fn diagnostic(d: &Diagnostic) -> Json {
    Json::Obj(vec![
        ("text", d.to_string().into()),
        ("kind", d.kind.label().into()),
        ("bit", d.bit_pos.into()),
        ("doc", d.schema_loc.as_ref().map(|l| l.doc.to_string()).into()),
        ("line", d.schema_loc.as_ref().map(|l| l.line).into()),
    ])
}

fn element(s: &Schema, id: ElementId) -> Json {
    let e = s.element(id);
    let mut f = vec![
        ("kind", "element".into()),
        ("id", id.0.into()),
        ("name", e.name.local.as_str().into()),
        ("doc", e.common.loc.doc.to_string().into()),
        ("line", e.common.loc.line.into()),
        ("occurs", occurs(&e.occurs).into()),
        ("length", length(&e.length).into()),
        ("hidden", e.hidden.into()),
        ("inputValueCalc", e.input_value_calc.as_ref().map(|x| x.source.clone()).into()),
        ("outputValueCalc", e.output_value_calc.as_ref().map(|x| x.source.clone()).into()),
    ];
    match &e.content {
        Content::Simple(t) => {
            f.push(("type", t.prim.to_string().into()));
            f.push(("representation", t.representation.to_string().into()));
        }
        Content::Complex(t) => {
            f.push(("type", "complex".into()));
            f.push(("children", Json::Arr(vec![term(s, t)])));
        }
    }
    Json::Obj(f)
}

fn term(s: &Schema, t: &Term) -> Json {
    let group = |kind: &str, line: u32, children: &[Term]| {
        Json::Obj(vec![
            ("kind", kind.into()),
            ("line", line.into()),
            ("children", Json::Arr(children.iter().map(|t| term(s, t)).collect())),
        ])
    };
    match t {
        Term::Element(id) => element(s, *id),
        Term::Sequence(q) => group("sequence", q.common.loc.line, &q.children),
        Term::Choice(c) => group("choice", c.common.loc.line, &c.branches),
    }
}

fn occurs(o: &Occurs) -> String {
    let max = o.max.map_or("unbounded".to_string(), |m| m.to_string());
    let mut text = if o.min == 1 && o.max == Some(1) { String::new() } else { format!("{}..{max}", o.min) };
    if let Some(Prop::Expr(x)) = &o.count {
        text.push_str(&format!(", count {{{}}}", x.source));
    }
    text
}

fn length(l: &Length) -> String {
    match l {
        Length::Explicit { length: Prop::Const(n), units } => format!("{n} {units}"),
        Length::Explicit { length: Prop::Expr(x), units } => format!("{{{}}} {units}", x.source),
        Length::Implicit => "implicit".into(),
        Length::Delimited => "delimited".into(),
        Length::Prefixed { units, .. } => format!("prefixed, in {units}"),
        Length::Pattern { regex } => format!("pattern {regex}"),
        Length::EndOfParent => "end of parent".into(),
    }
}

fn node(inf: &Infoset, id: NodeId) -> Json {
    let n = inf.node(id);
    let range = |r: Option<(u64, u64)>| r.map_or(Json::Null, |(a, b)| Json::Arr(vec![a.into(), b.into()]));
    Json::Obj(vec![
        ("name", n.name.local.as_str().into()),
        ("decl", n.decl.into()),
        ("type", n.prim.map(|p| p.to_string()).into()),
        ("value", n.value.as_ref().map(|v| v.to_string()).into()),
        ("nil", n.nilled.into()),
        ("hidden", n.hidden.into()),
        ("data", range(n.data_range)),
        ("content", range(n.content_range)),
        ("valueRange", range(n.value_range)),
        ("children", Json::Arr(n.children.iter().map(|c| node(inf, *c)).collect())),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const READINGS: &str = include_str!("../../../examples/readings/readings.dfdl.xsd");

    fn encode(main: &str, root: &str, data: &[u8], files: &[(&str, &str)]) -> Vec<u8> {
        let mut fields = vec![main.as_bytes(), root.as_bytes(), data];
        for (n, t) in files {
            fields.push(n.as_bytes());
            fields.push(t.as_bytes());
        }
        let mut out = Vec::new();
        for f in fields {
            out.extend((f.len() as u32).to_le_bytes());
            out.extend(f);
        }
        out
    }

    #[test]
    fn decodes_requests() {
        let r = Request::decode(&encode("a.xsd", "", &[1, 2], &[("a.xsd", "<x/>")])).unwrap();
        assert_eq!(r.main, "a.xsd");
        assert_eq!(r.data, vec![1, 2]);
        assert_eq!(r.files, vec![("a.xsd".to_string(), "<x/>".to_string())]);
        assert!(Request::decode(&[5, 0, 0, 0, b'a']).is_err());
        assert!(Request::decode(&encode("a", "", &[], &[])[..12]).is_err());
    }

    #[test]
    fn parses_binary_data() {
        let data = [1, 0, 3, 0, 0x15, 0xff, 0xf9, 1, 0];
        let r = Request::decode(&encode("r.xsd", "", &data, &[("r.xsd", READINGS)])).unwrap();
        let json = run(&r);
        assert!(json.starts_with(r#"{"errors":[],"#), "{json}");
        assert!(json.contains(r#""roots":["record"]"#), "{json}");
        assert!(json.contains(r#""name":"reading","decl":3,"type":"xs:short","value":"-7""#), "{json}");
        assert!(json.contains(r#""bitsConsumed":72,"bitLength":72"#), "{json}");
        assert!(json.contains(r#""parseError":null"#), "{json}");
    }

    #[test]
    fn finds_includes_by_file_name() {
        let schema = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
            xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/" xmlns:ex="urn:ex" targetNamespace="urn:ex">
          <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
          <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
            <dfdl:format ref="ex:GeneralFormat"/>
          </xs:appinfo></xs:annotation>
          <xs:element name="word" type="xs:string" dfdl:lengthKind="delimited"/>
        </xs:schema>"#;
        let json = run(&Request {
            main: "w.xsd".into(),
            data: b"hello".to_vec(),
            files: vec![("w.xsd".into(), schema.into())],
            ..Default::default()
        });
        assert!(json.contains(r#""value":"hello""#), "{json}");
    }

    #[test]
    fn reports_missing_files() {
        let json = run(&Request { main: "none.xsd".into(), ..Default::default() });
        assert!(json.contains("No schema file 'none.xsd'"), "{json}");
    }

    #[test]
    fn separates_errors_from_warnings() {
        let schema = r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"
            xmlns:dfdl="http://www.ogf.org/dfdl/dfdl-1.0/">
          <xs:include schemaLocation="org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd"/>
          <xs:annotation><xs:appinfo source="http://www.ogf.org/dfdl/">
            <dfdl:format ref="GeneralFormat" lengthKind="explicit"/>
          </xs:appinfo></xs:annotation>
          <xs:element name="word" type="xs:string" dfdl:lenght="3"/>
        </xs:schema>"#;
        let json =
            run(&Request { main: "w.xsd".into(), files: vec![("w.xsd".into(), schema.into())], ..Default::default() });
        let (errors, warnings) = json.split_once("\"warnings\"").unwrap();
        assert!(errors.contains("Property length is not defined") && !errors.contains("lenght"), "{json}");
        assert!(warnings.contains("Did you mean dfdl:length?"), "{json}");
    }
}
