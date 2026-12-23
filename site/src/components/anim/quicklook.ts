// Quick Look over File Explorer, as ../../../../src/quicklook.rs draws it and as it went when it was
// recorded: a 1000x800 piece of an Explorer window, the space bar, the arrow twice, space.
// The window behind is drawn in the large icons view, with the right arrow moving on.
import { Timeline, image, width, words, type Box, type Span } from './svg';

const note = `Trip to the coast

Friday
  Leave after lunch
  Pick up the tickets

Saturday
  Lighthouse walk in the morning
  Fish by the harbour

Pack
  Sunscreen, a hat, the camera charger`;

const zip = `4 files, 565 KB uncompressed

    188 KB  Boats at noon.jpg
    188 KB  Lighthouse.jpg
  21 bytes  Places.txt
    188 KB  Sunset.jpg`;

// File Explorer in its large icons view, so a handful of files fills the window at any size
const files: [string, string, string?][] = [
  ['folder', 'Boats'],
  ['jpg', 'Harbour.jpg', 'xMidYMid'],
  ['txt', 'Itinerary.txt'],
  ['zip', 'Summer photos.zip'],
  ['jpg', 'Lighthouse.jpg', 'xMinYMid'],
  ['txt', 'Places.txt'],
  ['jpg', 'Sunset.jpg', 'xMaxYMin'],
  ['txt', 'Tickets.txt'],
];
const tile = (i: number): Box => [212 + (i % 4) * 194, 128 + Math.floor(i / 4) * 236, 184, 204];

const label = (x: number, y: number, text: string, size: number, fill = '#e8e8e8', anchor = 'start') =>
  `<text class="an-explorer" x="${x}" y="${y}" font-size="${size}" fill="${fill}" text-anchor="${anchor}">${text}</text>`;
const folder = (x: number, y: number, zipped = false) =>
  `<path d="M${x} ${y + 12}q0-12 12-12h36l14 14h54q12 0 12 12v12H${x}z" fill="#d79b23"/>` +
  `<rect x="${x}" y="${y + 24}" width="128" height="80" rx="10" fill="#ffd25e"/>` +
  (zipped
    ? `<rect x="${x + 56}" y="${y + 24}" width="16" height="56" fill="#8a6a1c"/>` +
      [0, 1, 2, 3, 4].map((i) => `<rect x="${x + (i % 2 ? 64 : 58)}" y="${y + 28 + i * 10}" width="6" height="6" fill="#fff3c4"/>`).join('') +
      `<rect x="${x + 55}" y="${y + 78}" width="18" height="16" rx="3" fill="#e9e9ec"/>`
    : '');
const sheet = (x: number, y: number) =>
  `<path d="M${x} ${y + 6}q0-6 6-6h56l26 26v80q0 6-6 6H${x + 6}q-6 0-6-6z" fill="#f4f4f6"/>` +
  `<path d="M${x + 62} ${y}v20q0 6 6 6h20z" fill="#c9c9d1"/>` +
  [0, 1, 2, 3, 4].map((i) => `<rect x="${x + 14}" y="${y + 40 + i * 13}" width="${i === 4 ? 34 : 60}" height="5" rx="2.5" fill="#9a9aa6"/>`).join('');
const thumbnail = (x: number, y: number, part: string) =>
  `<rect x="${x}" y="${y}" width="152" height="108" rx="4" fill="#fff"/>` +
  `<svg x="${x + 4}" y="${y + 4}" width="144" height="100" viewBox="0 0 144 100" overflow="hidden">` +
  `${image('photo.webp', 0, 0, 144, 100).replace('preserveAspectRatio="none"', `preserveAspectRatio="${part} slice"`)}</svg>`;

const g = (cls: string, inner: string, extra = '') => `<g class="${cls}"${extra}>${inner}</g>`;

export function quickLook() {
  const t = new Timeline('ql', 10, 0, [
    [0, 852, 622],
    [0.1, 852, 622],
    [0.9, 498, 196],
    [1.36, 498, 196],
    [1.96, 852, 622],
    [10, 852, 622],
  ]);
  const picked = 1.1;
  const [space, second, third, closed] = [2.2, 4.2, 6, 7.8];
  const selected: Span[] = [
    [picked, second],
    [second, third],
    [third, 10],
  ];

  // the window: tabs, the address bar and the places down the side
  let list =
    '<rect width="1000" height="46" fill="#0f0f0f"/>' +
    '<path d="M12 46V18q0-8 8-8h200q8 0 8 8v28z" fill="#232323"/>' +
    '<g transform="translate(26 19) scale(.15)">' + folder(0, 0) + '</g>' +
    label(54, 33, 'Trip', 16) +
    '<path d="M864 24h14M912 18h12v12h-12zM960 18l12 12M972 18l-12 12" stroke="#bbb" stroke-width="1.4" fill="none"/>' +
    '<rect y="46" width="1000" height="56" fill="#232323"/>' +
    '<path d="M36 74H20m6-6-6 6 6 6M58 74h16m-6-6 6 6-6 6M104 82V66m-6 6 6-6 6 6" stroke="#cfcfcf" stroke-width="1.6" fill="none"/>' +
    '<rect x="134" y="57" width="590" height="34" rx="5" fill="#2d2d2d"/>' +
    label(150, 80, 'Pictures  \u203a  Trip', 16) +
    '<rect x="736" y="57" width="246" height="34" rx="5" fill="#2d2d2d"/>' +
    label(752, 80, 'Search Trip', 16, '#9a9a9a') +
    '<rect x="196" y="102" width="1" height="698" fill="#333"/>' +
    '<rect x="10" y="282" width="176" height="38" rx="5" fill="#ffffff" fill-opacity=".1"/>' +
    ['Home', 'Desktop', 'Downloads', 'Documents', 'Pictures', 'Music']
      .map((name, i) => `<rect x="24" y="${129 + i * 40}" width="18" height="16" rx="3" fill="${['#e2a33a', '#3b8fd9', '#3aa76d', '#8c8fa3', '#3b8fd9', '#c65d86'][i]}"/>` + label(56, 143 + i * 40, name, 17))
      .join('');

  files.forEach((_, i) => {
    const [x, y, w, h] = tile(i);
    const hover = t.over(tile(i)).filter(([a]) => !(i >= 1 && i <= 3 && a >= selected[i - 1][0] && a < selected[i - 1][1]));
    if (hover.length) list += `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="8" fill="#ffffff" fill-opacity=".08" class="${t.show(hover)}"/>`;
  });
  list += selected
    .map((span, i) => {
      const [x, y, w, h] = tile(i + 1);
      return `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="8" fill="#ffffff" fill-opacity=".15" stroke="#ffffff" stroke-opacity=".55" class="${t.show([span], i === 0)}"/>`;
    })
    .join('');
  list += files
    .map(([kind, name, part], i) => {
      const [x, y] = tile(i);
      const picture =
        kind === 'folder' ? folder(x + 28, y + 24) : kind === 'zip' ? folder(x + 28, y + 24, true) : kind === 'txt' ? sheet(x + 48, y + 20) : thumbnail(x + 16, y + 24, part!);
      return picture + label(x + 92, y + 172, name, 17, '#fff', 'middle');
    })
    .join('');

  // A window: its frame and title strip, the close button and what's shown
  const window = (x: number, y: number, w: number, h: number, title: string, inner: string) => {
    const [cx, cy] = [x + 18, y + 17];
    return (
      `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="8" fill="#363636" filter="url(#ql-shadow)"/>` +
      inner +
      words(Math.round(x + w / 2 - width(title, 12.5, 600) / 2), y + 7.5, title, 12.5, 600, { opacity: 0.8 }) +
      `<circle cx="${cx}" cy="${cy}" r="9" fill="#3e3e42"/><path d="M${cx - 3.24} ${cy - 3.24}l6.48 6.48M${cx + 3.24} ${cy - 3.24}l-6.48 6.48" stroke="#ebebf0" stroke-width="1.4" stroke-linecap="round"/>`
    );
  };
  const lines = (text: string) =>
    text
      .split('\n')
      .map((line, i) =>
        line
          ? `<text class="an-mono" x="89" y="${75 + 19 * i}" font-size="13" fill="#fff" fill-opacity=".9" textLength="${(line.length * 7.148).toFixed(1)}" lengthAdjust="spacingAndGlyphs">${line}</text>`
          : '',
      )
      .join('');
  const page = (title: string, text: string) =>
    window(69, 13, 806, 778, title, `<rect x="75" y="47" width="794" height="738" fill="#1e1e20"/>${lines(text)}`);

  // Windows opens a window by fading it in as it grows, quickly at first, and closes it the other way
  const origin = ' style="transform-origin:472px 402px"';
  const small = 'opacity:0;transform:scale(.84)';
  const grow = t.motion([
    [0, small],
    [space, small],
    [space + 0.033, 'opacity:.55;transform:scale(.91)'],
    [space + 0.083, 'opacity:1;transform:scale(.947)'],
    [space + 0.15, 'opacity:1;transform:scale(.978)'],
    [space + 0.27, 'opacity:1;transform:none'],
    [10, 'opacity:1;transform:none'],
  ]);
  const shrink = t.motion([
    [0, 'opacity:1;transform:none'],
    [closed, 'opacity:1;transform:none'],
    [closed + 0.15, 'opacity:0;transform:scale(.96)'],
    [10, 'opacity:0;transform:scale(.96)'],
  ]);
  const windows =
    g(t.show([[space, second]], true), g(grow, window(16, 129, 912, 546, 'Harbour.jpg', image('photo.webp', 22, 163, 900, 506)), origin)) +
    g(t.show([[second, third]]), page('Itinerary.txt', note)) +
    g(t.show([[third, closed + 0.15]]), g(shrink, page('Summer photos.zip', zip), origin));

  // The key that does it, inside the picture: Space, then the arrow while it moves on, then Space
  const [toArrow, toSpace] = [3.4, 7];
  const cap = (shown: boolean, down: boolean) =>
    `opacity:${shown ? 1 : 0};transform:translateY(${down ? 3 : 0}px);box-shadow:0 ${down ? 0 : 3}px 0 #a9a9b0,0 8px 18px rgb(0 0 0 / .35)`;
  const key = (from: [number, number][], presses: number[]) => {
    const shown = (at: number) => from.some(([a, b]) => at >= a && at < b);
    const times = [...new Set([0, toArrow, toSpace, ...presses.flatMap((p) => [p, p + 0.3])])].sort((a, b) => a - b);
    return t.motion(
      times.map((at): [number, string] => [at, cap(shown(at), presses.some((p) => at >= p && at < p + 0.3))]),
      'step-end',
    );
  };
  const keys = { space: key([[0, toArrow], [toSpace, 11]], [space, closed]), next: key([[toArrow, toSpace]], [second, third]) };

  const svg =
    '<filter id="ql-shadow" x="-20%" y="-20%" width="140%" height="140%"><feDropShadow dx="0" dy="9" stdDeviation="16" flood-opacity=".5"/></filter>' +
    '<rect width="1000" height="800" fill="#181818"/>' +
    list +
    windows +
    t.pointer([]);
  return { svg, keys, css: t.style() };
}
