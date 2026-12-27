// This season's weather over the hero's desktop, by the month on the visitor's clock. It moves as
// the Seasons section's scenes do (seasons.ts): things fall, settle on the windows and the Dock,
// slide off when those move, and a quick pointer sweeps them away.
import { isPaused, onPause, still } from './pause';

type Season = 'spring' | 'summer' | 'autumn' | 'winter';
type Flake = { x: number; y: number; vx: number; vy: number; r: number; turn: number; spin: number; phase: number; colour: string; thrown: number; near: boolean };
type Pile = { x: number; y: number; drift: Float32Array; lying: Flake[] };
type Ledge = { id: Element; x: number; y: number; w: number; max: number; covered?: number[][] };
type Landed = Ledge & { pile: Pile };
type Box = { x: number; y: number; w: number; h: number };

const petals = ['#ffdee8', '#ffc4d6', '#f8a8c4', '#fff0f4'];
const leaves = ['#d6541c', '#b22222', '#e8a824', '#8c5420', '#c87a28', '#806820'];
const snow = '#ecf4ff';

// one flake for each this many pixels of the desktop
const area: Record<Season, number> = { winter: 2400, spring: 9000, summer: 26000, autumn: 13000 };
const column = 3; // a snow drift is measured in columns this wide
const sweepSpeed = 140; // pixels a second, as in the app

const between = (a: number, b: number) => a + Math.random() * (b - a);

function seasonOfToday(): Season {
  const month = new Date().getMonth();
  return month >= 2 && month <= 4 ? 'spring' : month >= 5 && month <= 7 ? 'summer' : month >= 8 && month <= 10 ? 'autumn' : 'winter';
}

export function weather(demo: HTMLElement) {
  const season = seasonOfToday();
  const canvas = document.createElement('canvas');
  canvas.className = 'weather';
  canvas.setAttribute('aria-hidden', 'true');
  // over the windows and the Dock, under the dimming
  canvas.style.cssText = 'position:absolute;inset:0;z-index:550;width:100%;height:100%;pointer-events:none';
  const context = canvas.getContext('2d');
  if (!context) return;
  const g: CanvasRenderingContext2D = context;
  demo.append(canvas);

  let width = 0;
  let height = 0;
  let falling: Flake[] = [];
  let thrown: Flake[] = [];
  let now: Landed[] = [];
  const piles = new Map<Element, Pile>();
  let time = 0;
  let then = 0;
  let frame = 0;
  let seen = false;

  const shown = (el: Element) => !el.closest('[hidden]') && el.getClientRects().length > 0;
  function inside(el: Element): Box {
    const box = el.getBoundingClientRect();
    const host = demo.getBoundingClientRect();
    return { x: box.left - host.left - demo.clientLeft, y: box.top - host.top - demo.clientTop, w: box.width, h: box.height };
  }

  // Windows and the Dock take what falls. A window behind another only where it shows.
  function ledges(): Ledge[] {
    const windows = [...demo.querySelectorAll<HTMLElement>('[data-window]')]
      .filter(shown)
      .map((el) => ({ el, z: Number(el.style.zIndex) || 1, ...inside(el) }));
    const dock = demo.querySelector('[data-dock]')!;
    const d = inside(dock);
    return [
      ...windows.map((w) => ({
        id: w.el,
        x: w.x + 6,
        y: w.y,
        w: w.w - 12,
        max: 9,
        covered: windows.filter((o) => o.z > w.z && o.y <= w.y && o.y + o.h > w.y).map((o) => [o.x, o.x + o.w]),
      })),
      { id: dock, x: d.x + 12, y: d.y, w: d.w - 24, max: 7 },
    ];
  }
  // kept clear, so that a menu or a panel can be read
  const holes = () =>
    [...demo.querySelectorAll('[data-panel], [data-spotlight], [data-main], [data-sub], [data-nc], .bar')].filter(shown).map(inside);

  const born = (y: number): Flake => {
    const flake: Flake = {
      x: between(0, width),
      y,
      vx: 0,
      vy: 0,
      r: 2,
      turn: between(0, Math.PI * 2),
      spin: between(-1.6, 1.6),
      phase: between(0, Math.PI * 2),
      colour: snow,
      thrown: 0,
      near: Math.random() < 0.5,
    };
    if (season === 'winter') {
      flake.r = between(1, 2.8);
      flake.vy = 14 + flake.r * 13;
    } else if (season === 'spring') {
      flake.r = between(3.2, 5.2);
      flake.vy = between(22, 36);
      flake.colour = petals[(Math.random() * petals.length) | 0];
    } else if (season === 'autumn') {
      flake.r = between(5, 7.5);
      flake.vy = between(30, 48);
      flake.colour = leaves[(Math.random() * leaves.length) | 0];
    } else {
      flake.r = between(1.6, 2.6);
      flake.y = between(height * 0.1, height * 0.92);
    }
    return flake;
  };

  const covered = (ledge: Ledge, x: number) => ledge.covered?.some(([a, b]) => x >= a && x <= b);

  // What lay on something that moved or closed falls off it
  function shed(pile: Pile) {
    pile.drift.forEach((h, i) => {
      if (h > 1 && i % 3 === 0) thrown.push({ ...born(pile.y - h), x: pile.x + i * column, vx: between(-12, 12), vy: between(0, 30), thrown: 1.4 });
    });
    for (const f of pile.lying) thrown.push({ ...f, vx: between(-20, 20), vy: between(0, 30), thrown: 1.4 });
  }

  // snow that was already lying when the visitor arrived
  function lay(ledge: Ledge, pile: Pile) {
    const seed = between(0, Math.PI * 2);
    for (let i = 0; i < pile.drift.length; i++) {
      const ends = Math.min(1, (i + 1) / 6, (pile.drift.length - i) / 6);
      pile.drift[i] = ledge.max * (0.55 + 0.17 * Math.sin(i * 0.17 + seed) + 0.1 * Math.sin(i * 0.53 + seed * 2)) * ends;
    }
  }

  // Matches the piles to where the ledges are now
  function look(first = false) {
    const alive = new Set<Element>();
    now = ledges().map((ledge) => {
      alive.add(ledge.id);
      const columns = Math.max(0, Math.floor(ledge.w / column));
      let pile = piles.get(ledge.id);
      if (pile && (Math.abs(pile.x - ledge.x) > 1.5 || Math.abs(pile.y - ledge.y) > 1.5 || pile.drift.length !== columns)) {
        shed(pile);
        pile = undefined;
      }
      if (!pile) {
        pile = { x: ledge.x, y: ledge.y, drift: new Float32Array(columns), lying: [] };
        piles.set(ledge.id, pile);
        if (first && season === 'winter') lay(ledge, pile);
      }
      return { ...ledge, pile };
    });
    for (const [id, pile] of piles)
      if (!alive.has(id)) {
        shed(pile);
        piles.delete(id);
      }
  }

  function settle(f: Flake, was: number) {
    if (!f.near) return false;
    for (const ledge of now) {
      if (f.x < ledge.x || f.x >= ledge.x + ledge.w) continue;
      const at = Math.floor((f.x - ledge.x) / column);
      if (at >= ledge.pile.drift.length) continue;
      const top = ledge.y - ledge.pile.drift[at];
      if (was > top || f.y < top || covered(ledge, f.x)) continue;
      if (season === 'winter') {
        for (let i = -2; i <= 2; i++) {
          const c = at + i;
          if (c >= 0 && c < ledge.pile.drift.length) ledge.pile.drift[c] = Math.min(ledge.max, ledge.pile.drift[c] + (f.r * 0.3) / (1 + Math.abs(i)));
        }
      } else {
        if (Math.random() > 0.55) return false;
        ledge.pile.lying.push({ ...f, y: top - between(0.5, 3) });
        if (ledge.pile.lying.length > 60) ledge.pile.lying.shift();
      }
      return true;
    }
    return false;
  }

  function step(dt: number) {
    time += dt;
    if (season === 'summer') {
      for (const f of falling) {
        f.phase += between(-2.4, 2.4) * dt;
        const drag = Math.exp(-2.2 * dt);
        f.vx = f.vx * drag + Math.cos(f.phase) * 34 * dt;
        f.vy = f.vy * drag + Math.sin(f.phase) * 34 * dt;
        f.x += f.vx * dt;
        f.y += f.vy * dt;
        if (f.x < 24 || f.x > width - 24) f.phase = Math.PI - f.phase;
        if (f.y < 24 || f.y > height - 24) f.phase = -f.phase;
        f.x = Math.min(width - 4, Math.max(4, f.x));
        f.y = Math.min(height - 4, Math.max(4, f.y));
      }
      return;
    }
    const sway = season === 'winter' ? 9 : 22;
    for (let i = 0; i < falling.length; i++) {
      const f = falling[i];
      const was = f.y;
      f.x += Math.sin(time * 1.3 + f.phase) * sway * dt;
      f.y += f.vy * dt;
      f.turn += f.spin * dt;
      if (settle(f, was) || f.y > height + 8) falling[i] = born(-8);
    }
    for (const f of thrown) {
      f.vy += 220 * dt;
      f.x += f.vx * dt;
      f.y += f.vy * dt;
      f.turn += f.spin * 3 * dt;
      f.thrown -= dt;
    }
    thrown = thrown.filter((f) => f.thrown > 0);
  }

  function shape(f: Flake, pale: boolean) {
    if (season === 'winter') {
      g.beginPath();
      g.arc(f.x, f.y, f.r, 0, Math.PI * 2);
      g.fillStyle = f.colour;
      g.fill();
      if (pale) g.stroke();
      return;
    }
    g.save();
    g.translate(f.x, f.y);
    g.rotate(f.turn);
    g.beginPath();
    g.fillStyle = f.colour;
    if (season === 'spring') g.ellipse(0, 0, f.r, f.r * 0.62, 0, 0, Math.PI * 2);
    else {
      g.moveTo(-f.r, 0);
      g.quadraticCurveTo(0, -f.r * 0.95, f.r, 0);
      g.quadraticCurveTo(0, f.r * 0.95, -f.r, 0);
    }
    g.fill();
    g.restore();
  }

  // the snow lying on one ledge: each unbroken run of it is one drift
  function drifts(ledge: Landed, pale: boolean) {
    const drift = ledge.pile.drift;
    const at = (j: number) => drift[Math.min(drift.length - 1, Math.max(0, j))];
    let run: { x: number; h: number }[] = [];
    const close = () => {
      if (run.length > 1) {
        g.beginPath();
        g.moveTo(run[0].x - 1.5, ledge.y + 1);
        for (const p of run) g.lineTo(p.x, ledge.y - p.h);
        for (let i = run.length - 1; i >= 0; i--) g.lineTo(run[i].x, ledge.y + 1);
        g.closePath();
        g.fillStyle = snow;
        g.fill();
        if (pale) {
          g.beginPath();
          run.forEach((p, i) => (i ? g.lineTo(p.x, ledge.y - p.h) : g.moveTo(p.x, ledge.y - p.h)));
          g.stroke();
        }
      }
      run = [];
    };
    for (let i = 0; i < drift.length; i++) {
      const x = ledge.x + (i + 0.5) * column;
      if (drift[i] < 0.3 || covered(ledge, x)) close();
      else run.push({ x, h: (at(i - 2) + 2 * at(i - 1) + 3 * at(i) + 2 * at(i + 1) + at(i + 2)) / 9 });
    }
    close();
  }

  function paint() {
    g.clearRect(0, 0, width, height);
    // white on the light page needs an edge to be seen at all
    const pale = document.documentElement.dataset.theme === 'light';
    g.strokeStyle = 'rgb(80 112 150 / 0.55)';
    g.lineWidth = 0.8;
    if (season === 'summer') {
      for (const f of falling) {
        const light = 0.55 + 0.45 * Math.sin(time * 2 + f.turn * 3);
        const glow = g.createRadialGradient(f.x, f.y, 0, f.x, f.y, f.r * 6);
        glow.addColorStop(0, `rgb(255 250 186 / ${light})`);
        glow.addColorStop(0.2, `rgb(198 232 72 / ${light * 0.7})`);
        glow.addColorStop(1, 'rgb(198 232 72 / 0)');
        g.fillStyle = glow;
        g.fillRect(f.x - f.r * 6, f.y - f.r * 6, f.r * 12, f.r * 12);
      }
    } else {
      falling.forEach((f) => shape(f, pale));
      thrown.forEach((f) => shape(f, pale));
      for (const ledge of now) {
        ledge.pile.lying.forEach((f) => shape(f, pale));
        if (season === 'winter') drifts(ledge, pale);
      }
    }
    for (const box of holes()) g.clearRect(box.x, box.y, box.w, box.h);
  }

  function sweep(x: number, y: number, vx: number, vy: number) {
    if (Math.hypot(vx, vy) < sweepSpeed) return;
    const fling = (f: Flake) =>
      thrown.push({ ...f, vx: vx * 0.18 + between(-40, 40), vy: -between(30, 120), thrown: between(0.7, 1.3) });
    if (season === 'summer') {
      for (const f of falling) {
        const far = Math.hypot(f.x - x, f.y - y);
        if (far > 70 || !far) continue;
        f.vx = ((f.x - x) / far) * 210;
        f.vy = ((f.y - y) / far) * 210;
        f.phase = Math.atan2(f.y - y, f.x - x);
      }
      return;
    }
    for (const ledge of now) {
      ledge.pile.lying = ledge.pile.lying.filter((f) => {
        if (Math.abs(f.x - x) > 28 || Math.abs(f.y - y) > 28) return true;
        fling(f);
        return false;
      });
      if (Math.abs(ledge.y - y) > 30) continue;
      ledge.pile.drift.forEach((h, i) => {
        const at = ledge.x + (i + 0.5) * column;
        if (h < 0.5 || Math.abs(at - x) > 24) return;
        if (i % 2 === 0) fling({ ...born(ledge.y - h), x: at });
        ledge.pile.drift[i] = 0;
      });
    }
  }

  // Sizes the canvas and runs ahead, so the scene is already lived in when it is first seen
  function build() {
    width = demo.clientWidth;
    height = demo.clientHeight;
    if (!width) return;
    const sharp = Math.min(devicePixelRatio || 1, 2);
    canvas.width = Math.round(width * sharp);
    canvas.height = Math.round(height * sharp);
    g.setTransform(sharp, 0, 0, sharp, 0, 0);
    piles.clear();
    thrown = [];
    falling = Array.from({ length: Math.round((width * height) / area[season]) }, () => born(between(-8, height)));
    look(true);
    for (let i = 0; i < 520; i++) step(1 / 30);
    paint();
  }

  function run(at: number) {
    const dt = Math.min(0.05, (at - then) / 1000);
    then = at;
    look();
    step(dt);
    paint();
    frame = requestAnimationFrame(run);
  }
  const moving = () => seen && !still.matches && !isPaused() && !document.hidden;
  function update() {
    if (moving() && !frame) {
      then = performance.now();
      frame = requestAnimationFrame(run);
    } else if (!moving() && frame) {
      cancelAnimationFrame(frame);
      frame = 0;
    }
  }

  let last: { x: number; y: number; at: number } | undefined;
  demo.addEventListener('pointermove', (event) => {
    const box = demo.getBoundingClientRect();
    const next = { x: event.clientX - box.left, y: event.clientY - box.top, at: event.timeStamp };
    if (last && frame && next.at > last.at && next.at - last.at < 120) {
      const dt = (next.at - last.at) / 1000;
      sweep(next.x, next.y, (next.x - last.x) / dt, (next.y - last.y) / dt);
    }
    last = next;
  });

  // While it is stopped, what lies on a window still has to go with it when the visitor moves it
  let waiting = 0;
  const settleAgain = () => {
    if (frame || waiting) return;
    // after the click or the drag has had its effect
    waiting = window.setTimeout(() => {
      waiting = 0;
      look();
      thrown = [];
      paint();
    }, 50);
  };
  for (const type of ['pointermove', 'pointerup', 'click', 'keyup']) demo.addEventListener(type, settleAgain);

  new ResizeObserver(() => {
    if (Math.abs(demo.clientWidth - width) > 1 || Math.abs(demo.clientHeight - height) > 1) build();
  }).observe(demo);
  new IntersectionObserver((entries) => {
    seen = entries.at(-1)!.isIntersecting;
    update();
  }).observe(demo);
  onPause(update);
}
