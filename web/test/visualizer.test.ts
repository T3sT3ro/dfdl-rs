// Runs the processor and the indexes in Node. Build the processor first: pnpm processor
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { Model, Paint, describeRange, describeSize } from '../src/model.ts';
import { type Request, run } from '../src/processor.ts';

const repository = new URL('../../', import.meta.url);
const wasm = 'target/wasm32-unknown-unknown/release/dfdl_wasm.wasm';
const processor = await WebAssembly.compile(await readFile(new URL(wasm, repository)));

async function points(change: (schema: string) => string = (s) => s): Promise<Request> {
  const schema = await readFile(new URL('examples/points/points.dfdl.xsd', repository), 'utf8');
  const data = await readFile(new URL('examples/points/points.csv', repository));
  const files = new Map([['points.dfdl.xsd', change(schema)]]);
  return { main: 'points.dfdl.xsd', root: '', data: new Uint8Array(data), files };
}

test('elements have a path, a declaration and their bytes', async () => {
  const request = await points();
  const model = new Model(await run(processor, request), request.data.length);
  assert.deepEqual(
    model.nodes.slice(0, 5).map((n) => n.path),
    ['/points', '/points/point[1]', '/points/point[1]/name', '/points/point[1]/x', '/points/point[1]/y'],
  );

  const x = model.nodes[3]!;
  assert.equal(x.json.value, '0');
  assert.equal(model.nodes[x.parent!]!.path, '/points/point[1]');
  const declaration = model.declaration(x)!;
  assert.equal(declaration.json.kind === 'element' && declaration.json.name, 'x');
  assert.equal(model.uses(declaration).length, 3);

  // The data starts with "origin,0,0" and a line feed.
  const owners = [0, 5, 6, 7, 8, 9, 10].map((byte) => model.nodes[model.owner[byte]!]!.json.name);
  assert.deepEqual(owners, ['name', 'name', 'point', 'x', 'point', 'y', 'points']);
  const { FieldA, FieldB, Markup } = Paint;
  assert.deepEqual([...model.paint.slice(5, 11)], [FieldA, Markup, FieldB, Markup, FieldA, Markup]);
});

test('a result has the infoset as XML and JSON', async () => {
  const result = await run(processor, await points());
  assert.match(result.xml!, /<name>origin<\/name>/);
  assert.equal(JSON.parse(result.json!).points.point[1].name, 'peak');
});

test('a schema error has a position, and the model is empty', async () => {
  const request = await points((schema) => schema.replace('type="xs:int"', 'type="xs:number"'));
  const result = await run(processor, request);
  assert.equal(result.errors.length, 1);
  assert.equal(result.errors[0]!.doc, 'points.dfdl.xsd');
  assert.ok(result.errors[0]!.line! > 1);
  assert.equal(new Model(result, request.data.length).nodes.length, 0);
});

test('ranges and sizes are in bytes if possible', () => {
  assert.equal(describeRange([0, 16]), 'bytes 0 to 1 (2 bytes)');
  assert.equal(describeRange([8, 16]), 'byte 1');
  assert.equal(describeRange([8, 8]), 'empty, at byte 1');
  assert.equal(describeRange([3, 5]), 'bits 3 to 4 (2 bits)');
  assert.equal(describeRange(null), 'none');
  assert.equal(describeSize(12), '12 bits');
});
