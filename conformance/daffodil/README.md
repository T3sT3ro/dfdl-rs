# Apache Daffodil test suite

TDML test suites and base schemas from [Apache Daffodil](https://github.com/apache/daffodil) `v4.3.1` (commit `020ada67`), Apache License 2.0 (see `LICENSE` and `NOTICE`).

`resources/` merges two Daffodil resource roots, so that absolute schema locations such as `/org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd` resolve against it:

- `daffodil-test/src/test/resources/`
- `daffodil-core/src/main/resources/org/apache/daffodil/xsd/`
- `daffodil-core/src/main/resources/IBMdefined/`, the IBM DFDL formats that some suites include

The files are unmodified. To update them, run `scripts/fetch-daffodil-tests.sh <tag>`.

`ignored.txt` lists the test cases that Daffodil's build does not run: its tests mark them `@Ignore`, or have no test for them. `scripts/daffodil-ignored-tests.py` reads them from `daffodil-test/src/test/scala`.
