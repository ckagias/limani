// The three menu bar pictures: the system menu, Control Center and Notification Center, each as
// ../../../../src draws it (menubar.rs, menu.rs, control.rs, notifications.rs, widgets.rs) on the
// wallpaper, with a pointer that moves as it did when they were recorded.
import * as g from './glyphs';
import { BAR, H, MENU, W, cc, nc, rows } from './layout.mjs';
import { Timeline, glass, image, pill, width, words, type Box, type Span } from './svg';

const BLUE = '#0a84ff';
const ROW_BLUE = '#0a61e5';

const picture = (name: string, inner: string) =>
  `<defs><linearGradient id="shade-${name}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#000" stop-opacity=".34"/><stop offset="1" stop-color="#000" stop-opacity="0"/></linearGradient></defs>${inner}`;
const wallpaper = (side: 'left' | 'right') => image(`wall-${side}.webp`, 0, 0, W, H);
const shade = (name: string) => `<rect width="${W}" height="${BAR}" fill="url(#shade-${name})"/>`;
/** The bar's symbols are white at 235 of 255. */
const symbols = (inner: string) => `<g style="color:#fff" opacity=".92">${inner}</g>`;
const group = (cls: string, inner: string) => `<g class="${cls}">${inner}</g>`;

// The status items at the right of the bar, each in its width and 8 either side
const CC_PILL: Box = [245, 3, 31, 22];
const CLOCK_PILL: Box = [277, 3, 135, 22];
const PILLS: Box[] = [
  [89, 3, 23, 22],
  [112, 3, 37, 22],
  [149, 3, 34.5, 22],
  [183.5, 3, 30.5, 22],
  [214, 3, 31, 22],
];

/** The right end of the bar; its clock counts the loop's seconds from `second`. */
function status(t: Timeline, name: string, second: number, open: { pill: Box; span: Span }) {
  const letter = width('A', 13, 600);
  const lit = PILLS.concat([CC_PILL, CLOCK_PILL])
    .map((box) => {
      const [x, y, w, h] = box;
      const isOpen = box === open.pill;
      const hover = t.over([x, 0, w, BAR], isOpen ? [0, open.span[0]] : [0, t.length]);
      // While its panel is open the pointer is caught by it, and only the open item stays lit
      const outside = hover.filter(([a]) => a < open.span[0] || a >= open.span[1]);
      return (
        (outside.length ? pill(x, y, w, h, 5, 28, ` class="${t.show(outside)}"`) : '') +
        (isOpen ? pill(x, y, w, h, 5, 50, ` class="${t.show([open.span], true)}"`) : '')
      );
    })
    .join('');
  const clock = Array.from({ length: Math.ceil(t.length) }, (_, k) => {
    const text = `Wed 23 Dec   11:54:${String(second + k).padStart(2, '0')}`;
    const cls = t.show([[k, Math.min(k + 1, t.length)]], k === 2);
    return group(cls, words(Math.round(404 - width(text, 13)), 4, text, 13));
  }).join('');
  const box =
    `<mask id="key-${name}"><rect x="120" y="6" width="21" height="16" rx="4" fill="#fff"/>` +
    `<text class="an-ui" x="${Math.round(120 + (21 - letter) / 2)}" y="18.9" font-size="13" font-weight="600" fill="#000">A</text></mask>` +
    `<rect x="120" y="6" width="21" height="16" fill="currentColor" mask="url(#key-${name})"/>`;
  return (
    lit +
    symbols(
      g.chevronLeft(100.5, 14) + box + g.wired(166.2, 14) + g.headphones(198.8, 14) + g.magnifier(229.5, 14) + g.switches(260.5, 14),
    ) +
    clock
  );
}

// ---- the system menu ----

export function menu() {
  const t = new Timeline('mn', 7, 0, [
    [0, 300, 470],
    [0.1, 300, 470],
    [0.95, 24, 1],
    [1.2, 24, 14],
    [2.12, 24, 14],
    [2.57, 110, 76],
    [2.92, 110, 76],
    [3.27, 120, 120],
    [3.62, 120, 120],
    [3.87, 130, 142],
    [4.32, 130, 142],
    [4.77, 340, 130],
    [5.33, 340, 130],
    [6.03, 300, 470],
    [7, 300, 470],
  ]);
  const open: Span = [1.32, 5.03];
  const hand: Span[] = t.over([8, 0, 110, BAR]);
  const { x, y, w, h, pad } = MENU;
  const inner = x + pad;
  const items = rows
    .map(({ item, y: top, h: tall }) => {
      const mid = top + tall / 2;
      if (!item) return `<rect x="${inner + 5}" y="${Math.round(mid - 0.5)}" width="${w - 2 * pad - 10}" height="1" fill="#fff" fill-opacity=".157"/>`;
      const [icon, text, keys, more] = item as [string, string, string?, boolean?];
      const hover = t.over([x, top, w, tall], open);
      hand.push(...hover);
      const content = (lit: boolean) => {
        const textTop = Math.round(mid - 9.5);
        let out = `<g style="color:#fff" opacity=".92"${lit ? '' : ' class="an-lift"'}>${g.menuIcon(icon, inner + 12, mid)}</g>`;
        out += words(inner + 24, textTop, text, 13, 400, { shadow: !lit });
        const right = x + w - pad - 9;
        if (keys) out += words(Math.floor(right - width(keys, 13)), textTop, keys, 13, 400, { opacity: lit ? 0.85 : 0.45, shadow: !lit });
        if (more) out += `<path d="M${right - 3.5} ${mid - 4.5}L${right + 0.5} ${mid}L${right - 3.5} ${mid + 4.5}" fill="none" stroke="#fff" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>`;
        return out;
      };
      const lit = hover.length
        ? group(t.show(hover), `<rect x="${inner}" y="${top}" width="${w - 2 * pad}" height="${tall}" rx="5" fill="${ROW_BLUE}"/>${content(true)}`)
        : '';
      return content(false) + lit;
    })
    .join('');

  // The bar slides in as the pointer reaches the top, 0.15s easing out, and away again
  const slide = t.motion(
    [
      [0, `transform:translateY(-${BAR}px)`],
      [0.92, `transform:translateY(-${BAR}px);animation-timing-function:cubic-bezier(.33,1,.68,1)`],
      [1.07, 'transform:none'],
      [5.25, 'transform:none;animation-timing-function:cubic-bezier(.33,1,.68,1)'],
      [5.4, `transform:translateY(-${BAR}px)`],
      [7, `transform:translateY(-${BAR}px)`],
    ],
  );
  const hoverAnchor = t.over([8, 0, 34, BAR], [0, open[0]]);
  const bar = group(
    slide,
    shade('menu') +
      pill(8, 3, 34, 22, 5, 28, ` class="${t.show(hoverAnchor)}"`) +
      pill(8, 3, 34, 22, 5, 50, ` class="${t.show([open], true)}"`) +
      symbols(g.anchor(25, 14, 16)) +
      words(52, 4, 'Desktop', 13, 600),
  );
  const svg = picture('menu', wallpaper('left') + bar + group(t.show([open], true), glass('menu-menu') + items) + t.pointer(merge(hand)));
  return { svg, css: t.style() };
}

/** Spans in order, those that touch made one. */
function merge(spans: Span[]) {
  const out: Span[] = [];
  for (const [a, b] of [...spans].sort((p, q) => p[0] - q[0])) {
    const last = out[out.length - 1];
    if (last && a <= last[1] + 0.05) last[1] = Math.max(last[1], b);
    else out.push([a, b]);
  }
  return out;
}

type Panel = { id: string; x: number; y: number; w: number; h: number; r: number };
/** The little light a tile takes while the pointer is on it. */
const hovered = (t: Timeline, p: Panel, spans: Span[]) =>
  spans.length ? pill(p.x, p.y, p.w, p.h, p.r, 18, ` class="${t.show(spans)}"`) : '';
const box = (p: Panel): Box => [p.x, p.y, p.w, p.h];

/** A button under the tiles: small, as wide as its words. */
function button(t: Timeline, scene: string, p: Panel, text: string, span: Span, hand: Span[], rest: boolean) {
  const hover = t.over(box(p), span);
  hand.push(...hover);
  const used = width(text, 11, 600);
  return group(t.show([span], rest), glass(`${scene}-${p.id}`) + hovered(t, p, hover) + words(Math.round(p.x + (p.w - used) / 2), Math.round(p.y + (p.h - 16) / 2), text, 11, 600));
}

// ---- Control Center ----

export function controlCenter() {
  const panels = Object.fromEntries(cc(width('Edit Controls', 11, 600)).map((p) => [p.id, p])) as Record<string, Panel>;
  const t = new Timeline('cc', 7, 0.8, [
    [0, 120, 600],
    [0.1, 120, 600],
    [1, 262, 14],
    [2.12, 262, 14],
    [2.62, 172, 229],
    [2.97, 172, 229],
    [3.37, 297, 305],
    [3.72, 297, 305],
    [4.22, 262, 539],
    [4.72, 262, 539],
    [5.37, 262, 14],
    [5.87, 262, 14],
    [6.57, 120, 600],
    [7, 120, 600],
  ]);
  const open: Span = [1.32, 5.58];
  // The sliders of the screens come a moment later, once their brightness has been read
  const read = 1.48;
  const hand: Span[] = t.over([89, 0, 323, BAR]);

  /** One tile: its glass, its light under the pointer and what stands on it. */
  const tile = (id: string, inner: string, lit: Span[] = t.over(box(panels[id]), open)) => {
    hand.push(...t.over(box(panels[id]), open));
    return glass(`cc-${id}`) + hovered(t, panels[id], lit) + inner;
  };
  const disc = (cx: number, cy: number, spans: Span[]) =>
    `<circle cx="${cx}" cy="${cy}" r="18" fill="#fff" fill-opacity=".157"/>` +
    (spans.length ? `<circle cx="${cx}" cy="${cy}" r="18" fill="#fff" fill-opacity=".09" class="${t.show(spans)}"/>` : '');
  const icon = (inner: string) => `<g style="color:#fff">${inner}</g>`;

  const pillTile = (id: string, title: string[], sub: string | null, draw: (x: number, y: number) => string, own: boolean) => {
    const p = panels[id];
    const [x, cy] = [p.x + 14, p.y + p.h / 2];
    const onDisc: Box = [x, cy - 18, 36, 36];
    const switched = own ? t.over(onDisc, open) : [];
    // Over its own round switch only the switch lights, not the whole pill
    const whole = own ? subtract(t.over(box(p), open), switched) : t.over(box(p), open);
    let text = words(x + 44, cy - 18, title[0], 13, 600);
    if (title[1]) text += words(x + 44, cy - 1, title[1], 13, 600);
    if (sub) text += words(x + 44, cy - 1, sub, 12, 400, { opacity: 0.6 });
    return tile(id, disc(x + 18, cy, switched) + icon(draw(x + 18, cy)) + text, whole);
  };
  const round = (id: string, draw: (x: number, y: number, s: number) => string) => {
    const p = panels[id];
    return tile(id, icon(draw(p.x + 32, p.y + 32, 1.25)));
  };

  const music = () => {
    const p = panels.music;
    const [x, y] = [p.x + 14, p.y + 14];
    const art = `<svg x="${x}" y="${y}" width="40" height="40" viewBox="0 0 40 40"><clipPath id="art"><rect width="40" height="40" rx="8"/></clipPath><g clip-path="url(#art)"><path fill="#4b3a5e" d="M0 0h40v40H0z"/><circle fill="#f6c88a" cx="24" cy="15" r="7"/><path fill="#8a5560" d="M0 27l12-8 10 7 8-4 10 6v12H0z"/><path fill="#2e2b42" d="M0 32h40v8H0z"/></g></svg>`;
    const buttons = (['previous', 'pause', 'next'] as const)
      .map((kind, i) => {
        const [cx, cy] = [p.x + 70 + (i - 1) * 41, p.y + 112];
        const over = t.over([cx - 17, cy - 17, 34, 34], open);
        hand.push(...over);
        const lit = over.length ? `<circle cx="${cx}" cy="${cy}" r="16" fill="#fff" fill-opacity=".12" class="${t.show(over)}"/>` : '';
        return lit + `<g style="color:#fff" opacity=".92">${g.media(kind, cx, cy)}</g>`;
      })
      .join('');
    return glass('cc-music') + art + words(x, p.y + 60, 'Morning Tide', 13, 600) + words(x, p.y + 77, 'The Harbour Lights', 12, 400, { opacity: 0.6 }) + buttons;
  };

  const slider = (id: string, title: string, level: number) => {
    const p = panels[id];
    const cy = p.y + 42;
    const [left, right] = [p.x, p.x + p.w];
    const track: Box = [left + 36, cy - 11, p.w - 72, 22];
    const w = p.w - 72;
    const sound = id.startsWith('sound');
    const ends = sound
      ? g.speaker(left + 17.75, cy, 0) + g.speaker(right - 26.8, cy, 3)
      : g.sun(left + 22, cy, 0.75) + g.sun(right - 20, cy, 1.05);
    const filled = Math.max(level * w, 4);
    const held = t.over(track, open);
    hand.push(...held);
    const knob = held.length
      ? `<g class="${t.show(held)}"><circle cx="${left + 36 + level * w}" cy="${cy}" r="7" fill="#fff"/><circle cx="${left + 36 + level * w}" cy="${cy}" r="6.5" fill="none" stroke="#000" stroke-opacity=".2"/></g>`
      : '';
    return (
      glass(`cc-${id}`) +
      words(left + 14, cy - 33, title, 13, 600) +
      `<g style="color:#fff" opacity=".86">${ends}</g>` +
      `<rect x="${left + 36}" y="${cy - 2}" width="${w}" height="4" rx="2" fill="#fff" fill-opacity=".196"/>` +
      `<rect x="${left + 36}" y="${cy - 2}" width="${filled}" height="4" rx="2" fill="#fff" fill-opacity=".94"/>` +
      knob
    );
  };

  const dark = (() => {
    const [cx, cy] = [panels.dark.x + 32, panels.dark.y + 32];
    hand.push(...t.over(box(panels.dark), open));
    return glass('cc-dark') + `<circle cx="${cx}" cy="${cy}" r="32" fill="#fff"/><g style="color:${BLUE}">${g.darkMode(cx, cy, 1.25)}</g>`;
  })();

  const tiles =
    pillTile('wifi', ['Wi-Fi'], 'Off', (x, y) => g.wifi(x, y, 1.1), true) +
    music() +
    pillTile('bluetooth', ['Bluetooth'], 'Off', (x, y) => g.bluetooth(x, y, 1.1), true) +
    pillTile('nearby', ['Nearby'], 'Off', (x, y) => g.sharing(x, y, 1.1), false) +
    round('task', g.taskView) +
    round('mirror', g.mirroring) +
    dark +
    round('shot', g.screenshot) +
    pillTile('focus', ['Do Not', 'Disturb'], null, (x, y) => g.moon(x, y, 1.1), true);

  const early = group(t.show([[open[0], read]]), slider('soundEarly', 'Sound', 1) + glass('cc-editEarly') + words(Math.round(panels.editEarly.x + 11), panels.editEarly.y + 4, 'Edit Controls', 11, 600));
  const late = group(t.show([[read, open[1]]], true), slider('left', 'Left Display', 0.35) + slider('main', 'Main Display', 0.2) + slider('sound', 'Sound', 1));
  const edit = button(t, 'cc', panels.edit, 'Edit Controls', [read, open[1]], hand, true);

  const svg = picture(
    'cc',
    wallpaper('right') +
      shade('cc') +
      status(t, 'cc', 8, { pill: CC_PILL, span: open }) +
      group(t.show([open], true), tiles) +
      early +
      late +
      edit +
      t.pointer(merge(hand)),
  );
  return { svg, css: t.style() };
}

/** `spans` without what's in `others`. */
function subtract(spans: Span[], others: Span[]) {
  return spans.flatMap(([a, b]) => {
    const out: Span[] = [];
    let from = a;
    for (const [c, d] of others) {
      if (d <= from || c >= b) continue;
      if (c > from) out.push([from, c]);
      from = d;
    }
    if (from < b) out.push([from, b]);
    return out;
  });
}

// ---- Notification Center ----

export function notificationCenter() {
  const panels = Object.fromEntries(nc(width('Edit Widgets', 11, 600)).map((p) => [p.id, p])) as Record<string, Panel>;
  const t = new Timeline('nc', 7, 1.6, [
    [0, 120, 600],
    [0.1, 120, 600],
    [1, 350, 14],
    [2.12, 350, 14],
    [2.62, 142, 122],
    [3.02, 142, 122],
    [3.47, 142, 305],
    [3.82, 142, 305],
    [4.32, 325, 305],
    [4.82, 325, 305],
    [5.42, 350, 14],
    [5.92, 350, 14],
    [6.62, 120, 600],
    [7, 120, 600],
  ]);
  const open: Span = [1.32, 5.63];
  const measured = 2.02; // the processor's share is known a moment after it opens
  const hand: Span[] = t.over([89, 0, 323, BAR]);

  const card = (id: string, inner: string) => {
    const hover = t.over(box(panels[id]), open);
    hand.push(...hover);
    return glass(`nc-${id}`) + hovered(t, panels[id], hover) + inner;
  };
  const ring = (cx: number, cy: number, r: number, stroke: number, share: number) => {
    const length = 2 * Math.PI * r;
    return (
      `<circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="#fff" stroke-opacity=".14" stroke-width="${stroke}"/>` +
      (share
        ? `<circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="#30d158" stroke-width="${stroke}" stroke-linecap="round" stroke-dasharray="${(share * length).toFixed(2)} 999" transform="rotate(-90 ${cx} ${cy})"/>`
        : '')
    );
  };

  const system = (() => {
    const { x, y } = panels.system;
    const row = (i: number, name: string, figure: string, share: number, detail?: string) => {
      const top = y + 14 + 79 * i;
      return (
        ring(x + 40, top + 33, 23, 6, share) +
        words(x + 76, top + 8, name, 11, 600, { opacity: 0.6 }) +
        words(x + 76, top + 22, figure, 24, 600) +
        (detail ? words(x + 76, top + 52, detail, 10, 400, { opacity: 0.6 }) : '')
      );
    };
    return (
      group(t.show([[open[0], measured]]), row(0, 'CPU', '—', 0)) +
      group(t.show([[measured, open[1]]], true), row(0, 'CPU', '18%', 0.18)) +
      row(1, 'Memory', '51%', 0.51, '15.9 of 31 GB')
    );
  })();

  const storage = (() => {
    const { x, y } = panels.storage;
    const [cx, cy] = [x + 49, y + 50];
    return (
      ring(cx, cy, 31, 7, 1 - 691 / 1862) +
      `<g opacity=".9"><rect x="${cx - 14}" y="${cy - 8}" width="28" height="16" rx="4" fill="none" stroke="#fff" stroke-width="2"/><circle cx="${cx + 7}" cy="${cy + 2}" r="2" fill="#fff"/></g>` +
      words(x + 14, y + 98, '691 GB', 30, 600) +
      words(x + 14, y + 142, 'free of 1862 GB on C:', 11, 400, { opacity: 0.6 })
    );
  })();

  // December 2026: the 1st is a Tuesday, today is the 23rd
  const calendar = (() => {
    const { x, y } = panels.calendar;
    const left = x + 11;
    const cell = (173 - 22) / 7;
    const centre = (column: number) => left + cell * (column + 0.5);
    let out = words(left + 3, y + 11, 'DECEMBER', 11, 600, { fill: BLUE, shadow: false });
    [...'SMTWTFS'].forEach((d, i) => {
      out += words(+(centre(i) - width(d, 10, 600) / 2).toFixed(2), y + 29, d, 10, 600, { opacity: i % 6 === 0 ? 0.45 : 0.7 });
    });
    for (let day = 1; day <= 31; day++) {
      const at = day + 1;
      const [column, line] = [at % 7, Math.floor(at / 7)];
      const cx = centre(column);
      const cy = y + 45 + 20 * (line + 0.5);
      const today = day === 23;
      if (today) out += `<circle cx="${cx.toFixed(2)}" cy="${cy}" r="10" fill="${BLUE}"/>`;
      out += words(+(cx - width(String(day), 11, 600) / 2).toFixed(2), cy - 8, String(day), 11, 600, {
        opacity: column % 6 === 0 && !today ? 0.55 : 1,
        shadow: !today,
      });
    }
    return out;
  })();

  // A white face ringed with a tick a second: the second's own is black and those before it fade
  const clock = (() => {
    const { x, y } = panels.clockCard;
    const [cx, cy] = [x + 86.5, y + 86.5];
    const second = 18;
    const ticks = Array.from({ length: 60 }, (_, i) => {
      const a = (i * Math.PI) / 30;
      const [dx, dy] = [Math.sin(a), -Math.cos(a)];
      const outer = g.rim(dx, dy, 86.5 - 8, 17);
      const age = (second - i + 60) % 60;
      const p = (r: number) => `${(cx + dx * r).toFixed(2)} ${(cy + dy * r).toFixed(2)}`;
      return `<path d="M${p(outer - 5)}L${p(outer)}" class="nc-tick" style="animation-delay:${t.delay - age}s" opacity="${((255 - Math.floor((age * 217) / 59)) / 255).toFixed(3)}"/>`;
    }).join('');
    return (
      `<rect x="${x}" y="${y}" width="173" height="173" rx="18" fill="#f4f4f6" fill-opacity=".96"/>` +
      `<g stroke="#1c1c1e" stroke-width="1.8" stroke-linecap="round">${ticks}</g>` +
      `<g style="color:#1c1c1e">${g.figures('11:54', cx, cy, 138)}</g>`
    );
  })();

  const cards =
    card('system', system) +
    card('storage', storage) +
    card('calendar', calendar) +
    (() => {
      const hover = t.over(box(panels.clockCard), open);
      hand.push(...hover);
      return glass('nc-clockCard') + clock;
    })();
  const edit = button(t, 'nc', panels.widgets, 'Edit Widgets', open, hand, true);

  const svg = picture(
    'nc',
    wallpaper('right') +
      shade('nc') +
      status(t, 'nc', 15, { pill: CLOCK_PILL, span: open }) +
      group(t.show([open], true), cards) +
      edit +
      t.pointer(merge(hand)),
  );
  return { svg, css: t.style() + '@media (prefers-reduced-motion:no-preference){.nc-tick{animation:nc-tick 60s steps(60,jump-none) infinite}@keyframes nc-tick{from{opacity:1}to{opacity:.149}}}' };
}
