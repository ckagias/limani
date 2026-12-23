import { nameOf } from './apps';
import { createDock } from './dock';
import { createGenie, stillCopy } from './genie';
import { createMenu } from './menu';
import { createSpotlight } from './spotlight';
import { createNotificationCenter } from './widgets';

export function start(demo: HTMLElement) {
  const all = <T extends HTMLElement>(q: string) => [...demo.querySelectorAll<T>(q)];
  const one = <T extends HTMLElement>(q: string) => demo.querySelector<T>(q)!;
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const dock = createDock(demo, () => calm.matches);
  const genie = createGenie(demo);

  // Windows
  const windows = new Map(all('[data-window]').map((w) => [w.dataset.window!, w]));
  const running = new Set(['notes']);
  let order = ['notes'];
  const inFront = () => order.at(-1);

  function refresh() {
    order.forEach((id, i) => (windows.get(id)!.style.zIndex = String(i + 1)));
    for (const id of windows.keys()) {
      dock.icon(id).classList.toggle('running', running.has(id));
      dock.icon(id).classList.toggle('front', inFront() === id);
      windows.get(id)!.classList.toggle('front', inFront() === id);
    }
    demo.classList.toggle('covered', order.length > 0);
    one('[data-front]').textContent = inFront() ? nameOf(inFront()!) : 'Desktop';
  }
  function raise(id: string) {
    if (inFront() === id) return;
    order = [...order.filter((o) => o !== id), id];
    refresh();
  }
  // Minimized windows come back out of their icon; a launched app's window just appears
  const minimized = new Set<string>();
  function show(id: string, focus = true) {
    const el = windows.get(id)!;
    const hidden = el.hidden;
    el.hidden = false;
    running.add(id);
    raise(id);
    if (minimized.delete(id) && !calm.matches) genie.pour(el, dock.icon(id), true);
    else if (hidden && !calm.matches)
      el.animate([{ opacity: 0, scale: 0.96 }, { opacity: 1, scale: 1 }], { duration: 150, easing: 'ease-out' });
    if (focus) el.focus({ preventScroll: true });
  }
  function putAway(id: string, quit: boolean) {
    const el = windows.get(id)!;
    const hadFocus = el.contains(document.activeElement);
    order = order.filter((o) => o !== id);
    // Closing never plays the genie, as in the app
    if (quit) {
      running.delete(id);
      minimized.delete(id);
      genie.stop(el);
    } else {
      minimized.add(id);
      if (!calm.matches) genie.pour(el, dock.icon(id), false);
    }
    el.hidden = true;
    refresh();
    if (hadFocus) dock.icon(id).focus({ preventScroll: true });
  }
  // The green light: the window fills the room between the menu bar and the Dock, and goes back
  const places = new Map<HTMLElement, { left: string; top: string }>();
  const dockBox = one('[data-dock]');
  const fill = (el: HTMLElement) =>
    Object.assign(el.style, { left: '0px', top: '30px', width: '100%', height: `${dockBox.offsetTop - 36}px` });
  function zoom(el: HTMLElement) {
    const box = () => ({ left: `${el.offsetLeft}px`, top: `${el.offsetTop}px`, width: `${el.offsetWidth}px`, height: `${el.offsetHeight}px` });
    const from = box();
    const was = places.get(el);
    if (was) {
      places.delete(el);
      Object.assign(el.style, was, { width: '', height: '' });
    } else {
      places.set(el, { left: el.style.left, top: el.style.top });
      fill(el);
    }
    el.classList.toggle('zoomed', !was);
    const button = el.querySelector('[data-zoom]')!;
    button.setAttribute('aria-label', `${was ? 'Maximize' : 'Restore'} ${el.getAttribute('aria-label')}`);
    if (!calm.matches) el.animate([from, box()], { duration: 200, easing: 'ease-out' });
  }

  const launching = new Set<string>();
  function open(id: string) {
    if (running.has(id) || calm.matches) return show(id);
    if (launching.has(id)) return;
    launching.add(id);
    dock.bounce(id);
    setTimeout(() => {
      launching.delete(id);
      // Somebody who has moved on to something else meanwhile keeps their place
      const at = document.activeElement;
      show(id, !at || at === document.body || at === dock.icon(id));
    }, 380);
  }
  for (const id of windows.keys())
    dock.icon(id).addEventListener('click', () => (inFront() === id ? putAway(id, false) : open(id)));

  for (const [id, el] of windows) {
    el.addEventListener('pointerdown', () => raise(id));
    el.addEventListener('focusin', () => raise(id));
    el.querySelector('[data-minimize]')!.addEventListener('click', () => putAway(id, false));
    el.querySelector('[data-close]')!.addEventListener('click', () => putAway(id, true));
    el.querySelector('[data-zoom]')!.addEventListener('click', () => zoom(el));
    const grip = el.querySelector<HTMLElement>('[data-grip]')!;
    grip.addEventListener('pointerdown', (e) => {
      if (e.button || places.has(el) || (e.target as Element).closest('button')) return;
      const dx = e.clientX - el.offsetLeft;
      const dy = e.clientY - el.offsetTop;
      const move = (m: PointerEvent) => {
        const left = Math.min(demo.clientWidth - 90, Math.max(90 - el.offsetWidth, m.clientX - dx));
        const top = Math.min(demo.clientHeight - 90, Math.max(30, m.clientY - dy));
        el.style.left = `${left}px`;
        el.style.top = `${top}px`;
      };
      grip.setPointerCapture(e.pointerId);
      grip.addEventListener('pointermove', move);
      grip.addEventListener('lostpointercapture', () => grip.removeEventListener('pointermove', move), { once: true });
    });
    grip.addEventListener('dblclick', (e) => (e.target as Element).closest('button') || zoom(el));
  }

  // Control Center
  const panel = one('[data-panel]');
  const panelButton = one('[data-open-panel]');
  function showPanel(on: boolean) {
    panel.hidden = !on;
    panelButton.setAttribute('aria-expanded', String(on));
  }
  panelButton.addEventListener('click', () => showPanel(panel.hidden));

  const spotlight = createSpotlight(demo, (what) => {
    if (what !== 'panel') return open(what);
    showPanel(true);
    panelButton.focus({ preventScroll: true });
  });

  const menu = createMenu(demo, {
    open: (id) => show(id),
    front: inFront,
    quit: (id) => putAway(id, true),
  });

  // What hangs from the menu bar: a press or the focus going elsewhere puts each away
  const hanging = [
    { box: panel, opener: panelButton, hide: (focus: boolean) => {
      if (panel.hidden) return;
      showPanel(false);
      if (focus) panelButton.focus({ preventScroll: true });
    } },
    spotlight,
    menu,
    createNotificationCenter(demo),
  ];
  const putBack = (at: Node) => {
    for (const h of hanging) if (!h.box.contains(at) && !h.opener.contains(at)) h.hide(false);
  };
  document.addEventListener('pointerdown', (e) => putBack(e.target as Node));
  demo.addEventListener('focusout', (e) => e.relatedTarget && putBack(e.relatedTarget as Node));
  // Spotlight and the menu take Esc themselves
  demo.addEventListener('keydown', (e) => {
    if (e.key !== 'Escape') return;
    for (const h of hanging) h.hide(h.box.contains(document.activeElement));
  });

  // Its switches
  const page = document.documentElement;
  const button = (name: string) => one(`[data-switch=${name}]`);
  const does: Record<string, (on: boolean) => void> = {
    wifi(on) {
      button('wifi').querySelector('[data-state]')!.textContent = on ? 'Harbour' : 'Off';
      one('[data-wifi-mark]').classList.toggle('off', !on);
    },
    bluetooth(on) {
      button('bluetooth').querySelector('[data-state]')!.textContent = on ? 'On' : 'Off';
      one('[data-bluetooth-mark]').toggleAttribute('hidden', !on);
    },
    focus(on) {
      one('[data-focus-mark]').toggleAttribute('hidden', !on);
    },
    dark(on) {
      page.dataset.theme = on ? 'dark' : 'light';
      try {
        localStorage.setItem('starlight-theme', page.dataset.theme);
      } catch {} // storage is blocked: the choice lasts until the page closes
    },
  };
  for (const b of all('[data-switch]'))
    b.addEventListener('click', () => {
      const on = b.getAttribute('aria-pressed') !== 'true';
      b.setAttribute('aria-pressed', String(on));
      does[b.dataset.switch!](on);
    });
  const theme = () => button('dark').setAttribute('aria-pressed', String(page.dataset.theme === 'dark'));
  new MutationObserver(theme).observe(page, { attributeFilter: ['data-theme'] });
  theme();

  let thumb: HTMLElement | undefined;
  let thumbTimer = 0;
  one('[data-screenshot]').addEventListener('click', () => {
    showPanel(false);
    panelButton.focus({ preventScroll: true });
    thumb?.remove();
    const copy = stillCopy(demo);
    // The icons stay where they are: the copy's <use> finds the first ones
    copy.querySelectorAll('symbol, .demo-spot, .genie').forEach((s) => s.remove());
    const wide = demo.clientWidth;
    const scale = Math.min(170, wide * 0.36) / wide;
    copy.style.cssText = `width:${wide}px;height:${demo.clientHeight}px;transform:scale(${scale})`;
    thumb = document.createElement('div');
    thumb.className = 'thumb';
    thumb.inert = true;
    thumb.style.cssText = `width:${wide * scale}px;height:${demo.clientHeight * scale}px`;
    thumb.append(copy);
    demo.append(thumb);
    if (!calm.matches) thumb.animate([{ transform: 'translateX(120%)' }, { transform: 'none' }], { duration: 300, easing: 'ease-out' });
    clearTimeout(thumbTimer);
    thumbTimer = window.setTimeout(() => thumb?.remove(), 5000);
  });

  let playing = true;
  const players = all('[data-play]');
  for (const p of players)
    p.addEventListener('click', () => {
      playing = !playing;
      for (const q of players) {
        q.setAttribute('aria-label', playing ? 'Pause' : 'Play');
        q.querySelector('use')!.setAttribute('href', playing ? '#dg-pause' : '#dg-play');
      }
    });

  // Browsers can bring back a slider's last place on reload, so each is read once at the start too
  const slide = (q: string, set: (v: number) => void) => {
    const input = one<HTMLInputElement>(q);
    const read = () => set(Number(input.value));
    input.addEventListener('input', read);
    read();
    return input;
  };
  slide('[data-brightness]', (v) => (one('[data-dim]').style.opacity = String((1 - v / 100) * 0.6)));
  slide('[data-sound]', (v) => one('[data-sound-mark] use').setAttribute('href', v ? '#dg-speaker' : '#dg-muted'));
  // The size asked for, which a narrow desktop may not have room for
  let wanted = 0;
  const size = slide('[data-size]', (v) => {
    dock.set({ size: (wanted = v) });
    for (const el of places.keys()) fill(el);
  });
  // Off for those who asked for less motion; the slider still turns it on
  if (calm.matches) one<HTMLInputElement>('[data-magnification]').value = '1';
  slide('[data-magnification]', (v) => dock.set({ magnification: v }));

  new ResizeObserver(() => {
    genie.stopAll();
    size.max = String(Math.max(25, Math.min(72, Math.floor(dock.mostSize()))));
    size.value = String(wanted);
    for (const el of windows.values()) if (!places.has(el)) el.style.left = el.style.top = '';
    // Windows that were maximized go back to where they started
    for (const place of places.values()) place.left = place.top = '';
    dock.redraw();
    for (const el of places.keys()) fill(el);
  }).observe(demo);

  // The clock, as the app writes it: Thu 17 Dec 13:53
  const clock = one<HTMLTimeElement>('[data-clock]');
  const tell = () => {
    const now = new Date();
    const part = (o: Intl.DateTimeFormatOptions) => now.toLocaleString('en-GB', o);
    clock.children[0].textContent = `${part({ weekday: 'short' })} ${now.getDate()} ${part({ month: 'short' })}`;
    clock.children[1].textContent = part({ hour: '2-digit', minute: '2-digit' });
    setTimeout(tell, 60_050 - (now.getTime() % 60_000));
  };
  tell();
  refresh();
}
