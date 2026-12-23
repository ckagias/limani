// The hero's harbour, drawn as SVG when the site is built. Every colour is a class that
// Scenery.astro gives a value, so the same drawing is a night harbour or a day one with the theme.
// The two sides are drawn on a 360 x 720 canvas; the water's edge is its bottom.

/** A repeatable random number, so every build draws the same harbour. */
function dice(seed: number) {
  let s = seed;
  return (from = 0, to = 1) => {
    s = (s * 16807) % 2147483647;
    return from + (s / 2147483647) * (to - from);
  };
}

const n = (v: number) => Math.round(v * 10) / 10;
const rect = (x: number, y: number, w: number, h: number, cls: string, extra = '') =>
  `<rect x="${n(x)}" y="${n(y)}" width="${n(w)}" height="${n(h)}" class="${cls}"${extra}/>`;
const path = (d: string, cls: string, extra = '') => `<path d="${d}" class="${cls}"${extra}/>`;
const circle = (x: number, y: number, r: number, cls: string, extra = '') =>
  `<circle cx="${n(x)}" cy="${n(y)}" r="${n(r)}" class="${cls}"${extra}/>`;

/** Light from above on the walls and dark at their feet, the lamps' glow, and the light on the water. */
const defs = (id: string) => `<defs>
<linearGradient id="${id}-wall" x1="0" y1="0" x2="0" y2="1">
<stop offset="0" stop-color="#fff" stop-opacity=".12"/><stop offset=".55" stop-color="#fff" stop-opacity="0"/>
<stop offset="1" stop-color="#000" stop-opacity=".2"/></linearGradient>
<radialGradient id="${id}-glow"><stop offset="0" class="g-lamp" stop-opacity=".75"/>
<stop offset=".35" class="g-lamp" stop-opacity=".22"/><stop offset="1" class="g-lamp" stop-opacity="0"/></radialGradient>
</defs>`;

interface House {
  x: number;
  /** the foot of the wall */
  y: number;
  w: number;
  h: number;
  wall: string;
  roof: 'flat' | 'pediment' | 'tile';
  shutter?: string;
}

/** One house: a lit front, a shaded side, its roof, rows of shuttered windows and a door. */
function house(id: string, r: ReturnType<typeof dice>, { x, y, w, h, wall, roof, shutter = 'blue' }: House) {
  const top = y - h;
  const side = Math.max(9, w * 0.17);
  let out = '';
  // the side that turns away from the light
  out += path(`M${x} ${top}l${-side} ${side * 0.45}V${y}H${x}z`, wall);
  out += path(`M${x} ${top}l${-side} ${side * 0.45}V${y}H${x}z`, 'shade');
  out += rect(x, top, w, h, wall);
  out += rect(x, top, w, h, '', ` fill="url(#${id}-wall)"`);

  if (roof === 'pediment') {
    const rise = w * 0.2;
    out += path(`M${x - 4} ${top}L${x + w / 2} ${n(top - rise)}L${x + w + 4} ${top}z`, 'trim');
    out += path(`M${x + 4} ${top - 3}L${x + w / 2} ${n(top - rise + 5)}L${x + w - 4} ${top - 3}z`, wall);
    out += circle(x + w / 2, top - rise * 0.38, Math.min(4, rise * 0.16), 'glass');
    out += rect(x - 5, top - 1, w + 10, 5, 'trim');
    out += rect(x - 2, top + 4, w + 4, 2, 'shade');
  } else if (roof === 'tile') {
    const rise = w * 0.17;
    out += path(`M${x - side - 3} ${n(top + side * 0.45)}L${x - side * 0.2} ${n(top - rise)}L${x + w - side * 0.6} ${n(top - rise)}L${x + w + 5} ${top + 2}H${x}z`, 'tile');
    for (let tx = x + 5; tx < x + w - 2; tx += 7)
      out += path(`M${n(tx)} ${top + 1}L${n(tx - side * 0.45)} ${n(top - rise + 2)}`, 'tile-line');
    out += rect(x - 2, top, w + 7, 4, 'tile-edge');
  } else {
    // a flat roof with its low parapet, and now and then a pot or a chimney
    out += rect(x - 2, top - 5, w + 4, 7, 'trim');
    out += rect(x, top + 2, w, 2, 'shade');
    if (r() > 0.45) {
      const cx = x + r(w * 0.15, w * 0.7);
      out += rect(cx, top - 16, 9, 12, wall) + rect(cx - 2, top - 19, 13, 4, 'trim');
    }
  }

  const cols = Math.max(1, Math.floor((w - 8) / 27));
  const rows = Math.max(1, Math.floor((h - 8) / 38));
  const step = w / cols;
  const door = Math.floor(r(0, cols));
  for (let row = 0; row < rows; row++) {
    for (let col = 0; col < cols; col++) {
      const wx = x + step * col + step / 2 - 6;
      const wy = top + 13 + row * 38;
      const ground = row === rows - 1;
      if (ground && col === door) {
        out += path(`M${n(wx - 1)} ${y}V${n(y - 24)}a7 7 0 0 1 14 0V${y}z`, `door-${shutter}`);
        out += path(`M${n(wx - 3)} ${y}V${n(y - 24)}a9 9 0 0 1 18 0V${y}`, 'frame');
        out += rect(wx - 5, y - 3, 22, 3, 'trim');
        continue;
      }
      const lit = r() > 0.6;
      out += rect(wx - 1.5, wy - 1.5, 15, 21, 'frame-fill');
      out += rect(wx, wy, 12, 18, lit ? 'glass lit' : 'glass');
      out += path(`M${n(wx + 6)} ${wy}v18M${n(wx)} ${wy + 7}h12`, 'bar');
      // shutters, open or half drawn
      if (r() > 0.25) out += rect(wx - 6.5, wy - 1, 5, 20, `shutter-${shutter}`) + rect(wx + 13.5, wy - 1, 5, 20, `shutter-${shutter}`);
      out += rect(wx - 3, wy + 19.5, 18, 2.5, 'trim');
      // a little iron balcony under a few of the upper windows
      if (!ground && r() > 0.72) {
        out += rect(wx - 8, wy + 20, 28, 3, 'trim');
        for (let b = 0; b <= 6; b++) out += path(`M${n(wx - 7 + b * 4.3)} ${wy + 9}v11`, 'iron');
        out += path(`M${n(wx - 8)} ${wy + 9}h28`, 'iron');
      }
    }
  }
  return out;
}

/** A cypress: a narrow dark flame with strokes of a lighter side. */
function cypress(r: ReturnType<typeof dice>, x: number, y: number, h: number) {
  const w = h * 0.13;
  let out = path(`M${x} ${y - h}C${x + w * 0.5} ${y - h * 0.82} ${x + w * 1.25} ${y - h * 0.4} ${x + w * 0.45} ${y}H${x - w * 0.45}C${x - w * 1.25} ${y - h * 0.4} ${x - w * 0.5} ${y - h * 0.82} ${x} ${y - h}z`, 'cypress');
  for (let i = 0; i < h / 5; i++) {
    const t = r(0.08, 0.9);
    const spread = w * Math.sin(Math.PI * Math.min(0.95, t * 0.85 + 0.1)) * 0.75;
    const lx = x + r(-spread, spread);
    const ly = y - h + t * h;
    out += path(`M${n(lx)} ${n(ly + 8)}q${n(r(-3, 3))} -5 0 -11`, lx > x ? 'cypress-lit' : 'cypress-dark');
  }
  return out;
}

/** A leaf or a bract: a pointed oval, turned. */
const leaf = (x: number, y: number, size: number, turn: number, cls: string) =>
  `<path transform="translate(${n(x)} ${n(y)}) rotate(${n(turn)}) scale(${n(size / 10)})" d="M0 0C3-5 9-5 12 0C9 5 3 5 0 0z" class="${cls}"/>`;

/** A spray of bougainvillea along a stem: dark leaves first, then bracts in threes. */
function spray(r: ReturnType<typeof dice>, points: [number, number][], thickness: number, density = 1) {
  const [start, ...rest] = points;
  let d = `M${start[0]} ${start[1]}`;
  for (let i = 0; i < rest.length; i++) {
    const [px, py] = i ? rest[i - 1] : start;
    const [x, y] = rest[i];
    d += `Q${n((px + x) / 2 + r(-18, 18))} ${n((py + y) / 2 - 14)} ${x} ${y}`;
  }
  let out = path(d, 'stem', ` stroke-width="${thickness}"`);
  const along = (t: number): [number, number] => {
    const i = Math.min(points.length - 2, Math.floor(t * (points.length - 1)));
    const u = t * (points.length - 1) - i;
    return [points[i][0] + (points[i + 1][0] - points[i][0]) * u, points[i][1] + (points[i + 1][1] - points[i][1]) * u];
  };
  let leaves = '';
  let flowers = '';
  const clumps = Math.round(points.length * 7 * density);
  for (let c = 0; c < clumps; c++) {
    const t = (c + r()) / clumps;
    const [cx, cy] = along(Math.min(1, t));
    const reach = 26 * (1 - t * 0.45);
    for (let i = 0; i < 4; i++)
      leaves += leaf(cx + r(-reach, reach), cy + r(-reach, reach), r(8, 13), r(0, 360), r() > 0.5 ? 'leaf' : 'leaf-2');
    if (r() > 0.12) {
      const fx = cx + r(-reach * 0.8, reach * 0.8);
      const fy = cy + r(-reach * 0.8, reach * 0.8);
      for (let f = 0; f < 3 + Math.round(r(0, 3)); f++) {
        const ox = fx + r(-11, 11);
        const oy = fy + r(-9, 9);
        const size = r(5.5, 8.5);
        const turn = r(0, 120);
        const tone = `bract-${1 + Math.floor(r(0, 3))}`;
        for (let k = 0; k < 3; k++) flowers += leaf(ox, oy, size, turn + k * 120, tone);
        flowers += circle(ox, oy, 1, 'pollen');
      }
    }
  }
  return out + leaves + flowers;
}

/** The stone quay at the foot of a side: a pale coping over courses of rough blocks. */
function quay(r: ReturnType<typeof dice>, x: number, y: number, w: number, h: number) {
  let out = rect(x, y, w, h, 'stone-gap');
  for (let row = 0, at = y + 9; at < y + h; row++) {
    const tall = r(15, 20);
    for (let bx = x - (row % 2) * 14; bx < x + w; ) {
      const wide = r(22, 46);
      out += rect(bx + 1, at, wide - 2, Math.min(tall, y + h - at), `stone-${1 + Math.floor(r(0, 3))}`, ' rx="4"');
      bx += wide;
    }
    at += tall + 2;
  }
  out += rect(x, y, w, 8, 'coping', ' rx="3"');
  for (let bx = x + 26; bx < x + w; bx += r(26, 44)) out += path(`M${n(bx)} ${y + 1}v7`, 'stone-line');
  return out;
}

const bollard = (x: number, y: number) =>
  path(`M${x - 6} ${y}l1.5-13h-3a9.5 6 0 0 1 17 0h-3l1.5 13z`, 'iron-fill') + path(`M${x - 4} ${y - 12}q-1 5 0 9`, 'iron-light');

/** A clay storage jar with its two handles. */
const amphora = (x: number, y: number, s = 1) =>
  `<g transform="translate(${x} ${y}) scale(${s})">` +
  path('M-5-34h10l-2 6c9 5 11 14 7 22L5 0h-10l-5-6c-4-8-2-17 7-22z', 'clay') +
  path('M-4-30c-9 0-11 5-9 11M4-30c9 0 11 5 9 11', 'clay-handle') +
  path('M-10-15q10 4 20 0M-9-10q9 3 18 0', 'clay-band') +
  path('M5-25c6 6 5 15 0 22', 'clay-shade') +
  rect(-7, -37, 14, 4, 'clay', ' rx="2"') +
  '</g>';

/** The near side of the town: terraces of houses, the chapel's blue dome, cypresses and the quay. */
export function townSide() {
  const r = dice(7);
  const id = 'town';
  let out = defs(id);

  // the hill behind, with its dry-stone terraces and scrub
  out += path('M0 118C38 108 70 140 112 172S196 238 232 296S322 392 360 438V700H0z', 'hill-far');
  for (let i = 0; i < 70; i++) {
    const x = r(0, 340);
    const y = r(150 + x * 0.85, 690);
    out += path(`M${n(x)} ${n(y)}h${n(r(10, 30))}`, 'terrace');
  }
  for (let i = 0; i < 90; i++) {
    const x = r(0, 340);
    out += circle(x, r(150 + x * 0.85, 620), r(2, 5.5), 'scrub');
  }
  // far-off houses higher up the hill
  for (const [x, y, s] of [[14, 176, 0.8], [40, 190, 1], [176, 270, 0.9], [204, 296, 0.75], [234, 338, 1], [268, 372, 0.8], [30, 232, 0.7]]) {
    out += rect(x, y - 18 * s, 24 * s, 18 * s, 'far-wall') + rect(x + 16 * s, y - 18 * s, 8 * s, 18 * s, 'shade');
    out += path(`M${x - 2} ${n(y - 18 * s)}l${n(14 * s)} ${n(-8 * s)}l${n(14 * s)} ${n(8 * s)}z`, 'far-roof');
    out += rect(x + 5 * s, y - 13 * s, 4 * s, 6 * s, r() > 0.5 ? 'glass lit' : 'glass');
  }

  out += cypress(r, 190, 372, 150) + cypress(r, 214, 392, 108);

  // the chapel at the top: a whitewashed cube, a blue dome and a little belfry
  out += path('M56 262l-16 7v92h16z', 'white') + path('M56 262l-16 7v92h16z', 'shade');
  out += rect(56, 262, 96, 102, 'white') + rect(56, 262, 96, 102, '', ` fill="url(#${id}-wall)"`);
  out += rect(52, 257, 104, 7, 'trim');
  out += rect(70, 236, 68, 24, 'white') + rect(70, 236, 16, 24, 'shade');
  for (const x of [80, 98, 116]) out += path(`M${x} 258v-10a6 6 0 0 1 12 0v10z`, x === 98 ? 'glass lit' : 'glass');
  out += path('M68 237C68 188 88 174 104 174S140 188 140 237z', 'dome');
  out += path('M76 232c0-30 9-45 22-51c-9 15-12 30-12 51z', 'dome-shine');
  out += path('M104 174c22 0 36 16 36 63h-16c0-34-6-54-20-63z', 'shade');
  out += rect(66, 234, 76, 5, 'trim');
  out += circle(104, 170, 5, 'trim') + path('M104 165v-20M97 152h14', 'cross');
  out += path('M86 364v-34a18 18 0 0 1 36 0v34z', 'door-blue') + path('M82 364v-34a22 22 0 0 1 44 0v34', 'frame');
  out += path('M104 364v-52', 'bar');
  // belfry
  out += rect(150, 214, 34, 150, 'white') + rect(150, 214, 9, 150, 'shade');
  out += path('M147 214a20 20 0 0 1 40 0z', 'dome') + rect(147, 212, 40, 5, 'trim') + path('M167 194v-12M162 186h10', 'cross');
  out += path('M157 252v-16a10 10 0 0 1 20 0v16z', 'hole') + path('M163 240q4-8 8 0l2 6h-12z', 'brass');
  out += rect(147, 254, 40, 5, 'trim');

  // the terraces, back to front
  const rows: House[] = [
    { x: 12, y: 430, w: 74, h: 80, wall: 'ochre', roof: 'pediment', shutter: 'green' },
    { x: 100, y: 440, w: 66, h: 68, wall: 'white', roof: 'flat' },
    { x: 180, y: 462, w: 72, h: 90, wall: 'rose', roof: 'tile', shutter: 'green' },
    { x: 262, y: 500, w: 56, h: 74, wall: 'white', roof: 'flat' },
  ];
  const middle: House[] = [
    { x: 26, y: 548, w: 86, h: 112, wall: 'white', roof: 'flat' },
    { x: 126, y: 556, w: 78, h: 96, wall: 'blue', roof: 'pediment', shutter: 'white' },
    { x: 216, y: 570, w: 62, h: 78, wall: 'cream', roof: 'tile', shutter: 'brown' },
    { x: 290, y: 590, w: 58, h: 66, wall: 'terra', roof: 'pediment', shutter: 'green' },
  ];
  const front: House[] = [
    { x: 6, y: 672, w: 62, h: 118, wall: 'terra', roof: 'pediment', shutter: 'white' },
    { x: 80, y: 672, w: 92, h: 108, wall: 'cream', roof: 'pediment', shutter: 'brown' },
    { x: 186, y: 672, w: 66, h: 84, wall: 'white', roof: 'flat' },
    { x: 264, y: 672, w: 62, h: 66, wall: 'ochre', roof: 'tile' },
  ];
  for (const h of rows) out += house(id, r, h);
  out += cypress(r, 96, 548, 132) + cypress(r, 254, 552, 96);
  for (const h of middle) out += house(id, r, h);
  // the white-edged steps that climb from the water
  for (let i = 0; i < 9; i++) out += rect(328 - i * 4, 668 - i * 9, 34 + i * 2, 9, i % 2 ? 'stone-2' : 'stone-1') + rect(328 - i * 4, 668 - i * 9, 34 + i * 2, 2.5, 'coping');
  for (const h of front) out += house(id, r, h);

  out += quay(r, 0, 670, 360, 50);
  out += bollard(116, 670) + bollard(232, 670);
  out += amphora(176, 670, 0.9) + amphora(336, 670, 1.1) + amphora(322, 670, 0.75);
  return out;
}

/** The bougainvillea that pours over the town's outer corner. It sways from where it's rooted. */
export function townVine() {
  const r = dice(31);
  return (
    spray(r, [[-6, 640], [6, 520], [24, 440], [22, 372]], 5, 1.1) +
    spray(r, [[10, 452], [48, 470], [74, 508], [80, 556]], 3.5, 0.9) +
    spray(r, [[-4, 560], [34, 590], [44, 640], [56, 668]], 3, 0.8) +
    spray(r, [[18, 396], [56, 388], [92, 412]], 2.5, 0.7)
  );
}

/** The far side: the windmill's hill, the lighthouse on the stone mole, a tamarisk and the nets. */
export function moleSide() {
  const r = dice(19);
  const id = 'mole';
  let out = defs(id);

  out += path('M360 126C330 130 318 232 262 266S178 300 140 372S40 478 0 512V700H360z', 'hill-far');
  for (let i = 0; i < 60; i++) {
    const x = r(20, 350);
    const y = r(Math.max(290, 520 - x), 640);
    out += path(`M${n(x)} ${n(y)}h${n(r(10, 30))}`, 'terrace');
  }
  for (let i = 0; i < 90; i++) {
    const x = r(10, 360);
    out += circle(x, r(Math.max(290, 530 - x), 640), r(2, 5.5), 'scrub');
  }

  // the windmill: a round whitewashed tower under a cap of thatch (its sails turn on their own layer)
  out += path('M228 306L232 196h68l4 110z', 'white');
  out += path('M228 306L232 196h68l4 110z', '', ` fill="url(#${id}-wall)"`);
  out += path('M286 196h14l4 110h-16z', 'shade');
  out += path('M226 199C236 176 254 162 266 152c14 10 32 26 40 47q-40 8-80 0z', 'thatch');
  for (let i = 0; i < 16; i++) out += path(`M266 154L${n(228 + i * 5.1)} ${n(200 + r(-2, 4))}`, 'thatch-line');
  for (const [x, y] of [[246, 232], [278, 254], [250, 280]]) out += path(`M${x} ${y}v-9a5 5 0 0 1 10 0v9z`, y === 254 ? 'glass lit' : 'glass');
  out += rect(222, 303, 88, 7, 'coping', ' rx="3"');

  out += cypress(r, 340, 388, 146) + cypress(r, 318, 396, 104);

  const houses: House[] = [
    { x: 252, y: 476, w: 66, h: 74, wall: 'white', roof: 'flat' },
    { x: 326, y: 490, w: 56, h: 92, wall: 'ochre', roof: 'pediment', shutter: 'green' },
    { x: 190, y: 520, w: 56, h: 58, wall: 'rose', roof: 'tile', shutter: 'white' },
    { x: 264, y: 574, w: 90, h: 90, wall: 'cream', roof: 'pediment', shutter: 'brown' },
    { x: 196, y: 596, w: 58, h: 62, wall: 'white', roof: 'flat' },
    { x: 296, y: 640, w: 66, h: 68, wall: 'blue', roof: 'flat', shutter: 'white' },
  ];
  for (const h of houses) out += house(id, r, h);

  // the mole and the lighthouse at its end
  out += quay(r, 46, 636, 314, 84);
  out += path('M46 636l-34 84h34z', 'stone-1') + path('M46 636l-20 50', 'stone-line');
  out += quay(r, 92, 600, 92, 44);
  out += path('M112 600l8-214h36l8 214z', 'white') + path('M112 600l8-214h36l8 214z', '', ` fill="url(#${id}-wall)"`);
  out += path('M146 386h10l8 214h-18z', 'shade');
  for (const y of [392, 446, 500]) {
    const inset = (600 - y) * 0.038;
    out += path(`M${n(112 + inset)} ${y}H${n(164 - inset)}l1 16H${n(111 + inset)}z`, 'band');
  }
  out += path('M130 600v-28a8 8 0 0 1 16 0v28z', 'door-blue');
  out += rect(133, 424, 10, 14, 'glass', ' rx="5"') + rect(133, 476, 10, 14, 'glass lit', ' rx="5"') + rect(133, 532, 10, 14, 'glass', ' rx="5"');
  // the gallery, its railing, the lantern and its cap
  out += rect(108, 378, 60, 9, 'trim', ' rx="2"');
  for (let x = 112; x <= 164; x += 6.5) out += path(`M${x} 378v-14`, 'iron');
  out += path('M110 364h56', 'iron');
  out += rect(122, 346, 32, 32, 'lantern');
  out += path('M130 346v32M138 346v32M146 346v32', 'iron');
  out += path('M116 347c4-18 14-23 22-25c8 2 18 7 22 25z', 'cap');
  out += circle(138, 318, 4.5, 'cap') + path('M138 314v-14', 'iron');

  out += bollard(70, 636) + bollard(204, 636) + bollard(286, 636);
  out += amphora(232, 636) + amphora(248, 636, 0.72);
  // a heap of fishing nets with its cork floats
  out += path('M308 636c4-22 22-30 38-20c10-6 18 4 18 20z', 'net');
  for (let i = 0; i < 12; i++) out += path(`M${n(310 + i * 4.4)} 636q${n(r(2, 10))} ${n(-r(10, 24))} ${n(r(10, 20))} ${n(-r(2, 8))}`, 'net-line');
  for (let i = 0; i < 7; i++) out += circle(r(314, 356), r(618, 634), 3.4, 'cork');
  return out;
}

/** A tamarisk at the outer corner: a leaning trunk and soft, feathery plumes. */
export function tamarisk() {
  const r = dice(53);
  let out = path('M366 648c-14-44-6-74-24-112c-10-22-24-30-40-44M344 544c6-30 2-52 16-78M336 524c-18-8-20-26-22-44', 'trunk');
  const crowns: [number, number, number][] = [[304, 478, 40], [346, 452, 46], [316, 436, 34], [360, 508, 38], [286, 510, 26]];
  for (const [cx, cy, size] of crowns)
    for (let i = 0; i < size * 3.4; i++) {
      const a = r(0, Math.PI * 2);
      const d = Math.sqrt(r()) * size;
      const x = cx + Math.cos(a) * d;
      const y = cy + Math.sin(a) * d * 0.72;
      out += path(`M${n(x)} ${n(y)}q${n(r(-7, 7))} ${n(r(0, 7))} ${n(r(-6, 6))} ${n(r(7, 17))}`, r() > 0.55 ? 'plume-lit' : r() > 0.3 ? 'plume' : 'plume-pink');
    }
  return out;
}

/** The windmill's sails: twelve spars, each with a triangle of canvas, around the hub at 100,100. */
export function sails() {
  let out = '';
  for (let i = 0; i < 12; i++)
    out +=
      `<g transform="rotate(${i * 30} 100 100)">` +
      path('M100 100V6', 'spar') +
      path('M100.8 14Q124 22 127 37L100.8 70z', 'canvas') +
      path('M127 37L100.8 70', 'canvas-rope') +
      '</g>';
  // the rope that ties the tips together
  const tip = (i: number) => `${n(100 + 94 * Math.sin((i * Math.PI) / 6))} ${n(100 - 94 * Math.cos((i * Math.PI) / 6))}`;
  out += path(`M${Array.from({ length: 12 }, (_, i) => tip(i)).join('L')}z`, 'canvas-rope');
  return out + circle(100, 100, 9, 'spar-fill') + circle(100, 100, 3.5, 'brass');
}

/** A kaiki, the wooden boat of Greek harbours: a high curved stem and stern, painted strakes,
    a mast with its furled sail and a small wheelhouse. Drawn on 240 x 230, waterline at 200. */
export function kaiki(hull: 'white' | 'blue') {
  const r = dice(hull === 'white' ? 3 : 11);
  const body = 'M10 148C14 172 30 196 50 202H184C206 198 224 172 232 130C214 150 190 160 150 164C98 170 48 164 10 148z';
  let out = '';
  // rigging, mast and the sail rolled on its boom
  out += path('M118 24L20 150M118 24L228 134M118 62L66 160M118 62L170 160', 'rope');
  out += path('M116 166L117 20h4l2 146z', 'wood');
  out += path('M120 112L196 92', 'boom');
  out += path('M124 110c14-9 26-8 36-12s24-10 34-7c-6 10-22 14-34 17s-24 8-36 2z', 'sail');
  for (let x = 134; x < 190; x += 14) out += path(`M${x} ${n(117 - (x - 120) * 0.27)}l-4-12`, 'rope');
  out += path('M121 24l26 7l-26 8z', 'flag');
  // wheelhouse
  out += rect(56, 128, 44, 38, 'boat-white', ' rx="3"') + rect(52, 124, 52, 7, 'boat-trim', ' rx="3"');
  out += rect(62, 136, 13, 13, 'glass lit', ' rx="2"') + rect(81, 136, 13, 13, 'glass', ' rx="2"');
  // stem and stern posts
  out += path('M14 156C8 142 6 130 9 116h6c-1 14 2 26 8 38z', 'wood');
  out += path('M224 148C232 130 234 112 232 96h-6c0 18-4 34-12 48z', 'wood');
  // hull
  out += path(body, hull === 'white' ? 'boat-white' : 'boat-blue');
  out += path('M10 148C48 164 98 170 150 164C190 160 214 150 232 130L229 142C212 160 188 170 150 174C100 180 50 175 13 158z', hull === 'white' ? 'boat-blue' : 'boat-white');
  out += path('M10 148C48 164 98 170 150 164C190 160 214 150 232 130', 'gunwale');
  out += path('M24 182C60 192 120 195 160 190C188 186 208 176 220 164', 'strake');
  out += path('M34 192C70 200 130 202 164 198C186 195 200 189 210 180C204 190 196 199 184 202H50C44 200 38 196 34 192z', 'boat-red');
  // plank seams, the name board at the bow and a tyre for a fender
  out += path('M30 172C70 184 130 186 176 180', 'seam');
  out += path('M188 160q14-4 26-13l-2 9q-12 9-24 12z', 'brass');
  out += circle(72, 178, 7, 'fender') + path('M72 171l2-13', 'rope');
  // the lantern at the stern, lit at night
  out += path('M28 154v-22', 'iron') + circle(28, 129, 4.5, 'glass lit') + circle(28, 129, 14, 'halo');
  // its broken image in the water
  for (let i = 0; i < 46; i++) {
    const y = r(204, 228);
    const spread = 100 - (y - 204) * 2.4;
    const x = 122 + r(-spread, spread);
    out += path(`M${n(x)} ${n(y)}h${n(r(5, 20))}`, r() > 0.7 ? 'ref-lamp' : r() > 0.45 ? 'ref-2' : 'ref-1');
  }
  return out;
}

/** Short strokes of light on the water. The tile repeats every 600, so it can slide for ever. */
export function ripples(seed: number, count: number) {
  const r = dice(seed);
  let out = '';
  for (let i = 0; i < count; i++) {
    const y = r(4, 116);
    const x = r(0, 600);
    const long = r(6, 16) + y * 0.22;
    const cls = r() > 0.82 ? 'ripple-lit' : 'ripple';
    for (const shift of [-600, 0, 600]) out += path(`M${n(x + shift)} ${n(y)}q${n(long / 2)} -3 ${n(long)} 0`, cls);
  }
  return out;
}

/** The colours of one side's houses and lamps, smeared down into the water under it. */
export function reflections(seed: number) {
  const r = dice(seed);
  let out = '';
  for (let i = 0; i < 150; i++) {
    const x = r(0, 340);
    const y = r(2, 92);
    const cls = ['ref-1', 'ref-2', 'ref-3', 'ref-lamp'][Math.floor(r(0, 4))];
    out += path(`M${n(x)} ${n(y)}h${n(r(6, 26) * (1 - y / 140))}`, cls);
  }
  return out;
}

const stops = (list: [number, string, number?][]) =>
  list.map(([at, colour, alpha = 1]) => `<stop offset="${at}" stop-color="${colour}" stop-opacity="${alpha}"/>`).join('');
const radial = (id: string, list: [number, string, number?][]) => `<radialGradient id="${id}">${stops(list)}</radialGradient>`;

/** The moon by night and the sun by day, each with light around it that fades to nothing. */
function skyBody() {
  const x = 948;
  const y = 44;
  const r = 15;
  // a crescent lit from the lower left, its terminator half an ellipse
  const lit = `M${x} ${y - r}A${r} ${r} 0 0 0 ${x} ${y + r}A7 ${r} 0 0 1 ${x} ${y - r}Z`;
  // the dark seas: across, down, half-width, half-height
  const seas = [[-9, -4, 4.5, 5.5], [-10, 5, 3, 3.5], [-6, -10, 4, 2.5], [-2, -5, 4.5, 3.5], [-3, 3, 5, 4], [2, 9, 3, 2.5], [-7, 9, 2.5, 2]];
  const craters = [[-11, 1, 0.8], [-6, 11, 1.1], [-8, -8, 0.6], [1, -9, 0.7]];

  const defs =
    `<linearGradient id="sky-moon" gradientUnits="userSpaceOnUse" x1="${x - r}" y1="0" x2="${x - 5}" y2="0">${stops([[0, '#fffbea'], [0.6, '#ece5c8'], [1, '#a9a48f']])}</linearGradient>` +
    radial('sky-sea', [[0, '#8d8a7a', 0.55], [0.6, '#8d8a7a', 0.3], [1, '#8d8a7a', 0]]) +
    `<clipPath id="sky-lit"><path d="${lit}"/></clipPath>` +
    radial('sky-sun', [[0, '#fffef6'], [0.45, '#ffefaa'], [0.8, '#ffd05a'], [1, '#ffaa33']]) +
    radial('sky-moonlight', [[0, '#cfdcff', 0.3], [0.22, '#cfdcff', 0.16], [0.45, '#cfdcff', 0.06], [0.7, '#cfdcff', 0.015], [1, '#cfdcff', 0]]) +
    radial('sky-sunlight', [[0, '#ffcc4d', 0.75], [0.22, '#ffcc4d', 0.42], [0.45, '#ffc861', 0.17], [0.7, '#ffd58a', 0.05], [1, '#ffd58a', 0]]);

  // only the lit part of the moon is painted: the rest is the sky itself
  let moon = circle(x - 4, y + 2, 66, '', ' fill="url(#sky-moonlight)"');
  moon += `<g transform="rotate(-30 ${x} ${y})"><path d="${lit}" fill="url(#sky-moon)"/><g clip-path="url(#sky-lit)">`;
  for (const [dx, dy, w, h] of seas) moon += `<ellipse cx="${x + dx}" cy="${y + dy}" rx="${w}" ry="${h}" fill="url(#sky-sea)"/>`;
  for (const [dx, dy, size] of craters)
    moon += circle(x + dx, y + dy, size, '', ' fill="#8d8a7a" fill-opacity=".3"') + circle(x + dx - 0.3, y + dy - 0.3, size * 0.6, '', ' fill="#fffbea" fill-opacity=".5"');
  moon += '</g></g>';

  const sun = circle(x, y, 72, '', ' fill="url(#sky-sunlight)"') + circle(x, y, 15.5, '', ' fill="url(#sky-sun)"');
  return `<defs>${defs}</defs><g class="moon-g">${moon}</g><g class="sun-g">${sun}</g>`;
}

/** Far islands across the water, with the lights of their villages and the moon or sun: the backdrop
    of the top bar. Drawn on 1200 x 170, the sea's edge at 106; the middle is behind the bar. */
export function horizon(sky = true) {
  const r = dice(5);
  let out = '';
  if (sky) {
    for (let i = 0; i < 90; i++) out += circle(r(60, 1140), r(0, 90), r(0.5, 1.4), 'star', ` opacity="${n(r(0.3, 1))}"`);
    out += skyBody();
  }
  out += path('M60 106C130 100 170 52 238 42S330 86 392 92S480 62 560 70S700 104 790 98S900 66 970 70S1090 92 1150 106z', 'isle-far');
  out += path('M90 106C130 98 168 68 222 72S300 104 372 106zM850 106C930 100 956 74 1012 68S1100 96 1140 106z', 'isle-near');
  // a small windmill and a chapel on the near island, and the village along its shore
  out += path('M236 74l2-22h12l2 22z', 'isle-wall') + path('M236 53l8-9l8 9z', 'isle-roof');
  for (let i = 0; i < 8; i++) out += path(`M244 56L${n(244 + 17 * Math.cos((i * Math.PI) / 4))} ${n(56 + 17 * Math.sin((i * Math.PI) / 4))}`, 'isle-spar');
  out += rect(1006, 58, 16, 13, 'isle-wall') + path('M1008 58a6 7 0 0 1 12 0z', 'isle-dome');
  for (let i = 0; i < 90; i++) {
    const left = i % 2 === 0;
    const x = left ? r(150, 320) : r(915, 1080);
    const lift = Math.max(0, 1 - Math.abs(x - (left ? 228 : 1006)) / 90);
    out += rect(x, 100 - r(0, 22) * lift, r(5, 9), r(4, 7), r() > 0.55 ? 'isle-lamp' : 'isle-wall');
  }
  if (!sky) return out;
  out += rect(0, 105, 1200, 65, 'isle-sea');
  out += path('M0 106H1200', 'isle-edge');
  for (let i = 0; i < 150; i++) out += path(`M${n(r(60, 1120))} ${n(r(110, 165))}h${n(r(6, 30))}`, r() > 0.82 ? 'ripple-lit' : 'ripple');
  // the path of light on the water, under the moon
  for (let i = 0; i < 26; i++) {
    const y = 110 + i * 2.2;
    out += path(`M${n(948 - r(4, 14 + i))} ${n(y)}h${n(r(10, 22 + i))}`, 'ripple-lit');
  }
  return out;
}
