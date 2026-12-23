// The Dock's magnification, worked out as src/render.rs and src/main.rs do it.
import { apps, DIVIDER } from './apps';

/** How far the magnification reaches either side of the pointer, in icon slots. */
const REACH = 2.5;
/** Seconds to grow and to shrink back. */
const GROW = 0.15;
const SHRINK = 0.2;
/** One bounce of a launching app, and how high it goes as a share of the icon. */
const BOUNCE_MS = 600;
const BOUNCE_HEIGHT = 0.5;

const clamp = (v: number, low: number, high: number) => Math.min(high, Math.max(low, v));

export function createDock(demo: HTMLElement, still: () => boolean) {
  const dock = demo.querySelector<HTMLElement>('[data-dock]')!;
  const buttons = [...dock.querySelectorAll<HTMLElement>('[data-app]')];
  const count = apps.length;

  let size = 40;
  let magnification = 1.75;
  let cursor = 0;
  let amount = 0;
  let target = 0;
  let last = 0;
  let frame = 0;

  /** The biggest icon that leaves the Dock room to grow. Dock.astro's --icon has the same sum. */
  const mostSize = () => (demo.clientWidth - 16) / 10.9;

  function metrics() {
    const icon = Math.min(size, mostSize());
    const gap = (icon * 10) / 48;
    const restLeft = (i: number) => i * (icon + gap) + (i >= DIVIDER ? gap : 0);
    const row = restLeft(count - 1) + icon;
    // On a narrow screen the icons grow only as far as the screen has room for
    const room = demo.clientWidth - 8 - row - 2 * gap;
    const most = Math.max(1, 1 + room / (REACH * icon));
    return { icon, gap, restLeft, row, big: Math.min(magnification, most) };
  }

  function draw() {
    if (amount === 0) {
      dock.style.left = dock.style.translate = '';
      for (const b of buttons) b.style.width = b.style.height = '';
      return;
    }
    const { icon, gap, restLeft, row, big } = metrics();
    const u = clamp(cursor - (demo.clientWidth - row) / 2, -gap, row + gap);
    const reach = REACH * (icon + gap);
    const eased = amount * amount * (3 - 2 * amount);
    const sizes = buttons.map((_, i) => {
      const distance = Math.abs(u - (restLeft(i) + icon / 2));
      const weight = distance < reach ? (1 + Math.cos((Math.PI * distance) / reach)) / 2 : 0;
      return icon * (1 + (big - 1) * eased * weight);
    });
    const lefts: number[] = [];
    let x = 0;
    sizes.forEach((s, i) => {
      if (i === DIVIDER) x += gap;
      lefts.push(x);
      x += s + gap;
    });
    const end = x - gap;

    // The point under the pointer stays under it, so icons never slide away from it
    let mapped = u;
    if (u >= row) mapped = end + (u - row);
    else if (u > 0) {
      let k = count - 1;
      while (k > 0 && restLeft(k) > u) k--;
      const to = k === count - 1 ? row : restLeft(k + 1);
      const stop = k === count - 1 ? end : lefts[k + 1];
      mapped = lefts[k] + ((u - restLeft(k)) / (to - restLeft(k))) * (stop - lefts[k]);
    }
    dock.style.left = `${(demo.clientWidth - row) / 2 - gap + u - mapped}px`;
    dock.style.translate = 'none';
    buttons.forEach((b, i) => (b.style.width = b.style.height = `${sizes[i]}px`));
  }

  function step(now: number) {
    const elapsed = Math.min(0.05, (now - last) / 1000);
    last = now;
    if (still()) amount = target;
    else if (target > amount) amount = Math.min(target, amount + elapsed / GROW);
    else amount = Math.max(target, amount - elapsed / SHRINK);
    draw();
    frame = amount === target ? 0 : requestAnimationFrame(step);
  }
  function wake() {
    if (frame) return;
    last = performance.now();
    frame = requestAnimationFrame(step);
  }

  function over(x: number | null) {
    const at = x === null ? -1 : buttons.findIndex((b) => {
      const r = b.getBoundingClientRect();
      return x >= r.left && x <= r.right;
    });
    buttons.forEach((b, i) => b.classList.toggle('over', i === at));
  }
  function pointer(e: PointerEvent) {
    cursor = e.clientX - demo.getBoundingClientRect().left - demo.clientLeft;
    target = 1;
    over(e.clientX);
    wake();
  }
  function leave() {
    target = 0;
    over(null);
    wake();
  }
  dock.addEventListener('pointerdown', pointer);
  dock.addEventListener('pointermove', pointer);
  dock.addEventListener('pointerleave', leave);
  dock.addEventListener('pointercancel', leave);

  // One Tab stop, with the arrows moving along the icons
  dock.addEventListener('keydown', (e) => {
    const at = buttons.indexOf(document.activeElement as HTMLElement);
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: count - 1 }[e.key];
    if (at < 0 || to === undefined) return;
    e.preventDefault();
    buttons[(to + count) % count].focus();
  });
  dock.addEventListener('focusin', (e) => {
    const at = buttons.indexOf(e.target as HTMLElement);
    if (at < 0) return;
    buttons.forEach((b, i) => (b.tabIndex = i === at ? 0 : -1));
    if (!buttons[at].matches(':focus-visible')) return;
    const { icon, restLeft, row } = metrics();
    cursor = (demo.clientWidth - row) / 2 + restLeft(at) + icon / 2;
    target = 1;
    wake();
  });
  dock.addEventListener('focusout', (e) => {
    if (!dock.contains(e.relatedTarget as Node) && !dock.matches(':hover')) leave();
  });

  return {
    icon: (id: string) => buttons.find((b) => b.dataset.app === id)!,
    mostSize,
    redraw: draw,
    set(change: { size?: number; magnification?: number }) {
      size = change.size ?? size;
      magnification = change.magnification ?? magnification;
      dock.style.setProperty('--size', `${size}px`);
      draw();
    },
    bounce(id: string) {
      if (still()) return;
      const svg = this.icon(id).querySelector('.icon')!;
      // A thrown ball: quick up, slowing at the top, quick down
      svg.animate(
        [
          { transform: 'none', easing: 'cubic-bezier(.33,.67,.67,1)' },
          { transform: `translateY(${-BOUNCE_HEIGHT * 100}%)`, easing: 'cubic-bezier(.33,0,.67,.33)' },
          { transform: 'none' },
        ],
        BOUNCE_MS,
      );
    },
  };
}
