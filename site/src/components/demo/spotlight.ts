import { apps } from './apps';
import { calculate } from './sum';

type Kind = 'Applications' | 'System Settings' | 'Folders' | 'Documents';
interface Entry {
  name: string;
  kind: Kind;
  icon: string;
  /** The app it opens, or 'panel' for Control Center */
  opens: string;
  words?: string;
}
interface Row {
  name: string;
  note: string;
  icon: string;
  run: () => void;
}

/** What the right-hand side says, and how many of each kind follow the top hit, as in src/search.rs. */
const kinds: Record<Kind, { note: string; limit: number }> = {
  Applications: { note: 'Application', limit: 3 },
  'System Settings': { note: 'Setting', limit: 4 },
  Folders: { note: 'Folder', limit: 2 },
  Documents: { note: 'Document', limit: 4 },
};
const entries: Entry[] = [
  ...apps.slice(0, 6).map((a): Entry => ({ name: a.name, kind: 'Applications', icon: `di-${a.id}`, opens: a.id, words: a.id })),
  { name: 'Dock size', kind: 'System Settings', icon: 'di-settings', opens: 'settings', words: 'bigger smaller large small' },
  { name: 'Magnification', kind: 'System Settings', icon: 'di-settings', opens: 'settings', words: 'dock zoom bigger enlarge' },
  { name: 'Wi-Fi', kind: 'System Settings', icon: 'di-winsettings', opens: 'panel', words: 'wifi network internet' },
  { name: 'Bluetooth', kind: 'System Settings', icon: 'di-winsettings', opens: 'panel' },
  { name: 'Dark Mode', kind: 'System Settings', icon: 'di-winsettings', opens: 'panel', words: 'light theme appearance' },
  { name: 'Sound', kind: 'System Settings', icon: 'di-winsettings', opens: 'panel', words: 'volume' },
  { name: 'Display', kind: 'System Settings', icon: 'di-winsettings', opens: 'panel', words: 'brightness screen' },
  { name: 'Downloads', kind: 'Folders', icon: 'di-downloads', opens: 'downloads' },
  { name: 'Recycle Bin', kind: 'Folders', icon: 'di-bin', opens: 'bin', words: 'trash' },
  { name: 'Ferry times.txt', kind: 'Documents', icon: 'di-document', opens: 'files' },
  { name: 'Boat repairs.txt', kind: 'Documents', icon: 'di-document', opens: 'files' },
  { name: 'Harbour map.pdf', kind: 'Documents', icon: 'di-document', opens: 'files' },
  { name: 'Lighthouse.jpg', kind: 'Documents', icon: 'di-photos', opens: 'files' },
  { name: 'Tide table.pdf', kind: 'Documents', icon: 'di-document', opens: 'downloads' },
];

function score(entry: Entry, query: string) {
  const name = entry.name.toLowerCase();
  const lead = { Applications: 60, 'System Settings': 40, Folders: 20, Documents: 0 }[entry.kind];
  if (name === query) return 1000 + lead;
  if (name.startsWith(query)) return 900 + lead;
  if (name.split(/[^a-z0-9]+/).some((w) => w.startsWith(query))) return 700 + lead;
  const words = `${name} ${entry.words ?? ''}`.split(/[^a-z0-9]+/);
  if (query.split(/\s+/).every((q) => words.some((w) => w.startsWith(q)))) return 500 + lead;
  return query.length > 1 && name.includes(query) ? 300 + lead : 0;
}

export function createSpotlight(demo: HTMLElement, open: (what: string) => void) {
  const box = demo.querySelector<HTMLElement>('[data-spotlight]')!;
  const input = box.querySelector('input')!;
  const list = box.querySelector<HTMLElement>('[role=listbox]')!;
  const hint = box.querySelector<HTMLElement>('[data-hint]')!;
  const opener = demo.querySelector<HTMLElement>('[data-open-spotlight]')!;
  let rows: Row[] = [];
  let options: HTMLElement[] = [];
  let selected = 0;

  function select(i: number, scroll = true) {
    selected = i;
    options.forEach((o, n) => o.setAttribute('aria-selected', String(n === i)));
    if (options[i]) input.setAttribute('aria-activedescendant', options[i].id);
    else input.removeAttribute('aria-activedescendant');
    // Only the list scrolls: scrollIntoView could move the page too
    const o = options[i];
    if (!scroll || !o) return;
    const top = i === 0 ? 0 : o.offsetTop - list.offsetTop;
    if (top < list.scrollTop) list.scrollTop = top;
    else if (top + o.offsetHeight > list.scrollTop + list.clientHeight) list.scrollTop = top + o.offsetHeight - list.clientHeight + 8;
  }

  function search() {
    const query = input.value.trim().toLowerCase();
    list.replaceChildren();
    rows = [];
    options = [];
    const heading = (text: string) => {
      const h = document.createElement('h4');
      h.textContent = text;
      h.setAttribute('role', 'presentation');
      list.append(h);
    };
    const add = (row: Row) => {
      const i = rows.push(row) - 1;
      const option = document.createElement('div');
      option.id = `demo-hit-${i}`;
      option.setAttribute('role', 'option');
      option.innerHTML = `<svg aria-hidden="true"><use href="#${row.icon}"></use></svg><span></span><small></small>`;
      if (row.icon.startsWith('dg-')) option.querySelector('svg')!.classList.add('glyph');
      option.querySelector('span')!.textContent = row.name;
      option.querySelector('small')!.textContent = row.note;
      option.addEventListener('pointermove', () => selected !== i && select(i, false));
      option.addEventListener('click', () => row.run());
      options.push(option);
      list.append(option);
    };

    if (query) {
      const sum = calculate(query);
      if (sum !== null) {
        heading('Calculator');
        add({
          name: `${input.value.trim()} = ${sum}`,
          note: 'Copy',
          icon: 'dg-sum',
          run() {
            navigator.clipboard?.writeText(sum).catch(() => {});
            hide(true);
          },
        });
      }
      const row = (e: Entry): Row => ({
        name: e.name,
        note: kinds[e.kind].note,
        icon: e.icon,
        run() {
          hide(false);
          open(e.opens);
        },
      });
      const found = entries
        .map((entry) => ({ entry, points: score(entry, query) }))
        .filter((f) => f.points > 0)
        .sort((a, b) => b.points - a.points)
        .map((f) => f.entry);
      const top = found.shift();
      if (top) {
        heading('Top Hit');
        add(row(top));
      }
      for (const [kind, { limit }] of Object.entries(kinds)) {
        const some = found.filter((e) => e.kind === kind).slice(0, limit);
        if (some.length) heading(kind);
        some.forEach((e) => add(row(e)));
      }
    }
    list.hidden = !rows.length;
    input.setAttribute('aria-expanded', String(rows.length > 0));
    hint.hidden = rows.length > 0;
    hint.textContent = query ? 'Nothing on this small desktop matches' : 'Try “notepad”, “dock size” or “12*3”';
    select(0);
  }

  function show() {
    input.value = '';
    search();
    box.hidden = false;
    opener.setAttribute('aria-expanded', 'true');
    input.focus({ preventScroll: true });
  }
  function hide(giveFocusBack: boolean) {
    if (box.hidden) return;
    box.hidden = true;
    opener.setAttribute('aria-expanded', 'false');
    if (giveFocusBack) opener.focus({ preventScroll: true });
  }

  input.addEventListener('input', search);
  box.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    const n = rows.length;
    if (e.key === 'Escape') {
      // Esc clears the search first, then puts Spotlight away
      if (input.value) {
        input.value = '';
        search();
      } else hide(true);
    } else if (e.key === 'ArrowDown' && n) select((selected + 1) % n);
    else if (e.key === 'ArrowUp' && n) select((selected + n - 1) % n);
    else if (e.key === 'Enter') rows[selected]?.run();
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
  // A press anywhere else in the box keeps the typing where it is
  box.addEventListener('pointerdown', (e) => e.target !== input && e.preventDefault());
  opener.addEventListener('click', () => (box.hidden ? show() : hide(true)));

  return { box, opener, hide };
}
