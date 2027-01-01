// The Buddy's behaviour, as src/buddy.rs does it: it rests, walks along its bar and back, blinks,
// smiles, naps and hops, and reacts to the pointer. Here twenty-seven live on a shelf, and the one
// picked also lives on the demo's Dock, which it leaves while the pointer is in it.

import { isPaused, onPause, still } from '../landing/pause';

const NEUTRAL = 0;
const BLINK = 1;
const SMILE = 2;
const HAPPY = 3;
const SLEEPY = 4;
/** The first of the four walking pictures. */
const WALK = 5;

const SIDE = 32;
const BLINK_FOR = 160;
const SMILE_FOR = 1000;
const HOP_FOR = 380;
const SLEEP_FOR = 3000;
const HOVER_AGAIN = 1500;
const COMES_BACK_AFTER = 1200;
/** How long one drift up and down of a floater takes. */
const DRIFT_EVERY = 2600;
const STEP_EVERY = 125;
/** Logical pixels a second. */
const SPEED = 90;
/** How high a hop goes, in the art's own pixels. */
const HOP_HIGH = 4;

type Kind = 'front' | 'side' | 'sidewalk' | 'float' | 'swim';
type Spot = 'left' | 'right' | 'home';
type Act =
  | { do: 'rest'; for: number }
  | { do: 'blink' | 'smile' | 'sleep' }
  | { do: 'hop'; times: number }
  | { do: 'walk'; to: Spot };

const rest = (s: number): Act => ({ do: 'rest', for: s * 1000 });
const walk = (to: Spot): Act => ({ do: 'walk', to });
const hop = (times: number): Act => ({ do: 'hop', times });

const round = (): Act[] => [
  rest(1.2),
  walk('left'),
  { do: 'smile' },
  rest(1),
  hop(1),
  rest(1),
  walk('right'),
  rest(1.2),
  { do: 'blink' },
  rest(1),
  walk('home'),
  rest(1.5),
  { do: 'sleep' },
  rest(1),
  hop(2),
  rest(1),
];

/** A screen position on a whole device pixel. */
const snap = (v: number) => Math.round(v * devicePixelRatio) / devicePixelRatio;
/** The CSS size of one art pixel, near `wanted`, that is a whole number of device pixels. */
const unit = (wanted: number) => Math.max(1, Math.round(wanted * devicePixelRatio)) / devicePixelRatio;

class Actor {
  private script: Act[] = [];
  private act: Act;
  /** Its own clock, which only runs while it is on screen. */
  private t = 0;
  private since = 0;
  private x = NaN;
  private from = 0;
  private to = 0;
  private left = false;
  private blinkAt = 1500 + Math.random() * 3000;
  private blinkUntil = 0;
  private hoverOkAt = 0;
  /** The width of the bar it walks along. */
  span = 0;
  /** The size of one art pixel. */
  k = 2;
  visible = false;
  private drawn = '';

  constructor(
    private readonly sprite: HTMLElement,
    private readonly kind: Kind,
    /** What slides along the bar: the button around the sprite, on the Dock. On the shelf nothing does,
     * and each stays over its name. */
    private readonly mover: HTMLElement | null,
    /** Where it rests, as a share of the walkway. */
    private readonly home: number,
    /** Stretches the rests, so that the ones on the shelf keep out of step. */
    private readonly idle: number,
    wait: number,
  ) {
    this.act = rest(wait);
  }

  private get floats() {
    return this.kind === 'float' || this.kind === 'swim';
  }

  private get walkway() {
    const room = Math.max(0, this.span - SIDE * this.k);
    return room < 8 ? 0 : room;
  }

  private spot(to: Spot) {
    return this.walkway * (to === 'left' ? 0 : to === 'right' ? 1 : this.home);
  }

  private begin(act: Act) {
    this.act = act;
    this.since = this.t;
    if (act.do === 'walk') {
      this.to = this.spot(act.to);
      this.from = Number.isNaN(this.x) ? this.to : this.x;
    }
  }

  private lasts() {
    switch (this.act.do) {
      case 'rest':
        return this.act.for;
      case 'blink':
        return BLINK_FOR;
      case 'smile':
        return SMILE_FOR;
      case 'sleep':
        return SLEEP_FOR;
      case 'hop':
        return HOP_FOR * this.act.times;
      case 'walk':
        return (Math.abs(this.to - this.from) / ((SPEED * this.k) / 2)) * 1000;
    }
  }

  private at() {
    if (this.act.do !== 'walk') return this.x;
    return this.from + (this.to - this.from) * Math.min(1, (this.t - this.since) / Math.max(1, this.lasts()));
  }

  hover() {
    if (this.t < this.hoverOkAt || this.act.do === 'walk') return;
    this.hoverOkAt = this.t + HOVER_AGAIN;
    this.script.unshift(hop(1));
    this.begin({ do: 'smile' });
  }

  click() {
    this.hoverOkAt = this.t + HOVER_AGAIN;
    this.x = this.at();
    this.begin(hop(2));
  }

  /** Back on its bar after being away: at its resting place, with a hop. */
  arrive() {
    this.x = this.spot('home');
    this.script = round();
    this.begin(hop(1));
  }

  get posed() {
    return this.drawn !== '';
  }

  /** Standing still, for reduced motion or a pause. */
  stand() {
    this.act = rest(1);
    this.script = [];
    this.x = NaN;
    this.since = this.t;
    this.draw(NEUTRAL, this.spot('home'), this.floats ? 2 : 0);
  }

  tick(elapsed: number) {
    this.t += elapsed;
    this.x = Number.isNaN(this.x) ? this.spot('home') : Math.min(this.x, this.walkway);
    for (let i = 0; i < 4 && this.t - this.since >= this.lasts(); i++) {
      if (this.act.do === 'walk') this.x = this.to;
      if (!this.script.length) this.script = round();
      const next = this.script.shift()!;
      this.begin(next.do === 'rest' ? { do: 'rest', for: next.for * this.idle } : next);
    }

    const since = this.t - this.since;
    const at = Math.min(this.at(), this.walkway);
    if (this.act.do === 'walk' && this.to !== this.from) this.left = this.to < this.from;
    if (this.act.do === 'rest' && this.t >= this.blinkAt) {
      this.blinkUntil = this.t + BLINK_FOR;
      this.blinkAt = this.t + 2000 + Math.random() * 3000;
    }

    let face = NEUTRAL;
    let lift = 0;
    switch (this.act.do) {
      case 'rest':
        if (this.t < this.blinkUntil) face = BLINK;
        break;
      case 'blink':
        face = BLINK;
        break;
      case 'smile':
        face = SMILE;
        break;
      case 'sleep':
        face = SLEEPY;
        break;
      case 'hop':
        face = HAPPY;
        lift = Math.sin(((since / HOP_FOR) % 1) * Math.PI) * HOP_HIGH;
        break;
      case 'walk':
        // A floater glides: it keeps its resting picture and just slides along
        if (!this.floats) face = WALK + (Math.floor(since / STEP_EVERY) % 4);
    }
    if (this.floats) {
      const high = 2 + Math.sin((this.t / DRIFT_EVERY) * Math.PI * 2);
      // While it glides it moves in whole art pixels, so it doesn't jitter against the slide
      lift += this.act.do === 'walk' ? Math.round(high) : high;
    }
    this.draw(face, at, lift);
  }

  private draw(face: number, at: number, lift: number) {
    // The side views look the way they walk; the others look straight out
    const flip =
      this.left && (this.kind === 'side' || this.kind === 'swim' || (face >= WALK && this.kind === 'sidewalk'));
    const x = snap(at);
    const y = -snap(lift * this.k);
    const key = `${face} ${x} ${y} ${flip}`;
    if (key === this.drawn) return;
    this.drawn = key;
    this.sprite.style.setProperty('--f', String(face));
    if (this.mover) this.mover.style.translate = `${x}px`;
    this.sprite.style.translate = `0 ${y}px`;
    this.sprite.style.scale = flip ? '-1 1' : '';
  }

  /** Draws again even if nothing changed, after a resize. */
  redraw() {
    this.drawn = '';
  }
}

export function start(section: HTMLElement) {
  const stopped = () => still.matches || isPaused();
  const actors = new Set<Actor>();
  let frame = 0;
  let last = 0;

  function step(now: number) {
    const elapsed = Math.min(100, Math.max(0, now - last));
    last = now;
    let any = false;
    for (const actor of actors)
      if (actor.visible) {
        any = true;
        actor.tick(elapsed);
      }
    frame = any && !stopped() ? requestAnimationFrame(step) : 0;
  }
  function wake() {
    if (stopped()) {
      cancelAnimationFrame(frame);
      frame = 0;
      // Paused, each holds the picture it has; reduced motion puts it at rest
      for (const actor of actors) if (still.matches || !actor.posed) actor.stand();
    } else if (!frame) {
      last = performance.now();
      frame = requestAnimationFrame(step);
    }
  }

  // --- The shelf ---
  const buttons = [...section.querySelectorAll<HTMLButtonElement>('[data-buddy]')];
  const shelf = buttons.map((button, i) => {
    const sprite = button.querySelector<HTMLElement>('.sprite')!;
    const actor = new Actor(sprite, button.dataset.kind as Kind, null, 0.5, 1 + Math.random(), 0.3 + Math.random() * 5);
    actors.add(actor);
    button.addEventListener('pointerenter', (e) => {
      if (e.pointerType === 'mouse' && !stopped()) actor.hover();
    });
    button.addEventListener('click', () => {
      if (!stopped()) actor.click();
      pick(i);
    });
    return actor;
  });

  const list = section.querySelector<HTMLElement>('[data-shelves]')!;
  function measure() {
    const k = unit(matchMedia('(min-width: 1024px)').matches ? 3 : 2);
    list.style.setProperty('--k', `${k}px`);
    shelf.forEach((actor, i) => {
      actor.k = k;
      actor.span = buttons[i].clientWidth;
      actor.redraw();
    });
    wake();
  }
  new ResizeObserver(measure).observe(list);
  new IntersectionObserver((entries) => {
    const entry = entries.at(-1)!;
    for (const actor of shelf) actor.visible = entry.isIntersecting;
    wake();
  }).observe(list);

  onPause(wake);

  // --- The one on the demo's Dock ---
  const status = section.querySelector<HTMLElement>('[data-status]')!;
  const said = status.querySelector<HTMLElement>('[data-said]')!;
  let onDock: { index: number; actor: Actor; remove: () => void } | null = null;

  function take() {
    onDock?.remove();
    onDock = null;
    for (const b of buttons) b.setAttribute('aria-pressed', 'false');
    status.hidden = true;
  }

  function pick(index: number) {
    if (onDock?.index === index) {
      if (!stopped()) onDock.actor.click();
      return;
    }
    const slot = document.querySelector<HTMLElement>('[data-buddy-slot]');
    if (!slot) return;
    take();
    onDock = { index, ...place(slot, buttons[index]) };
    buttons[index].setAttribute('aria-pressed', 'true');
    said.textContent = `${buttons[index].dataset.name} is on the Dock in the demo.`;
    status.hidden = false;
  }

  function place(slot: HTMLElement, from: HTMLButtonElement) {
    const dock = slot.closest<HTMLElement>('[data-dock]') ?? slot.parentElement!;
    const button = document.createElement('button');
    button.type = 'button';
    button.className = 'buddy-on-dock';
    button.setAttribute('aria-label', `${from.dataset.name} the Buddy: hop`);
    const sprite = from.querySelector<HTMLElement>('.sprite')!.cloneNode() as HTMLElement;
    sprite.removeAttribute('style');
    sprite.style.setProperty('--row', from.dataset.row!);
    sprite.style.setProperty('--sheet', getComputedStyle(section).getPropertyValue('--sheet'));
    button.append(sprite);
    slot.replaceChildren(button);

    const actor = new Actor(sprite, from.dataset.kind as Kind, button, 0.72, 1, 1);
    actors.add(actor);

    function size() {
      // The Dock's height is its icon and two gaps of 10/48 of one, whatever the magnification
      const icon = dock.offsetHeight / (1 + 20 / 48);
      actor.k = unit((2 * icon) / 40);
      actor.span = slot.clientWidth || dock.clientWidth;
      button.style.setProperty('--k', `${actor.k}px`);
      actor.redraw();
      wake();
    }
    const resized = new ResizeObserver(size);
    resized.observe(dock);
    resized.observe(slot);
    const seen = new IntersectionObserver((entries) => {
      const entry = entries.at(-1)!;
      actor.visible = entry.isIntersecting;
      wake();
    });
    seen.observe(dock);
    size();
    if (!stopped()) actor.arrive();

    // It steps aside while the pointer or the keyboard is in the Dock, and comes back with a hop
    let back = 0;
    let inside = false;
    const leave = () => {
      clearTimeout(back);
      button.toggleAttribute('data-away', true);
    };
    const comeBack = () => {
      clearTimeout(back);
      back = window.setTimeout(() => {
        const held = dock.querySelector(':focus-visible');
        if (inside || (held && held !== button) || !button.hasAttribute('data-away')) return;
        button.removeAttribute('data-away');
        if (stopped()) actor.stand();
        else actor.arrive();
      }, COMES_BACK_AFTER);
    };
    const events = new AbortController();
    const { signal } = events;
    const enter = () => {
      inside = true;
      leave();
    };
    dock.addEventListener('pointermove', enter, { signal });
    dock.addEventListener('pointerdown', enter, { signal });
    dock.addEventListener(
      'pointerleave',
      () => {
        inside = false;
        comeBack();
      },
      { signal },
    );
    dock.addEventListener(
      'focusin',
      (e) => {
        if (e.target !== button && (e.target as Element).matches(':focus-visible')) leave();
      },
      { signal },
    );
    dock.addEventListener(
      'focusout',
      (e) => {
        if (e.target !== button) comeBack();
      },
      { signal },
    );

    // What happens to the Buddy is not the Dock's business
    for (const type of ['pointermove', 'pointerdown', 'click', 'keydown'] as const)
      button.addEventListener(type, (e) => {
        if (e instanceof KeyboardEvent && !/^(Arrow|Home|End)/.test(e.key)) return;
        e.stopPropagation();
      });
    button.addEventListener('pointerenter', (e) => {
      if (e.pointerType === 'mouse' && !stopped()) actor.hover();
    });
    button.addEventListener('click', () => {
      if (!stopped()) actor.click();
    });

    return {
      actor,
      remove() {
        clearTimeout(back);
        events.abort();
        resized.disconnect();
        seen.disconnect();
        actors.delete(actor);
        button.remove();
      },
    };
  }

  status.querySelector('[data-see]')!.addEventListener('click', () => {
    document.querySelector('[data-buddy-slot]')?.closest('[data-demo]')?.scrollIntoView({
      behavior: still.matches ? 'auto' : 'smooth',
      block: 'center',
    });
  });
  status.querySelector('[data-off]')!.addEventListener('click', () => {
    const index = onDock?.index;
    take();
    if (index !== undefined) buttons[index].focus();
  });
}
