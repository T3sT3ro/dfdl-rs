//! Runs the TDML suites of Apache Daffodil in `conformance/` against dfdl-rs, for
//! development. The suites use layers, functions and character sets that Daffodil's tests
//! define; this crate has them as fixtures. With a baseline, the run fails only on test cases
//! that the baseline does not list. Failing test cases that Daffodil's own build does not run
//! (`@Ignore`) count as skipped. `dfdl test` runs TDML files for users.

mod baseline;
mod charsets;
mod functions;
mod layers;

use clap::Parser;
use dfdl_tdml::run::{Listing, SuiteResult, find_files, write_results};
use dfdl_tdml::{Profile, Rules, Runner, Status};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const RESOURCES: &str = "conformance/daffodil/resources";
const IGNORED: &str = "conformance/daffodil/ignored.txt";

/// Run the TDML suites of Apache Daffodil against dfdl-rs. Run it in the repository root.
#[derive(Parser)]
#[command(name = "conformance")]
struct Args {
    /// A directory that schema locations resolve against
    #[arg(short = 'I', long = "resources", value_name = "DIR", default_value = RESOURCES)]
    resources: Vec<PathBuf>,

    /// Run only test cases whose name contains this text
    #[arg(short = 'n', long = "name", value_name = "NAME")]
    name: Option<String>,

    /// List each failing test case with the reason
    #[arg(short = 'v', long = "verbose")]
    verbose: bool,

    /// List each test case that reports the expected kind of error, but with other text
    #[arg(long = "wording")]
    wording: bool,

    /// The profile that the schemas are compiled with: default, strict or daffodil
    #[arg(long = "profile", value_name = "PROFILE", default_value_t = Profile::Default)]
    profile: Profile,

    /// Fail only on failing test cases that this file does not list
    #[arg(long = "baseline", value_name = "FILE")]
    baseline: Option<PathBuf>,

    /// Write the failing test cases to this file, for --baseline
    #[arg(long = "write-baseline", value_name = "FILE")]
    write_baseline: Option<PathBuf>,

    /// Write a Markdown summary of the results
    #[arg(long = "report", value_name = "FILE")]
    report: Option<PathBuf>,

    /// Test cases that Daffodil's build does not run; they count as skipped when they fail
    #[arg(long = "ignored", value_name = "FILE", default_value = IGNORED)]
    ignored: PathBuf,

    /// TDML files or directories to run
    #[arg(default_value = RESOURCES)]
    paths: Vec<PathBuf>,
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(code) => code,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::from(2)
        }
    }
}

fn run(args: Args) -> Result<ExitCode, String> {
    let mut files = Vec::new();
    for p in &args.paths {
        files.extend(find_files(p)?);
    }
    std::panic::set_hook(Box::new(|_| {}));
    let runner = Runner::new(args.resources.clone())
        .with_rules(Rules::profile(args.profile))
        .with_layers(layers::layers())
        .with_functions(&functions::functions())
        .with_charsets(charsets::charsets());
    let name = args.name.clone();
    let filter = move |n: &str| name.as_ref().is_none_or(|f| n.contains(f.as_str()));
    let mut done = runner.run_files(&files, &filter);
    let resources = &args.resources;
    let text = std::fs::read_to_string(&args.ignored).map_err(|e| format!("{}: {e}", args.ignored.display()))?;
    let ignored = skip_ignored(&mut done, resources, &baseline::read(&text));
    let stdout = std::io::stdout();
    let mut o = stdout.lock();
    let listing = Listing { failing: args.verbose, passing: false, wording: args.wording };
    let totals = write_results(&mut o, &done, listing).map_err(|e| format!("stdout: {e}"))?;
    if totals.wording > 0 {
        let _ = writeln!(
            o,
            "{} of the passed test cases report the expected kind of error, but with other text \
             (list them with --wording)",
            totals.wording
        );
    }
    if !ignored.is_empty() {
        let list = if args.verbose { ":" } else { " (list them with -v)" };
        let _ = writeln!(
            o,
            "{} of the skipped test cases fail, but Daffodil's build does not run them either{list}",
            ignored.len()
        );
        if args.verbose {
            for (case, message) in &ignored {
                let _ = writeln!(o, "  {case}\n    {message}");
            }
        }
    }
    let (failures, passing) = case_names(&done, resources);
    let failing: BTreeSet<String> = failures.keys().cloned().collect();
    if let Some(f) = &args.write_baseline {
        let profile = match args.profile {
            Profile::Default => String::new(),
            p => format!("--profile {p} "),
        };
        let command = format!("{profile}--write-baseline {}", f.display());
        std::fs::write(f, baseline::write(&failing, &command)).map_err(|e| format!("{}: {e}", f.display()))?;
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
        std::fs::write(r, report(&done, resources, comparison.as_ref(), ignored.len()))
            .map_err(|e| format!("{}: {e}", r.display()))?;
    }
    let ok = match &comparison {
        Some(c) => c.new.is_empty(),
        None => totals.failed == 0 && totals.unloaded == 0,
    };
    Ok(if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// The name of a suite in reports: its path in a resource directory, or the path as given.
fn suite_name(path: &Path, roots: &[PathBuf]) -> String {
    roots.iter().find_map(|r| path.strip_prefix(r).ok()).unwrap_or(path).display().to_string()
}

/// Marks the failing test cases that Daffodil does not run as skipped, and returns them with
/// their messages. Cases are "suite: name" lines.
fn skip_ignored(done: &mut [SuiteResult], roots: &[PathBuf], ignored: &BTreeSet<String>) -> Vec<(String, String)> {
    let mut skipped = Vec::new();
    for d in done {
        let suite = suite_name(&d.path, roots);
        for r in d.results.iter_mut().flatten().filter(|r| r.status == Status::Fail) {
            let case = format!("{suite}: {}", r.name);
            if ignored.contains(&case) {
                let message = r.message.replace('\n', " ");
                r.status = Status::Skip;
                r.message = format!("Daffodil's build does not run this test case. It fails: {message}");
                skipped.push((case, message));
            }
        }
    }
    skipped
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

fn report(
    done: &[SuiteResult],
    roots: &[PathBuf],
    comparison: Option<&baseline::Comparison>,
    ignored: usize,
) -> String {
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
         expected kind of error, but with other text than the test case expects. {ignored} of the \
         skipped test cases fail, but Daffodil's build does not run them either.\n\n"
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
