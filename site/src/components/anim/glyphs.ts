// The app's own symbols as SVG, point for point from ../../../../src (glyphs.rs, menu.rs,
// control.rs, figures.rs). Each is drawn in the current colour around (cx, cy), at 100%.

const n = (v: number) => +v.toFixed(2);
const P = (x: number, y: number) => `${n(x)} ${n(y)}`;
/** render::arc: degrees counter-clockwise from the right. */
const arc = (cx: number, cy: number, r: number, from: number, to: number, move = true) => {
  const steps = 32;
  return Array.from({ length: steps + 1 }, (_, i) => {
    const a = ((from + ((to - from) * i) / steps) * Math.PI) / 180;
    return `${i === 0 && move ? 'M' : 'L'}${P(cx + r * Math.cos(a), cy - r * Math.sin(a))}`;
  }).join('');
};
const circle = (cx: number, cy: number, r: number) =>
  `M${P(cx - r, cy)}a${n(r)} ${n(r)} 0 1 0 ${n(2 * r)} 0a${n(r)} ${n(r)} 0 1 0 ${n(-2 * r)} 0z`;
const rect = (x: number, y: number, w: number, h: number, r: number) =>
  `M${P(x + r, y)}h${n(w - 2 * r)}a${n(r)} ${n(r)} 0 0 1 ${P(r, r)}v${n(h - 2 * r)}a${n(r)} ${n(r)} 0 0 1 ${P(-r, r)}h${n(-(w - 2 * r))}a${n(r)} ${n(r)} 0 0 1 ${P(-r, -r)}v${n(-(h - 2 * r))}a${n(r)} ${n(r)} 0 0 1 ${P(r, -r)}z`;
const poly = (...points: [number, number][]) => `M${points.map(([x, y]) => P(x, y)).join('L')}`;
const fill = (d: string, extra = '') => `<path d="${d}" fill="currentColor"${extra}/>`;
const stroke = (d: string, width: number, extra = '') =>
  `<path d="${d}" fill="none" stroke="currentColor" stroke-width="${n(width)}" stroke-linecap="round" stroke-linejoin="round"${extra}/>`;

/** A disc with another bitten out of it. */
function crescent(cx: number, cy: number, r: number, bx: number, by: number, br: number) {
  const dx = bx - cx;
  const dy = by - cy;
  const d = Math.hypot(dx, dy);
  const a = (r * r - br * br + d * d) / (2 * d);
  const h = Math.sqrt(r * r - a * a);
  const mx = cx + (a * dx) / d;
  const my = cy + (a * dy) / d;
  const one = P(mx - (h * dy) / d, my + (h * dx) / d);
  const two = P(mx + (h * dy) / d, my - (h * dx) / d);
  return fill(`M${one}A${n(r)} ${n(r)} 0 1 1 ${two}A${n(br)} ${n(br)} 0 0 0 ${one}z`);
}

export function anchor(cx: number, cy: number, size: number) {
  const k = size / 16;
  const barbs = [
    [2.6, -1],
    [13.4, 1],
  ]
    .map(([tip, side]) => {
      const d = `${poly([tip, 8.2], [tip + side * 1.7, 11], [tip - side * 1.9, 11])}z`;
      return stroke(d, 0.8) + fill(d);
    })
    .join('');
  return `<g transform="translate(${n(cx - 8 * k)} ${n(cy - 8 * k)}) scale(${n(k)})">${stroke(circle(8, 2.7, 1.8), 1.4)}${stroke('M8 4.8V14.2', 2)}${stroke('M5 7H11', 1.6)}${stroke('M2.6 10C2.9 12.7 5.3 14.3 8 14.3C10.7 14.3 13.1 12.7 13.4 10', 1.8)}${barbs}</g>`;
}

export function menuIcon(kind: string, cx: number, cy: number) {
  switch (kind) {
    case 'computer':
      return stroke(`${rect(cx - 6, cy - 5.5, 12, 8.5, 1.8)}M${P(cx - 3, cy + 5.5)}H${n(cx + 3)}`, 1.4);
    case 'gear': {
      const teeth = Array.from({ length: 8 }, (_, i) => {
        const a = (i * Math.PI) / 4;
        const [dx, dy] = [Math.cos(a), Math.sin(a)];
        const at = (r: number, side: number): [number, number] => [cx + dx * r - dy * side, cy + dy * r + dx * side];
        return `${poly(at(3.5, 1.35), at(6.6, 1.35), at(6.6, -1.35), at(3.5, -1.35))}z`;
      }).join('');
      return fill(teeth) + stroke(circle(cx, cy, 3.6), 2.6);
    }
    case 'store':
      return stroke(rect(cx - 5.5, cy - 2.5, 11, 9, 2) + arc(cx, cy - 2.5, 3, 0, 180), 1.4);
    case 'anchor':
      return anchor(cx, cy, 14);
    case 'activity':
      return stroke(poly([cx - 6.5, cy], [cx - 3.5, cy], [cx - 1.5, cy - 5], [cx + 1.5, cy + 5], [cx + 3.5, cy], [cx + 6.5, cy]), 1.4);
    case 'moon':
      return crescent(cx - 0.5, cy + 0.5, 6, cx + 3, cy - 2.5, 5);
    case 'restart': {
      const [r, to] = [5.2, 395];
      const a = (to * Math.PI) / 180;
      const [ex, ey] = [cx + r * Math.cos(a), cy + 0.5 - r * Math.sin(a)];
      const [tx, ty] = [-Math.sin(a), -Math.cos(a)];
      const [nx, ny] = [-ty, tx];
      const head = `${poly([ex + 2.6 * tx, ey + 2.6 * ty], [ex - 1.2 * tx + 3 * nx, ey - 1.2 * ty + 3 * ny], [ex - 1.2 * tx - 3 * nx, ey - 1.2 * ty - 3 * ny])}z`;
      return fill(head) + stroke(arc(cx, cy + 0.5, r, 95, to), 1.4);
    }
    case 'power':
      return stroke(`${arc(cx, cy + 0.5, 5.5, 125, 415)}M${P(cx, cy - 6.5)}V${n(cy - 0.5)}`, 1.5);
    case 'lock':
      return (
        fill(rect(cx - 5, cy - 1, 10, 7.5, 1.6)) +
        stroke(`M${P(cx - 3.2, cy - 1)}V${n(cy - 3)}${arc(cx, cy - 3, 3.2, 180, 0, false)}L${P(cx + 3.2, cy - 1)}`, 1.4)
      );
    case 'person':
      return fill(circle(cx, cy - 1.8, 2.3)) + stroke(arc(cx, cy, 6.5, 0, 360) + arc(cx, cy + 6.2, 4, 35, 145), 1.2);
    case 'clock':
      return stroke(`${arc(cx, cy, 6.3, 0, 360)}M${P(cx, cy - 3.8)}V${n(cy)}L${P(cx + 2.8, cy + 1.6)}`, 1.3);
    case 'quit':
      return stroke(
        `${arc(cx, cy, 6.3, 0, 360)}M${P(cx - 2.6, cy - 2.6)}L${P(cx + 2.6, cy + 2.6)}M${P(cx + 2.6, cy - 2.6)}L${P(cx - 2.6, cy + 2.6)}`,
        1.3,
      );
    default:
      return '';
  }
}

// ---- the menu bar's status symbols (glyphs.rs) ----

export const chevronLeft = (cx: number, cy: number) =>
  stroke(poly([cx + 2.75, cy - 5], [cx - 2.75, cy], [cx + 2.75, cy + 5]), 1.5);

export function magnifier(cx: number, cy: number) {
  const [x, y, r] = [cx - 1.5, cy - 1.5, 5.25];
  const edge = r * Math.SQRT1_2;
  return stroke(`${circle(x, y, r)}M${P(x + edge, y + edge)}L${P(x + 8.25, y + 8.25)}`, 1.5);
}

export function wired(cx: number, cy: number) {
  const chevrons = [-1, 1].map((s) => poly([cx + s * 5, cy - 4.5], [cx + s * 8.5, cy], [cx + s * 5, cy + 4.5])).join('');
  return stroke(chevrons, 1.5) + fill([-2.9, 0, 2.9].map((d) => circle(cx + d, cy, 1.1)).join(''));
}

export function headphones(cx: number, cy: number) {
  const [w, line] = [14.4, 1.5];
  const cups = [cx - w / 2, cx + w / 2 - 4].map((left) => rect(left, cy - 0.5, 4, 7, 1.8)).join('');
  return stroke(arc(cx, cy, (w - line) / 2, 0, 180), line) + fill(cups);
}

/** Control Center's two switches: the top one an outline, the lower one solid with its knob cut out. */
export function switches(cx: number, cy: number) {
  const [w, h, gap, line] = [15, 6.6, 1.2, 1.3];
  const [left, top] = [cx - w / 2, cy - h - gap / 2];
  const low = top + h + gap;
  return (
    stroke(rect(left + line / 2, top + line / 2, w - line, h - line, (h - line) / 2), line) +
    fill(circle(left + h / 2, top + h / 2, 1.7)) +
    fill(rect(left, low, w, h, h / 2) + circle(left + w - h / 2, low + h / 2, 1.9), ' fill-rule="evenodd"')
  );
}

// ---- Control Center (control.rs) ----

export function wifi(cx: number, cy: number, s: number) {
  const apex = cy + 6.25 * s;
  const wedge = `M${P(cx, apex)}${arc(cx, apex, 4.2 * s, 47, 133, false)}z`;
  return fill(wedge) + stroke(arc(cx, apex, 7.1 * s, 49, 131) + arc(cx, apex, 11.2 * s, 49, 131), 2.4 * s);
}

export function bluetooth(cx: number, cy: number, s: number) {
  const [a, b] = [4 * s, 8 * s];
  return stroke(poly([cx - a, cy - a], [cx + a, cy + a], [cx, cy + b], [cx, cy - b], [cx + a, cy - a], [cx - a, cy + a]), 1.6 * s);
}

export const sharing = (cx: number, cy: number, s: number) =>
  fill(circle(cx, cy, 1.8 * s)) + stroke(arc(cx, cy, 4.8 * s, -45, 225) + arc(cx, cy, 8.2 * s, -45, 225), 1.5 * s);

export const taskView = (cx: number, cy: number, s: number) =>
  fill([-4.5, 0, 4.5].map((d) => circle(cx - 7 * s, cy + d * s, 1.4 * s)).join('')) +
  stroke(rect(cx - 3 * s, cy - 6 * s, 11 * s, 12 * s, 2 * s), 1.5 * s);

export const mirroring = (cx: number, cy: number, s: number) =>
  stroke(
    poly([cx - 5 * s, cy + 2.5 * s], [cx - 8 * s, cy + 2.5 * s], [cx - 8 * s, cy - 7 * s], [cx + 4 * s, cy - 7 * s], [cx + 4 * s, cy - 3 * s]) +
      rect(cx - 5 * s, cy - 3 * s, 13 * s, 10 * s, 1.5 * s),
    1.5 * s,
  );

export const darkMode = (cx: number, cy: number, s: number) =>
  stroke(circle(cx, cy, 7.5 * s), 1.5 * s) + fill(`${arc(cx, cy, 5 * s, 90, 270)}z`);

export function screenshot(cx: number, cy: number, s: number) {
  const corners = [
    [-1, -1],
    [1, -1],
    [-1, 1],
    [1, 1],
  ]
    .map(([x, y]) => {
      const [ax, ay] = [cx + x * 8 * s, cy + y * 7 * s];
      return poly([ax, ay - y * 3.5 * s], [ax, ay], [ax - x * 3.5 * s, ay]);
    })
    .join('');
  const camera =
    poly([cx - 1.8 * s, cy - 2.6 * s], [cx - 0.9 * s, cy - 4 * s], [cx + 0.9 * s, cy - 4 * s], [cx + 1.8 * s, cy - 2.6 * s]) +
    rect(cx - 4.8 * s, cy - 2.6 * s, 9.6 * s, 6.4 * s, 1.6 * s);
  return stroke(corners, 1.4 * s) + stroke(camera, 1.2 * s) + stroke(circle(cx, cy + 0.6 * s, 1.6 * s), 1.1 * s);
}

export const moon = (cx: number, cy: number, s: number) => crescent(cx, cy, 6.5 * s, cx + 3.5 * s, cy - 3 * s, 5.2 * s);

export function sun(cx: number, cy: number, s: number) {
  const rays = Array.from({ length: 8 }, (_, i) => {
    const [dx, dy] = [Math.cos((i * Math.PI) / 4), Math.sin((i * Math.PI) / 4)];
    return `M${P(cx + dx * 5.5 * s, cy + dy * 5.5 * s)}L${P(cx + dx * 7.5 * s, cy + dy * 7.5 * s)}`;
  }).join('');
  return fill(circle(cx, cy, 3.2 * s)) + stroke(rays, 1.4 * s);
}

export function speaker(left: number, cy: number, waves: number) {
  const body = `${poly([left + 0.5, cy - 2.8], [left + 3.4, cy - 2.8], [left + 8, cy - 6], [left + 8, cy + 6], [left + 3.4, cy + 2.8], [left + 0.5, cy + 2.8])}z`;
  const arcs = [3.4, 6.3, 9.2].slice(0, waves).map((r) => arc(left + 8, cy, r, -47, 47)).join('');
  return fill(body) + stroke(body, 1) + (arcs && stroke(arcs, 1.35));
}

export function media(kind: 'previous' | 'pause' | 'next', cx: number, cy: number) {
  const triangle = (tip: number, back: number) => `${poly([back, cy - 6], [tip, cy], [back, cy + 6])}z`;
  if (kind === 'pause') return fill(rect(cx - 5, cy - 7, 3.5, 14, 1) + rect(cx + 1.5, cy - 7, 3.5, 14, 1));
  return fill(kind === 'next' ? triangle(cx + 1, cx - 8) + triangle(cx + 9, cx) : triangle(cx - 1, cx + 8) + triangle(cx - 9, cx));
}

// ---- the clock widget's figures (figures.rs), only those of 11:54 ----

const WIDTHS: Record<string, number> = { '1': 20, '4': 29, '5': 29, ':': 12 };
const K = 9.5 * 0.5523;
const figure: Record<string, string> = {
  '1': fill(`${poly([0, 8.5], [10.5, 0], [20, 0], [20, 66], [10, 66], [10, 12], [0, 18.5])}z`),
  ':': fill(circle(6, 17, 6) + circle(6, 50, 6)),
  '4':
    fill(
      `${poly([14, 0], [25, 0], [25, 44], [29, 44], [29, 53.5], [25, 53.5], [25, 66], [15, 66], [15, 53.5], [0, 53.5], [0, 44])}z${poly([15, 18], [15, 44], [8.5, 44])}z`,
      ' fill-rule="evenodd"',
    ),
  '5':
    fill(`${poly([2, 0], [27, 0], [27, 9.5], [11.3, 9.5], [10.5, 36], [10.5, 39], [0.5, 39], [0.5, 36])}z`) +
    `<path fill="none" stroke="currentColor" stroke-width="10" d="M5.5 36C5.5 31 10 27 15.5 27C21 27 24 31 24 37L24 51.5C24 ${n(51.5 + K)} ${n(14.5 + K)} 61 14.5 61C${n(14.5 - K)} 61 5 ${n(51.5 + K)} 5 51.5L5 45"/>`,
};

export function figures(time: string, cx: number, cy: number, room: number) {
  const chars = [...time];
  const length = chars.reduce((sum, c) => sum + WIDTHS[c], 0) + (chars.length - 1) * 4.5;
  const narrow = Math.min(room / length, 1);
  let left = cx - (length * narrow) / 2;
  return chars
    .map((c) => {
      const at = `<g transform="translate(${n(left)} ${n(cy - 33)}) scale(${n(narrow)} 1)">${figure[c]}</g>`;
      left += (WIDTHS[c] + 4.5) * narrow;
      return at;
    })
    .join('');
}

/** widgets.rs: how far from the centre the way (dx, dy) meets a square of rounded corners. */
export function rim(dx: number, dy: number, half: number, radius: number) {
  const [ax, ay] = [Math.abs(dx), Math.abs(dy)];
  const straight = half / Math.max(ax, ay);
  const centre = half - radius;
  if (straight * Math.min(ax, ay) <= centre) return straight;
  const along = centre * (ax + ay);
  return along + Math.sqrt(along * along - 2 * centre * centre + radius * radius);
}
