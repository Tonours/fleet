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
