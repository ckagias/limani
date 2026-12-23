// The app's bent glass (src/lens.rs): near the edge of a panel you see what lies a little
// further in, most right at the edge. Only Chromium bends what's behind an element; elsewhere
// the glass stays clear and flat.

/** How far inside the edge the bending reaches, and how far the edge itself looks, in pixels. */
const BENDS: Record<string, { reach: number; push: number }> = {
  dock: { reach: 20, push: 26 },
  tile: { reach: 18, push: 20 },
  panel: { reach: 20, push: 24 },
  menu: { reach: 14, push: 16 },
};

const SVG = 'http://www.w3.org/2000/svg';
let count = 0;

/** The displacement map of one rounded shape: red moves across, green down, grey stays. */
function map(width: number, height: number, radius: number, reach: number): string {
  const canvas = document.createElement('canvas');
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext('2d')!;
  const image = context.createImageData(width, height);
  const hw = width / 2;
  const hh = height / 2;
  const r = Math.min(radius, hw, hh);
  for (let y = 0, i = 0; y < height; y++) {
    for (let x = 0; x < width; x++, i += 4) {
      const fx = x + 0.5 - hw;
      const fy = y + 0.5 - hh;
      const dx = Math.abs(fx) - (hw - r);
      const dy = Math.abs(fy) - (hh - r);
      const distance = Math.hypot(Math.max(dx, 0), Math.max(dy, 0)) + Math.min(Math.max(dx, dy), 0) - r;
      let nx = dx > dy ? 1 : 0;
      let ny = 1 - nx;
      if (dx > 0 && dy > 0) {
        const length = Math.hypot(dx, dy);
        nx = dx / length;
        ny = dy / length;
      }
      const bend = Math.max(0, 1 - Math.max(0, -distance) / reach) ** 3;
      image.data[i] = 128 - Math.sign(fx) * nx * bend * 127;
      image.data[i + 1] = 128 - Math.sign(fy) * ny * bend * 127;
      image.data[i + 2] = 128;
      image.data[i + 3] = 255;
    }
  }
  context.putImageData(image, 0, 0);
  return canvas.toDataURL();
}

export function bendGlass(demo: HTMLElement) {
  // Safari and Firefox accept the syntax and then draw nothing, so go by the engine.
  if (!/Chrome\//.test(navigator.userAgent)) return;
  const defs = document.createElementNS(SVG, 'svg');
  defs.setAttribute('aria-hidden', 'true');
  defs.setAttribute('width', '0');
  defs.setAttribute('height', '0');
  defs.style.position = 'absolute';
  demo.append(defs);

  const bent = new Map<Element, () => void>();
  const sizes = new ResizeObserver((entries) => entries.forEach((entry) => bent.get(entry.target)?.()));

  demo.querySelectorAll<HTMLElement>('[data-glass]').forEach((element) => {
    const kind = BENDS[element.dataset.glass!];
    if (!kind) return;
    const id = `bent-${++count}`;
    const filter = document.createElementNS(SVG, 'filter');
    const picture = document.createElementNS(SVG, 'feImage');
    const move = document.createElementNS(SVG, 'feDisplacementMap');
    filter.id = id;
    filter.setAttribute('filterUnits', 'userSpaceOnUse');
    filter.setAttribute('color-interpolation-filters', 'sRGB');
    picture.setAttribute('preserveAspectRatio', 'none');
    picture.setAttribute('result', 'map');
    move.setAttribute('in', 'SourceGraphic');
    move.setAttribute('in2', 'map');
    move.setAttribute('xChannelSelector', 'R');
    move.setAttribute('yChannelSelector', 'G');
    filter.append(picture, move);
    defs.append(filter);

    let drawn = '';
    let wait = 0;
    const place = (width: number, height: number) => {
      for (const node of [filter, picture]) {
        node.setAttribute('width', String(width));
        node.setAttribute('height', String(height));
      }
    };
    const draw = async () => {
      const width = element.offsetWidth;
      const height = element.offsetHeight;
      const corner = getComputedStyle(element).borderTopLeftRadius;
      const radius = corner.endsWith('%') ? (parseFloat(corner) * width) / 100 : parseFloat(corner);
      const key = `${width} ${height} ${radius}`;
      if (!width || !height || key === drawn) return;
      drawn = key;
      const url = map(width, height, radius, kind.reach);
      // An unloaded map would shift the whole panel, so the filter goes on once it's there.
      const loaded = new Image();
      loaded.src = url;
      await loaded.decode();
      picture.setAttribute('href', url);
      move.setAttribute('scale', String(2 * Math.min(kind.push, height * 0.45)));
      place(width, height);
      element.style.backdropFilter = `url(#${id}) blur(var(--blur)) saturate(1.4)`;
    };
    bent.set(element, () => {
      // The Dock changes width on every frame of its magnification: stretch the map while it
      // moves, and draw it again once it holds still.
      if (!drawn) return void draw();
      if (element.offsetWidth) place(element.offsetWidth, element.offsetHeight);
      clearTimeout(wait);
      wait = window.setTimeout(draw, 120);
    });
    sizes.observe(element, { box: 'border-box' });
  });
}
