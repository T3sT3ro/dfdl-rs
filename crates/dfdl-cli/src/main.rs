//! The `dfdl` command: parse data with a DFDL schema, or run TDML test suites.

use dfdl::{Options, ParseOptions, Processor, ValidationMode};
use dfdl_tdml::suite::Suite;
use dfdl_tdml::{Runner, Status, TestResult};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Mutex;

const USAGE: &str = "\
Usage:
  dfdl parse -s <schema> [-r <root>] [-I <dir>]... [--validate] [<data file>]
  dfdl test [-I <dir>]... [-n <test name>] [--report <file>] [-v] <tdml file or dir>...

Options:
  -s, --schema <file>   the DFDL schema
  -r, --root <name>     the root element (default: the first global element)
  -I, --resources <dir> a directory that schema locations resolve against
                        (default: conformance/daffodil/resources if it exists)
  --validate            check facets and occurrence bounds after parsing
  -n, --name <name>     run only test cases whose name contains this text
  --report <file>       write a Markdown summary of the results
  -v, --verbose         list each failing test case with the reason
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("parse") => parse(&args[1..]),
        Some("test") => test(&args[1..]),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(code) => code,
        Err(m) => {
            eprintln!("error: {m}");
            ExitCode::from(2)
        }
    }
}

#[derive(Default)]
struct Args {
    schema: Option<PathBuf>,
    root: Option<String>,
    resources: Vec<PathBuf>,
    validate: bool,
    name: Option<String>,
    report: Option<PathBuf>,
    verbose: bool,
    positional: Vec<String>,
}

fn read_args(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = args.iter();
    while let Some(x) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{x} needs a value"));
        match x.as_str() {
            "-s" | "--schema" => a.schema = Some(value()?.into()),
            "-r" | "--root" => a.root = Some(value()?),
            "-I" | "--resources" => a.resources.push(value()?.into()),
            "-n" | "--name" => a.name = Some(value()?),
            "--report" => a.report = Some(value()?.into()),
            "--validate" => a.validate = true,
            "-v" | "--verbose" => a.verbose = true,
            "-h" | "--help" => return Err(USAGE.to_string()),
            s if s.starts_with('-') && s.len() > 1 => return Err(format!("unknown option {s}\n{USAGE}")),
            s => a.positional.push(s.to_string()),
        }
    }
    if a.resources.is_empty() {
        let d = PathBuf::from("conformance/daffodil/resources");
        if d.is_dir() {
            a.resources.push(d);
        }
    }
    Ok(a)
}

fn parse(args: &[String]) -> Result<ExitCode, String> {
    let a = read_args(args)?;
    let schema = a.schema.ok_or("missing --schema")?;
    let mut opts = Options { resource_roots: a.resources, ..Default::default() };
    opts.compile.root = a.root.map(|r| (None, r));
    let p = match Processor::compile_file(&schema, &opts) {
        Ok(p) => p,
        Err(diags) => {
            for d in &diags.0 {
                eprintln!("{d}");
            }
            return Ok(ExitCode::FAILURE);
        }
    };
    for w in p.warnings() {
        eprintln!("{w}");
    }
    let data = match a.positional.first() {
        Some(f) => std::fs::read(f).map_err(|e| format!("{f}: {e}"))?,
        None => {
            let mut v = Vec::new();
            std::io::stdin().read_to_end(&mut v).map_err(|e| e.to_string())?;
            v
        }
    };
    let validation = if a.validate { ValidationMode::Limited } else { ValidationMode::Off };
    let out = p.parse(&data, &ParseOptions { validation, ..Default::default() });
    for d in &out.diagnostics {
        eprintln!("{d}");
    }
    if let Some(e) = &out.error {
        eprintln!("{e}");
        return Ok(ExitCode::FAILURE);
    }
    println!("{}", dfdl::to_xml(&out.infoset));
    let left = data.len() as u64 * 8 - out.bits_consumed;
    if left > 0 {
        eprintln!("Left over data: {left} bit(s) after bit {}", out.bits_consumed);
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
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

fn test(args: &[String]) -> Result<ExitCode, String> {
    let a = read_args(args)?;
    if a.positional.is_empty() {
        return Err(format!("no TDML files given\n{USAGE}"));
    }
    let mut files = Vec::new();
    for p in &a.positional {
        find_tdml(Path::new(p), &mut files);
    }
    std::panic::set_hook(Box::new(|_| {}));
    let runner = Runner::new(a.resources.clone());
    let name = a.name.clone();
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
    let (mut pass, mut fail, mut skip) = (0, 0, 0);
    let stdout = std::io::stdout();
    let mut o = stdout.lock();
    for s in &done {
        match &s.results {
            Err(m) => {
                let _ = writeln!(o, "{}: cannot load: {m}", s.path.display());
            }
            Ok(rs) => {
                let c = |st| rs.iter().filter(|r| r.status == st).count();
                let (p, f, k) = (c(Status::Pass), c(Status::Fail), c(Status::Skip));
                pass += p;
                fail += f;
                skip += k;
                if rs.is_empty() {
                    continue;
                }
                let _ = writeln!(o, "{}: {p} passed, {f} failed, {k} skipped", s.path.display());
                if a.verbose {
                    for r in rs.iter().filter(|r| r.status == Status::Fail) {
                        let msg = r.message.replace('\n', " ");
                        let _ = writeln!(o, "  FAIL {}: {msg}", r.name);
                    }
                }
            }
        }
    }
    let _ = writeln!(o, "\nTotal: {pass} passed, {fail} failed, {skip} skipped");
    if let Some(r) = &a.report {
        std::fs::write(r, report(&done, &a.resources)).map_err(|e| format!("{}: {e}", r.display()))?;
    }
    Ok(if fail == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

fn report(done: &[SuiteResult], roots: &[PathBuf]) -> String {
    let mut s = String::from("# Conformance report\n\nResults of the Apache Daffodil TDML suites.\n\n");
    s.push_str("| Suite | Passed | Failed | Skipped |\n|---|---:|---:|---:|\n");
    let (mut tp, mut tf, mut tk) = (0, 0, 0);
    for d in done {
        let name = roots.iter().find_map(|r| d.path.strip_prefix(r).ok()).unwrap_or(&d.path).display().to_string();
        match &d.results {
            Ok(rs) if !rs.is_empty() => {
                let c = |st| rs.iter().filter(|r| r.status == st).count();
                let (p, f, k) = (c(Status::Pass), c(Status::Fail), c(Status::Skip));
                tp += p;
                tf += f;
                tk += k;
                s.push_str(&format!("| {name} | {p} | {f} | {k} |\n"));
            }
            Ok(_) => {}
            Err(_) => s.push_str(&format!("| {name} | cannot load | | |\n")),
        }
    }
    s.push_str(&format!("| **Total** | **{tp}** | **{tf}** | **{tk}** |\n"));
    s
}
