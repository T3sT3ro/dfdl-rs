//! A baseline of failing TDML test cases. With a baseline, a run fails only when a case
//! fails that the baseline does not list, so CI can catch regressions while many cases still
//! fail.

use std::collections::BTreeSet;

/// How the failing test cases of a run differ from a baseline. Cases are "suite: name" lines.
pub struct Comparison {
    /// Cases that fail but are not in the baseline.
    pub new: Vec<String>,
    /// Cases in the baseline that passed in this run.
    pub fixed: Vec<String>,
}

/// Reads a baseline: one case per line; empty lines and lines that start with '#' are ignored.
pub fn read(text: &str) -> BTreeSet<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()
}

/// Writes the failing cases as a baseline. `args` are the arguments that write it again.
pub fn write(failing: &BTreeSet<String>, args: &str) -> String {
    let mut s = format!(
        "# TDML test cases that fail. A run with --baseline fails only on cases that are not listed here.\n\
         # Update this file with `cargo run --release -p dfdl-conformance -- {args}`.\n",
    );
    for f in failing {
        s.push_str(f);
        s.push('\n');
    }
    s
}

/// Compares the failing and passing cases of a run with a baseline. Cases of the baseline that
/// did not run, for example because of a name filter, are neither new nor fixed.
pub fn compare(known: &BTreeSet<String>, failing: &BTreeSet<String>, passing: &BTreeSet<String>) -> Comparison {
    Comparison {
        new: failing.difference(known).cloned().collect(),
        fixed: known.intersection(passing).cloned().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> BTreeSet<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn read_skips_comments_and_empty_lines() {
        assert_eq!(read("# header\n\na.tdml: one\n  b.tdml: two  \n"), set(&["a.tdml: one", "b.tdml: two"]));
    }

    #[test]
    fn write_then_read() {
        let failing = set(&["a.tdml: one", "b.tdml: two"]);
        assert_eq!(read(&write(&failing, "--write-baseline f.txt")), failing);
    }

    #[test]
    fn compare_finds_new_and_fixed_cases() {
        let known = set(&["a: still", "a: fixed", "a: not run"]);
        let c = compare(&known, &set(&["a: still", "a: new"]), &set(&["a: fixed", "a: other"]));
        assert_eq!(c.new, vec!["a: new"]);
        assert_eq!(c.fixed, vec!["a: fixed"]);
    }
}
