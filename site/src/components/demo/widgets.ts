// Notification Center's calendar and clock, as src/widgets.rs and src/figures.rs draw them.

const MONTHS = ['JANUARY', 'FEBRUARY', 'MARCH', 'APRIL', 'MAY', 'JUNE', 'JULY', 'AUGUST', 'SEPTEMBER', 'OCTOBER', 'NOVEMBER', 'DECEMBER'];

function calendar(svg: Element, now: Date) {
  const year = now.getFullYear();
  const month = now.getMonth();
  const today = now.getDate();
  const first = new Date(year, month, 1).getDay();
  const cell = (173 - 22) / 7;
  const x = (column: number) => 11 + cell * (column + 0.5);
  const weekend = (column: number) => column === 0 || column === 6;
  let drawn = `<text class="month bold" x="14" y="22" font-size="11">${MONTHS[month]}</text><g class="bold" text-anchor="middle">`;
  [...'SMTWTFS'].forEach((letter, column) => {
    drawn += `<text class="${weekend(column) ? 'weekend' : 'faint'}" x="${x(column)}" y="39" font-size="10">${letter}</text>`;
  });
  const days = new Date(year, month + 1, 0).getDate();
  for (let day = 1; day <= days; day++) {
    const at = first + day - 1;
    const column = at % 7;
    const y = 45 + 20 * (Math.floor(at / 7) + 0.5);
    if (day === today) drawn += `<circle class="today" cx="${x(column)}" cy="${y}" r="10"/>`;
    const kind = day === today ? 'on-today' : weekend(column) ? 'weekend' : '';
    drawn += `<text class="${kind}" x="${x(column)}" y="${y + 4}" font-size="11">${day}</text>`;
  }
  svg.innerHTML = `${drawn}</g>`;
  svg.setAttribute('aria-label', `Calendar, ${now.toLocaleDateString('en-GB', { day: 'numeric', month: 'long', year: 'numeric' })}`);
}

// The tall figures: filled shapes, and lines 10 wide
const K = 9.5 * 0.5523;
/** The round top of a figure, from (5, 14.5) over to (24, 14.5). */
const ARCH = `C5 ${14.5 - K} ${14.5 - K} 5 14.5 5C${14.5 + K} 5 24 ${14.5 - K} 24 14.5`;
/** The round bottom, from (24, 51.5) under to (5, 51.5). */
const CUP = `C24 ${51.5 + K} ${14.5 + K} 61 14.5 61C${14.5 - K} 61 5 ${51.5 + K} 5 51.5`;
const stadium = (l: number, t: number, r: number, b: number) => {
  const w = (r - l) / 2;
  const k = w * 0.5523;
  const x = l + w;
  return `M${l} ${t + w}C${l} ${t + w - k} ${x - k} ${t} ${x} ${t}C${x + k} ${t} ${r} ${t + w - k} ${r} ${t + w}V${b - w}C${r} ${b - w + k} ${x + k} ${b} ${x} ${b}C${x - k} ${b} ${l} ${b - w + k} ${l} ${b - w}Z`;
};
const SIX = `M24 21V14.5C24 ${14.5 - K} ${14.5 + K} 5 14.5 5C${14.5 - K} 5 5 ${14.5 - K} 5 14.5V51.5C5 ${51.5 + K} ${14.5 - K} 61 14.5 61C${14.5 + K} 61 24 ${51.5 + K} 24 51.5V41C24 35 20 31 14.5 31C9.5 31 5 35 5 41`;
const FIGURES: Record<string, { line?: string; fill?: string; turned?: boolean }> = {
  0: { line: stadium(5, 5, 24, 61) },
  1: { fill: 'M0 8.5L10.5 0H20V66H10V12L0 18.5Z' },
  2: { line: `M5 22V14.5${ARCH}V19C24 33 5 45 5 57`, fill: 'M0 56.5H29V66H0Z' },
  3: { line: `M5 21V14.5${ARCH}V22.5C24 29 20 32.5 13 32.5H10M13 32.5C20 32.5 24 36.5 24 43V51.5${CUP}V45` },
  4: { fill: 'M14 0H25V44H29V53.5H25V66H15V53.5H0V44ZM15 18V44H8.5Z' },
  5: { line: `M5.5 36C5.5 31 10 27 15.5 27C21 27 24 31 24 37V51.5${CUP}V45`, fill: 'M2 0H27V9.5H11.3L10.5 36V39H.5V36Z' },
  6: { line: SIX },
  7: { fill: 'M0 0H29V9.5L16 66H5.5L18 9.5H0Z' },
  8: { line: stadium(5.5, 5, 23.5, 32.5) + stadium(5, 32.5, 24, 61) },
  9: { line: SIX, turned: true },
  ':': { fill: 'M0 17a6 6 0 1 0 12 0a6 6 0 1 0-12 0M0 50a6 6 0 1 0 12 0a6 6 0 1 0-12 0' },
};
const wide = (f: string) => (f === ':' ? 12 : f === '1' ? 20 : 29);

/** How far from the centre the way (dx, dy) meets a square of half side `half` with rounded corners. */
function rim(dx: number, dy: number, half: number, radius: number) {
  const ax = Math.abs(dx);
  const ay = Math.abs(dy);
  const straight = half / Math.max(ax, ay);
  const centre = half - radius;
  if (straight * Math.min(ax, ay) <= centre) return straight;
  const along = centre * (ax + ay);
  return along + Math.sqrt(along * along - 2 * centre * centre + radius * radius);
}

function clock(svg: Element, now: Date) {
  const second = now.getSeconds();
  const mid = 86.5;
  let drawn = '<g stroke="#1c1c1e" stroke-width="1.8" stroke-linecap="round">';
  for (let tick = 0; tick < 60; tick++) {
    const a = (tick * 6 * Math.PI) / 180;
    const dx = Math.sin(a);
    const dy = -Math.cos(a);
    const outer = rim(dx, dy, mid - 8, 17);
    const inner = outer - 5;
    const age = (second + 60 - tick) % 60;
    drawn += `<path opacity="${(255 - (age * 217) / 59) / 255}" d="M${mid + dx * inner} ${mid + dy * inner}L${mid + dx * outer} ${mid + dy * outer}"/>`;
  }
  drawn += '</g>';
  const time = now.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
  const figures = [...time];
  const length = figures.reduce((sum, f) => sum + wide(f), 4.5 * (figures.length - 1));
  const narrow = Math.min(1, 138 / length);
  let left = mid - (length * narrow) / 2;
  for (const f of figures) {
    const { line, fill, turned } = FIGURES[f];
    drawn += `<g transform="matrix(${narrow} 0 0 1 ${left} ${mid - 33})" fill="#1c1c1e">`;
    if (fill) drawn += `<path fill-rule="evenodd" d="${fill}"/>`;
    if (line) drawn += `<path fill="none" stroke="#1c1c1e" stroke-width="10" d="${line}"${turned ? ' transform="rotate(180 14.5 33)"' : ''}/>`;
    drawn += '</g>';
    left += (wide(f) + 4.5) * narrow;
  }
  svg.innerHTML = drawn;
  svg.setAttribute('aria-label', `Clock, ${time}`);
}

export function createNotificationCenter(demo: HTMLElement) {
  const box = demo.querySelector<HTMLElement>('[data-nc]')!;
  const opener = demo.querySelector<HTMLElement>('[data-open-nc]')!;
  const month = box.querySelector('[data-calendar]')!;
  const face = box.querySelector('[data-face]')!;
  let timer = 0;

  function tick() {
    const now = new Date();
    calendar(month, now);
    clock(face, now);
    timer = window.setTimeout(tick, 1020 - now.getMilliseconds());
  }
  function hide(giveFocusBack: boolean) {
    if (box.hidden) return;
    clearTimeout(timer);
    box.hidden = true;
    opener.setAttribute('aria-expanded', 'false');
    if (giveFocusBack) opener.focus({ preventScroll: true });
  }
  opener.addEventListener('click', () => {
    if (!box.hidden) return hide(true);
    tick();
    box.hidden = false;
    opener.setAttribute('aria-expanded', 'true');
    box.focus({ preventScroll: true });
  });
  // Editing the widgets is for the real one
  box.querySelector('[data-nc-done]')!.addEventListener('click', () => hide(true));

  return { box, opener, hide };
}
