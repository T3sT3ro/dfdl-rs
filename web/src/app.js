// The dfdl-rs visualizer: parses data with a DFDL schema in the browser, and shows the
// schema, the infoset and the data side by side. The processor is crates/dfdl-wasm.

import processorUrl from '../../target/wasm32-unknown-unknown/release/dfdl_wasm.wasm?url';
import pointsSchema from '../../examples/points/points.dfdl.xsd?url&no-inline';
import pointsData from '../../examples/points/points.csv?url&no-inline';
import readingsSchema from '../../examples/readings/readings.dfdl.xsd?url&no-inline';
import readingsData from '../../examples/readings/readings.bin?url&no-inline';

const EXAMPLES = [
  { name: 'Points (CSV text)', schema: pointsSchema, file: 'points.dfdl.xsd', data: pointsData, dataFile: 'points.csv' },
  { name: 'Readings (binary)', schema: readingsSchema, file: 'readings.dfdl.xsd', data: readingsData, dataFile: 'readings.bin' },
];

const BYTES_PER_ROW = 16;
// A tree opens elements this deep, and only if they have at most this many children.
const OPEN_DEPTH = 4;
const OPEN_CHILDREN = 64;
// A tree shows this many children at first, and the rest on request.
const CHILDREN_PER_PAGE = 500;

const $ = (id) => document.getElementById(id);

const state = {
  files: new Map(), // schema file name -> text
  main: '',
  root: '',
  data: new Uint8Array(),
  result: null,
  nodes: [], // infoset elements in document order: { id, json, parent, children, path }
  terms: [], // schema terms in document order: { id, json, parent, children }
  termOfDecl: new Map(), // element declaration id -> schema term id
  owner: new Int32Array(), // for each byte, the deepest infoset element whose data covers it
  paint: new Uint8Array(), // for each byte: 0 nothing, 1 and 2 alternate fields, 3 markup
  marks: new Uint8Array(), // for each byte: 0 nothing, 1 selected, 2 selected value
  errorByte: -1,
  selection: null, // { kind: 'node' | 'term', id }
};

// ---------------------------------------------------------------------------------------
// The processor

let wasmModule;
let wasm;

async function loadProcessor() {
  const response = await fetch(processorUrl);
  if (!response.ok) throw new Error('The processor could not be loaded');
  wasmModule = await WebAssembly.compile(await response.arrayBuffer());
  wasm = await WebAssembly.instantiate(wasmModule, {});
}

// Fields with a 4-byte little-endian length before each, as crates/dfdl-wasm reads them.
function encodeRequest() {
  const enc = new TextEncoder();
  const fields = [enc.encode(state.main), enc.encode(state.root), state.data];
  for (const [name, text] of state.files) fields.push(enc.encode(name), enc.encode(text));
  const bytes = new Uint8Array(fields.reduce((n, f) => n + 4 + f.length, 0));
  const view = new DataView(bytes.buffer);
  let at = 0;
  for (const f of fields) {
    view.setUint32(at, f.length, true);
    bytes.set(f, at + 4);
    at += 4 + f.length;
  }
  return bytes;
}

async function runProcessor(request) {
  try {
    const e = wasm.exports;
    const at = e.dfdl_input(request.length) >>> 0;
    new Uint8Array(e.memory.buffer, at, request.length).set(request);
    const len = e.dfdl_run() >>> 0;
    const out = new Uint8Array(e.memory.buffer, e.dfdl_output() >>> 0, len);
    return JSON.parse(new TextDecoder().decode(out));
  } catch (err) {
    // A panic stops the WebAssembly instance; the next request gets a new one.
    wasm = await WebAssembly.instantiate(wasmModule, {});
    return { errors: [{ text: `The processor stopped with an internal error (${err.message}).` }] };
  }
}

async function update() {
  if (!state.main) return;
  setStatus('Parsing…');
  state.result = await runProcessor(encodeRequest());
  state.selection = null;
  indexResult();
  renderAll();
}

// ---------------------------------------------------------------------------------------
// Indexes of the result

// Calls f for each byte that overlaps the bit range [start, end).
function forBytes(start, end, f) {
  const last = Math.min(Math.ceil(end / 8), state.data.length);
  for (let b = Math.floor(start / 8); b < last; b++) f(b);
}

function indexResult() {
  const r = state.result;
  const n = state.data.length;
  state.nodes = [];
  state.terms = [];
  state.termOfDecl = new Map();
  state.owner = new Int32Array(n).fill(-1);
  state.paint = new Uint8Array(n);
  state.marks = new Uint8Array(n);
  state.errorByte = r.parseError?.bit != null ? Math.floor(r.parseError.bit / 8) : -1;

  let fields = 0;
  const visitNode = (json, parent, path) => {
    const node = { id: state.nodes.length, json, parent, children: [], path };
    state.nodes.push(node);
    const [ds, de] = json.data ?? [0, 0];
    const [cs, ce] = json.content ?? [ds, de];
    forBytes(ds, de, (b) => (state.owner[b] = node.id));
    forBytes(ds, cs, (b) => (state.paint[b] = 3));
    forBytes(ce, de, (b) => (state.paint[b] = 3));
    if (json.type) {
      const color = 1 + (fields++ % 2);
      forBytes(cs, ce, (b) => (state.paint[b] = color));
    }
    const counts = new Map();
    for (const c of json.children) counts.set(c.name, (counts.get(c.name) ?? 0) + 1);
    const seen = new Map();
    for (const c of json.children) {
      const i = (seen.get(c.name) ?? 0) + 1;
      seen.set(c.name, i);
      const step = counts.get(c.name) > 1 ? `${c.name}[${i}]` : c.name;
      node.children.push(visitNode(c, node.id, `${path}/${step}`));
    }
    return node.id;
  };
  if (r.infoset) visitNode(r.infoset, -1, `/${r.infoset.name}`);

  const visitTerm = (json, parent) => {
    const term = { id: state.terms.length, json, parent, children: [] };
    state.terms.push(term);
    if (json.kind === 'element') state.termOfDecl.set(json.id, term.id);
    for (const c of json.children ?? []) term.children.push(visitTerm(c, term.id));
    return term.id;
  };
  if (r.schema) visitTerm(r.schema, -1);
}

// ---------------------------------------------------------------------------------------
// Trees

const escapeHtml = (s) =>
  String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

class Tree {
  constructor(el, items, label, onSelect) {
    this.el = el;
    this.items = items;
    this.label = label;
    this.onSelect = onSelect;
    this.rows = new Map(); // item id -> { row, kids }
  }

  show(rootIds) {
    this.rows.clear();
    this.el.replaceChildren(...rootIds.map((id) => this.item(id, 0)));
  }

  item(id, depth) {
    const it = this.items[id];
    const wrap = document.createElement('div');
    const row = document.createElement('div');
    row.className = 'row';
    row.style.paddingLeft = `${depth * 14 + 4}px`;
    row.innerHTML = `<span class="caret">${it.children.length ? '▸' : ''}</span>${this.label(it)}`;
    const kids = document.createElement('div');
    wrap.append(row, kids);
    const entry = { row, kids, depth, open: false };
    this.rows.set(id, entry);
    row.addEventListener('click', (ev) => {
      if (ev.target.classList.contains('caret')) this.toggle(id);
      else this.onSelect(id);
    });
    if (depth < OPEN_DEPTH && it.children.length > 0 && it.children.length <= OPEN_CHILDREN) this.toggle(id);
    return wrap;
  }

  toggle(id, open) {
    const entry = this.rows.get(id);
    const it = this.items[id];
    entry.open = open ?? !entry.open;
    entry.row.querySelector('.caret').textContent = it.children.length ? (entry.open ? '▾' : '▸') : '';
    entry.kids.replaceChildren();
    if (entry.open) this.showChildren(it.children, entry, 0);
  }

  showChildren(ids, entry, from) {
    const page = ids.slice(from, from + CHILDREN_PER_PAGE);
    entry.kids.append(...page.map((c) => this.item(c, entry.depth + 1)));
    const rest = ids.length - from - page.length;
    if (rest > 0) {
      const more = document.createElement('div');
      more.className = 'row more';
      more.style.paddingLeft = `${(entry.depth + 1) * 14 + 4}px`;
      more.textContent = `Show ${rest} more`;
      more.addEventListener('click', () => {
        more.remove();
        this.showChildren(ids, entry, from + CHILDREN_PER_PAGE);
      });
      entry.kids.append(more);
    }
  }

  shown(id) {
    return this.rows.get(id)?.row.isConnected ?? false;
  }

  // Opens the ancestors of an item, and the pages of children that hold it.
  reveal(id) {
    const chain = [id];
    for (let p = this.items[id].parent; p >= 0; p = this.items[p].parent) chain.unshift(p);
    for (let i = 0; i + 1 < chain.length; i++) {
      if (!this.shown(chain[i])) return;
      const entry = this.rows.get(chain[i]);
      if (!entry.open) this.toggle(chain[i], true);
      while (!this.shown(chain[i + 1])) {
        const more = entry.kids.querySelector(':scope > .more');
        if (!more) return;
        more.click();
      }
    }
    this.rows.get(id)?.row.scrollIntoView({ block: 'nearest' });
  }

  mark(ids, cls) {
    for (const e of this.el.querySelectorAll(`.row.${cls}`)) e.classList.remove(cls);
    for (const id of ids) this.rows.get(id)?.row.classList.add(cls);
  }
}

function termLabel(t) {
  const j = t.json;
  if (j.kind !== 'element') return `<span class="group">${j.kind}</span>`;
  const facts = [j.type, j.occurs, j.length].filter(Boolean).join(' · ');
  return `<span class="name">${escapeHtml(j.name)}</span><span class="muted">${escapeHtml(facts)}</span>`;
}

function shortValue(v) {
  return v.length > 60 ? `${v.slice(0, 60)}…` : v;
}

function nodeLabel(n) {
  const j = n.json;
  let value = '';
  if (j.nil) value = '<span class="muted">nil</span>';
  else if (j.value != null) value = `<span class="value">${escapeHtml(shortValue(j.value))}</span>`;
  else if (j.type) value = '<span class="muted">no value</span>';
  return `<span class="name">${escapeHtml(j.name)}</span>${value}`;
}

const schemaTree = new Tree($('schema-tree'), state.terms, termLabel, (id) => select({ kind: 'term', id }));
const infosetTree = new Tree($('infoset-tree'), state.nodes, nodeLabel, (id) => select({ kind: 'node', id }));

// ---------------------------------------------------------------------------------------
// Hex view

const hex = $('hex');
const hexRows = $('hex-rows');
const rowHeight = () => parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--row'));

const hex2 = (b) => b.toString(16).padStart(2, '0');
const printable = (b) => (b >= 0x20 && b < 0x7f ? escapeHtml(String.fromCharCode(b)) : '.');

const PAINT_CLASSES = ['', ' f1', ' f2', ' mk'];

function byteClass(b) {
  const r = state.result;
  let c = `b${PAINT_CLASSES[state.paint[b]]}`;
  if (state.marks[b] === 1) c += ' sel';
  else if (state.marks[b] === 2) c += ' selv';
  if (r && b * 8 >= r.bitsConsumed) c += ' rest';
  if (b === state.errorByte) c += ' err';
  return c;
}

function renderHex() {
  const n = state.data.length;
  const h = rowHeight();
  const rows = Math.ceil(n / BYTES_PER_ROW);
  $('hex-spacer').style.height = `${rows * h}px`;
  const first = Math.max(0, Math.floor(hex.scrollTop / h) - 4);
  const last = Math.min(rows, first + Math.ceil(hex.clientHeight / h) + 8);
  hexRows.style.transform = `translateY(${first * h}px)`;
  let html = '';
  for (let r = first; r < last; r++) {
    let bytes = '';
    let text = '';
    for (let i = 0; i < BYTES_PER_ROW; i++) {
      const b = r * BYTES_PER_ROW + i;
      if (b >= n) {
        bytes += '<span class="b">  </span>';
        continue;
      }
      const c = byteClass(b);
      bytes += `<span class="${c}" data-b="${b}">${hex2(state.data[b])}</span>`;
      text += `<span class="${c}" data-b="${b}">${printable(state.data[b])}</span>`;
    }
    const offset = (r * BYTES_PER_ROW).toString(16).padStart(8, '0');
    html += `<div class="hex-row"><span class="off">${offset}</span><span class="bytes">${bytes}</span><span>${text}</span></div>`;
  }
  hexRows.innerHTML = html;
}

function scrollHexTo(byte) {
  const h = rowHeight();
  const top = Math.floor(byte / BYTES_PER_ROW) * h;
  if (top < hex.scrollTop || top + h > hex.scrollTop + hex.clientHeight) {
    hex.scrollTop = top - hex.clientHeight / 3;
  }
  renderHex();
}

hex.addEventListener('scroll', renderHex);
new ResizeObserver(renderHex).observe(hex);

hexRows.addEventListener('click', (ev) => {
  const b = ev.target.dataset?.b;
  if (b == null) return;
  const owner = state.owner[+b];
  if (owner >= 0) select({ kind: 'node', id: owner });
});

hexRows.addEventListener('mouseover', (ev) => {
  const b = ev.target.dataset?.b;
  if (b == null) return;
  const owner = state.owner[+b];
  const at = `0x${(+b).toString(16).padStart(4, '0')} (${b})`;
  if (owner < 0) {
    $('hover').textContent = at;
    return;
  }
  const j = state.nodes[owner].json;
  $('hover').textContent = `${at}  ${state.nodes[owner].path}${j.value != null ? ` = ${shortValue(j.value)}` : ''}`;
});

// ---------------------------------------------------------------------------------------
// Selection and details

function bitRange(range) {
  if (!range) return 'none';
  const [s, e] = range;
  const len = e - s;
  if (s % 8 === 0 && e % 8 === 0) {
    return len === 0 ? `empty, at byte ${s / 8}` : `bytes ${s / 8} to ${e / 8 - 1} (${len / 8} bytes)`;
  }
  return `bits ${s} to ${e - 1} (${len} bits)`;
}

function declFacts(j) {
  const facts = [
    ['Type', j.type],
    ['Occurs', j.occurs],
    ['Length', j.length],
    ['Representation', j.representation],
    ['Input value', j.inputValueCalc && `{${j.inputValueCalc}}`],
    ['Output value', j.outputValueCalc && `{${j.outputValueCalc}}`],
    ['Declared', `line ${j.line} of ${j.doc}`],
  ];
  return facts.filter(([, v]) => v);
}

function showDetails(title, facts) {
  const rows = facts.map(([k, v]) => `<dt>${escapeHtml(k)}</dt><dd>${escapeHtml(v)}</dd>`).join('');
  $('details').classList.remove('muted');
  $('details').innerHTML = `<h3>${escapeHtml(title)}</h3><dl>${rows}</dl>`;
}

function select(sel) {
  state.selection = sel;
  state.marks.fill(0);
  if (sel.kind === 'node') {
    const node = state.nodes[sel.id];
    const j = node.json;
    const [ds, de] = j.data ?? [0, 0];
    forBytes(ds, de, (b) => (state.marks[b] = 1));
    if (j.valueRange) forBytes(j.valueRange[0], j.valueRange[1], (b) => (state.marks[b] = 2));
    infosetTree.reveal(sel.id);
    infosetTree.mark([sel.id], 'selected');
    const term = state.termOfDecl.get(j.decl);
    if (term != null) schemaTree.reveal(term);
    schemaTree.mark(term == null ? [] : [term], 'related');
    const decl = term == null ? [] : declFacts(state.terms[term].json).filter(([k]) => k !== 'Type');
    showDetails(node.path, [
      ['Value', j.nil ? 'nil' : (j.value ?? (j.type ? 'no value' : 'complex'))],
      ['Type', j.type ?? 'complex'],
      ['Data', bitRange(j.data)],
      ['Content', bitRange(j.content)],
      ['Value range', bitRange(j.valueRange)],
      ...(j.hidden ? [['Hidden', 'yes']] : []),
      ...decl,
    ]);
    if (j.data) scrollHexTo(Math.floor(j.data[0] / 8));
    else renderHex();
  } else {
    const term = state.terms[sel.id];
    const j = term.json;
    schemaTree.reveal(sel.id);
    schemaTree.mark([sel.id], 'selected');
    const uses = j.kind === 'element' ? state.nodes.filter((n) => n.json.decl === j.id) : [];
    for (const n of uses) if (n.json.data) forBytes(n.json.data[0], n.json.data[1], (b) => (state.marks[b] = 1));
    infosetTree.mark(
      uses.map((n) => n.id),
      'related',
    );
    if (j.kind === 'element') {
      showDetails(j.name, [...declFacts(j), ['In the infoset', `${uses.length} times`]]);
    } else {
      showDetails(j.kind, [['Declared', `line ${j.line}`]]);
    }
    const first = uses.find((n) => n.json.data);
    if (first) scrollHexTo(Math.floor(first.json.data[0] / 8));
    else renderHex();
  }
}

// ---------------------------------------------------------------------------------------
// Rendering

function setStatus(text, error = false) {
  $('status').textContent = text;
  $('status').classList.toggle('error', error);
}

function renderAll() {
  const r = state.result;
  schemaTree.items = state.terms;
  infosetTree.items = state.nodes;
  schemaTree.show(state.terms.length ? [0] : []);
  infosetTree.show(state.nodes.length ? [0] : []);
  $('xml').textContent = r.xml ?? '';

  const roots = r.roots ?? [];
  $('root').replaceChildren(...roots.map((name) => new Option(name, name, false, name === r.schema?.name)));
  $('hover').textContent = '';

  const messages = [
    ...r.errors.map((d) => ({ ...d, error: true })),
    ...(r.warnings ?? []),
    ...(r.parseError ? [{ ...r.parseError, error: true }] : []),
    ...(r.diagnostics ?? []),
  ];
  $('messages').replaceChildren(
    ...messages.map((d) => {
      const li = document.createElement('li');
      li.textContent = d.text;
      if (d.error) li.className = 'error';
      if (d.bit != null) {
        li.dataset.bit = d.bit;
        li.addEventListener('click', () => scrollHexTo(Math.floor(d.bit / 8)));
      }
      return li;
    }),
  );

  const size = (bits) => (bits % 8 === 0 ? `${bits / 8} bytes` : `${bits} bits`);
  if (r.errors.length) setStatus('The schema has errors', true);
  else if (r.parseError) setStatus(`Parse error at byte ${Math.floor((r.parseError.bit ?? 0) / 8)}`, true);
  else if (r.bitsConsumed < r.bitLength) {
    setStatus(`Parsed ${size(r.bitsConsumed)} of ${size(r.bitLength)}; the rest is left over`, true);
  } else setStatus(`Parsed ${size(r.bitLength)}`);

  $('details').classList.add('muted');
  $('details').textContent = 'Select an element in the schema, the infoset or the data.';
  hex.scrollTop = 0;
  renderHex();
}

// ---------------------------------------------------------------------------------------
// Inputs

function setFiles(files) {
  state.files = files;
  const names = [...files.keys()];
  if (!files.has(state.main)) state.main = names.find((n) => n.endsWith('.dfdl.xsd')) ?? names[0] ?? '';
  $('main').replaceChildren(...names.map((n) => new Option(n, n, false, n === state.main)));
  state.root = '';
}

function setData(name, bytes) {
  state.data = bytes;
  $('data-name').textContent = `${name}, ${bytes.length} bytes`;
}

async function loadExample(example) {
  setFiles(new Map([[example.file, await (await fetch(example.schema)).text()]]));
  setData(example.dataFile, new Uint8Array(await (await fetch(example.data)).arrayBuffer()));
  await update();
}

$('schema-files').addEventListener('change', async (ev) => {
  const files = new Map();
  for (const f of ev.target.files) files.set(f.name, await f.text());
  setFiles(files);
  $('example').value = '';
  await update();
});

$('data-file').addEventListener('change', async (ev) => {
  const f = ev.target.files[0];
  if (!f) return;
  setData(f.name, new Uint8Array(await f.arrayBuffer()));
  $('example').value = '';
  await update();
});

$('main').addEventListener('change', async (ev) => {
  state.main = ev.target.value;
  state.root = '';
  await update();
});

$('root').addEventListener('change', async (ev) => {
  state.root = ev.target.value;
  await update();
});

$('example').addEventListener('change', async (ev) => {
  const example = EXAMPLES[+ev.target.value];
  if (example) await loadExample(example);
});

for (const button of document.querySelectorAll('.tabs button')) {
  button.addEventListener('click', () => {
    for (const b of document.querySelectorAll('.tabs button')) b.classList.toggle('active', b === button);
    $('infoset-tree').hidden = button.dataset.view !== 'tree';
    $('xml').hidden = button.dataset.view !== 'xml';
  });
}

EXAMPLES.forEach((e, i) => $('example').append(new Option(e.name, i)));

try {
  await loadProcessor();
  setStatus('Choose an example, or load a schema and data');
  $('example').value = '0';
  await loadExample(EXAMPLES[0]);
} catch (err) {
  setStatus(err.message, true);
}
