// A tree of <details> elements. The name of each item is a link, so the browser handles the
// keyboard, the history and the opening of items.
import { h } from './dom.ts';
import type { Item } from './model.ts';

// At first, a tree opens items up to this depth that have at most this many children.
const OPEN_DEPTH = 4;
const OPEN_CHILDREN = 64;
// An item shows this many children at first, and more on request.
const CHILDREN_PER_PAGE = 500;

interface Row {
  link: HTMLAnchorElement;
  /** Absent for an item without children. */
  branch?: { details: HTMLDetailsElement; list: HTMLUListElement; shown: number };
}

export class Tree<T> {
  readonly #container: HTMLElement;
  readonly #label: (item: T) => (Node | string)[];
  #items: Item<T>[] = [];
  #rows = new Map<number, Row>();
  /** Which items are open, by path. It survives a new result for the same schema. */
  #open = new Map<string, boolean>();

  constructor(container: HTMLElement, label: (item: T) => (Node | string)[]) {
    this.#container = container;
    this.#label = label;
  }

  show(items: Item<T>[], keepOpen: boolean) {
    this.#items = items;
    this.#rows.clear();
    if (!keepOpen) this.#open.clear();
    const [root] = items;
    this.#container.replaceChildren(...(root ? [h('ul', {}, this.#row(root, 0))] : []));
  }

  /** Opens the ancestors of an item and scrolls to it. */
  reveal(item: Item<T>) {
    const ancestors: Item<T>[] = [];
    for (let p = item.parent; p !== null; p = this.#items[p]!.parent) ancestors.unshift(this.#items[p]!);
    for (const [i, ancestor] of ancestors.entries()) {
      const { branch } = this.#rows.get(ancestor.id)!;
      const child = ancestors[i + 1] ?? item;
      this.#fill(ancestor, i, ancestor.children.indexOf(child.id) + 1);
      branch!.details.open = true;
    }
    this.#rows.get(item.id)!.link.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  /** Marks the selected item, and the items of the other tree that belong to it. */
  mark(selected: Item<T> | undefined, related: Item<T>[] = []) {
    for (const link of this.#container.querySelectorAll('a[aria-current], a.related')) {
      link.removeAttribute('aria-current');
      link.classList.remove('related');
    }
    if (selected) this.#rows.get(selected.id)?.link.setAttribute('aria-current', 'true');
    for (const item of related) this.#rows.get(item.id)?.link.classList.add('related');
  }

  #row(item: Item<T>, depth: number): HTMLLIElement {
    const link = h('a', { href: `#${item.path}` }, ...this.#label(item.json));
    if (item.children.length === 0) {
      this.#rows.set(item.id, { link });
      return h('li', {}, link);
    }
    const list = h('ul');
    const details = h('details', {}, h('summary', {}, link), list);
    this.#rows.set(item.id, { link, branch: { details, list, shown: 0 } });
    // Children are created when they are needed, because an infoset can be large.
    details.addEventListener('toggle', () => {
      this.#open.set(item.path, details.open);
      if (details.open) this.#fill(item, depth, 1);
    });
    if (this.#open.get(item.path) ?? (depth < OPEN_DEPTH && item.children.length <= OPEN_CHILDREN)) {
      this.#fill(item, depth, 1);
      details.open = true;
    }
    return h('li', {}, details);
  }

  /** Creates pages of children until at least `count` children exist. */
  #fill(item: Item<T>, depth: number, count: number) {
    const branch = this.#rows.get(item.id)!.branch!;
    while (branch.shown < count) {
      const page = item.children.slice(branch.shown, branch.shown + CHILDREN_PER_PAGE);
      branch.list.querySelector(':scope > .more')?.remove();
      branch.list.append(...page.map((id) => this.#row(this.#items[id]!, depth + 1)));
      branch.shown += page.length;
      const rest = item.children.length - branch.shown;
      if (rest > 0) {
        const more = h('button', { type: 'button', textContent: `Show more (${rest} left)` });
        more.addEventListener('click', () => this.#fill(item, depth, branch.shown + 1));
        branch.list.append(h('li', { className: 'more' }, more));
      }
    }
  }
}
