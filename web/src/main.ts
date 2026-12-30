// The dfdl-rs visualizer: parses data with a DFDL schema in the browser, and shows the
// schema, the infoset and the data side by side. The processor is crates/dfdl-wasm.
//
// The URL holds the format, the sample and, after #, the selected element.
import processorUrl from '../../target/wasm32-unknown-unknown/release/dfdl_wasm.wasm?url';
import { ByteTable } from './bytes.ts';
import { byId, h } from './dom.ts';
import { type Item, Model, describeRange, describeSize } from './model.ts';
import type { BitRange, ElementDecl, InfosetElement, Request, Result, SchemaTerm } from './processor.ts';
import { formats, readSchemas, samplesOf } from './samples.ts';
import { hasSource, initSource, openLine, setSourceFiles, showLine } from './source.ts';
import { Tree } from './tree.ts';

/** The query of the URL whose sample is open. */
let openSearch = '';
const request = { main: '', root: '', data: new Uint8Array(), files: new Map<string, string>() };
let model = new Model({ errors: [] }, 0);

const format = byId('format', HTMLSelectElement);
const sample = byId('sample', HTMLSelectElement);
const main = byId('main', HTMLSelectElement);
const root = byId('root', HTMLSelectElement);
const status = byId('status', HTMLOutputElement);
const busy = byId('busy', HTMLProgressElement);
const hover = byId('hover', HTMLOutputElement);
const details = byId('details', HTMLElement);

const schemaTree = new Tree<SchemaTerm>(byId('schema-tree', HTMLElement), (term) => {
  if (term.kind !== 'element') return [h('em', {}, term.kind)];
  return [h('b', {}, term.name), h('small', {}, [term.type, term.occurs, term.length].filter(Boolean).join(' · '))];
});

const infosetTree = new Tree<InfosetElement>(byId('infoset-tree', HTMLElement), (element) => {
  const name = h('b', { className: element.hidden ? 'hidden' : '' }, element.name);
  if (!element.type) return [name];
  return [name, element.value === null ? h('small', {}, valueText(element)) : h('samp', {}, valueText(element))];
});

const bytes = new ByteTable(byId('bytes', HTMLElement), (byte, event) => {
  const owner = model.nodes[model.owner[byte]!];
  if (event === 'mouseover') {
    const value = owner?.json.type ? ` = ${valueText(owner.json)}` : '';
    hover.value = `Byte ${byte}${owner ? `: ${owner.path}${value}` : ''}`;
  } else if (owner) {
    location.hash = owner.path;
  }
});

function valueText(element: InfosetElement): string {
  if (element.nil) return 'nil';
  if (element.value === null) return element.type ? 'no value' : 'complex';
  return element.value.length > 200 ? `${element.value.slice(0, 200)}…` : element.value;
}

// ---------------------------------------------------------------------------------------
// The processor

const processor = WebAssembly.compileStreaming(fetch(processorUrl));
let worker: Worker | undefined;

/** Runs the request in a new worker. A run that has not finished is stopped, and its promise
 *  stays pending. */
async function parse(request: Request): Promise<Result> {
  const module = await processor;
  worker?.terminate();
  const current = new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' });
  worker = current;
  return new Promise((resolve, reject) => {
    current.onmessage = (event: MessageEvent<Result>) => {
      current.terminate();
      resolve(event.data);
    };
    current.onerror = (event) => reject(new Error(event.message));
    current.postMessage({ module, request });
  });
}

async function update({ isEdit = false } = {}) {
  if (!request.main) return;
  busy.hidden = false;
  showStatus('Parsing…');
  try {
    const { data } = request;
    const result = await parse(request);
    model = new Model(result, data.length);
    show(data, isEdit);
  } catch (error) {
    showStatus(String(error), true);
  }
  busy.hidden = true;
}

// ---------------------------------------------------------------------------------------
// The result

function show(data: Uint8Array<ArrayBuffer>, isEdit: boolean) {
  const { result } = model;
  schemaTree.show(model.terms, isEdit);
  infosetTree.show(model.nodes, isEdit);
  bytes.show(model, data);
  hover.value = '';
  byId('xml', HTMLPreElement).textContent = result.xml ?? '';
  byId('json', HTMLPreElement).textContent = result.json ?? '';
  if (result.roots) root.replaceChildren(...options(result.roots, result.schema?.name));

  const errors = [...result.errors, ...(result.parseError ? [result.parseError] : [])];
  const others = [...(result.warnings ?? []), ...(result.diagnostics ?? [])];
  byId('messages', HTMLUListElement).replaceChildren(
    ...[...errors, ...others].map((d, i) => {
      const { bit, doc, line } = d;
      const text = position(d.text, () => {
        if (bit != null) bytes.scrollTo(Math.floor(bit / 8));
        if (hasSource(doc) && line != null) openLine(doc, line);
      });
      return h('li', { className: i < errors.length ? 'error' : '' }, text);
    }),
  );

  const { bitsConsumed = 0, bitLength = 0 } = result;
  if (result.errors.length) showStatus('The schema has errors', true);
  else if (result.parseError) showStatus(`Parse error at byte ${Math.floor((result.parseError.bit ?? 0) / 8)}`, true);
  else if (bitsConsumed < bitLength) {
    showStatus(`Parsed ${describeSize(bitsConsumed)} of ${describeSize(bitLength)}; the rest is left over`, true);
  } else showStatus(`Parsed ${describeSize(bitLength)}`);
  // While the user edits the source, it must not scroll.
  showSelection({ scrollSource: !isEdit });
}

/** A button that shows a position in the data or in the schema. */
function position(text: string, show: () => void): HTMLButtonElement {
  const button = h('button', { type: 'button', className: 'position' }, text);
  button.addEventListener('click', show);
  return button;
}

function showStatus(text: string, isError = false) {
  status.value = text;
  status.classList.toggle('error', isError);
}

/** Shows the element in the URL in the trees, the data and the details. */
function showSelection({ scrollSource = true } = {}) {
  const path = decodeURIComponent(location.hash.slice(1));
  const node = model.nodes.find((n) => n.path === path);
  const term = node ? model.declaration(node) : model.terms.find((t) => t.path === path);
  const uses = node || !term ? [] : model.uses(term);
  if (term) schemaTree.reveal(term);
  if (scrollSource && term?.json.kind === 'element' && hasSource(term.json.doc)) showLine(term.json.doc, term.json.line);
  if (node) infosetTree.reveal(node);
  schemaTree.mark(node ? undefined : term, node && term ? [term] : []);
  infosetTree.mark(node, uses);

  const selected = (node ? [node] : uses).map((n) => n.json.data).filter((range) => range !== null);
  bytes.mark(selected, node?.json.type && node.json.valueRange ? [node.json.valueRange] : []);
  if (selected[0]) bytes.scrollTo(Math.floor(selected[0][0] / 8));

  if (node) showDetails(node.path, [...nodeFacts(node), ...(term?.json.kind === 'element' ? declFacts(term.json) : [])]);
  else if (term?.json.kind === 'element') {
    showDetails(term.json.name, [['Type', term.json.type], ...declFacts(term.json), ['In the infoset', `${uses.length} times`]]);
  } else if (term) showDetails(term.json.kind, [['Declared', `line ${term.json.line}`]]);
  else details.replaceChildren(h('p', {}, 'Select an element in the schema, the infoset or the data.'));
}

type Fact = [name: string, value: Node | string | null | undefined];

function nodeFacts({ json }: Item<InfosetElement>): Fact[] {
  const { data, type } = json;
  const ifDifferent = (range: BitRange | null) => (range && String(range) !== String(data) ? describeRange(range) : null);
  return [
    ['Value', json.nil ? 'nil' : (json.value ?? valueText(json))],
    ['Type', type ?? 'complex'],
    ['Data', describeRange(data)],
    ['Content', ifDifferent(json.content)],
    ['Value range', type && ifDifferent(json.valueRange)],
    ['Hidden', json.hidden ? 'yes' : null],
  ];
}

function declFacts(json: ElementDecl): Fact[] {
  return [
    ['Occurs', json.occurs],
    ['Length', json.length],
    ['Representation', json.representation],
    ['Input value', json.inputValueCalc && `{${json.inputValueCalc}}`],
    ['Output value', json.outputValueCalc && `{${json.outputValueCalc}}`],
    ['Declared', declared(json)],
  ];
}

function declared({ line, doc }: ElementDecl): Node | string {
  const text = `line ${line} of ${doc}`;
  return hasSource(doc) ? position(text, () => openLine(doc, line)) : text;
}

function showDetails(title: string, facts: Fact[]) {
  const rows = facts.flatMap(([name, value]) => (value ? [h('dt', {}, name), h('dd', {}, value)] : []));
  details.replaceChildren(h('h3', {}, title), h('dl', {}, ...rows));
}

// ---------------------------------------------------------------------------------------
// The input

function options(names: Iterable<string>, selected?: string): HTMLOptionElement[] {
  return Array.from(names, (name) => new Option(name, name, false, name === selected));
}

function group(label: string, children: HTMLOptionElement[]): HTMLOptGroupElement {
  return h('optgroup', { label, hidden: children.length === 0 }, ...children);
}

function setSchema(files: Map<string, string>, name?: string, rootName = '') {
  request.files = files;
  request.main = name ?? [...files.keys()].find((n) => n.endsWith('.dfdl.xsd')) ?? [...files.keys()][0] ?? '';
  request.root = rootName;
  main.replaceChildren(...options(files.keys(), request.main));
  root.replaceChildren();
  setSourceFiles(files, request.main);
}

function clearSelection() {
  history.replaceState(null, '', location.pathname + location.search);
}

function setData(name: string, data: Uint8Array<ArrayBuffer>) {
  request.data = data;
  byId('data-name', HTMLElement).textContent = `${name}, ${describeSize(data.length * 8)}`;
}

/** Opens the sample that the URL names, or else the first one. */
async function openFromUrl() {
  const { search } = location;
  const query = new URLSearchParams(search);
  const chosen = formats.find((f) => f.id === query.get('format')) ?? formats[0]!;
  const samples = await samplesOf(chosen);
  const current = samples.find((s) => s.name === query.get('sample')) ?? samples[0]!;
  format.value = chosen.id;
  const names = (isInvalid: boolean) => options(samples.filter((s) => s.isInvalid === isInvalid).map((s) => s.name), current.name);
  sample.replaceChildren(group('Valid data', names(false)), group('Data with an error', names(true)));

  const [files, data] = await Promise.all([readSchemas(current.schema), current.read()]);
  if (location.search !== search) return; // The user has chosen something else.
  openSearch = `?${new URLSearchParams({ format: chosen.id, sample: current.name })}`;
  history.replaceState(null, '', openSearch + location.hash);
  setSchema(files, current.schema.slice(current.schema.lastIndexOf('/') + 1), current.root);
  setData(current.name, data);
  await update();
}

/** Goes to a sample, as a link would. */
function goTo(query: Record<string, string>) {
  history.pushState(null, '', `?${new URLSearchParams(query)}`);
  void openFromUrl();
}

/** Opens files of the user. Files that end in .xsd or .xml are schemas. */
async function openFiles(schemas: File[], data: File | undefined) {
  if (schemas.length) setSchema(new Map(await Promise.all(schemas.map(async (f) => [f.name, await f.text()] as const))));
  if (data) setData(data.name, new Uint8Array(await data.arrayBuffer()));
  if (!schemas.length && !data) return;
  format.selectedIndex = -1;
  sample.replaceChildren();
  openSearch = '';
  history.pushState(null, '', location.pathname);
  await update();
}

const openForm = byId('open', HTMLDialogElement).querySelector('form')!;
openForm.addEventListener('submit', (event) => {
  const form = new FormData(openForm);
  openForm.reset();
  if ((event.submitter as HTMLButtonElement | null)?.value !== 'open') return;
  // A file input without a choice gives a file without a name.
  const files = (name: string) => form.getAll(name).filter((f): f is File => f instanceof File && f.name !== '');
  void openFiles(files('schemas'), files('data')[0]);
});

document.addEventListener('dragover', (event) => event.preventDefault());
document.addEventListener('drop', (event) => {
  event.preventDefault();
  const files = Map.groupBy(event.dataTransfer?.files ?? [], (f) => /\.(xsd|xml)$/i.test(f.name));
  void openFiles(files.get(true) ?? [], files.get(false)?.[0]);
});

main.addEventListener('change', () => {
  setSchema(request.files, main.value);
  clearSelection();
  void update();
});
root.addEventListener('change', () => {
  request.root = root.value;
  clearSelection();
  void update();
});
format.addEventListener('change', () => goTo({ format: format.value }));
sample.addEventListener('change', () => goTo({ format: format.value, sample: sample.value }));
initSource(() => void update({ isEdit: true }));
addEventListener('hashchange', () => showSelection());
addEventListener('popstate', () => {
  if (location.search !== openSearch) void openFromUrl();
});

const categories = Map.groupBy(formats, (f) => f.category);
format.replaceChildren(
  ...Array.from(categories, ([category, members]) => group(category, members.map((f) => new Option(f.name, f.id)))),
);
await openFromUrl();
