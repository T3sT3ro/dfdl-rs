# Conformance

The tests are the TDML suites of Apache Daffodil, copied to [conformance/daffodil](../conformance/daffodil). They test reading and writing. CI fails when a test case fails that the baseline does not list. There are two baselines, one for each profile that CI runs:

| Profile | Baseline | Passed | Failed | Skipped |
|---|---|---:|---:|---:|
| `default` | [baseline.txt](../conformance/baseline.txt) | 4667 | 107 | 69 |
| `daffodil` | [baseline-daffodil.txt](../conformance/baseline-daffodil.txt) | 4691 | 78 | 74 |

Most of the failures expect results that conflict with the DFDL spec, or an error with other words. [#75](https://github.com/T3sT3ro/dfdl-rs/issues/75) explains each of them. One file, `escapeScheme.tdml`, cannot be loaded because it is not well-formed XML.

Daffodil does not support some features of the spec, so its suites do not test them. The tests for these features are in [not_in_daffodil.rs](../crates/dfdl/tests/not_in_daffodil.rs).

## Run the suites

The development binary `conformance` runs them, with the layers, functions and character sets that Daffodil's tests define. Run it in the repository root:

```sh
# All suites; fail only on test cases that the baseline does not list, as CI does
cargo run --release -p dfdl-conformance -- --baseline conformance/baseline.txt

# The failing test cases of one directory with the reasons, and a Markdown summary
cargo run --release -p dfdl-conformance -- -v --report report.md conformance/daffodil/resources/org/apache/daffodil/usertests

# Update the baseline after fixing test cases
cargo run --release -p dfdl-conformance -- --write-baseline conformance/baseline.txt
cargo run --release -p dfdl-conformance -- --profile daffodil --write-baseline conformance/baseline-daffodil.txt
```

`--wording` lists the test cases that get the expected kind of error with other text.

Daffodil's own build does not run some of its test cases: its tests mark them `@Ignore`, or have no test for them. Daffodil fails them too, or their expectations are wrong. [conformance/daffodil/ignored.txt](../conformance/daffodil/ignored.txt) lists them. When they fail here, they count as skipped, and `-v` lists them apart from the other failures.
