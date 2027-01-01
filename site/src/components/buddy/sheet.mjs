// Writes sheet.png and sheet.json beside this file from the app's own Buddy art, so the pictures on
// the page are the app's, pixel for pixel. Run it again whenever src/buddy/art.rs changes:
//   node src/components/buddy/sheet.mjs
import { readFileSync, writeFileSync } from 'node:fs';
import { crc32, deflateSync } from 'node:zlib';

const here = (path) => new URL(path, import.meta.url);
const art = readFileSync(here('../../../../src/buddy/art.rs'), 'utf8').replaceAll('\r', '');
const rules = readFileSync(here('../../../../src/buddy.rs'), 'utf8');

const SIDE = 32;
const ACROSS = 9;

const fail = (why) => {
  throw new Error(`art.rs: ${why}`);
};

/** A list of names in buddy.rs, such as FLOATERS. */
const list = (name) => {
  const found = rules.match(new RegExp(`const ${name}: \\[&str; \\d+\\] = \\[([^\\]]*)\\]`)) ?? fail(`no ${name} in buddy.rs`);
  return [...found[1].matchAll(/"(\w+)"/g)].map((m) => m[1]);
};

const characters = new Map(
  [...art.matchAll(/^const (\w+): Art = Art \{\n([\s\S]*?)^\};/gm)].map(([, constant, body]) => {
    const name = body.match(/name: "(\w+)"/)?.[1] ?? fail(`${constant} has no name`);
    const colours = new Map([...body.matchAll(/\(b'(.)', 0x([0-9a-f]{6})\)/gi)].map((m) => [m[1], parseInt(m[2], 16)]));
    const rows = [...body.slice(body.indexOf('frames:')).matchAll(/"([^"]*)"/g)].map((m) => m[1]);
    if (rows.length !== ACROSS * SIDE || rows.some((r) => r.length !== SIDE)) fail(`${name} is not ${ACROSS} frames of ${SIDE}x${SIDE}`);
    return [constant, { name, colours, rows }];
  }),
);

// The order of the rows is that of ALL
const all = art.match(/pub const ALL: \[&Art; \d+\] = \[([^\]]*)\]/)?.[1] ?? fail('no ALL');
const order = [...all.matchAll(/&(\w+)/g)].map((m) => characters.get(m[1]) ?? fail(`no ${m[1]}`));
if (order.map((c) => c.name).join() !== list('NAMES').join()) fail('ALL and NAMES differ');

const width = SIDE * ACROSS;
const height = SIDE * order.length;
// Each line of a PNG starts with a filter byte, 0 for none
const stride = width * 4 + 1;
const data = Buffer.alloc(stride * height);
order.forEach(({ name, colours, rows }, row) => {
  rows.forEach((line, i) => {
    const frame = Math.floor(i / SIDE);
    const y = row * SIDE + (i % SIDE);
    [...line].forEach((letter, x) => {
      if (letter === '.') return;
      const rgb = colours.get(letter) ?? fail(`${name} has no colour for ${letter}`);
      data.writeUInt32BE(((rgb << 8) | 255) >>> 0, y * stride + 1 + (frame * SIDE + x) * 4);
    });
  });
});

const chunk = (type, body) => {
  const out = Buffer.alloc(body.length + 12);
  out.writeUInt32BE(body.length, 0);
  out.write(type, 4, 'latin1');
  body.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + body.length)), 8 + body.length);
  return out;
};
const header = Buffer.alloc(13);
header.writeUInt32BE(width, 0);
header.writeUInt32BE(height, 4);
header.set([8, 6, 0, 0, 0], 8); // 8 bits a channel, with alpha
writeFileSync(
  here('sheet.png'),
  Buffer.concat([
    Buffer.from('\x89PNG\r\n\x1a\n', 'latin1'),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(data, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]),
);

const side = list('SIDE_VIEW');
const sideWalk = list('SIDE_WALK');
const floaters = list('FLOATERS');
// A floater drawn from the side (the anglerfish) swims: it drifts, and also turns the way it goes
const kind = (name) =>
  floaters.includes(name)
    ? side.includes(name)
      ? 'swim'
      : 'float'
    : side.includes(name)
      ? 'side'
      : sideWalk.includes(name)
        ? 'sidewalk'
        : 'front';
// How far the middle of what's drawn in the resting picture is right of the middle of the picture
const off = (rows) => {
  const drawn = rows.slice(0, SIDE).flatMap((line) => [...line].flatMap((letter, x) => (letter === '.' ? [] : [x])));
  return (Math.min(...drawn) + Math.max(...drawn) + 1 - SIDE) / 2;
};
const sheet = order.map(({ name, rows }) => ({ name, kind: kind(name), off: off(rows) }));
writeFileSync(here('sheet.json'), `${JSON.stringify(sheet)}\n`);
console.log(`sheet.png ${width}x${height}, ${order.length} characters`);
