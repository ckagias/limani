// What the drawings are put together from: words set as the app sets them, its pictures, and the
// timeline of each loop: where the pointer is, and what shows when.
import places from './places.json';
import widths from './widths.json';
import { LINE } from './layout.mjs';

const urls = import.meta.glob<string>('./img/*', { eager: true, query: '?url', import: 'default' });
export const src = (name: string) => urls[`./img/${name}`];

export const image = (name: string, x: number, y: number, w: number, h: number, extra = '') =>
  `<image href="${src(name)}" x="${x}" y="${y}" width="${w}" height="${h}" preserveAspectRatio="none"${extra}/>`;

/** A panel's glass with its shadow, from render.mjs. */
export const glass = (name: string) => {
  const p = places[name as keyof typeof places];
  return image(`${name}.webp`, p.x, p.y, p.w, p.h);
};

const escape = (text: string) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;');

export const width = (text: string, size: number, weight = 400, explorer = false) =>
  (widths as Record<string, number>)[`${explorer ? 'x ' : ''}${size} ${weight} ${text}`];

interface Words {
  opacity?: number;
  explorer?: boolean;
  /** the faint shadow the app puts under white words on glass */
  shadow?: boolean;
  fill?: string;
}
/** `text` with the top of its line at (x, top), as the app places it. */
export function words(x: number, top: number, text: string, size: number, weight = 400, o: Words = {}) {
  const { opacity = 1, explorer = false, shadow = true, fill = '#fff' } = o;
  const w = width(text, size, weight, explorer);
  const length = w ? ` textLength="${w}" lengthAdjust="spacingAndGlyphs"` : '';
  const kind = `${explorer ? 'an-explorer' : 'an-ui'}${shadow ? ' an-shade' : ''}`;
  return `<text class="${kind}" x="${x}" y="${+(top + LINE[size as keyof typeof LINE]).toFixed(2)}" font-size="${size}" font-weight="${weight}" fill="${fill}" opacity="${opacity}"${length}>${escape(text)}</text>`;
}

export const pill = (x: number, y: number, w: number, h: number, r: number, alpha: number, extra = '') =>
  `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="#fff" fill-opacity="${+(alpha / 255).toFixed(3)}"${extra}/>`;

export type Span = [number, number];
type Point = [t: number, x: number, y: number];
export type Box = [x: number, y: number, w: number, h: number];

/** One loop of `length` seconds, started `delay` seconds late. */
export class Timeline {
  private css: string[] = [];
  private count = 0;
  constructor(
    private name: string,
    readonly length: number,
    readonly delay = 0,
    readonly path: Point[] = [],
  ) {}

  private percent(t: number) {
    return `${+((Math.min(Math.max(t, 0), this.length) / this.length) * 100).toFixed(3)}%`;
  }

  private rule(body: string, timing: string) {
    const name = `${this.name}-${this.count++}`;
    this.css.push(`.${name}{animation:${name} ${this.length}s ${timing} ${this.delay}s infinite both}@keyframes ${name}{${body}}`);
    return name;
  }

  /** The class of what shows only during `spans`. `rest`: whether it shows with no motion. */
  show(spans: Span[], rest = false) {
    const off = 'opacity:0;visibility:hidden';
    const on = 'opacity:1;visibility:visible';
    const frames = new Map<string, string>([['0%', off]]);
    for (const [from, to] of spans) {
      frames.set(this.percent(from), on);
      if (to < this.length) frames.set(this.percent(to), off);
    }
    const name = this.rule([...frames].map(([at, v]) => `${at}{${v}}`).join(''), 'step-end');
    return rest ? name : `${name} an-off`;
  }

  /** Where the pointer is at `t`, each stretch eased as the recordings' moves were. */
  at(t: number): [number, number] {
    let [, x, y] = this.path[0];
    for (let i = 1; i < this.path.length; i++) {
      const [t0, x0, y0] = this.path[i - 1];
      const [t1, x1, y1] = this.path[i];
      if (t >= t1) [x, y] = [x1, y1];
      else if (t > t0) {
        const u = (t - t0) / (t1 - t0);
        const e = u * u * (3 - 2 * u);
        return [x0 + (x1 - x0) * e, y0 + (y1 - y0) * e];
      }
    }
    return [x, y];
  }

  /** When the pointer is inside any of `boxes`, within `span`. */
  over(boxes: Box | Box[], span: Span = [0, this.length]): Span[] {
    const all = (typeof boxes[0] === 'number' ? [boxes] : boxes) as Box[];
    const spans: Span[] = [];
    let since: number | undefined;
    for (let i = Math.round(span[0] * 60); i <= Math.round(span[1] * 60); i++) {
      const [px, py] = this.at(i / 60);
      const inside = i < Math.round(span[1] * 60) && all.some(([x, y, w, h]) => px >= x && px < x + w && py >= y && py < y + h);
      if (inside) since ??= i / 60;
      else if (since !== undefined) {
        spans.push([since, i / 60]);
        since = undefined;
      }
    }
    return spans;
  }

  /** The pointer: an arrow, and a hand while over anything that can be pressed. */
  pointer(hand: Span[]) {
    const frames = this.path.map(([t, x, y]) => `${this.percent(t)}{transform:translate(${x}px,${y}px)}`).join('');
    const move = this.rule(frames, 'cubic-bezier(.3333,0,.6667,1)');
    const arrow: Span[] = [];
    let from = 0;
    for (const [a, b] of hand) {
      arrow.push([from, a]);
      from = b;
    }
    arrow.push([from, this.length]);
    // The hand's point is 6 right of its picture's corner, the arrow's at it
    return `<g class="${this.show([[0, this.length]])}"><g class="${move}"><g class="${this.show(arrow)}">${image('pointer-arrow.png', 0, 0, 32, 32)}</g><g class="${this.show(hand)}">${image('pointer-hand.png', -6.5, 0, 32, 32)}</g></g></g>`;
  }

  /** Any other motion: keyframes by seconds. */
  motion(frames: [number, string][], timing = 'linear') {
    return this.rule(frames.map(([t, css]) => `${this.percent(t)}{${css}}`).join(''), timing);
  }

  style() {
    return `@media (prefers-reduced-motion:no-preference){${this.css.join('')}}`;
  }
}
