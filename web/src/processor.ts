// The interface of crates/dfdl-wasm. This module also runs in Node, for the tests.

export interface Request {
  /** The name of the main schema file. */
  main: string;
  /** The root element; empty for the first global element. */
  root: string;
  data: Uint8Array;
  /** The schema files: name and text. */
  files: Map<string, string>;
}

/** Positions of bits in the data. The end is exclusive. */
export type BitRange = [start: number, end: number];

export interface Diagnostic {
  text: string;
  bit?: number | null;
  doc?: string | null;
  line?: number | null;
}

export interface ElementDecl {
  kind: 'element';
  id: number;
  name: string;
  type: string;
  doc: string;
  line: number;
  occurs: string;
  length: string;
  hidden: boolean;
  representation?: string;
  inputValueCalc: string | null;
  outputValueCalc: string | null;
  children?: SchemaTerm[];
}

export interface Group {
  kind: 'sequence' | 'choice';
  line: number;
  children: SchemaTerm[];
}

export type SchemaTerm = ElementDecl | Group;

export interface InfosetElement {
  name: string;
  /** The id of the element declaration. */
  decl: number;
  /** Null for a complex element. */
  type: string | null;
  value: string | null;
  nil: boolean;
  hidden: boolean;
  /** Everything that belongs to the element, including its markup. */
  data: BitRange | null;
  content: BitRange | null;
  valueRange: BitRange | null;
  children: InfosetElement[];
}

export interface Result {
  /** Schema definition errors. If there are any, the fields after `warnings` are absent. */
  errors: Diagnostic[];
  warnings?: Diagnostic[];
  roots?: string[];
  schema?: ElementDecl;
  infoset?: InfosetElement | null;
  /** The infoset as XML, or why it cannot be written as XML. */
  xml?: string;
  json?: string;
  bitsConsumed?: number;
  bitLength?: number;
  diagnostics?: Diagnostic[];
  parseError?: Diagnostic | null;
}

interface Exports {
  memory: WebAssembly.Memory;
  dfdl_input(length: number): number;
  dfdl_run(): number;
  dfdl_output(): number;
}

/** Fields with a 4-byte little-endian length before each, as crates/dfdl-wasm reads them. */
export function encodeRequest(request: Request): Uint8Array {
  const text = new TextEncoder();
  const fields = [text.encode(request.main), text.encode(request.root), request.data];
  for (const [name, content] of request.files) fields.push(text.encode(name), text.encode(content));
  const bytes = new Uint8Array(fields.reduce((sum, f) => sum + 4 + f.length, 0));
  const view = new DataView(bytes.buffer);
  let at = 0;
  for (const field of fields) {
    view.setUint32(at, field.length, true);
    bytes.set(field, at + 4);
    at += 4 + field.length;
  }
  return bytes;
}

/** Compiles the schema and parses the data. Each run has its own WebAssembly instance. */
export async function run(module: WebAssembly.Module, request: Request): Promise<Result> {
  const instance = await WebAssembly.instantiate(module);
  const e = instance.exports as unknown as Exports;
  const input = encodeRequest(request);
  try {
    // WebAssembly returns addresses as signed numbers.
    const at = e.dfdl_input(input.length) >>> 0;
    new Uint8Array(e.memory.buffer, at, input.length).set(input);
    const length = e.dfdl_run() >>> 0;
    const output = new Uint8Array(e.memory.buffer, e.dfdl_output() >>> 0, length);
    return JSON.parse(new TextDecoder().decode(output));
  } catch (error) {
    return { errors: [{ text: `The processor stopped with an internal error (${error}).` }] };
  }
}
