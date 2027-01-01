/** The times and the curves of `style.css`, for what a script moves. Nothing when the owner asked for stillness. */
export function moving() {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const style = getComputedStyle(document.documentElement);
  const read = (name: string) => style.getPropertyValue(`--${name}`).trim();
  return (time: 'leave' | 'settle' | 'pass', curve: 'in' | 'out') => {
    const length = read(time);
    return { duration: parseFloat(length) * (length.endsWith('ms') ? 1 : 1000), easing: read(curve) };
  };
}

/** A page comes from its side: the right one for a page further along the bar, else the left one. */
export function arrive(page: Element | null | undefined, further: boolean) {
  const timed = moving();
  if (timed) page?.animate([{ opacity: 0.3, translate: further ? '16px' : '-16px' }, {}], timed('pass', 'out'));
}

/** The page of what has just started comes from under the one that asked for it. */
export function rise(page: Element | null | undefined) {
  const timed = moving();
  if (timed) page?.animate([{ opacity: 0.3, translate: '0 1.5rem' }, {}], timed('pass', 'out'));
}

/** What stands after something, up to the end of its page. */
export function after(thing: Element, page: Element) {
  const all: HTMLElement[] = [];
  for (let one: Element | null = thing; one && one !== page; one = one.parentElement)
    for (let next = one.nextElementSibling; next; next = next.nextElementSibling) if (next instanceof HTMLElement) all.push(next);
  return all;
}

const closes = 'closes';
/**
 * Takes something away by this act. The page is at once as it stays: a picture of what leaves fades where it stood, in
 * `over`, then the `others` come from where they were to close the space. What scrolls around them, `cuts`, would cut the
 * ones that start under its edge: it holds the room for them meanwhile.
 */
export function takeAway(thing: HTMLElement, over: HTMLElement, others: readonly HTMLElement[], act: () => void, cuts?: HTMLElement) {
  const timed = moving();
  if (!timed) return act();
  for (const move of document.getAnimations()) if (move.id === closes) move.finish();
  const place = thing.getBoundingClientRect();
  const was = others.map((one) => one.getBoundingClientRect());
  const picture = thing.cloneNode(true) as HTMLElement;
  act();
  picture.inert = true;
  for (const name of ['data-target', 'data-level', 'data-remark', 'id'])
    for (const part of [picture, ...picture.querySelectorAll(`[${name}]`)]) part.removeAttribute(name);
  picture.style.position = 'absolute';
  over.append(picture);
  const base = picture.offsetParent!;
  const { left, top } = base.getBoundingClientRect();
  Object.assign(picture.style, {
    ...{ inset: 'auto', margin: 0, maxWidth: 'none', width: `${place.width}px`, height: `${place.height}px` },
    ...{ left: `${place.left - left - base.clientLeft + base.scrollLeft}px`, top: `${place.top - top - base.clientTop + base.scrollTop}px` },
  });
  const leave = timed('leave', 'in');
  picture.animate([{}, { opacity: 0 }], { ...leave, fill: 'forwards' }).onfinish = () => picture.remove();
  const shows = ({ top, bottom }: DOMRect) => bottom > 0 && top < innerHeight;
  const moved = others.flatMap((one, i) => {
    const now = one.getBoundingClientRect();
    const by = was[i].top - now.top;
    return Math.abs(by) >= 1 && (shows(was[i]) || shows(now)) ? [{ one, by }] : [];
  });
  const room = Math.max(0, ...moved.filter(({ one }) => cuts?.contains(one)).map(({ by }) => by));
  if (cuts && room) Object.assign(cuts.style, { paddingBottom: `${room}px`, marginBottom: `${-room}px` });
  const [first] = moved.map(({ one, by }) =>
    one.animate([{ translate: `0 ${by}px` }, {}], { ...timed('settle', 'out'), id: closes, delay: leave.duration, fill: 'backwards' }),
  );
  if (first && cuts) first.onfinish = () => Object.assign(cuts.style, { paddingBottom: '', marginBottom: '' });
}

/**
 * What a finger let go of, at each frame of 16 ms: it leaves at the speed of the finger, in pixels for a millisecond,
 * and slows down to its place. The spring never bounces: thrown against its way, it only goes there faster.
 */
export function spring(from: number, to: number, speed: number, pull: number) {
  const way = from - to;
  const push = speed + pull * way;
  const held = way > 0 ? Math.max(0, push) : Math.min(0, push);
  const left = (ms: number) => (way + held * ms) * Math.exp(-pull * ms);
  const places = [from];
  for (let ms = 16; ms < 480 && (ms < 96 || Math.abs(left(ms)) > 0.5); ms += 16) places.push(to + left(ms));
  return [...places, to];
}

/**
 * What waited lower on the page comes up to where it is read: the eye follows it, over 24 to 140 px. It comes from under
 * what is below it, so its own place cuts it as long as it moves.
 */
export function riseFrom(page: HTMLElement, from: number) {
  const timed = moving();
  const place = page.parentElement;
  if (!timed || !place) return;
  place.style.overflowY = 'clip';
  const move = page.animate([{ opacity: 0.6, translate: `0 ${Math.min(140, Math.max(24, from))}px` }, {}], timed('pass', 'out'));
  move.onfinish = move.oncancel = () => void place.style.removeProperty('overflow-y');
}

/** Until then a finger can still press, in pixels. */
export const slop = 7;
/** Only the end of its way says how fast a finger went: one that has stopped throws nothing. In milliseconds. */
export const recent = 90;
/** Where it resists, a sheet or a bar swipe goes this many times the root of the way of the finger. */
export const stiff = 1.6;

/** Damped resistance past a boundary (`sign(way) * sqrt(|way|) * 1.6`). */
export const resists = (way: number) => {
  const n = typeof way === 'number' && Number.isFinite(way) ? way : 0;
  if (!n) return 0;
  const out = Number((Math.sign(n) * Math.sqrt(Math.abs(n)) * stiff).toFixed(4));
  return Object.is(out, -0) ? 0 : out;
};

/** A page that is late hears of few places: with a single one of late, it counts from the one before. */
export function speedOf(points: { v: number; at: number }[], now: number) {
  const last = points.at(-1);
  if (!last || now - last.at >= recent) return 0;
  const from = points.find(({ at }) => now - at < recent && at < last.at) ?? points.at(-2);
  return from && from.at < last.at ? (last.v - from.v) / (last.at - from.at) : 0;
}

/**
 * Follows a finger until it lifts, on what it touches: a list that is drawn again can take that away, and the page would
 * hear of the finger no more.
 */
export function heed(
  { target, identifier }: { target: EventTarget; identifier: number },
  ends: (e: TouchEvent) => void,
  moves?: (at: Touch, e: TouchEvent) => void,
  passive = true,
) {
  const finger = new AbortController();
  const { signal } = finger;
  const on = target as HTMLElement;
  const find = ({ touches }: TouchEvent) => Array.from(touches).find((one) => one.identifier === identifier);
  const lifts = (e: TouchEvent) => {
    if (find(e)) return;
    finger.abort();
    ends(e);
  };
  on.addEventListener('touchend', lifts, { signal });
  on.addEventListener('touchcancel', lifts, { signal });
  if (moves)
    on.addEventListener(
      'touchmove',
      (e) => {
        const at = find(e);
        if (at) moves(at, e);
      },
      { signal, passive },
    );
  return finger;
}
