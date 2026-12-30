// Indexes of a result: which element owns which byte, and where each element is declared.
// This module also runs in Node, for the tests.
import type { BitRange, InfosetElement, Result, SchemaTerm } from './processor.ts';

/** An item of a tree. Its id is its position in the list of all items. */
export interface Item<T> {
  id: number;
  json: T;
  parent: number | null;
  children: number[];
  /** Identifies the item in the URL of the page. */
  path: string;
}

/** What a byte belongs to. Neighboring fields alternate, so that they have different colors.
 *  Markup is everything in an element that no field covers, such as a separator. */
export const Paint = { None: 0, FieldA: 1, FieldB: 2, Markup: 3 } as const;

export class Model {
  readonly result: Result;
  readonly nodes: Item<InfosetElement>[] = [];
  readonly terms: Item<SchemaTerm>[] = [];
  /** For each byte, the deepest infoset element that covers it, or -1. */
  readonly owner: Int32Array;
  /** For each byte, a value of `Paint`. */
  readonly paint: Uint8Array;
  readonly #termOfDecl = new Map<number, Item<SchemaTerm>>();
  #fields = 0;

  constructor(result: Result, byteLength: number) {
    this.result = result;
    this.owner = new Int32Array(byteLength).fill(-1);
    this.paint = new Uint8Array(byteLength);
    if (result.schema) this.#addTerm(result.schema, null);
    if (result.infoset) this.#addNode(result.infoset, null, `/${result.infoset.name}`);
  }

  declaration(node: Item<InfosetElement>): Item<SchemaTerm> | undefined {
    return this.#termOfDecl.get(node.json.decl);
  }

  /** The infoset elements of an element declaration. */
  uses(term: Item<SchemaTerm>): Item<InfosetElement>[] {
    const { json } = term;
    return json.kind === 'element' ? this.nodes.filter((n) => n.json.decl === json.id) : [];
  }

  #addTerm(json: SchemaTerm, parent: number | null): number {
    const id = this.terms.length;
    const term: Item<SchemaTerm> = { id, json, parent, children: [], path: `term-${id}` };
    this.terms.push(term);
    if (json.kind === 'element') this.#termOfDecl.set(json.id, term);
    term.children = (json.children ?? []).map((c) => this.#addTerm(c, id));
    return id;
  }

  #addNode(json: InfosetElement, parent: number | null, path: string): number {
    const id = this.nodes.length;
    const node: Item<InfosetElement> = { id, json, parent, children: [], path };
    this.nodes.push(node);
    this.#paint(json, id);

    const counts = Map.groupBy(json.children, (c) => c.name);
    const seen = new Map<string, number>();
    node.children = json.children.map((c) => {
      const index = (seen.get(c.name) ?? 0) + 1;
      seen.set(c.name, index);
      const step = counts.get(c.name)!.length > 1 ? `${c.name}[${index}]` : c.name;
      return this.#addNode(c, id, `${path}/${step}`);
    });
    return id;
  }

  // A parent comes before its children, so the children replace what it wrote.
  #paint(json: InfosetElement, id: number) {
    if (!json.data) return;
    fillBytes(this.owner, json.data, id);
    fillBytes(this.paint, json.data, Paint.Markup);
    if (json.type) {
      const color = this.#fields++ % 2 ? Paint.FieldB : Paint.FieldA;
      fillBytes(this.paint, json.content ?? json.data, color);
    }
  }
}

/** Sets the item of each byte that overlaps the range. */
export function fillBytes(array: Int32Array | Uint8Array, [start, end]: BitRange, value: number) {
  if (end > start) array.fill(value, Math.floor(start / 8), Math.ceil(end / 8));
}

export function describeRange(range: BitRange | null): string {
  if (!range) return 'none';
  const [start, end] = range;
  const length = end - start;
  if (start % 8 || end % 8) return `bits ${start} to ${end - 1} (${length} bits)`;
  if (length === 0) return `empty, at byte ${start / 8}`;
  return length === 8 ? `byte ${start / 8}` : `bytes ${start / 8} to ${end / 8 - 1} (${length / 8} bytes)`;
}

export function describeSize(bits: number): string {
  if (bits % 8) return `${bits} bits`;
  return bits === 8 ? '1 byte' : `${bits / 8} bytes`;
}
