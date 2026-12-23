// The hero's entrance, once on load: the headline rises line by line out of word masks, then the
// lead and each button fade up 60ms apart. motion.css keeps the words unseen until this takes over.
const html = document.documentElement;
const EASE = 'cubic-bezier(.22, 1, .36, 1)';

// Puts each word of the headline in its own mask and groups them into the lines the browser set.
// restore() gives the headline its own nodes back.
function maskWords(h1: HTMLElement) {
  const own = document.createDocumentFragment();
  own.append(...h1.childNodes);
  const copy = own.cloneNode(true) as DocumentFragment;
  const words: HTMLElement[] = [];

  const walk = (node: Node) =>
    [...node.childNodes].forEach((child) => {
      if (child.nodeType !== Node.TEXT_NODE) return walk(child);
      const parts = document.createDocumentFragment();
      // not \s: a no-break space has to keep its two words together
      for (const part of (child.textContent ?? '').split(/([ \t\r\n]+)/)) {
        if (!part) continue;
        if (!part.trim()) {
          parts.append(part);
          continue;
        }
        const mask = document.createElement('span');
        const word = document.createElement('span');
        mask.className = 'm-w';
        mask.setAttribute('aria-hidden', 'true');
        word.className = 'm-w__in';
        word.textContent = part;
        mask.append(word);
        parts.append(mask);
        words.push(word);
      }
      (child as ChildNode).replaceWith(parts);
    });
  walk(copy);

  const labelled = h1.hasAttribute('aria-label');
  if (!labelled) h1.setAttribute('aria-label', (own.textContent ?? '').replace(/\s+/g, ' ').trim());
  h1.append(copy);

  const lines: HTMLElement[][] = [];
  let top: number | null = null;
  for (const word of words) {
    const y = word.parentElement!.getBoundingClientRect().top;
    if (top === null || Math.abs(y - top) > 3) {
      lines.push([]);
      top = y;
    }
    lines[lines.length - 1].push(word);
  }

  return {
    lines,
    restore() {
      h1.replaceChildren(own);
      if (!labelled) h1.removeAttribute('aria-label');
    },
  };
}

function enter() {
  const hero = document.querySelector<HTMLElement>('.hero');
  const h1 = hero?.querySelector('h1');
  if (!hero || !h1) return;
  const done = () => hero.classList.add('is-entered');

  // no head script, reduced motion, or a visitor already below the hero (a reload half way down)
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (!html.classList.contains('m-enter') || still || hero.getBoundingClientRect().bottom < 0) return done();
  // too late: motion.css is already fading the words in
  const late = () => void setTimeout(done, 450);
  if (html.classList.contains('m-enter-done')) return late();

  const animations: Animation[] = [];
  let masks: ReturnType<typeof maskWords> | undefined;
  let over = false;
  const finish = () => {
    if (over) return;
    over = true;
    for (const animation of animations) animation.cancel();
    masks?.restore();
    hero.classList.remove('is-entering');
    done();
  };

  // the fonts first, or the lines break elsewhere; 250ms at most
  Promise.race([document.fonts.ready, new Promise((r) => setTimeout(r, 250))])
    .then(() => {
      if (html.classList.contains('m-enter-done')) {
        over = true;
        return late();
      }
      masks = maskWords(h1);
      hero.classList.add('is-entering');

      const lineStep = Math.min(80, 240 / Math.max(1, masks.lines.length - 1));
      masks.lines.forEach((words, line) => {
        for (const word of words)
          animations.push(
            word.animate([{ transform: 'translateY(calc(100% + .2em))' }, { transform: 'none' }], {
              duration: 700,
              delay: 80 + line * lineStep,
              easing: EASE,
              fill: 'both',
            }),
          );
      });

      // the rest starts as the last line is half way up
      const after = 80 + (masks.lines.length - 1) * lineStep + 220;
      const lead = hero.querySelector('.lead');
      const steps = [...(lead ? [lead] : []), ...(hero.querySelector('.btn-row')?.children ?? [])];
      steps.forEach((el, i) => {
        const timing: KeyframeAnimationOptions = { duration: 520, delay: after + i * 60, easing: EASE, fill: 'both' };
        animations.push(
          el.animate([{ opacity: 0 }, { opacity: 1 }], timing),
          // added to the element's own transform, so a button still lifts under the pointer
          el.animate([{ transform: 'translateY(12px)' }, { transform: 'none' }], { ...timing, composite: 'add' }),
        );
      });

      Promise.all(animations.map((a) => a.finished)).then(finish, finish);
      // a hidden tab never finishes an animation
      setTimeout(finish, 2400);
    })
    .catch(() => {
      finish();
    });
}

enter();
