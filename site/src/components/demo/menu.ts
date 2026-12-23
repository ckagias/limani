// The anchor's menu: opening, the highlight that follows pointer and arrow keys, and Recent Items.
import { nameOf } from './apps';

interface Does {
  open(id: string): void;
  /** The app in front, if any. */
  front(): string | undefined;
  quit(id: string): void;
}

export function createMenu(demo: HTMLElement, does: Does) {
  const one = <T extends HTMLElement>(q: string) => demo.querySelector<T>(q)!;
  const box = one('[data-menu]');
  const opener = one('[data-open-menu]');
  const main = one('[data-main]');
  const sub = one('[data-sub]');
  const recent = one('[data-act=recent]');
  const quit = one('[data-act=quit]');
  const clear = one('[data-clear]');
  const rows = (sheet: HTMLElement) => [...sheet.querySelectorAll<HTMLElement>('button:not([aria-disabled=true])')];
  const focus = (el: HTMLElement) => el.focus({ preventScroll: true });

  function unfold(on: boolean) {
    sub.hidden = !on;
    recent.setAttribute('aria-expanded', String(on));
    if (!on) return;
    // Beside its row, or over the menu where there's no room
    sub.style.top = `${main.offsetTop + recent.offsetTop - 5}px`;
    sub.style.left = `${Math.min(main.offsetLeft + main.offsetWidth - 3, demo.clientWidth - sub.offsetWidth - 8)}px`;
  }

  function hide(giveFocusBack: boolean) {
    if (box.hidden) return;
    unfold(false);
    box.hidden = true;
    opener.setAttribute('aria-expanded', 'false');
    if (giveFocusBack) focus(opener);
  }

  function show(keyboard: boolean) {
    const front = does.front();
    quit.querySelector('span')!.textContent = front ? `Force Quit ${nameOf(front)}` : 'Force Quit…';
    quit.querySelector('small')!.hidden = !!front;
    box.hidden = false;
    opener.setAttribute('aria-expanded', 'true');
    // Nothing is lit until the pointer or a key picks a row
    focus(keyboard ? rows(main)[0] : main);
  }

  opener.addEventListener('click', (e) => (box.hidden ? show(e.detail === 0) : hide(true)));
  opener.addEventListener('keydown', (e) => {
    if (e.key !== 'ArrowDown') return;
    e.preventDefault();
    if (box.hidden) show(true);
    else focus(rows(main)[0]);
  });

  function choose(row: HTMLElement) {
    if (row.getAttribute('aria-disabled') === 'true') return;
    if (row === recent) {
      unfold(true);
      return focus(rows(sub)[0]);
    }
    if (row === clear) {
      sub.querySelectorAll('[data-recent]').forEach((b) => b.remove());
      clear.setAttribute('aria-disabled', 'true');
      return hide(true);
    }
    const front = does.front();
    hide(true);
    if (row.dataset.act === 'settings') does.open('settings');
    else if (row.dataset.open) does.open(row.dataset.open);
    else if (row === quit && front) does.quit(front);
  }

  for (const sheet of [main, sub]) {
    sheet.addEventListener('pointermove', (e) => {
      if (e.pointerType === 'touch') return;
      const row = (e.target as Element).closest('button');
      if (sheet === main) unfold(row === recent);
      // Off the rows nothing is lit
      focus(row && row.getAttribute('aria-disabled') !== 'true' ? row : main);
    });
    sheet.addEventListener('click', (e) => {
      const row = (e.target as Element).closest('button');
      if (!row) return;
      // A tap on Recent Items folds and unfolds it, without moving into it
      if (row === recent && e.detail) return unfold(sub.hidden || matchMedia('(hover: hover)').matches);
      choose(row);
    });
  }

  box.addEventListener('keydown', (e) => {
    const sheet = sub.contains(document.activeElement) ? sub : main;
    const list = rows(sheet);
    const at = list.indexOf(document.activeElement as HTMLElement);
    if (e.key === 'ArrowDown') focus(list[(at + 1) % list.length]);
    else if (e.key === 'ArrowUp') focus(list[(Math.max(at, 0) + list.length - 1) % list.length]);
    else if (e.key === 'Home') focus(list[0]);
    else if (e.key === 'End') focus(list.at(-1)!);
    else if (e.key === 'ArrowRight' && document.activeElement === recent) choose(recent);
    else if ((e.key === 'ArrowLeft' || e.key === 'Escape') && sheet === sub) {
      unfold(false);
      focus(recent);
    } else if (e.key === 'Escape') hide(true);
    else if (e.key === 'Tab') return hide(true);
    else return;
    e.preventDefault();
    e.stopPropagation();
  });

  return { box, opener, hide };
}
