# dfdl-rs

A [DFDL 1.0](docs/DFDL%20spec%20GFD.240.pdf) (OGF GFD.240) processor written in Rust. DFDL describes text and binary data formats with annotated XML Schema; a processor uses the description to parse data into an infoset and to write it back.

Status: the parser is in progress. The unparser and the generation of Rust parsers and serializers from a schema are planned (see [Roadmap](#roadmap)).

## Usage

```sh
# Parse a file and print the infoset as XML
cargo run -p dfdl-cli -- parse -s format.dfdl.xsd data.bin

# Run TDML test suites (here: all vendored Apache Daffodil suites)
cargo run --release -p dfdl-cli -- test conformance/daffodil/resources --report report.md
```

## Crates

| Crate | Role |
|---|---|
| `dfdl-core` | Shared domain types: values, names, diagnostics, the infoset, ports |
| `dfdl-io` | Bit-level reading and writing, character sets; no dependencies |
| `dfdl-expr` | The DFDL expression language |
| `dfdl-ir` | The compiled schema that the runtime interprets and code generators translate |
| `dfdl-compiler` | DFDL schema (XSD) to IR |
| `dfdl-runtime` | Parser that interprets the IR |
| `dfdl-xml` | Adapters: reading schema files, writing XML infosets |
| `dfdl-tdml` | Runner for TDML test files |
| `dfdl` | Library facade: compile a schema, parse data |
| `dfdl-cli` | The `dfdl` command |
| `dfdl-codegen` | Code generation (not started) |

See [docs/architecture.md](docs/architecture.md) for how they fit together.

## Conformance

The tests are the TDML suites of Apache Daffodil, vendored in [conformance/daffodil](conformance/daffodil). Unparser test cases are skipped for now.

## Roadmap

Work is tracked in [GitHub issues](https://github.com/T3sT3ro/dfdl-rs/issues) grouped by [milestones](https://github.com/T3sT3ro/dfdl-rs/milestones):

- **0.1**: parsing of common text and binary formats, TDML runner, CLI
- **0.2**: the rest of DFDL 1.0 parsing, web visualizer
- **0.3**: unparsing and round trips
- **0.4**: generated Rust parsers and serializers that need only a thin runtime
