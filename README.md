# dfdl-rs

**Describe a data format once. Then read it and write it.**

dfdl-rs reads and writes text and binary data. You describe the format in a schema, and the program does the rest: you write no parser and no serializer. The schemas use [DFDL](docs/DFDL%20spec%20GFD.240.pdf) (Data Format Description Language), an open standard that adds notes on the layout of the data to XML Schema.

**[Try it in your browser](https://dashunderdash.com/dfdl-rs/)**: open a sample such as a ZIP file or a WAV file, and see which bytes belong to which value.

> [!WARNING]
> This is an early version. Most of the code was written with AI, and nobody has reviewed all of it by hand. Check the results before you rely on them.

## What it does

This part of a [schema](examples/points/points.dfdl.xsd) describes one line of a file:

```xml
<xs:sequence dfdl:separator=",">
  <xs:element name="name" type="xs:string"/>
  <xs:element name="x" type="xs:int"/>
  <xs:element name="y" type="xs:int"/>
</xs:sequence>
```

With it, dfdl-rs turns the line `peak,12,-7` into XML or JSON, and turns the XML or JSON back into the line:

```xml
<point>
  <name>peak</name>
  <x>12</x>
  <y>-7</y>
</point>
```

The same works for binary formats with lengths, counts, checksums and compressed parts.

## Why it exists

Code that reads a format, code that writes it and the document that describes it are often three separate things, and they stop matching over time. A DFDL schema replaces all three.

The established DFDL processor is [Apache Daffodil](https://daffodil.apache.org). It runs on Java. dfdl-rs brings DFDL to Rust programs, small command line tools and web pages. It also turns a schema into a [dissector for Wireshark](docs/cli.md#generate-a-wireshark-dissector). The next goal is to generate Rust code from a schema, so that a program can read and write a format without a schema processor inside it.

## Why choose it over Daffodil?

| | dfdl-rs | Daffodil 4.3.1 |
|---|---|---|
| Needs | One program of about 8 MB | Java 17 or later |
| Runs in | The command line, Rust, the browser (WebAssembly) | The command line, Java, Scala, tools such as Apache NiFi |
| Where the two differ | Follows the spec, or Daffodil with [`--profile daffodil`](docs/cli.md#profiles-and-rules) | Has its own behavior in some cases |
| Features of the spec that only one has | Floating elements, default values when writing, `endOfParent` lengths, stop values, logical nil values, IBM 390 floats, errors for undecodable text | None that we know of |
| Validation | The checks that the spec lists, when reading and writing | Also full XML Schema and Schematron, when reading |
| Compiled schemas can be saved | No | Yes |
| Code generation | [Wireshark dissectors](docs/cli.md#generate-a-wireshark-dissector), for a part of DFDL; Rust is planned | C, for a part of DFDL |
| Maturity | New | Used and maintained for years |

**Choose dfdl-rs** if you do not want to depend on Java, if you write Rust, if you need DFDL in a web page, or if your schema uses one of the features that Daffodil does not have.

**Choose Daffodil** if you need software with a long record of use, a Java or Scala API, or full XML Schema validation.

[#36](https://github.com/T3sT3ro/dfdl-rs/issues/36) compares both in detail, together with the DFDL spec and Kaitai Struct.

## Status

Last update: 2026-12-31.

| Part | Status |
|---|---|
| Reading data | ✅ All of DFDL 1.0 that we know of |
| Writing data | ✅ The same |
| Command line, Rust library, [web page](https://dashunderdash.com/dfdl-rs/) | ✅ |
| Schemas for [27 formats and data types](formats) | ✅ ZIP, gzip, WAV, SQLite, Protocol Buffers and others |
| Wireshark dissectors | 🚧 Binary formats; no separators and no numbers written as text |
| Generated Rust code | ❌ Not started |

dfdl-rs runs the test suites of Daffodil. Of the 4843 test cases:

- **4667 pass** (4691 with `--profile daffodil`).
- **69 are skipped.** Daffodil's own build does not run them either, or they do not apply.
- **107 fail.** 57 of them expect a result that conflicts with the spec. In most others, dfdl-rs reports the expected error with other words, or supports a feature for which Daffodil's test expects an error. [#75](https://github.com/T3sT3ro/dfdl-rs/issues/75) explains each one.

[#95](https://github.com/T3sT3ro/dfdl-rs/issues/95) lists what is missing, and the [milestones](https://github.com/T3sT3ro/dfdl-rs/milestones) show what comes next.

## Quick start

You need [Rust](https://rustup.rs) 1.88 or later. The crates are not on crates.io yet.

```sh
git clone https://github.com/T3sT3ro/dfdl-rs
cd dfdl-rs
cargo install --path crates/dfdl-cli
```

Read a file. The result is XML, or JSON with `-I json`:

```sh
dfdl parse -s examples/points/points.dfdl.xsd examples/points/points.csv > points.xml
```

Change a value and write the file again:

```sh
sed 's|<y>-7</y>|<y>99</y>|' points.xml | dfdl unparse -s examples/points/points.dfdl.xsd
```

```text
origin,0,0
peak,12,99
valley,-3,4
```

[docs/cli.md](docs/cli.md) has more examples: binary data, error messages, encodings, and how strict `dfdl` is.

### In a Rust program

```toml
[dependencies]
dfdl = { git = "https://github.com/T3sT3ro/dfdl-rs" }
```

```rust,no_run
use dfdl::{Options, ParseOptions, Processor, UnparseOptions};

let schema = "examples/points/points.dfdl.xsd".as_ref();
let points = Processor::compile_file(schema, &Options::default()).unwrap();

let parsed = points.parse(b"peak,12,-7\n", &ParseOptions::default());
let xml = dfdl::to_xml(&parsed.infoset);

let written = points.unparse(&dfdl::from_xml(&xml).unwrap(), &UnparseOptions::default());
assert_eq!(written.data, b"peak,12,-7\n");
```

## More

- [The `dfdl` command](docs/cli.md)
- [Format schemas](formats), and [which formats are planned](https://github.com/T3sT3ro/dfdl-rs/issues/82)
- [Architecture and crates](docs/architecture.md)
- [Conformance tests](docs/conformance.md)
- [Web visualizer](web)

## License

[Apache-2.0](LICENSE). The tests in [conformance/daffodil](conformance/daffodil) come from Apache Daffodil and have their own [license](conformance/daffodil/LICENSE) and [notice](conformance/daffodil/NOTICE).
