// The genie effect, with the shape and timing of src/genie.rs: the window bends into a funnel and
// pours down it into its Dock icon, and flows back out the same way. As in the app, a picture of
// the window is cut into thin strips; here each strip is a copy of the window showing a few rows.

/** How long a pour takes, the app's default (settings.genie_seconds). */
const SECONDS = 0.5;
/** Roughly how tall a strip is, and how many there may be at most. */
const STRIP = 4;
const MOST_STRIPS = 90;
/** Rows of the next strip that each one draws too, so no gap shows between them. */
const OVERLAP = 1;

const clamp = (v: number) => Math.min(1, Math.max(0, v));
/** How far the sides have bent into a funnel at time `t`, 0 to 1. */
const bendAt = (t: number) => {
  const u = clamp(t / 0.5);
  return u * u * (3 - 2 * u);
};
/** How far the window has slid down the funnel: faster and faster. */
const slideAt = (t: number) => clamp((t - 0.15) / 0.85) ** 2;

/** A copy that only looks like `el`: nothing in it answers to the names the scripts look for. */
export function stillCopy(el: HTMLElement) {
  const copy = el.cloneNode(true) as HTMLElement;
  for (const part of [copy, ...copy.querySelectorAll('*')])
    for (const name of part.getAttributeNames())
      // A radio copied with its name would take the check away from the real one
      if (name === 'id' || name === 'name' || (name.startsWith('data-') && name !== 'data-glass' && !name.startsWith('data-astro')))
        part.removeAttribute(name);
  const typed = el.querySelectorAll('textarea');
  copy.querySelectorAll('textarea').forEach((area, i) => (area.value = typed[i].value));
  return copy;
}

interface Flight {
  layer: HTMLElement;
  /** 0 is the window in its place, 1 is all of it gone into the icon. */
  at: number;
  /** 1 pours in, -1 flows out. */
  way: number;
  frame: number;
  draw: () => void;
}

export function createGenie(demo: HTMLElement) {
  const flights = new Map<HTMLElement, Flight>();

  function stop(win: HTMLElement) {
    const flight = flights.get(win);
    if (!flight) return;
    cancelAnimationFrame(flight.frame);
    flight.layer.remove();
    flights.delete(win);
    win.style.opacity = win.style.pointerEvents = '';
  }

  /** Cuts `win`, which must be showing, into strips and returns what places them. */
  function build(win: HTMLElement, icon: HTMLElement) {
    const left = win.offsetLeft;
    const top = win.offsetTop;
    const wide = win.offsetWidth;
    const tall = win.offsetHeight;
    const outer = demo.getBoundingClientRect();
    const to = icon.getBoundingClientRect();
    const iconLeft = to.left - outer.left - demo.clientLeft;
    const iconTop = to.top - outer.top - demo.clientTop;
    const iconBottom = iconTop + to.height;
    const travel = Math.max(0, iconBottom - top);
    const span = Math.max(1, iconTop - top);

    const layer = document.createElement('div');
    layer.className = 'genie';
    layer.inert = true;
    layer.setAttribute('aria-hidden', 'true');

    const picture = stillCopy(win);
    Object.assign(picture.style, { left: '0', width: `${wide}px`, height: `${tall}px`, opacity: '', pointerEvents: '' });
    picture.removeAttribute('role');

    const row = Math.max(STRIP, Math.ceil(tall / MOST_STRIPS));
    const strips: { el: HTMLElement; from: number; rows: number }[] = [];
    for (let from = 0; from < tall; from += row) {
      const rows = Math.min(row + OVERLAP, tall - from);
      const el = document.createElement('div');
      el.style.width = `${wide}px`;
      el.style.height = `${rows}px`;
      const part = picture.cloneNode(true) as HTMLElement;
      part.style.top = `${-from}px`;
      // cloneNode may leave behind what was typed
      const typed = picture.querySelectorAll('textarea');
      part.querySelectorAll('textarea').forEach((area, i) => (area.value = typed[i].value));
      el.append(part);
      layer.append(el);
      strips.push({ el, from, rows });
    }
    demo.append(layer);
    // Where a box was scrolled to only holds once it's on the page
    const scrolled = [...win.querySelectorAll('textarea, pre')];
    for (const { el } of strips)
      el.querySelectorAll('textarea, pre').forEach((box, i) => (box.scrollTop = scrolled[i].scrollTop));

    return {
      layer,
      draw(at: number) {
        const bend = bendAt(at);
        const shift = slideAt(at) * travel;
        // How far a height on screen is along the funnel: 0 at the window's width, 1 at the icon's
        const along = (y: number) => ((1 - Math.cos(Math.PI * clamp((y - top) / span))) / 2) * bend;
        for (const { el, from, rows } of strips) {
          const y0 = top + from + shift;
          // Nothing shows past the icon
          const y1 = Math.min(y0 + rows, iconBottom);
          if (y1 - y0 < 0.01) {
            el.style.visibility = 'hidden';
            continue;
          }
          const a0 = along(y0);
          const a1 = along(y1);
          const x0 = left + (iconLeft - left) * a0;
          const x1 = left + (iconLeft - left) * a1;
          const w0 = wide + (to.width - wide) * a0;
          const w1 = wide + (to.width - wide) * a1;
          // The strip's rectangle mapped onto a trapezoid, so the funnel's sides are smooth
          const k = w0 / w1 - 1;
          const b = x1 * (1 + k) - x0;
          const e = y1 * (1 + k) - y0;
          el.style.visibility = '';
          el.style.transform = `matrix3d(${w0 / wide},0,0,0,${b / rows},${e / rows},0,${k / rows},0,0,1,0,${x0},${y0},0,1)`;
        }
      },
    };
  }

  /**
   * Pours `win` into `icon`, or with `out` back out of it. The window must be showing when this
   * is called; after pouring in, the caller hides it. Turning round halfway carries on from there.
   */
  function pour(win: HTMLElement, icon: HTMLElement, out: boolean) {
    let flight = flights.get(win);
    if (!flight) {
      const { layer, draw } = build(win, icon);
      const made: Flight = { layer, at: out ? 1 : 0, way: 0, frame: 0, draw: () => draw(made.at) };
      flights.set(win, made);
      flight = made;
    }
    const f = flight;
    f.way = out ? -1 : 1;
    // Coming out, the real window waits unseen where it will be, so it can hold the focus
    win.style.opacity = out ? '0' : '';
    win.style.pointerEvents = out ? 'none' : '';
    f.draw();
    cancelAnimationFrame(f.frame);
    let last: number | undefined;
    const step = (now: number) => {
      // The first frame only starts the clock, so the time spent cutting the strips isn't lost
      if (last !== undefined) f.at = clamp(f.at + (f.way * Math.min(100, now - last)) / 1000 / SECONDS);
      last = now;
      if (f.at === (f.way > 0 ? 1 : 0)) return stop(win);
      f.draw();
      f.frame = requestAnimationFrame(step);
    };
    f.frame = requestAnimationFrame(step);
  }

  return {
    pour,
    stop,
    stopAll: () => [...flights.keys()].forEach(stop),
  };
}
