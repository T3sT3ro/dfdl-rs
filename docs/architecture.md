# Architecture

dfdl-rs follows a hexagonal layout: the processor in the middle does no I/O, and adapters connect it to files, XML and test runners through ports.

```
            adapters                     application              domain
  ┌──────────────────────────┐   ┌──────────────────────┐   ┌───────────────┐
  │ dfdl-xml  FileResolver ──┼──►│ dfdl-compiler        │──►│ dfdl-ir       │
  │           XmlInfoset-    │   │   (SchemaResolver)   │   │ dfdl-core     │
  │           Writer      ◄──┼───│ dfdl-runtime         │◄──│ dfdl-expr     │
  │ dfdl-daffodil  layers ───┼──►│   (InfosetOutputter, │   │ dfdl-io       │
  │ dfdl-json  JSON infosets │   │    Layer)            │   │               │
  │ dfdl-tdml, dfdl-cli,     │   │                      │   │               │
  │ dfdl-wasm,               │   │                      │   │               │
  │ dfdl-conformance         │   │                      │   │               │
  └──────────────────────────┘   └──────────────────────┘   └───────────────┘
```

- **Ports** are traits in `dfdl-core::ports`: `SchemaResolver` loads schema documents for the compiler, `InfosetOutputter` receives the infoset, `Layer` transforms the data of a sequence (`dfdlx:layer`, a Daffodil extension), `Function` is a function that expressions can call (Daffodil's user-defined functions), and `BlobStore` keeps the data of large binary objects outside the infoset (Daffodil's `dfdlx:objectKind`). The compiler reads XML only as the neutral `XmlElement` tree from `dfdl-core::xml`.
- **The IR** (`dfdl-ir`) is the contract between the compiler and its consumers. Every DFDL property is resolved during compilation: a value is a constant or a compiled expression (`Prop<T>`), so consumers never deal with XML or property scoping.
- **The runtime** (`dfdl-runtime`) interprets the IR with recursive descent. Points of uncertainty save and restore the parser state (position, bit order, infoset, variables).
- **Daffodil extensions** that can be separated live in the adapter crate `dfdl-daffodil`: its layers implement the `Layer` port, and it holds the schemas that define their variables. The facade `dfdl` adds them with the cargo feature `daffodil`, which is on by default; the compiler and the runtime only know the port.
- **Rules** (`dfdl-core/src/rules.rs`) are the places where the spec, Daffodil and real schemas differ. The compiler and the runtime report such a problem through `Rules::report`, which applies its level, or ask `Rules::like_daffodil` which behavior to follow. A new difference from Daffodil needs an entry in that file and a test in `crates/dfdl/tests/rules.rs`.
- **Code generation** (`dfdl-codegen`) translates the same IR into other languages. The generator for Wireshark writes one Lua file: a parser that is the same for all schemas (`parser.lua`), tables that describe the schema, and the code that shows the fields in Wireshark (`dissector.lua`). It reports every feature that it does not support as an error, so that a dissector never shows other values than `dfdl parse`. A generator for Rust is planned. Its code will depend only on `dfdl-io`, which has no dependencies without its feature `multibyte` (Japanese, Chinese and Korean encodings), so it stays small.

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
| `dfdl-wasm` | WebAssembly interface for the [web visualizer](../web) |
| `dfdl-codegen` | Code generation: Wireshark dissectors in Lua |

## Feature slices

Inside the compiler and the runtime, code is grouped by DFDL feature rather than by layer. Each roadmap feature has a module on both sides, and its tests come from the matching Daffodil TDML suites:

| Feature | Compiler (`features/`) | Runtime (`features/`) | IR |
|---|---|---|---|
| Lengths | `length.rs` | `length.rs` | `length.rs` |
| Initiators, terminators, separators | `common.rs`, `group.rs` | `markup.rs`, `sequence.rs` | `markup.rs` |
| Text and binary simple types | `text.rs`, `binary.rs`, `simple.rs` | `text.rs`, `binary.rs` | `text.rs`, `binary.rs` |
| Sequences and choices | `group.rs` | `sequence.rs`, `choice.rs` | `group.rs` |
| Arrays and optional elements | `occurs.rs` | `occurs.rs` | `occurs.rs` |
| Nils | `nil.rs` | `nil.rs` | `nil.rs` |
| Assertions, discriminators, variables | `statements.rs`, `variables.rs` | `statements.rs` | `statements.rs` |
| Validation | `simple.rs` (facets) | `validation.rs` | `lib.rs` (`Facets`) |
| Layers (Daffodil extension) | `layer.rs` | `layer.rs` | `group.rs` (`LayerUse`) |
| Defined character sets (Daffodil extension) | `charsets.rs` | `markup.rs` (`text_ctx`) | `lib.rs` (`Schema::charsets`) |
| Strings as XML (Daffodil's `stringAsXml`) | `simple.rs` (`dfdlx:runtimeProperties`) | `augment.rs`; the XML adapter in `dfdl-xml/string_as_xml.rs` | `lib.rs` (`SimpleType::runtime_properties`) |
