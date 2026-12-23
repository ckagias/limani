// One choice for everything on the landing page that moves by itself: paused or not. It is kept, so
// a visitor who stopped the harbour once doesn't have to stop it again.
const key = 'limani-motion';
export const still = matchMedia('(prefers-reduced-motion: reduce)');

let paused = false;
try {
  paused = localStorage.getItem(key) === 'paused';
} catch {} // storage is blocked: the choice lasts until the page closes

const heard = new Set<() => void>();
export const isPaused = () => paused;
export const onPause = (hear: () => void) => heard.add(hear);
export function setPaused(next: boolean) {
  paused = next;
  try {
    localStorage.setItem(key, next ? 'paused' : 'playing');
  } catch {}
  heard.forEach((hear) => hear());
}

// reduced motion switched, or the tab put away
still.addEventListener('change', () => heard.forEach((hear) => hear()));
document.addEventListener('visibilitychange', () => heard.forEach((hear) => hear()));
