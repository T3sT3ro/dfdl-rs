//! The `dfdl` command: parse and unparse data with a DFDL schema, or run TDML test suites.

use clap::{Args, Parser, Subcommand};
use dfdl::{ExternalVariable, FileBlobs, Options, ParseOptions, Processor, UnparseOptions, ValidationMode};
use dfdl_tdml::Runner;
use dfdl_tdml::run::{Listing, find_files, write_results};
use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "dfdl", version, about = "Parse and unparse data with a DFDL schema, or run TDML test suites.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Parse data with a DFDL schema and write the infoset as XML or JSON.
    Parse(ParseArgs),
    /// Write data from an XML or JSON infoset with a DFDL schema.
    Unparse(UnparseArgs),
    /// Run TDML test suites.
    Test(TestArgs),
}

/// The format of an infoset.
#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum InfosetType {
    Xml,
    Json,
}

#[derive(Args)]
struct SchemaArgs {
    /// The DFDL schema
    #[arg(short = 's', long = "schema", value_name = "FILE")]
    schema: PathBuf,

    /// A directory that schema locations resolve against
    #[arg(long = "resources", value_name = "DIR")]
    resources: Vec<PathBuf>,

    /// The value of an external variable; NAME can be {NAMESPACE}NAME
    #[arg(short = 'D', long = "variable", value_name = "NAME=VALUE", value_parser = name_value)]
    variables: Vec<(String, String)>,

    /// The value of a Daffodil tunable, such as maxOccursBounds=1000
    #[arg(short = 'T', long = "tunable", value_name = "NAME=VALUE", value_parser = name_value)]
    tunables: Vec<(String, String)>,
}

#[derive(Args)]
struct ParseArgs {
    #[command(flatten)]
    schema: SchemaArgs,

    /// The root element; NAME can be {NAMESPACE}NAME (default: the first global element)
    #[arg(short = 'r', long = "root", value_name = "NAME")]
    root: Option<String>,

    /// Write the infoset to this file (default: stdout)
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,

    /// The format of the infoset; JSON has the format of Daffodil, without namespaces
    #[arg(short = 'I', long = "infoset-type", value_name = "TYPE", default_value = "xml")]
    infoset_type: InfosetType,

    /// Check facets and occurrence bounds after parsing
    #[arg(long)]
    validate: bool,

    /// Where to write the data of blobs (dfdlx:objectKind='bytes')
    /// [default: dfdl-blobs in the temporary directory]
    #[arg(long = "blob-dir", value_name = "DIR")]
    blob_dir: Option<PathBuf>,

    /// Data file to parse (default: stdin)
    data_file: Option<PathBuf>,
}

#[derive(Args)]
struct UnparseArgs {
    #[command(flatten)]
    schema: SchemaArgs,

    /// The root element; NAME can be {NAMESPACE}NAME (default: the root element of the infoset)
    #[arg(short = 'r', long = "root", value_name = "NAME")]
    root: Option<String>,

    /// Write the data to this file (default: stdout)
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,

    /// The format of the infoset; JSON has the format of Daffodil, without namespaces
    #[arg(short = 'I', long = "infoset-type", value_name = "TYPE", default_value = "xml")]
    infoset_type: InfosetType,

    /// Infoset to unparse (default: stdin)
    infoset_file: Option<PathBuf>,
}

#[derive(Args)]
struct TestArgs {
    /// A directory that schema locations resolve against
    #[arg(long = "resources", value_name = "DIR")]
    resources: Vec<PathBuf>,

    /// Run only test cases whose name contains this text
    #[arg(short = 'n', long = "name", value_name = "NAME")]
    name: Option<String>,

    /// List the passing test cases too
    #[arg(short = 'v', long = "verbose")]
    verbose: bool,

    /// A TDML file, or a directory to search for *.tdml and *.tdml.xml files
    path: PathBuf,

    /// Run only the test cases with these names
    names: Vec<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let res = match cli.command {
        Command::Parse(args) => parse(args),
        Command::Unparse(args) => unparse(args),
        Command::Test(args) => test(args),
    };
    match res {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::from(2)
        }
    }
}

/// Reads `NAME=VALUE`.
fn name_value(s: &str) -> Result<(String, String), String> {
    let (name, value) = s.split_once('=').ok_or("expected NAME=VALUE")?;
    Ok((name.to_string(), value.to_string()))
}

/// Reads `{NAMESPACE}NAME` or `NAME`. Without a namespace, the name matches any namespace.
fn qualified(name: &str) -> (Option<String>, String) {
    match name.strip_prefix('{').and_then(|r| r.split_once('}')) {
        Some((ns, local)) => (Some(ns.to_string()), local.to_string()),
        None => (None, name.to_string()),
    }
}

fn variables(args: &SchemaArgs) -> Vec<ExternalVariable> {
    let var = |(name, value): &(String, String)| {
        let (ns, local) = qualified(name);
        ExternalVariable { ns, local, value: value.clone() }
    };
    args.variables.iter().map(var).collect()
}

/// Compiles the schema. Prints the diagnostics and returns `None` if it has errors.
fn compile(args: &SchemaArgs, root: Option<(Option<String>, String)>) -> Result<Option<Processor>, String> {
    let mut opts = Options { resource_roots: args.resources.clone(), ..Default::default() };
    opts.compile.root = root;
    for (name, value) in &args.tunables {
        opts.compile.set_tunable(name, value)?;
    }
    std::fs::metadata(&args.schema).map_err(|e| format!("{}: {e}", args.schema.display()))?;
    match Processor::compile_file(&args.schema, &opts) {
        Ok(p) => {
            for w in p.warnings() {
                eprintln!("{w}");
            }
            Ok(Some(p))
        }
        Err(diags) => {
            for d in &diags.0 {
                eprintln!("{d}");
            }
            Ok(None)
        }
    }
}

/// Reads a file, or stdin without one or for `-`.
fn read_input(file: Option<&Path>) -> Result<Vec<u8>, String> {
    match file.filter(|f| *f != Path::new("-")) {
        Some(f) => std::fs::read(f).map_err(|e| format!("{}: {e}", f.display())),
        None => {
            let mut v = Vec::new();
            std::io::stdin().read_to_end(&mut v).map_err(|e| format!("stdin: {e}"))?;
            Ok(v)
        }
    }
}

/// Writes to a file, or to stdout without one or for `-`.
fn write_output(file: Option<&Path>, data: &[u8]) -> Result<(), String> {
    match file.filter(|f| *f != Path::new("-")) {
        Some(f) => std::fs::write(f, data).map_err(|e| format!("{}: {e}", f.display())),
        None => {
            let mut o = std::io::stdout().lock();
            o.write_all(data).and_then(|()| o.flush()).map_err(|e| format!("stdout: {e}"))
        }
    }
}

fn parse(args: ParseArgs) -> Result<ExitCode, String> {
    let Some(p) = compile(&args.schema, args.root.as_deref().map(qualified))? else { return Ok(ExitCode::FAILURE) };
    let data = read_input(args.data_file.as_deref())?;
    let validation = if args.validate { ValidationMode::Limited } else { ValidationMode::Off };
    let dir = args.blob_dir.unwrap_or_else(|| std::env::temp_dir().join("dfdl-blobs"));
    let blobs = dfdl::Blobs(Some(Arc::new(FileBlobs::new(dir))));
    let out =
        p.parse(&data, &ParseOptions { validation, variables: variables(&args.schema), blobs, ..Default::default() });
    for d in &out.diagnostics {
        eprintln!("{d}");
    }
    if let Some(e) = &out.error {
        eprintln!("{e}");
        return Ok(ExitCode::FAILURE);
    }
    let infoset = match args.infoset_type {
        InfosetType::Xml => p.to_xml(&out.infoset),
        InfosetType::Json => p.to_json(&out.infoset),
    };
    write_output(args.output.as_deref(), format!("{infoset}\n").as_bytes())?;
    let left = data.len() as u64 * 8 - out.bits_consumed;
    if left > 0 {
        eprintln!("{}", left_over(&data, out.bits_consumed));
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

fn unparse(args: UnparseArgs) -> Result<ExitCode, String> {
    let source = args.infoset_file.as_ref().map_or("stdin".to_string(), |f| f.display().to_string());
    let bytes = read_input(args.infoset_file.as_deref())?;
    let text = String::from_utf8(bytes).map_err(|e| format!("{source}: the infoset is not UTF-8: {e}"))?;
    let json = args.infoset_type == InfosetType::Json;
    let input = if json { dfdl::from_json(&text) } else { dfdl::from_xml(&text) };
    let input = input.map_err(|e| format!("{source}: {e}"))?;
    let root = match &args.root {
        Some(r) => qualified(r),
        // A JSON infoset has no namespaces.
        None => ((!json).then(|| input.name.ns.clone()), input.name.local.clone()),
    };
    let Some(p) = compile(&args.schema, Some(root))? else { return Ok(ExitCode::FAILURE) };
    // Relative blob URIs are relative to the current directory.
    let blobs = dfdl::Blobs(Some(Arc::new(FileBlobs::new(std::env::temp_dir()))));
    let opts = UnparseOptions { variables: variables(&args.schema), match_local_names: json, blobs };
    let out = p.unparse(&input, &opts);
    for d in &out.diagnostics {
        eprintln!("{d}");
    }
    if let Some(e) = &out.error {
        eprintln!("{e}");
        return Ok(ExitCode::FAILURE);
    }
    write_output(args.output.as_deref(), &out.data)?;
    if !out.bit_len.is_multiple_of(8) {
        eprintln!(
            "The data is {} bits long, so the last {} bits of the last byte are not used",
            out.bit_len,
            8 - out.bit_len % 8
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// Describes the data after the parsed part, in bytes if the parser stopped at a byte.
fn left_over(data: &[u8], consumed: u64) -> String {
    let total = data.len() as u64 * 8;
    if !consumed.is_multiple_of(8) {
        return format!("Left over data: the schema describes {consumed} of {total} bits");
    }
    let rest = &data[(consumed / 8) as usize..];
    let head = &rest[..rest.len().min(16)];
    let more = if head.len() < rest.len() { " ..." } else { "" };
    let shown = match std::str::from_utf8(head) {
        Ok(s) if !s.chars().any(char::is_control) => format!("\"{s}\"{more}"),
        _ => format!("{}{more}", head.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")),
    };
    format!("Left over data: {} byte(s) after byte {} were not parsed: {shown}", rest.len(), consumed / 8)
}

fn test(args: TestArgs) -> Result<ExitCode, String> {
    let files = find_files(&args.path)?;
    std::panic::set_hook(Box::new(|_| {}));
    let runner = Runner::new(args.resources);
    let (name, names) = (args.name.clone(), args.names.clone());
    let filter = move |n: &str| {
        name.as_ref().is_none_or(|f| n.contains(f.as_str())) && (names.is_empty() || names.iter().any(|m| m == n))
    };
    let done = runner.run_files(&files, &filter);
    let stdout = std::io::stdout();
    let mut o = stdout.lock();
    let listing = Listing { failing: true, passing: args.verbose, wording: false };
    let totals = write_results(&mut o, &done, listing).map_err(|e| format!("stdout: {e}"))?;
    // Test cases that the command line asks for, but that no suite has.
    let ran: BTreeSet<&str> = done.iter().flat_map(|d| d.results.iter().flatten()).map(|r| r.name.as_str()).collect();
    let mut missing: Vec<String> =
        args.names.iter().filter(|n| !ran.contains(n.as_str())).map(|n| format!("No test case named '{n}'")).collect();
    if let Some(f) = args.name.as_ref().filter(|_| ran.is_empty() && args.names.is_empty()) {
        missing.push(format!("No test case name contains '{f}'"));
    }
    for m in &missing {
        let _ = writeln!(o, "{m}");
    }
    if totals.wording > 0 {
        let _ = writeln!(
            o,
            "{} of the passed test cases got an error of the expected kind, but with other text than \
             they expect (-v lists them)",
            totals.wording
        );
    }
    let ok = missing.is_empty() && totals.failed == 0 && totals.unloaded == 0;
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
