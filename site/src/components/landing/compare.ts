// The before and after: two still copies of the hero's desktop, one with Windows' own taskbar,
// window buttons and wallpaper, and a line to drag between them.
const start =
  '<svg viewBox="0 0 16 16" aria-hidden="true" fill="currentColor"><path d="M1 1h6.5v6.5H1zM8.5 1H15v6.5H8.5zM1 8.5h6.5V15H1zM8.5 8.5H15V15H8.5z"/></svg>';

export function compare(section: HTMLElement) {
  const demo = document.querySelector<HTMLElement>('#demo [data-demo]');
  const slider = section.querySelector<HTMLElement>('.slider');
  if (!demo || !slider) return;

  slider.querySelector(':scope > input')!.addEventListener('input', (event) => {
    slider.style.setProperty('--at', `${(event.target as HTMLInputElement).value}%`);
  });

  // a copy nothing else on the page can take for the real one
  function copyOfDemo() {
    const copy = demo!.cloneNode(true) as HTMLElement;
    copy.removeAttribute('data-demo');
    copy.querySelectorAll('.weather, .thumb, .genie, [data-buddy-slot]').forEach((el) => el.remove());
    copy.querySelectorAll('[id]').forEach((el) => el.removeAttribute('id'));
    copy.querySelectorAll('[name]').forEach((el) => el.removeAttribute('name'));
    return copy;
  }

  function windowsTaskbar() {
    // Limani's own tiles would not be on a taskbar without it
    const pinned = '[data-app]:not([data-app="settings"], [data-app="downloads"], [data-app="bin"])';
    const icons = [...demo!.querySelectorAll(`[data-dock] ${pinned} .icon`)].map((art) => {
      const icon = art.cloneNode(true) as Element;
      icon.removeAttribute('style');
      return `<span>${icon.outerHTML}</span>`;
    });
    const clock = new Date();
    const taskbar = document.createElement('div');
    taskbar.className = 'taskbar';
    taskbar.innerHTML = `<div class="mid"><span class="start">${start}</span>${icons.join('')}</div><div class="end">${clock.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' })}<br>${clock.toLocaleDateString('en-GB')}</div>`;
    return taskbar;
  }

  function draw() {
    const after = copyOfDemo();
    const before = copyOfDemo();
    before.querySelectorAll('.bar, .dock').forEach((el) => el.remove());
    const wall = before.querySelector<HTMLImageElement>('img.wall');
    if (wall) {
      wall.removeAttribute('srcset');
      wall.loading = 'lazy';
      wall.src = slider!.dataset.wall!;
    }
    before.querySelectorAll('[data-window]').forEach((el) => el.classList.add('winframe'));
    before.append(windowsTaskbar());
    for (const [side, copy] of [['after', after], ['before', before]] as const) {
      const box = slider!.querySelector<HTMLElement>(`.side.${side}`)!;
      box.inert = true;
      box.replaceChildren(copy);
    }
  }

  // the two copies stay as wide as the desktop they were made from
  new ResizeObserver(() => {
    if (demo.offsetWidth) slider.style.width = `${demo.offsetWidth}px`;
  }).observe(demo);
  // once the hero's own scripts have set it out, and before a visitor has changed it
  const later = () => setTimeout(draw, 400);
  if (document.readyState === 'complete') later();
  else addEventListener('DOMContentLoaded', later);
}
