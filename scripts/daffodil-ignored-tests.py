#!/usr/bin/env python3
"""Lists the TDML test cases that Daffodil's build does not run: its tests mark them @Ignore,
or have no test for them.

Usage: scripts/daffodil-ignored-tests.py <daffodil-test/src/test/scala> <resources> <tag>

Daffodil's test classes name their TDML file in an object, and run each test case with one
line:

    object TestFoo extends TdmlSuite { val tdmlResource = "/org/apache/daffodil/foo.tdml" }
    class TestFoo extends TdmlTests {
      val tdmlSuite = TestFoo
      @Test def case_1 = test
      @Ignore @Test def case_2 = test
    }

A case of a TDML file that a suite names counts if no class runs it. Suites of Daffodil's C
code generator (TDMLImplementation.DaffodilC) do not count, and neither do cases that the
TDML files in <resources> do not have. The output has the format of
conformance/baseline.txt: "<path of the TDML file>: <test case>".
"""
import pathlib
import re
import sys

scala_dir, resources, tag = sys.argv[1], pathlib.Path(sys.argv[2]), sys.argv[3]
suites = {}  # object name -> TDML resource, for the Daffodil runtime only
classes = []  # (object name, [(test case, ignored)])
for f in sorted(pathlib.Path(scala_dir).rglob("*.scala")):
    for part in re.split(r"(?m)^(?=(?:object|class) \w+)", f.read_text()):
        m = re.match(r"object (\w+) extends TdmlSuite", part)
        r = re.search(r'tdmlResource\s*=\s*"/?([^"]+)"', part)
        if m and r and "DaffodilC" not in part:
            suites[m.group(1)] = r.group(1)
        m = re.match(r"class \w+ extends TdmlTests", part)
        s = re.search(r"val tdmlSuite\s*=\s*(\w+)", part)
        if m and s:
            tests = re.finditer(r"(@Ignore\s+)?@Test\s+def\s+(\w+)\s*=\s*test\b", part)
            classes.append((s.group(1), [(t.group(2), bool(t.group(1))) for t in tests]))

run = set()
for suite, tests in classes:
    if suite in suites:
        run.update(f"{suites[suite]}: {name}" for name, ign in tests if not ign)

case_re = re.compile(r'<(?:\w+:)?(?:parser|unparser)TestCase\b[^>]*?\bname="([^"]+)"')
print(f"# Test cases that the build of Apache Daffodil {tag} does not run: its tests mark them @Ignore,")
print("# or have no test for them. The conformance tool counts them as skipped when they fail.")
print("# Written by scripts/fetch-daffodil-tests.sh.")
for tdml in sorted(set(suites.values())):
    path = resources / tdml
    if path.exists():
        text = re.sub(r"(?s)<!--.*?-->", "", path.read_text(errors="replace"))
        for name in sorted(set(case_re.findall(text))):
            if f"{tdml}: {name}" not in run:
                print(f"{tdml}: {name}")
