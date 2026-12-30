# dfdl-rs

A [DFDL 1.0](docs/DFDL%20spec%20GFD.240.pdf) (OGF GFD.240) processor written in Rust. DFDL describes text and binary data formats with annotated XML Schema; a processor uses the description to parse data into an infoset and to write it back.

Status: the parser and the unparser are in progress. The generation of Rust parsers and serializers from a schema is planned (see [Roadmap](#roadmap)).

## Usage

Build the command once:

```sh
cargo build --release -p dfdl-cli
```

### Parse a text file

[examples/points](examples/points) describes lines of the form `name,x,y`:

```sh
./target/release/dfdl parse -s examples/points/points.dfdl.xsd examples/points/points.csv
```

```xml
<ex:points xmlns:ex="urn:example:points">
  <point>
    <name>origin</name>
    <x>0</x>
    <y>0</y>
  </point>
  <point>
    <name>peak</name>
    <x>12</x>
    <y>-7</y>
  </point>
  <point>
    <name>valley</name>
    <x>-3</x>
    <y>4</y>
  </point>
</ex:points>
```

### Parse binary data from stdin

[examples/readings](examples/readings) describes a 1-byte version, a 2-byte count and that many 2-byte readings:

```sh
printf '\x01\x00\x03\x00\x15\xff\xf9\x01\x00' | ./target/release/dfdl parse -s examples/readings/readings.dfdl.xsd
```

```xml
<ex:record xmlns:ex="urn:example:readings">
  <version>1</version>
  <count>3</count>
  <reading>21</reading>
  <reading>-7</reading>
  <reading>256</reading>
</ex:record>
```

### Errors

When the data does not match the schema, the command prints where the parser stopped and exits with status 1:

```sh
printf 'origin,0,zero\n' | ./target/release/dfdl parse -s examples/points/points.dfdl.xsd
```

```text
Parse Error: Failed to populate point[1]. Cause: Unable to parse xs:int from text 'zero'
Schema context: element y Location line 30 column 15 in .../examples/points/points.dfdl.xsd
Data location: byte 13 (bit 104)
```

Other options:

- `-r NAME` picks the root element.
- `-I json` writes the infoset as JSON, in the format of Daffodil: arrays are JSON arrays, and names have no namespaces.
- `-o FILE` writes the infoset to a file. `-` stands for stdin or stdout.
- `-D NAME=VALUE` sets an external variable, and `-T NAME=VALUE` sets a Daffodil tunable such as `maxOccursBounds`.
- `--validate` checks facets and occurrence counts.
- `--stream` parses again where each parse ends, until the data ends, for data that holds many records. NUL characters separate the infosets. `dfdl unparse --stream` reads such infosets and writes their data one after the other.
- `--resources DIR` adds a directory that absolute schema locations resolve against. Daffodil's `org/apache/daffodil/xsd/DFDLGeneralFormat.dfdl.xsd`, which many schemas include, is built in. It defines every property, which helps because DFDL has no default values: if no format defines a property that the data needs, `dfdl` prints a warning or an error.
- `--profile` and `--rule` set how strict `dfdl` is; see [below](#profiles-and-rules).

`dfdl parse --help` lists all options. The exit status is 0 on success, 1 if the schema or the data has errors (validation errors included), and 2 for wrong arguments and files that cannot be read.

### Unparse an infoset

`dfdl unparse` reads an XML infoset, or a JSON one with `-I json`, from a file or stdin and writes the data to stdout, or to the file given with `-o`. Parse a file, change a value and write it back:

```sh
./target/release/dfdl parse -s examples/points/points.dfdl.xsd examples/points/points.csv > points.xml
sed 's|<y>-7</y>|<y>99</y>|' points.xml | ./target/release/dfdl unparse -s examples/points/points.dfdl.xsd
```

```text
origin,0,0
peak,12,99
valley,-3,4
```

In the readings schema, `count` has `dfdl:outputValueCalc="{ fn:count(../reading) }"`, so the unparser computes it, and the infoset can leave it out:

```sh
printf '<ex:record xmlns:ex="urn:example:readings"><version>2</version><reading>5</reading><reading>-1</reading></ex:record>' \
  | ./target/release/dfdl unparse -s examples/readings/readings.dfdl.xsd | od -An -tx1
```

```text
 02 00 02 00 05 ff ff
```

When the infoset does not match the schema, the command says which element is wrong and exits with status 1:

```sh
printf '<ex:points xmlns:ex="urn:example:points"><point><name>a</name><x>abc</x><y>1</y></point></ex:points>' \
  | ./target/release/dfdl unparse -s examples/points/points.dfdl.xsd
```

```text
Unparse Error: Cannot convert 'abc' to xs:int: it is not a valid xs:int
Schema context: element x Location line 29 column 15 in .../examples/points/points.dfdl.xsd
```

### Profiles and rules

Schemas in use do not always follow the spec, and Apache Daffodil differs from it in some places. A profile says how `dfdl` treats these cases:

| `--profile` | Problems in the schema | Results |
|---|---|---|
| `default` | Warnings, if they do not change the result | As the spec says |
| `strict` | Errors, for everything that the spec calls an error | As the spec says |
| `daffodil` | Errors only where Daffodil has them | Like Daffodil where it differs from the spec |

`--rule NAME=VALUE` changes one rule of the profile. A *check* finds a problem and has a level: `off`, `warn` or `error`. A *behavior* is a case where the spec and Daffodil give other results, and follows `spec` or `daffodil`. The name of a category (`spec`, `daffodil`, `suspicious`) sets all its checks. Later options win. Messages of checks end with the name of the rule:

```sh
sed 's/ textStandardZeroRep=""//' examples/points/points.dfdl.xsd > points.dfdl.xsd
./target/release/dfdl parse -s points.dfdl.xsd --rule undefined-property=error examples/points/points.csv
```

```text
Schema Definition Error: Property textStandardZeroRep is not defined [undefined-property]
Schema context: element x Location line 29 column 15 in .../points.dfdl.xsd
```

`dfdl rules` lists all rules with their values in each profile. The `daffodil` profile only covers the differences that have a rule. The library has the same settings in `CompileOptions::rules`.

### Encodings

`dfdl:encoding` takes an IANA name or a CCSID, in upper or lower case:

- Unicode: UTF-8, UTF-16 and UTF-32
- ASCII and pages that extend it: ISO-8859-1 to ISO-8859-16, `windows-1250` to `windows-1258`, DOS pages such as `IBM437` and `IBM850`, `KOI8-R`, `KOI8-U`, `macintosh`, `TIS-620`
- EBCDIC: `IBM037`, `IBM273`, `IBM500`, `IBM1047`, `IBM01140` and others
- Japanese, Chinese and Korean: `Shift_JIS`, `Windows-31J`, `EUC-JP`, `GB2312`, `GBK`, `GB18030`, `Big5`, `EUC-KR`, `windows-949`
- DFDL and Daffodil encodings that start with `X-DFDL-`

`Shift_JIS` and `EUC-JP` have only the characters of the Japanese standards. Text from Windows usually needs `Windows-31J`.

### Run TDML test suites

`dfdl test` runs a TDML file, or every `*.tdml` and `*.tdml.xml` file in a directory, and lists the failing test cases with the reason. Names after the file pick test cases, `-n TEXT` picks the test cases whose name contains the text, and `-v` lists the passing test cases too.

```sh
# Two test cases of one suite
./target/release/dfdl test --resources conformance/daffodil/resources conformance/daffodil/resources/org/apache/daffodil/usertests/test-csv.tdml csv_02 csv_03

# The test cases in one directory whose name contains "csv"
./target/release/dfdl test --resources conformance/daffodil/resources -n csv conformance/daffodil/resources/org/apache/daffodil/usertests
```

Error messages are not part of the DFDL spec. A test case that expects an error passes when it gets an error of the expected kind, if the test case names one, that has most of the expected words and all of the expected numbers, even if the text differs. `-v` lists these test cases.

### Web visualizer

[The visualizer](https://dashunderdash.com/dfdl-rs/) is a page that shows the schema, the infoset and the data side by side. Selecting an element highlights its bytes, and clicking a byte selects the element. It has the samples of all [formats](#formats), and opens your own files. The schema source can be edited, and the result follows. The processor runs in the browser as WebAssembly; nothing is uploaded.

CI publishes it after each merge. To run it locally, you need Node 24 or later and [pnpm](https://pnpm.io):

```sh
rustup target add wasm32-unknown-unknown
cd web
pnpm install
pnpm dev      # then open http://localhost:5173
pnpm test
pnpm build    # writes a static page to web/dist
```

## Formats

[formats](formats) holds DFDL schemas for binary formats, with tests. [#82](https://github.com/T3sT3ro/dfdl-rs/issues/82) tracks them, and lists public schemas for other formats.

```sh
./target/release/dfdl parse -s formats/filesystem/mbr_partition_table/mbr_partition_table.dfdl.xsd \
  formats/filesystem/mbr_partition_table/three_partitions.bin
```

## Crates

| Crate | Role |
|---|---|
| `dfdl-core` | Shared domain types: values, names, diagnostics, the infoset, ports |
| `dfdl-io` | Bit-level reading and writing, character sets |
| `dfdl-expr` | The DFDL expression language |
| `dfdl-ir` | The compiled schema that the runtime interprets and code generators translate |
| `dfdl-compiler` | DFDL schema (XSD) to IR |
| `dfdl-runtime` | Parser and unparser that interpret the IR |
| `dfdl-xml` | Adapters: reading schema files, writing and reading XML infosets |
| `dfdl-json` | Adapters: writing and reading JSON infosets in the format of Daffodil |
| `dfdl-daffodil` | Extensions of Apache Daffodil: its layers (`dfdlx:layer`), such as gzip and base64, the IPv4 checksum layer of a public schema, and its `DFDLGeneralFormat` schemas |
| `dfdl-tdml` | Runner for TDML test files |
| `dfdl-conformance` | Development binary that runs Daffodil's TDML suites against a baseline |
| `dfdl` | Library facade: compile a schema, parse and unparse data |
| `dfdl-cli` | The `dfdl` command |
| `dfdl-wasm` | WebAssembly interface for the [web visualizer](web) |
| `dfdl-codegen` | Code generation (not started) |

See [docs/architecture.md](docs/architecture.md) for how they fit together.

## Conformance

The tests are the TDML suites of Apache Daffodil, vendored in [conformance/daffodil](conformance/daffodil). Both parser and unparser test cases run. CI fails when a test case fails that [conformance/baseline.txt](conformance/baseline.txt) does not list. Some test cases in the baseline expect results that conflict with the DFDL spec; [#75](https://github.com/T3sT3ro/dfdl-rs/issues/75) lists them. CI also runs the suites with the profile `daffodil`, with which 24 of those 42 test cases pass, against [conformance/baseline-daffodil.txt](conformance/baseline-daffodil.txt).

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

Daffodil's own build does not run some of its test cases: its tests mark them `@Ignore`, or have no test for them. Daffodil fails them too, or their expectations are wrong. [conformance/daffodil/ignored.txt](conformance/daffodil/ignored.txt) lists them. When they fail here, they count as skipped, and `-v` lists them apart from the other failures.

## Roadmap

Work is tracked in [GitHub issues](https://github.com/T3sT3ro/dfdl-rs/issues) grouped by [milestones](https://github.com/T3sT3ro/dfdl-rs/milestones):

- **0.1**: parsing of common text and binary formats, TDML runner, CLI
- **0.2**: the rest of DFDL 1.0 parsing, web visualizer
- **0.3**: unparsing and round trips
- **0.4**: generated Rust parsers and serializers that need only a thin runtime

## License

[Apache-2.0](LICENSE). The tests in [conformance/daffodil](conformance/daffodil) come from Apache Daffodil and have their own [license](conformance/daffodil/LICENSE) and [notice](conformance/daffodil/NOTICE).
