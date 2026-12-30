// The data as a table of bytes. Only the visible rows exist, between two empty rows that have
// the height of the others.
import { h } from './dom.ts';
import { type Model, Paint, fillBytes } from './model.ts';
import type { BitRange } from './processor.ts';

const BYTES_PER_ROW = 16;
const EXTRA_ROWS = 4;
const PAINT_CLASSES = { [Paint.None]: '', [Paint.FieldA]: 'a', [Paint.FieldB]: 'b', [Paint.Markup]: 'markup' };

const hex = (n: number, digits: number) => n.toString(16).padStart(digits, '0');

export class ByteTable {
  readonly #container: HTMLElement;
  readonly #rows = h('tbody');
  readonly #head: HTMLTableSectionElement;
  #data = new Uint8Array();
  #model: Model | undefined;
  /** For each byte: 0, 1 if it is selected, or 2 if it holds the selected value. */
  #marks = new Uint8Array();

  constructor(container: HTMLElement, onByte: (byte: number, event: 'click' | 'mouseover') => void) {
    this.#container = container;
    const columns = Array.from({ length: BYTES_PER_ROW }, (_, i) => h('th', { scope: 'col' }, hex(i, 1)));
    this.#head = h('thead', {}, h('tr', {}, h('th', { scope: 'col' }, 'Offset'), ...columns, h('th', { scope: 'col' }, 'Text')));
    container.replaceChildren(h('table', {}, this.#head, this.#rows));
    container.addEventListener('scroll', () => this.#render());
    new ResizeObserver(() => this.#render()).observe(container);
    for (const type of ['click', 'mouseover'] as const) {
      this.#rows.addEventListener(type, (event) => {
        const byte = (event.target as HTMLElement).dataset['byte'];
        if (byte !== undefined) onByte(Number(byte), type);
      });
    }
  }

  show(model: Model, data: Uint8Array<ArrayBuffer>) {
    if (data !== this.#data) this.#container.scrollTop = 0;
    this.#model = model;
    this.#data = data;
    this.mark([], []);
  }

  mark(selected: BitRange[], values: BitRange[]) {
    this.#marks = new Uint8Array(this.#data.length);
    for (const range of selected) fillBytes(this.#marks, range, 1);
    for (const range of values) fillBytes(this.#marks, range, 2);
    this.#render();
  }

  scrollTo(byte: number) {
    const height = this.#rowHeight();
    const top = Math.floor(byte / BYTES_PER_ROW) * height;
    const visible = this.#container.clientHeight - this.#head.offsetHeight;
    const { scrollTop } = this.#container;
    if (top < scrollTop || top + height > scrollTop + visible) this.#container.scrollTop = top - visible / 3;
    this.#render();
  }

  #rowHeight(): number {
    return parseFloat(getComputedStyle(this.#container).getPropertyValue('--row'));
  }

  #render() {
    const height = this.#rowHeight();
    const count = Math.ceil(this.#data.length / BYTES_PER_ROW);
    const first = Math.max(0, Math.floor(this.#container.scrollTop / height) - EXTRA_ROWS);
    const last = Math.min(count, first + Math.ceil(this.#container.clientHeight / height) + 2 * EXTRA_ROWS);
    const space = (rows: number) => {
      const row = h('tr', { ariaHidden: 'true' });
      row.style.height = `${rows * height}px`;
      return row;
    };
    const rows = Array.from({ length: Math.max(0, last - first) }, (_, i) => this.#row(first + i));
    this.#rows.replaceChildren(space(first), ...rows, space(count - last));
  }

  #row(row: number): HTMLTableRowElement {
    const start = row * BYTES_PER_ROW;
    const cells: HTMLElement[] = [];
    const text = h('td', { className: 'text' });
    for (let byte = start; byte < start + BYTES_PER_ROW; byte++) {
      const value = this.#data[byte];
      if (value === undefined) {
        cells.push(h('td'));
        continue;
      }
      const className = this.#className(byte);
      const cell = h('td', { className, textContent: hex(value, 2) });
      const char = h('span', { className, textContent: value >= 0x20 && value < 0x7f ? String.fromCharCode(value) : '.' });
      cell.dataset['byte'] = char.dataset['byte'] = String(byte);
      cells.push(cell);
      text.append(char);
    }
    return h('tr', {}, h('th', { scope: 'row' }, hex(start, 8)), ...cells, text);
  }

  #className(byte: number): string {
    const model = this.#model!;
    const { bitsConsumed, parseError } = model.result;
    const classes = [PAINT_CLASSES[model.paint[byte] as keyof typeof PAINT_CLASSES]];
    if (this.#marks[byte]) classes.push(this.#marks[byte] === 2 ? 'value' : 'selected');
    if (bitsConsumed !== undefined && byte * 8 >= bitsConsumed) classes.push('rest');
    if (parseError?.bit != null && byte === Math.floor(parseError.bit / 8)) classes.push('error');
    return classes.join(' ');
  }
}
