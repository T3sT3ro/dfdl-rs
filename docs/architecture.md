# Architecture

dfdl-rs follows a hexagonal layout: the processor in the middle does no I/O, and adapters connect it to files, XML and test runners through ports.

```
            adapters                     application              domain
  ┌──────────────────────────┐   ┌──────────────────────┐   ┌───────────────┐
  │ dfdl-xml  FileResolver ──┼──►│ dfdl-compiler        │──►│ dfdl-ir       │
  │           XmlInfoset-    │   │   (SchemaResolver)   │   │ dfdl-core     │
  │           Writer      ◄──┼───│ dfdl-runtime         │◄──│ dfdl-expr     │
  │ dfdl-tdml, dfdl-cli,     │   │   (InfosetOutputter) │   │ dfdl-io       │
  │ dfdl-wasm                │   │                      │   │               │
  └──────────────────────────┘   └──────────────────────┘   └───────────────┘
```

- **Ports** are traits in `dfdl-core::ports`: `SchemaResolver` loads schema documents for the compiler, and `InfosetOutputter` receives the infoset. The compiler reads XML only as the neutral `XmlElement` tree from `dfdl-core::xml`.
- **The IR** (`dfdl-ir`) is the contract between the compiler and its consumers. Every DFDL property is resolved during compilation: a value is a constant or a compiled expression (`Prop<T>`), so consumers never deal with XML or property scoping.
- **The runtime** (`dfdl-runtime`) interprets the IR with recursive descent. Points of uncertainty save and restore the parser state (position, infoset, variables).
- **Code generation** (planned, `dfdl-codegen`) will translate the same IR into Rust code. Generated code depends only on `dfdl-io`, which has no dependencies, so it stays small.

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
