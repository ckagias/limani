// The genie effect on a piece of the desktop, with the shape of ../../../../src/genie.rs: a window
// is minimized, pours into its Dock icon, and flows back out when the icon is clicked. It is drawn
// on a canvas: cutting a window into strips each frame is too much for SVG.
import { still } from '../landing/pause';
import { W, H, left, top, wide, tall, title, lines, lineAt, buttons } from './genie-window';

// The Dock: resting icon size, the gap between two, and the line they stand on
const [size, gap, floor] = [76, 16, 756];
/** Which of the icons is Notepad's. */
const notepad = 2;

/** The loop, and how long each pour takes in it. */
const LENGTH = 7.5;
const POUR = 0.8;
const [minimize, restore] = [1.4, 4.1];
/** Points down each side of the funnel's outline. */
const POINTS = 40;

/** Where the pointer is, and when. */
const minimizeAt: [number, number] = [left + wide - 112, top + 22];
const iconAt: [number, number] = [600, floor - 34];
const path: [number, number, number][] = [
  [0, 800, 600],
  [0.25, 800, 600],
  [1.15, ...minimizeAt],
  [2.4, ...minimizeAt],
  [3.5, ...iconAt],
  [5.1, ...iconAt],
  [6.2, 800, 600],
  [LENGTH, 800, 600],
];

const ui = "'Segoe UI Variable Text', 'Segoe UI', system-ui, sans-serif";

const clamp = (v: number) => Math.min(1, Math.max(0, v));
const smooth = (v: number) => clamp(v) * clamp(v) * (3 - 2 * clamp(v));
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

function pointerAt(at: number): [number, number] {
  let [, x, y] = path[0];
  for (let i = 1; i < path.length; i++) {
    const [t0, x0, y0] = path[i - 1];
    const [t1, x1, y1] = path[i];
    if (at >= t1) [x, y] = [x1, y1];
    else if (at > t0) {
      const e = smooth((at - t0) / (t1 - t0));
      return [lerp(x0, x1, e), lerp(y0, y1, e)];
    }
  }
  return [x, y];
}

// Where each icon is: they swell near the pointer and make room for each other
function dock(count: number, [px, py]: [number, number]) {
  const near = smooth((py - 610) / 90);
  const sizes = Array.from({ length: count }, (_, i) => {
    const d = Math.abs(px - (600 + (i - (count - 1) / 2) * (size + gap))) / ((size + gap) * 2.2);
    return size * (1 + 0.45 * near * (d < 1 ? Math.cos((d * Math.PI) / 2) ** 2 : 0));
  });
  const row = sizes.reduce((sum, s) => sum + s + gap, 0);
  let x = 600 - row / 2 + gap / 2;
  const spots = sizes.map((s) => {
    const spot = { x, y: floor - s, size: s };
    x += s + gap;
    return spot;
  });
  return { spots, x: 600 - row / 2 - 10, width: row + 20 };
}

export function playGenie(canvas: HTMLCanvasElement) {
  const stage = canvas.closest('[data-an-stage]')!;
  const ctx = canvas.getContext('2d')!;
  const load = (src: string) => Object.assign(new Image(), { src });
  const icons = (JSON.parse(canvas.dataset.icons!) as string[]).map(load);
  const arrow = load(canvas.dataset.pointer!);
  // The window at rest is under the canvas, in SVG. This copy of it, drawn once for the size the
  // canvas is shown at, is what pours.
  const resting = canvas.parentElement!.querySelector<SVGElement>('.an-genie-window')!;
  const sheet = document.createElement('canvas');
  let k = 1;

  function drawSheet() {
    sheet.width = Math.round(wide * k);
    sheet.height = Math.round(tall * k);
    const g = sheet.getContext('2d')!;
    g.scale(k, k);
    g.beginPath();
    g.roundRect(0, 0, wide, tall, 9);
    g.clip();
    g.fillStyle = '#272727';
    g.fillRect(0, 0, wide, tall);
    g.fillStyle = '#1c1c1c';
    g.fillRect(0, 0, wide, 44);
    g.drawImage(icons[notepad], 14, 12, 20, 20);
    g.fillStyle = '#e8e8e8';
    g.font = `600 14px ${ui}`;
    g.fillText(title, 44, 27);
    g.strokeStyle = '#e8e8e8';
    g.lineWidth = 1.5;
    g.stroke(new Path2D(buttons));
    g.font = "26px Consolas, 'DM Mono', monospace";
    lines.forEach((line, i) => g.fillText(line, ...lineAt(i)));
    g.strokeStyle = 'rgb(255 255 255 / 0.22)';
    g.lineWidth = 2;
    g.beginPath();
    g.roundRect(0, 0, wide, tall, 9);
    g.stroke();
  }

  // The window `gone` of the way into `icon`, as src/genie.rs shapes it: the sides bend into a
  // funnel, then the window slides down it
  function pour(gone: number, icon: { x: number; y: number; size: number }) {
    const bend = smooth(gone / 0.5);
    const shift = clamp((gone - 0.15) / 0.85) ** 2 * (icon.y + icon.size - top);
    const span = Math.max(1, icon.y - top);
    const along = (y: number) => ((1 - Math.cos(Math.PI * clamp((y - top) / span))) / 2) * bend;
    const sides = (y: number): [number, number] => {
      const x = lerp(left, icon.x, along(y));
      return [x, x + lerp(wide, icon.size, along(y))];
    };
    const y0 = top + shift;
    // Nothing shows past the icon
    const y1 = Math.min(y0 + tall, icon.y + icon.size);
    if (y1 <= y0) return;

    const funnel = new Path2D();
    const ys = Array.from({ length: POINTS + 1 }, (_, i) => lerp(y0, y1, i / POINTS));
    ys.forEach((y) => funnel.lineTo(sides(y)[0], y));
    for (const y of [...ys].reverse()) funnel.lineTo(sides(y)[1], y);
    funnel.closePath();

    ctx.save();
    ctx.clip(funnel);
    // Rows about two screen pixels tall, each squeezed to the funnel's width at its height
    const row = 2 / k;
    for (let y = y0; y < y1; y += row) {
      const [x0, x1] = sides(y + row / 2);
      ctx.drawImage(sheet, 0, (y - y0) * k, sheet.width, 2, x0 - 1, y, x1 - x0 + 2, row + 0.6);
    }
    ctx.restore();
    ctx.strokeStyle = 'rgb(255 255 255 / 0.22)';
    ctx.lineWidth = 1.5;
    ctx.stroke(funnel);
  }

  function draw(at: number, moving = true) {
    const [px, py] = pointerAt(moving ? at : 0);
    const { spots, x, width } = dock(icons.length, [px, py]);
    const icon = spots[notepad];
    ctx.setTransform(k, 0, 0, k, 0, 0);
    ctx.clearRect(0, 0, W, H);
    ctx.imageSmoothingQuality = 'high';

    const whole = at < minimize || at >= restore + POUR;
    resting.style.visibility = whole ? '' : 'hidden';
    if (whole) {
      // The minimize button lights up under the pointer
      if (at < minimize && Math.abs(px - minimizeAt[0]) < 23 && Math.abs(py - minimizeAt[1]) < 18) {
        ctx.fillStyle = 'rgb(255 255 255 / 0.12)';
        ctx.beginPath();
        ctx.roundRect(left + wide - 135, top + 4, 46, 36, 6);
        ctx.fill();
      }
    } else if (at < minimize + POUR) pour((at - minimize) / POUR, icon);
    else if (at >= restore) pour(1 - (at - restore) / POUR, icon);

    ctx.fillStyle = 'rgb(40 40 44 / 0.55)';
    ctx.strokeStyle = 'rgb(255 255 255 / 0.3)';
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.roundRect(x, floor - size - 12, width, size + 28, 28);
    ctx.fill();
    ctx.stroke();
    spots.forEach((spot, i) => ctx.drawImage(icons[i], spot.x, spot.y, spot.size, spot.size));
    ctx.fillStyle = 'rgb(255 255 255 / 0.85)';
    ctx.beginPath();
    ctx.arc(iconAt[0], floor + 8, 3.5, 0, Math.PI * 2);
    ctx.fill();

    // The name over the icon under the pointer
    if (px >= icon.x && px < icon.x + icon.size && py >= icon.y && py < floor) {
      ctx.font = `600 15px ${ui}`;
      const name = 'Notepad';
      const room = ctx.measureText(name).width + 28;
      const middle = icon.x + icon.size / 2;
      ctx.fillStyle = 'rgb(40 40 44 / 0.85)';
      ctx.strokeStyle = 'rgb(255 255 255 / 0.25)';
      ctx.beginPath();
      ctx.roundRect(middle - room / 2, icon.y - 50, room, 30, 8);
      ctx.fill();
      ctx.stroke();
      ctx.fillStyle = '#fff';
      ctx.textAlign = 'center';
      ctx.textBaseline = 'middle';
      ctx.fillText(name, middle, icon.y - 35);
      ctx.textAlign = 'start';
      ctx.textBaseline = 'alphabetic';
    }
    if (moving) ctx.drawImage(arrow, px, py, 32, 32);
  }

  // It runs only while in view and not paused, which Stage.astro says on the element around it
  let at = 0;
  let last: number | undefined;
  let frame = 0;
  let ready = false;
  function step(now: number) {
    if (last !== undefined) at = (at + Math.min(100, now - last) / 1000) % LENGTH;
    last = now;
    draw(at);
    frame = requestAnimationFrame(step);
  }
  function sync() {
    cancelAnimationFrame(frame);
    last = undefined;
    if (!ready) return;
    if (still.matches) return draw(0, false);
    draw(at);
    if (!stage.hasAttribute('data-away') && !stage.hasAttribute('data-paused')) frame = requestAnimationFrame(step);
  }
  // The canvas has exactly as many pixels as it covers on screen, so nothing is resampled
  function fit([entry]: ResizeObserverEntry[]) {
    const exact = entry.devicePixelContentBoxSize?.[0];
    const width = exact ? exact.inlineSize : Math.round(entry.contentRect.width * devicePixelRatio);
    const height = exact ? exact.blockSize : Math.round(entry.contentRect.height * devicePixelRatio);
    if (!width || !height) return;
    canvas.width = width;
    canvas.height = height;
    k = width / W;
    if (!ready) return;
    drawSheet();
    sync();
  }

  Promise.all([...icons, arrow].map((img) => img.decode())).then(() => {
    ready = true;
    drawSheet();
    sync();
  });
  const sizes = new ResizeObserver(fit);
  try {
    sizes.observe(canvas, { box: 'device-pixel-content-box' });
  } catch {
    sizes.observe(canvas);
  }
  new MutationObserver(sync).observe(stage, { attributes: true, attributeFilter: ['data-away', 'data-paused'] });
  still.addEventListener('change', sync);
}
