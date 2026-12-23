// Draws the pictures the menu bar and Quick Look drawings stand on, into img/, and measures their words.
//   node src/components/anim/render.mjs      (run from site/; rerun after changing layout.mjs)
// The glass is the app's own working (../../../../src/lens.rs and glass.rs): the wallpaper behind each
// panel is blurred, lifted and tinted, bent at the edge, lit from the top, and a shadow goes under it.
// Widths need Windows' fonts, from C:\Windows\Fonts; without them widths.json is left as it is.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import sharp from 'sharp';
import { BAR, H, MENU, RIGHT, W, cc, nc, rows } from './layout.mjs';

const here = (p) => fileURLToPath(new URL(p, import.meta.url));
const wall = here('../../assets/harbour/wall-3.webp');
const photo = here('../../assets/harbour/wall-3.webp');
const img = here('img');
mkdirSync(img, { recursive: true });

// ---- words ----

const fontDir = ['/mnt/c/Windows/Fonts', 'C:/Windows/Fonts'].find((d) => existsSync(`${d}/SegUIVar.ttf`));
async function measure() {
  if (!fontDir) return JSON.parse(readFileSync(here('widths.json'), 'utf8'));
  const { chromium } = await import('playwright');
  const words = [];
  const add = (family, size, weight, list) => list.forEach((text) => words.push({ family, size, weight, text }));
  add('ui', 13, 400, rows.flatMap((r) => (r.item ? [r.item[1], r.item[2]].filter(Boolean) : [])));
  add('ui', 13, 600, ['Desktop', 'Wi-Fi', 'Bluetooth', 'Nearby', 'Do Not', 'Disturb', 'Morning Tide', 'Left Display', 'Main Display', 'Sound']);
  add('ui', 13, 400, Array.from({ length: 30 }, (_, s) => `Wed 23 Dec   11:54:${String(s).padStart(2, '0')}`));
  add('ui', 13, 600, ['A']);
  add('ui', 12, 400, ['Off', 'The Harbour Lights']);
  add('ui', 11, 600, ['Edit Controls', 'Edit Widgets', 'CPU', 'Memory', 'DECEMBER', ...'0123456789'.split(''), ...Array.from({ length: 31 }, (_, i) => String(i + 1))]);
  add('ui', 11, 400, ['free of 1862 GB on C:']);
  add('ui', 10, 600, ['S', 'M', 'T', 'W', 'F']);
  add('ui', 10, 400, ['15.9 of 31 GB']);
  add('ui', 24, 600, ['—', '18%', '51%']);
  add('ui', 30, 600, ['691 GB']);
  add('ui', 12.5, 600, ['Harbour.jpg', 'Itinerary.txt', 'Summer photos.zip']);
  add('explorer', 12, 400, [
    'Name', 'Date modified', 'Type', 'Size', 'Boats', 'Harbour.jpg', 'Itinerary.txt', 'Summer photos.zip',
    '12/23/2026 11:54 AM', '12/23/2026 11:55 AM', 'File folder', 'JPG File', 'Text Document', 'Compressed (zipp...', '68.4 KB', '190 bytes', '558 KB',
  ]);
  const face = (name, file, extra = '') =>
    `@font-face{font-family:${name};src:url(data:font/ttf;base64,${readFileSync(`${fontDir}/${file}`).toString('base64')});${extra}}`;
  const cache = `${process.env.HOME}/.cache/ms-playwright/chromium_headless_shell-1255/chrome-headless-shell-linux64/chrome-headless-shell`;
  const browser = await chromium.launch(existsSync(cache) ? { executablePath: cache } : {});
  const page = await browser.newPage();
  await page.setContent(`<style>${face('ui', 'SegUIVar.ttf', 'font-weight:300 700')}${face('explorer', 'segoeui.ttf')}</style>`);
  const out = await page.evaluate(async (words) => {
    await Promise.all(['400 13px ui', '600 13px ui', '400 12px explorer'].map((f) => document.fonts.load(f)));
    const context = document.createElement('canvas').getContext('2d');
    const span = document.body.appendChild(document.createElement('span'));
    span.style.cssText = 'position:absolute;white-space:pre';
    return Object.fromEntries(
      words.map(({ family, size, weight, text }) => {
        // Measured large and scaled down: at its own size the headless browser rounds each letter
        span.style.font = `${weight} ${size * 100}px ${family}`;
        // The app uses the Text cut of Segoe UI Variable
        span.style.fontVariationSettings = family === 'ui' ? '"opsz" 10.5' : 'normal';
        span.textContent = text;
        return [`${family === 'ui' ? '' : 'x '}${size} ${weight} ${text}`, +(span.getBoundingClientRect().width / 100).toFixed(2)];
      }),
    );
  }, words);
  await browser.close();
  writeFileSync(here('widths.json'), JSON.stringify(out, null, 1) + '\n');
  return out;
}

// ---- pictures ----

const S = 2; // drawn at twice the app's size, for sharp screens
const PAD = 40; // how far past a piece the wallpaper is read, for the edge to look out to

/** The screen as it is before a panel shows: the wallpaper, and the bar's shade along the top. */
async function screen(left) {
  const full = { width: 1920 * S, height: 1080 * S };
  const area = { left: Math.max(left - PAD, 0) * S, top: 0, width: 0, height: (H + PAD) * S };
  area.width = Math.min((left + W + PAD) * S, full.width) - area.left;
  const scaled = await sharp(wall).resize(full).removeAlpha().raw().toBuffer();
  const data = await sharp(scaled, { raw: { ...full, channels: 3 } }).extract(area).raw().toBuffer();
  for (let y = 0; y < BAR * S; y++) {
    const keep = 1 - 0.34 * (1 - (y + 0.5) / (BAR * S));
    for (let i = y * area.width * 3; i < (y + 1) * area.width * 3; i++) data[i] = Math.round(data[i] * keep);
  }
  return { data, w: area.width, h: area.height, x: area.left - left * S };
}

/** Three box blurs, across then down, as lens.rs does. */
function blur(data, w, h, radius, channels) {
  const other = new data.constructor(data.length);
  const pass = (from, to, along) => {
    const [lines, length, step, next] = along ? [h, w, 1, w] : [w, h, w, 1];
    for (let line = 0; line < lines; line++) {
      const start = line * next;
      const at = (i, k) => from[(start + Math.min(Math.max(i, 0), length - 1) * step) * channels + k];
      for (let k = 0; k < channels; k++) {
        let sum = 0;
        for (let i = -radius; i <= radius; i++) sum += at(i, k);
        for (let i = 0; i < length; i++) {
          to[(start + i * step) * channels + k] = sum / (2 * radius + 1);
          sum += at(i + radius + 1, k) - at(i - radius, k);
        }
      }
    }
  };
  for (let i = 0; i < 3; i++) {
    pass(data, other, true);
    pass(other, data, false);
  }
  return data;
}

function soften(under, style) {
  const pixels = blur(Float32Array.from(under.data), under.w, under.h, style.blur * S, 3);
  const [tr, tg, tb, ta] = style.tint;
  const tint = [tr, tg, tb];
  for (let i = 0; i < pixels.length; i += 3) {
    const grey = 0.213 * pixels[i] + 0.715 * pixels[i + 1] + 0.072 * pixels[i + 2];
    const share = Math.min(ta / 255 + (Math.max(grey - 120, 0) / 135) * 0.5, 0.8);
    for (let k = 0; k < 3; k++) {
      const lifted = Math.min(Math.max(grey + (pixels[i + k] - grey) * 1.3, 0), 255);
      pixels[i + k] = lifted + (tint[k] - lifted) * share;
    }
  }
  return { ...under, data: pixels };
}

const STYLES = {
  menu: { tint: [40, 40, 44, 52], blur: 7, reach: 14, push: 16, shadow: [30, 12, 64] },
  tile: { tint: [40, 40, 44, 52], blur: 7, reach: 18, push: 22, shadow: [12, 3, 48] },
  card: { tint: [40, 40, 44, 88], blur: 10, reach: 18, push: 22, shadow: [12, 3, 48] },
};
const roomFor = ([size, down]) => size + down;

/** One panel as webp: the glass itself, and its shadow round it. */
async function glass(picture, bar, style) {
  const room = roomFor(style.shadow) * S;
  const [left, top, width, height] = [bar.x * S, bar.y * S, bar.w * S, bar.h * S];
  const cw = Math.round(width) + 2 * room;
  const ch = Math.round(height) + 2 * room;
  const hw = width / 2;
  const hh = height / 2;
  const radius = Math.min(bar.r * S, hw, hh);
  // Signed distance from the rounded shape, from a point of the panel
  const distance = (px, py) => {
    const dx = Math.abs(px - hw) - (hw - radius);
    const dy = Math.abs(py - hh) - (hh - radius);
    return [Math.hypot(Math.max(dx, 0), Math.max(dy, 0)) + Math.min(Math.max(dx, dy), 0) - radius, dx, dy];
  };
  const [size, down, dark] = style.shadow;
  const shade = new Float32Array(cw * ch);
  for (let y = 0; y < ch; y++)
    for (let x = 0; x < cw; x++) shade[y * cw + x] = Math.min(Math.max(0.5 - distance(x - room + 0.5, y - room - down * S + 0.5)[0], 0), 1);
  blur(shade, cw, ch, Math.round((size / 3) * S), 1);

  const sample = (x, y, k) => {
    const fx = Math.min(Math.max(x - picture.x - 0.5, 0), picture.w - 1.001);
    const fy = Math.min(Math.max(y - 0.5, 0), picture.h - 1.001);
    const [x0, y0] = [Math.floor(fx), Math.floor(fy)];
    const [u, v] = [fx - x0, fy - y0];
    const at = (i, j) => picture.data[(j * picture.w + i) * 3 + k];
    return (at(x0, y0) * (1 - u) + at(x0 + 1, y0) * u) * (1 - v) + (at(x0, y0 + 1) * (1 - u) + at(x0 + 1, y0 + 1) * u) * v;
  };
  const sheenDepth = Math.min(bar.h * 0.22, 32) * S;
  const rim = [220, 70, 20, 185];
  const [reach, push] = [style.reach * S, style.push * S];
  const out = Buffer.alloc(cw * ch * 4);
  for (let y = 0; y < ch; y++) {
    for (let x = 0; x < cw; x++) {
      const px = x - room + 0.5;
      const py = y - room + 0.5;
      const [d, dx, dy] = distance(px, py);
      const cover = Math.min(Math.max(0.5 - d, 0), 1);
      const under = (shade[y * cw + x] * dark) / 255;
      const at = (y * cw + x) * 4;
      if (cover <= 0) {
        out[at + 3] = Math.round(under * 255);
        continue;
      }
      let [nx, ny] = dx > 0 && dy > 0 ? [dx / Math.hypot(dx, dy), dy / Math.hypot(dx, dy)] : dx > dy ? [1, 0] : [0, 1];
      nx *= Math.sign(px - hw);
      ny *= Math.sign(py - hh);
      const depth = Math.max(-d, 0);
      const bend = Math.max(1 - depth / reach, 0) ** 3;
      const sx = left + px + nx * bend * push;
      const sy = top + py + ny * bend * push;
      let light = Math.max(1 - py / sheenDepth, 0) * 60;
      if (depth < 8 * S) {
        const across = (px / width + py / height) / 2;
        const lit =
          across < 0.35
            ? rim[0] + ((rim[1] - rim[0]) * across) / 0.35
            : across < 0.65
              ? rim[1] + ((rim[2] - rim[1]) * (across - 0.35)) / 0.3
              : rim[2] + ((rim[3] - rim[2]) * (across - 0.65)) / 0.35;
        const share = depth < 1.3 * S ? 1 : depth < 3 * S ? 0.34 : depth < 5 * S ? 0.16 : 0.07;
        light = Math.max(light, lit * share);
      }
      const alpha = cover + under * (1 - cover);
      for (let k = 0; k < 3; k++) {
        const c = sample(sx, sy, k);
        out[at + k] = Math.round(((c + ((255 - c) * light) / 255) * cover) / alpha);
      }
      out[at + 3] = Math.round(alpha * 255);
    }
  }
  return sharp(out, { raw: { width: cw, height: ch, channels: 4 } }).webp({ quality: 86, alphaQuality: 90 }).toBuffer();
}

const widths = await measure();
const panels = {
  menu: { left: 0, style: 'menu', list: [{ id: 'menu', ...MENU }] },
  cc: { left: RIGHT, style: 'tile', list: cc(widths['11 600 Edit Controls']) },
  nc: { left: RIGHT, style: 'card', list: nc(widths['11 600 Edit Widgets']) },
};
const places = {};
for (const [scene, { left, style, list }] of Object.entries(panels)) {
  const before = await screen(left);
  const softened = new Map();
  for (const bar of list) {
    // The buttons under the panels are the same small glass as a tile's
    const own = bar.id === 'widgets' || bar.id.startsWith('edit') ? (scene === 'nc' ? 'card' : 'tile') : style;
    if (!softened.has(own)) softened.set(own, soften(before, STYLES[own]));
    writeFileSync(`${img}/${scene}-${bar.id}.webp`, await glass(softened.get(own), bar, STYLES[own]));
    const room = roomFor(STYLES[own].shadow);
    const round = (v) => +v.toFixed(2);
    places[`${scene}-${bar.id}`] = { x: round(bar.x - room), y: round(bar.y - room), w: round(Math.round(bar.w * S) / S + 2 * room), h: round(bar.h + 2 * room) };
  }
  // The wallpaper itself, at its own resolution
  const k = 2560 / 1920;
  await sharp(wall)
    .extract({ left: Math.round(left * k), top: 0, width: Math.round(W * k), height: Math.round(H * k) })
    .webp({ quality: 84 })
    .toFile(`${img}/wall-${left ? 'right' : 'left'}.webp`);
}
writeFileSync(here('places.json'), JSON.stringify(places, null, 1) + '\n');
// The picture Quick Look shows, at twice the 900x506 it takes in the app
await sharp(photo).resize(1800, 1012, { fit: 'cover' }).webp({ quality: 82 }).toFile(`${img}/photo.webp`);
console.log(`${Object.keys(places).length} panels drawn`);
