// The four scenes of the Seasons section. They act out what the app does (src/seasons.rs): petals,
// leaves and snow settle on the window and the Dock, a quick pointer sweeps them off, and
// fireflies settle nowhere and dart away. The colours are the app's.
import { isPaused, onPause, still } from './pause';

type Season = 'spring' | 'summer' | 'autumn' | 'winter';
type Flake = { x: number; y: number; vx: number; vy: number; r: number; turn: number; spin: number; phase: number; colour: string; thrown: number };
type Ledge = { left: number; top: number; width: number; drift: Float32Array };

const petals = ['#ffdee8', '#ffc4d6', '#f8a8c4', '#fff0f4'];
const leaves = ['#d6541c', '#b22222', '#e8a824', '#8c5420', '#c87a28', '#806820'];
const snow = '#ecf4ff';

// one flake for each this many pixels of the scene
const area: Record<Season, number> = { spring: 2600, summer: 6500, autumn: 3800, winter: 1100 };
const column = 3; // a snow drift is measured in columns this wide
const deepest = 9;
const sweepSpeed = 140; // pixels a second, as in the app

const between = (a: number, b: number) => a + Math.random() * (b - a);

function scene(stage: HTMLElement) {
  const season = stage.dataset.season as Season;
  const canvas = stage.querySelector('canvas')!;
  const draw = canvas.getContext('2d');
  if (!draw) return;

  let width = 0;
  let height = 0;
  let ledges: Ledge[] = [];
  let falling: Flake[] = [];
  let thrown: Flake[] = [];
  let lying: Flake[] = [];
  let seen = false;
  let frame = 0;
  let then = 0;
  let time = 0;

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
    };
    if (season === 'winter') {
      flake.r = between(1, 2.6);
      flake.vy = 14 + flake.r * 12;
    } else if (season === 'spring') {
      flake.r = between(3.2, 5.2);
      flake.vy = between(20, 34);
      flake.colour = petals[(Math.random() * petals.length) | 0];
    } else if (season === 'autumn') {
      flake.r = between(5, 7.5);
      flake.vy = between(28, 46);
      flake.colour = leaves[(Math.random() * leaves.length) | 0];
    } else {
      flake.r = between(1.6, 2.6);
      flake.y = between(height * 0.12, height * 0.92);
    }
    return flake;
  };

  function fireflies(dt: number) {
    for (const f of falling) {
      // wander: a slow change of mind, and drag that brings a dart back to a stroll
      f.phase += between(-2.4, 2.4) * dt;
      const drag = Math.exp(-2.2 * dt);
      f.vx = f.vx * drag + Math.cos(f.phase) * 34 * dt;
      f.vy = f.vy * drag + Math.sin(f.phase) * 34 * dt;
      f.x += f.vx * dt;
      f.y += f.vy * dt;
      // near an edge, head back in: turning the speed alone leaves the wish to go out
      if (f.x < 24 || f.x > width - 24) {
        const inward = f.x < 24 ? 1 : -1;
        f.vx = inward * Math.abs(f.vx);
        f.phase = Math.atan2(Math.sin(f.phase), inward * Math.abs(Math.cos(f.phase)));
      }
      if (f.y < 24 || f.y > height - 24) {
        const inward = f.y < 24 ? 1 : -1;
        f.vy = inward * Math.abs(f.vy);
        f.phase = Math.atan2(inward * Math.abs(Math.sin(f.phase)), Math.cos(f.phase));
      }
      f.x = Math.min(width - 4, Math.max(4, f.x));
      f.y = Math.min(height - 4, Math.max(4, f.y));
    }
  }

  function settle(f: Flake, was: number) {
    for (const ledge of ledges) {
      if (was > ledge.top || f.y < ledge.top || f.x < ledge.left || f.x > ledge.left + ledge.width) continue;
      if (season === 'winter') {
        const at = ((f.x - ledge.left) / column) | 0;
        for (let i = -2; i <= 2; i++) {
          const c = at + i;
          if (c >= 0 && c < ledge.drift.length) ledge.drift[c] = Math.min(deepest, ledge.drift[c] + (f.r * 0.32) / (1 + Math.abs(i)));
        }
      } else {
        if (Math.random() > 0.55) return false;
        lying.push({ ...f, y: ledge.top - between(0.5, 3) });
        if (lying.length > 90) lying.shift();
      }
      return true;
    }
    return false;
  }

  function step(dt: number) {
    time += dt;
    if (season === 'summer') return fireflies(dt);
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

  function shape(f: Flake) {
    const g = draw!;
    if (season === 'winter') {
      g.beginPath();
      g.arc(f.x, f.y, f.r, 0, Math.PI * 2);
      g.fillStyle = f.colour;
      g.fill();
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
    if (season === 'autumn') {
      g.fillStyle = 'rgb(60 30 10 / 0.55)';
      g.fillRect(-f.r - 2, -0.5, f.r * 1.6, 1);
    }
    g.restore();
  }

  function paint() {
    const g = draw!;
    g.clearRect(0, 0, width, height);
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
      return;
    }
    falling.forEach(shape);
    lying.forEach(shape);
    thrown.forEach(shape);
    if (season !== 'winter') return;
    g.fillStyle = snow;
    for (const ledge of ledges) {
      g.beginPath();
      g.moveTo(ledge.left, ledge.top + 1);
      ledge.drift.forEach((h, i) => g.lineTo(ledge.left + (i + 0.5) * column, ledge.top - h));
      g.lineTo(ledge.left + ledge.width, ledge.top + 1);
      g.fill();
    }
  }

  function sweep(x: number, y: number, vx: number, vy: number) {
    if (Math.hypot(vx, vy) < sweepSpeed) return;
    const fling = (f: Flake) =>
      thrown.push({ ...f, vx: vx * 0.18 + between(-40, 40), vy: -between(30, 120), thrown: between(0.7, 1.3) });
    if (season === 'summer') {
      for (const f of falling) {
        const dx = f.x - x;
        const dy = f.y - y;
        const far = Math.hypot(dx, dy);
        if (far > 70 || far === 0) continue;
        f.vx = (dx / far) * 210;
        f.vy = (dy / far) * 210;
        f.phase = Math.atan2(dy, dx);
      }
      return;
    }
    lying = lying.filter((f) => {
      if (Math.abs(f.x - x) > 28 || Math.abs(f.y - y) > 28) return true;
      fling(f);
      return false;
    });
    for (const ledge of ledges) {
      if (Math.abs(ledge.top - y) > 28) continue;
      ledge.drift.forEach((h, i) => {
        const at = ledge.left + (i + 0.5) * column;
        if (h < 0.5 || Math.abs(at - x) > 24) return;
        if (i % 2 === 0) fling({ ...born(ledge.top - h), x: at });
        ledge.drift[i] = 0;
      });
    }
  }

  // Sizes the canvas, finds what things can settle on, and runs ahead so the scene starts lived in
  function build() {
    const box = stage.getBoundingClientRect();
    if (!box.width) return;
    width = box.width;
    height = box.height;
    const sharp = Math.min(devicePixelRatio || 1, 2);
    canvas.width = Math.round(width * sharp);
    canvas.height = Math.round(height * sharp);
    draw!.setTransform(sharp, 0, 0, sharp, 0, 0);
    ledges = [...stage.querySelectorAll<HTMLElement>('[data-ledge]')].map((el) => ({
      left: el.offsetLeft + 3,
      top: el.offsetTop,
      width: el.offsetWidth - 6,
      drift: new Float32Array(Math.floor((el.offsetWidth - 6) / column)),
    }));
    lying = [];
    thrown = [];
    const count = Math.max(10, Math.round((width * height) / area[season]));
    falling = Array.from({ length: count }, () => born(between(-8, height)));
    for (let i = 0; i < 420; i++) step(1 / 30);
    paint();
  }

  function run(now: number) {
    const dt = Math.min(0.05, (now - then) / 1000);
    then = now;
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
  stage.addEventListener('pointermove', (event) => {
    const box = stage.getBoundingClientRect();
    const next = { x: event.clientX - box.left, y: event.clientY - box.top, at: event.timeStamp };
    if (last && moving() && next.at > last.at && next.at - last.at < 120) {
      const dt = (next.at - last.at) / 1000;
      sweep(next.x, next.y, (next.x - last.x) / dt, (next.y - last.y) / dt);
    }
    last = next;
  });
  stage.addEventListener('pointerleave', () => (last = undefined));

  new ResizeObserver(() => {
    const box = stage.getBoundingClientRect();
    if (Math.abs(box.width - width) > 1 || Math.abs(box.height - height) > 1) build();
  }).observe(stage);
  new IntersectionObserver((entries) => {
    const entry = entries.at(-1)!;
    seen = entry.isIntersecting;
    update();
  }).observe(stage);
  onPause(update);
}

export function seasons(section: HTMLElement) {
  section.querySelectorAll<HTMLElement>('[data-season]').forEach(scene);
}
