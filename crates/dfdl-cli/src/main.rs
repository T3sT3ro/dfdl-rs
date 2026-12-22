//! The `dfdl` command: parse and unparse data with a DFDL schema, or run TDML test suites.

mod baseline;

use clap::{Args, Parser, Subcommand};
use dfdl::{FileBlobs, Options, ParseOptions, Processor, UnparseOptions, ValidationMode};
use dfdl_tdml::suite::Suite;
use dfdl_tdml::{Runner, Status, TestResult};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::Mutex;

const DEFAULT_RESOURCES_DIR: &str = "conformance/daffodil/resources";

#[derive(Parser)]
#[command(name = "dfdl", about = "Parse and unparse data with a DFDL schema, or run TDML test suites.")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Parse input data using a DFDL schema and print the infoset as XML.
    Parse(ParseArgs),
    /// Write data from an XML infoset using a DFDL schema.
    Unparse(UnparseArgs),
    /// Run TDML test suites.
    Test(TestArgs),
}

#[derive(Args)]
struct SchemaArgs {
    /// The DFDL schema
    #[arg(short = 's', long = "schema", value_name = "FILE")]
    schema: PathBuf,

    /// A directory that schema locations resolve against
    #[arg(short = 'I', long = "resources", value_name = "DIR")]
    resources: Vec<PathBuf>,
}

#[derive(Args)]
struct ParseArgs {
    #[command(flatten)]
    schema: SchemaArgs,

    /// The root element (default: the first global element)
    #[arg(short = 'r', long = "root", value_name = "NAME")]
    root: Option<String>,

    /// Check facets and occurrence bounds after parsing
    #[arg(long)]
    validate: bool,

    /// Where to write the data of blobs (dfdlx:objectKind='bytes')
    /// [default: dfdl-blobs in the temporary directory]
    #[arg(long = "blob-dir", value_name = "DIR")]
    blob_dir: Option<PathBuf>,

    /// Data file to parse (reads from stdin if omitted)
    data_file: Option<PathBuf>,
}

#[derive(Args)]
struct UnparseArgs {
    #[command(flatten)]
    schema: SchemaArgs,

    /// The root element (default: the root element of the infoset)
    #[arg(short = 'r', long = "root", value_name = "NAME")]
    root: Option<String>,

    /// Write the data to this file (default: stdout)
    #[arg(short = 'o', long = "output", value_name = "FILE")]
    output: Option<PathBuf>,

    /// XML infoset to unparse (reads from stdin if omitted)
    infoset_file: Option<PathBuf>,
}

#[derive(Args)]
struct TestArgs {
    /// A directory that schema locations resolve against
    #[arg(short = 'I', long = "resources", value_name = "DIR")]
    resources: Vec<PathBuf>,

    /// Run only test cases whose name contains this text
    #[arg(short = 'n', long = "name", value_name = "NAME")]
    name: Option<String>,

    /// Write a Markdown summary of the results
    #[arg(long = "report", value_name = "FILE")]
    report: Option<PathBuf>,

    /// Fail only on failing test cases that this file does not list
    #[arg(long = "baseline", value_name = "FILE")]
    baseline: Option<PathBuf>,

    /// Write the failing test cases to this file, for --baseline
    #[arg(long = "write-baseline", value_name = "FILE")]
    write_baseline: Option<PathBuf>,

    /// List each failing test case with the reason
    #[arg(short = 'v', long = "verbose")]
    verbose: bool,

    /// List each test case that reports the expected kind of error, but with other text
    #[arg(long = "wording")]
    wording: bool,

    /// TDML files or directories to run
    #[arg(required = true)]
    paths: Vec<PathBuf>,
}

fn resolve_resources(mut resources: Vec<PathBuf>) -> Vec<PathBuf> {
    if resources.is_empty() {
        let default_dir = PathBuf::from(DEFAULT_RESOURCES_DIR);
        if default_dir.is_dir() {
            resources.push(default_dir);
        }
    }
    resources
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

/// Compiles the schema. Prints the diagnostics and returns `None` if it has errors.
fn compile(args: SchemaArgs, root: Option<(Option<String>, String)>) -> Result<Option<Processor>, String> {
    let mut opts = Options { resource_roots: resolve_resources(args.resources), ..Default::default() };
    opts.compile.root = root;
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

/// Reads a file, or stdin without one.
fn read_input(file: Option<&Path>) -> Result<Vec<u8>, String> {
    match file {
        Some(f) => std::fs::read(f).map_err(|e| format!("{}: {e}", f.display())),
        None => {
            let mut v = Vec::new();
            std::io::stdin().read_to_end(&mut v).map_err(|e| format!("stdin: {e}"))?;
            Ok(v)
        }
    }
}

fn parse(args: ParseArgs) -> Result<ExitCode, String> {
    let Some(p) = compile(args.schema, args.root.map(|r| (None, r)))? else { return Ok(ExitCode::FAILURE) };
    let data = read_input(args.data_file.as_deref())?;
    let validation = if args.validate { ValidationMode::Limited } else { ValidationMode::Off };
    let dir = args.blob_dir.unwrap_or_else(|| std::env::temp_dir().join("dfdl-blobs"));
    let blobs = dfdl::Blobs(Some(Arc::new(FileBlobs::new(dir))));
    let out = p.parse(&data, &ParseOptions { validation, blobs, ..Default::default() });
    for d in &out.diagnostics {
        eprintln!("{d}");
    }
    if let Some(e) = &out.error {
        eprintln!("{e}");
        return Ok(ExitCode::FAILURE);
    }
    println!("{}", p.to_xml(&out.infoset));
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
    let input = dfdl::from_xml(&text).map_err(|e| format!("{source}: {e}"))?;
    let root = match args.root {
        Some(r) => (None, r),
        None => (Some(input.name.ns.clone()), input.name.local.clone()),
    };
    let Some(p) = compile(args.schema, Some(root))? else { return Ok(ExitCode::FAILURE) };
    // Relative blob URIs are relative to the current directory.
    let blobs = dfdl::Blobs(Some(Arc::new(FileBlobs::new(std::env::temp_dir()))));
    let out = p.unparse(&input, &UnparseOptions { blobs, ..Default::default() });
    for d in &out.diagnostics {
        eprintln!("{d}");
    }
    if let Some(e) = &out.error {
        eprintln!("{e}");
        return Ok(ExitCode::FAILURE);
    }
    match &args.output {
        Some(f) => std::fs::write(f, &out.data).map_err(|e| format!("{}: {e}", f.display()))?,
        None => {
            let mut o = std::io::stdout().lock();
            o.write_all(&out.data).and_then(|()| o.flush()).map_err(|e| format!("stdout: {e}"))?;
        }
    }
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
        Ok(s) => format!("{s:?}{more}"),
        Err(_) => format!("{}{more}", head.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")),
    };
    format!("Left over data: {} byte(s) after byte {} were not parsed: {shown}", rest.len(), consumed / 8)
}

fn find_tdml(p: &Path, out: &mut Vec<PathBuf>) {
    if p.is_dir() {
        let mut entries: Vec<PathBuf> =
            std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        for e in entries {
            find_tdml(&e, out);
        }
    } else if p.extension().is_some_and(|e| e == "tdml" || e == "xml") && p.to_string_lossy().contains(".tdml") {
        out.push(p.to_path_buf());
    }
}

struct SuiteResult {
    path: PathBuf,
    results: Result<Vec<TestResult>, String>,
}

fn test(args: TestArgs) -> Result<ExitCode, String> {
    let resources = resolve_resources(args.resources);
    let mut files = Vec::new();
    for p in &args.paths {
        find_tdml(p, &mut files);
    }
    std::panic::set_hook(Box::new(|_| {}));
    let runner = Runner::new(resources.clone());
    let name = args.name;
    let filter = move |n: &str| name.as_ref().is_none_or(|f| n.contains(f.as_str()));
    let queue = Mutex::new(files.iter());
    let done = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                loop {
                    let Some(path) = queue.lock().unwrap().next() else { break };
                    let results = Suite::load(path).map(|suite| runner.run(&suite, &filter));
                    done.lock().unwrap().push(SuiteResult { path: path.clone(), results });
                }
            });
        }
    });
    let mut done = done.into_inner().unwrap();
    done.sort_by(|a, b| a.path.cmp(&b.path));
    let (mut pass, mut wording, mut fail, mut skip) = (0, 0, 0, 0);
    let stdout = std::io::stdout();
    let mut o = stdout.lock();
    for s in &done {
        match &s.results {
            Err(m) => {
                let _ = writeln!(o, "{}: cannot load: {m}", s.path.display());
            }
            Ok(rs) => {
                let c = |st| rs.iter().filter(|r| r.status == st).count();
                let (w, f, k) = (c(Status::Wording), c(Status::Fail), c(Status::Skip));
                let p = c(Status::Pass) + w;
                pass += p;
                wording += w;
                fail += f;
                skip += k;
                if rs.is_empty() {
                    continue;
                }
                let _ = writeln!(o, "{}: {p} passed, {f} failed, {k} skipped", s.path.display());
                for r in rs {
                    let label = match r.status {
                        Status::Fail if args.verbose => "FAIL",
                        Status::Wording if args.wording => "WORDING",
                        _ => continue,
                    };
                    let msg = r.message.replace('\n', " ");
                    let _ = writeln!(o, "  {label} {}: {msg}", r.name);
                }
            }
        }
    }
    let _ = writeln!(o, "\nTotal: {pass} passed, {fail} failed, {skip} skipped");
    if wording > 0 {
        let _ = writeln!(
            o,
            "{wording} of the passed test cases report the expected kind of error, but with other text \
             (list them with --wording)"
        );
    }
    let (failures, passing) = case_names(&done, &resources);
    let failing: BTreeSet<String> = failures.keys().cloned().collect();
    if let Some(f) = &args.write_baseline {
        std::fs::write(f, baseline::write(&failing)).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    let comparison = match &args.baseline {
        Some(f) => {
            let text = std::fs::read_to_string(f).map_err(|e| format!("{}: {e}", f.display()))?;
            let c = baseline::compare(&baseline::read(&text), &failing, &passing);
            let list = |o: &mut std::io::StdoutLock<'_>, title: &str, cases: &[String]| {
                if !cases.is_empty() {
                    let _ = writeln!(o, "\n{title} ({}):", cases.len());
                    for case in cases {
                        let _ = writeln!(o, "  {case}");
                        if let Some(m) = failures.get(case) {
                            let _ = writeln!(o, "    {m}");
                        }
                    }
                }
            };
            list(&mut o, "New failures that the baseline does not list", &c.new);
            list(&mut o, "Fixed test cases that the baseline still lists", &c.fixed);
            Some(c)
        }
        None => None,
    };
    if let Some(r) = &args.report {
        std::fs::write(r, report(&done, &resources, comparison.as_ref()))
            .map_err(|e| format!("{}: {e}", r.display()))?;
    }
    let ok = match &comparison {
        Some(c) => c.new.is_empty(),
        None => fail == 0,
    };
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// The name of a suite in reports: its path in a resource directory, or the path as given.
fn suite_name(path: &Path, roots: &[PathBuf]) -> String {
    roots.iter().find_map(|r| path.strip_prefix(r).ok()).unwrap_or(path).display().to_string()
}

/// The failing test cases with their messages, and the passing test cases. Cases are
/// "suite: name" lines. A suite that cannot be loaded fails as a whole.
fn case_names(done: &[SuiteResult], roots: &[PathBuf]) -> (BTreeMap<String, String>, BTreeSet<String>) {
    let (mut failing, mut passing) = (BTreeMap::new(), BTreeSet::new());
    for d in done {
        let suite = suite_name(&d.path, roots);
        match &d.results {
            Ok(rs) => {
                for r in rs {
                    let case = format!("{suite}: {}", r.name);
                    match r.status {
                        Status::Fail => {
                            failing.insert(case, r.message.replace('\n', " "));
                        }
                        Status::Pass | Status::Wording => {
                            passing.insert(case);
                        }
                        Status::Skip => {}
                    }
                }
            }
            Err(m) => {
                failing.insert(format!("{suite}: cannot load"), m.clone());
            }
        }
    }
    (failing, passing)
}

fn report(done: &[SuiteResult], roots: &[PathBuf], comparison: Option<&baseline::Comparison>) -> String {
    let mut table =
        String::from("| Suite | Passed | Other error text | Failed | Skipped |\n|---|---:|---:|---:|---:|\n");
    let s = &mut table;
    let (mut tp, mut tw, mut tf, mut tk) = (0, 0, 0, 0);
    for d in done {
        let name = suite_name(&d.path, roots);
        match &d.results {
            Ok(rs) if !rs.is_empty() => {
                let c = |st| rs.iter().filter(|r| r.status == st).count();
                let (w, f, k) = (c(Status::Wording), c(Status::Fail), c(Status::Skip));
                let p = c(Status::Pass) + w;
                tp += p;
                tw += w;
                tf += f;
                tk += k;
                s.push_str(&format!("| {name} | {p} | {w} | {f} | {k} |\n"));
            }
            Ok(_) => {}
            Err(_) => s.push_str(&format!("| {name} | cannot load | | | |\n")),
        }
    }
    s.push_str(&format!("| **Total** | **{tp}** | **{tw}** | **{tf}** | **{tk}** |\n"));
    let mut out = format!(
        "# Conformance report\n\nResults of the Apache Daffodil TDML suites: \
         **{tp} passed, {tf} failed, {tk} skipped**. {tw} of the passed test cases report the \
         expected kind of error, but with other text than the test case expects.\n\n"
    );
    if let Some(c) = comparison {
        let mut list = |title: &str, cases: &[String], none: &str| {
            out.push_str(&format!("### {title} ({})\n\n", cases.len()));
            if cases.is_empty() {
                out.push_str(none);
            }
            for case in cases {
                out.push_str(&format!("- `{case}`\n"));
            }
            out.push('\n');
        };
        list("New failures that the baseline does not list", &c.new, "None.\n");
        list("Fixed test cases that the baseline still lists", &c.fixed, "None.\n");
    }
    out.push_str("<details><summary>Results by suite</summary>\n\n");
    out.push_str(&table);
    out.push_str("\n</details>\n");
    out
}
