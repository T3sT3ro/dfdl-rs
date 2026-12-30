//! Running TDML files in parallel, and listing the results.

use crate::suite::Suite;
use crate::{Runner, Status, TestResult};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The results of one TDML file, or the error that kept it from loading.
pub struct SuiteResult {
    pub path: PathBuf,
    pub results: Result<Vec<TestResult>, String>,
}

/// Finds the TDML files to run: the file itself, or the `*.tdml` and `*.tdml.xml` files in a
/// directory and its subdirectories.
pub fn find_files(p: &Path) -> Result<Vec<PathBuf>, String> {
    if !p.is_dir() {
        std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        return Ok(vec![p.to_path_buf()]);
    }
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<PathBuf> =
            std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
        entries.sort();
        for e in entries {
            let name = e.file_name().unwrap_or_default().to_string_lossy();
            if e.is_dir() {
                walk(&e, out);
            } else if name.ends_with(".tdml") || name.ends_with(".tdml.xml") {
                out.push(e);
            }
        }
    }
    let mut out = Vec::new();
    walk(p, &mut out);
    if out.is_empty() {
        return Err(format!("{}: the directory has no *.tdml or *.tdml.xml files", p.display()));
    }
    Ok(out)
}

/// The stack of each thread. Schemas with deeply nested types need more than the default of
/// 2 MiB in debug builds.
const STACK_SIZE: usize = 16 << 20;

impl Runner {
    /// Runs the test cases whose names `filter` accepts, one file per thread. The results
    /// are sorted by path.
    pub fn run_files(&self, files: &[PathBuf], filter: &(dyn Fn(&str) -> bool + Sync)) -> Vec<SuiteResult> {
        let queue = Mutex::new(files.iter());
        let done = Mutex::new(Vec::new());
        let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
        std::thread::scope(|s| {
            for _ in 0..workers {
                let work = || {
                    loop {
                        let Some(path) = queue.lock().unwrap().next() else { break };
                        let results = Suite::load(path).map(|suite| self.run(&suite, filter));
                        done.lock().unwrap().push(SuiteResult { path: path.clone(), results });
                    }
                };
                std::thread::Builder::new().stack_size(STACK_SIZE).spawn_scoped(s, work).expect("a thread can start");
            }
        });
        let mut done = done.into_inner().unwrap();
        done.sort_by(|a, b| a.path.cmp(&b.path));
        done
    }
}

/// The number of test cases with each status. Test cases with other error text count as
/// passed, and also as `wording`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Totals {
    pub passed: usize,
    pub wording: usize,
    pub failed: usize,
    pub skipped: usize,
    /// Files that cannot be loaded.
    pub unloaded: usize,
}

/// The test cases that [`write_results`] lists below the line of each file.
#[derive(Clone, Copy, Debug, Default)]
pub struct Listing {
    pub failing: bool,
    pub passing: bool,
    /// Passing test cases that expect other error text, with the difference.
    pub wording: bool,
}

/// Writes a line with the counts of each file, the test cases that `listing` asks for, and a
/// line with the totals.
pub fn write_results(o: &mut dyn Write, done: &[SuiteResult], listing: Listing) -> io::Result<Totals> {
    let mut t = Totals::default();
    for s in done {
        let rs = match &s.results {
            Ok(rs) => rs,
            Err(m) => {
                t.unloaded += 1;
                writeln!(o, "{}: cannot load: {m}", s.path.display())?;
                continue;
            }
        };
        let c = |st| rs.iter().filter(|r| r.status == st).count();
        let (w, f, k) = (c(Status::Wording), c(Status::Fail), c(Status::Skip));
        let p = c(Status::Pass) + w;
        t.passed += p;
        t.wording += w;
        t.failed += f;
        t.skipped += k;
        if rs.is_empty() {
            continue;
        }
        writeln!(o, "{}: {p} passed, {f} failed, {k} skipped", s.path.display())?;
        for r in rs {
            let message = r.message.replace('\n', " ");
            match r.status {
                Status::Fail if listing.failing => writeln!(o, "  FAIL {}: {message}", r.name)?,
                Status::Wording if listing.wording => writeln!(o, "  WORDING {}: {message}", r.name)?,
                Status::Wording if listing.passing => writeln!(o, "  PASS {} (other error text: {message})", r.name)?,
                Status::Pass if listing.passing => writeln!(o, "  PASS {}", r.name)?,
                Status::Skip if listing.passing => writeln!(o, "  SKIP {}: {message}", r.name)?,
                _ => {}
            }
        }
    }
    write!(o, "\nTotal: {} passed, {} failed, {} skipped", t.passed, t.failed, t.skipped)?;
    match t.unloaded {
        0 => writeln!(o)?,
        n => writeln!(o, ", {n} file(s) cannot be loaded")?,
    }
    Ok(t)
}
