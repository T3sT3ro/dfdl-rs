// The text of the schema files, which can be edited.
import { byId, h } from './dom.ts';

const EDIT_DELAY_MS = 300;

const view = document.querySelector<HTMLInputElement>('[name="schema-view"][value="source"]')!;
const file = byId('source-file', HTMLSelectElement);
const text = byId('source-text', HTMLTextAreaElement);

let files = new Map<string, string>();

/** Calls `onEdit` when the user has changed a file and then stopped typing. */
export function initSource(onEdit: () => void) {
  let timer: number | undefined;
  text.addEventListener('input', () => {
    files.set(file.value, text.value);
    markLine(null);
    clearTimeout(timer);
    timer = window.setTimeout(onEdit, EDIT_DELAY_MS);
  });
  file.addEventListener('change', () => showFile(file.value));
}

/** Shows the main file. Edits change the map. */
export function setSourceFiles(newFiles: Map<string, string>, main: string) {
  files = newFiles;
  file.replaceChildren(...Array.from(files.keys(), (name) => h('option', {}, name)));
  showFile(main);
}

export const hasSource = (name: string | null | undefined): name is string => name != null && files.has(name);

/** Marks a line, and scrolls to it if it is not visible. */
export function showLine(name: string, line: number) {
  if (file.value !== name) showFile(name);
  markLine(line);
  const lineHeight = parseFloat(getComputedStyle(text).lineHeight);
  const top = (line - 1) * lineHeight;
  if (top < text.scrollTop || top + 2 * lineHeight > text.scrollTop + text.clientHeight) {
    text.scrollTop = top - text.clientHeight / 3;
  }
}

/** Switches to the source and shows a line. */
export function openLine(name: string, line: number) {
  view.checked = true;
  showLine(name, line);
}

function showFile(name: string) {
  file.value = name;
  text.value = files.get(name) ?? '';
  text.scrollTo(0, 0);
  markLine(null);
}

function markLine(line: number | null) {
  if (line === null) text.style.removeProperty('--marked-line');
  else text.style.setProperty('--marked-line', String(line));
}
