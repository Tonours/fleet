import { useCallback, useEffect, useEffectEvent, useRef, type MouseEvent, type TouchEvent as Touched } from 'react';
import { upright } from './media';
import { moving, spring } from './motion';

/** Until then a finger can still press, in pixels. */
const slop = 7;
/** Let go at this speed a sheet leaves from anywhere, in pixels for a millisecond. */
const throws = 0.45;
/** Past a third of its height it leaves too, unless the finger was bringing it back at this speed. */
const returns = -0.15;
/** Only the end of its way says how fast a finger went: one that has stopped throws nothing. In milliseconds. */
const recent = 90;
/** How hard the spring pulls a sheet: to its place, and out of the window. */
const [home, away] = [0.024, 0.03];

/** The sheets that a finger has thrown out: how fast it went, and when it let go. */
const thrown = new WeakMap<Element, { speed: number; since: number }>();

const veilOf = (box: Element) =>
  box.closest('[data-base-ui-portal], [data-part=left]')?.querySelector<HTMLElement>(':scope > .veil');

/** How far under its place it is drawn. Its place is on the bottom edge of the window. */
function lowOf(box: Element) {
  const low = box.getBoundingClientRect().bottom - document.documentElement.clientHeight;
  return Math.abs(low) < 0.5 ? 0 : low;
}

/** What is left of the veil. */
const veiled = (low: number, high: number) => Math.min(1, Math.max(0, 1 - low / high));

/** Written on the box and on its veil: on anything above, each move would work out the styles of all their lines again. */
function put(box: HTMLElement, low: number, high: number) {
  const veil = veilOf(box);
  box.style.translate = low ? `0 ${low}px` : '';
  if (veil) veil.style.opacity = low > 0 ? `${veiled(low, high)}` : '';
}

/** Stops it where it is, and says where. */
function hold(box: HTMLElement, high: number) {
  const low = lowOf(box);
  for (const part of [box, veilOf(box)]) {
    if (!part) continue;
    part.style.animation = 'none';
    for (const move of part.getAnimations()) move.cancel();
  }
  put(box, low, high);
  return low;
}

/** Lays a way over the place that it has already. */
function glide(box: HTMLElement, places: number[], high: number, how: KeyframeAnimationOptions = {}) {
  const timing = { duration: (places.length - 1) * 16, ...how };
  veilOf(box)?.animate({ opacity: places.map((low) => veiled(low, high)) }, timing);
  return box.animate({ translate: places.map((low) => `0 ${low}px`) }, timing);
}

function comesBack(box: HTMLElement, high: number, speed = 0) {
  const low = lowOf(box);
  if (!low) return;
  put(box, 0, high);
  if (moving()) glide(box, spring(low, 0, speed, home), high);
}

/** What has closed goes on out of the window: at the speed of the finger that threw it, else in the time of what leaves. */
export function sink(box: HTMLElement, timed: NonNullable<ReturnType<typeof moving>>) {
  const high = box.offsetHeight;
  const low = hold(box, high);
  const by = thrown.get(box);
  if (!by) return glide(box, [low, high], high, { ...timed('leave', 'in'), fill: 'forwards' });
  // A frame can have gone by before it closed: it is where it would have been.
  return glide(box, spring(low, high + 24, by.speed, away), high, { delay: by.since - performance.now(), fill: 'forwards' });
}

/** Where it resists, a sheet goes this many times the root of the way of the finger. */
const stiff = 1.6;
const resists = (way: number) => Math.sign(way) * Math.sqrt(Math.abs(way)) * stiff;
/** How far the finger went for a sheet to be there: over its place, further than it did. */
const wayTo = (low: number) => (low < 0 ? -((low / stiff) ** 2) : low);

/** Words in a box are the draft. */
const written = (box: HTMLElement) =>
  [...box.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('textarea, input:not([type=checkbox], [type=radio], [type=file])')].some(
    ({ value }) => value.trim(),
  );

/** Whether what is under the finger has the move for itself: a field, or what can still scroll that way. */
function scrolls(from: Element, box: HTMLElement, down: boolean) {
  for (let el: Element | null = from; el; el = el === box ? null : el.parentElement)
    if (
      el.matches('textarea, input, select') ||
      (down ? el.scrollTop > 0 : el.scrollHeight > el.clientHeight && /auto|scroll/.test(getComputedStyle(el).overflowY))
    )
      return true;
  return false;
}

/** A page that is late hears of few places: with a single one of late, it counts from the one before. */
function speedOf(points: { y: number; at: number }[], now: number) {
  const last = points.at(-1);
  if (!last || now - last.at >= recent) return 0;
  const from = points.find(({ at }) => now - at < recent && at < last.at) ?? points.at(-2);
  return from && from.at < last.at ? (last.y - from.y) / (last.at - from.at) : 0;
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
    on.addEventListener('touchmove', (e) => {
      const at = find(e);
      if (at) moves(at, e);
    }, { signal, passive });
  return finger;
}

/**
 * A sheet under the finger: down it follows, upwards it resists, and what scrolls in it keeps its scroll. With words in
 * a box it resists both ways, and only a button puts it away.
 */
function follow(box: HTMLElement, close: () => void) {
  let finger = new AbortController();
  const comes = ({ touches, target, timeStamp }: TouchEvent) => {
    if (touches.length > 1 || !(target instanceof HTMLElement || target instanceof SVGElement) || !matchMedia(upright).matches) return;
    finger.abort();
    const high = box.offsetHeight;
    // One that was on its way stops under the finger.
    const from = lowOf(box) && hold(box, high);
    const { clientX, clientY } = touches[0];
    /** Where the finger was when it began to drag. */
    let start: number | undefined;
    let draft = false;
    const points = [{ y: clientY, at: timeStamp }];
    const moves = (point: Touch, e: TouchEvent) => {
      if (start === undefined) {
        const [x, y] = [point.clientX - clientX, point.clientY - clientY];
        if (Math.hypot(x, y) < slop) return;
        if (!e.cancelable || e.touches.length > 1 || Math.abs(x) > Math.abs(y) || scrolls(target, box, y > 0)) {
          finger.abort();
          return comesBack(box, high);
        }
        // The browser tells of a finger once it is some way from where it came down: the sheet does not jump there.
        start = point.clientY;
        draft = written(box);
        // What it had pressed lets go, as under a mouse that drags.
        box.dispatchEvent(new Event('dragstart'));
      }
      e.preventDefault();
      points.push({ y: point.clientY, at: e.timeStamp });
      const way = point.clientY - start;
      const to = wayTo(from) + way;
      put(box, draft ? from + resists(way) : to < 0 ? resists(to) : to, high);
    };
    const lifts = (e: TouchEvent) => {
      const low = lowOf(box);
      const kept = e.type === 'touchcancel' || start === undefined || draft || written(box);
      // Where it resists it hardly moves, however fast the finger goes.
      const speed = kept || low < 0 ? 0 : speedOf(points, e.timeStamp);
      if (kept || (speed <= throws && (low <= high / 3 || speed <= returns))) return comesBack(box, high, speed);
      thrown.set(box, { speed, since: performance.now() });
      close();
    };
    finger = heed(touches[0], lifts, moves, false);
  };
  /** The library waits for what moves in a box that closes. A sheet stops where it is, and goes down from there. */
  const closes = new MutationObserver(() => {
    if (box.hasAttribute('data-closed') && matchMedia(upright).matches) hold(box, box.offsetHeight);
  });
  closes.observe(box, { attributeFilter: ['data-closed'] });
  /** The browser waits for an answer before it scrolls only where something was there to give one. */
  const asks = () => {};
  box.addEventListener('touchstart', comes, { passive: true });
  box.addEventListener('touchmove', asks, { passive: false });
  return () => {
    finger.abort();
    closes.disconnect();
    box.removeEventListener('touchstart', comes);
    box.removeEventListener('touchmove', asks);
  };
}

/** A ref for the grip of what rises from the bottom edge of a phone: what holds it follows the finger, and leaves by `close`. */
export function useDrag(close: () => void) {
  const leave = useEffectEvent(close);
  return useCallback((grip: HTMLElement | null) => {
    if (grip?.parentElement) return follow(grip.parentElement, () => leave());
  }, []);
}

/** A finger asks what can be done with a thing: it stays there so many milliseconds, and moves by so many pixels at most. */
const [stays, still] = [450, 8];

/**
 * A timer that rings so late tells that the window was busy: it may not have heard yet that the finger has left. It waits
 * for so long again. In milliseconds.
 */
const [busy, again] = [50, 100];

/**
 * A list that a finger has thrown goes on for so long at most, and tells it this often. One that comes meanwhile only
 * stops it, even when the page is late: it can hear of the finger long after, and of the scroll after the finger. In
 * milliseconds.
 */
const [flies, rolling] = [3_000, 100];

/** What a finger holds. Once `takes` has it, lifting the finger chooses nothing. Moving it before is a scroll. */
export function useHold<What>(takes: (what: What, on: HTMLElement) => void) {
  const finger = useRef<AbortController>(undefined);
  /** When a finger last made each part of the window scroll. One that scrolls without a finger keeps its place, or got shorter. */
  const rolled = useRef(new WeakMap<EventTarget, number>());
  const rolls = (el: Element | null, since: number): boolean =>
    !!el && ((rolled.current.get(el) ?? -Infinity) > since - rolling || rolls(el.parentElement, since));
  useEffect(() => {
    const page = new AbortController();
    const all = { capture: true, passive: true, signal: page.signal };
    let dragged = -Infinity;
    addEventListener('touchmove', ({ timeStamp }) => void (dragged = timeStamp), all);
    addEventListener('scroll', ({ target, timeStamp }) => {
      if (target && timeStamp - dragged < flies) rolled.current.set(target, timeStamp);
    }, all);
    return () => {
      page.abort();
      finger.current?.abort();
    };
  }, []);
  return (what: What) => ({
    onTouchStart({ touches, currentTarget, timeStamp }: Touched<HTMLElement>) {
      finger.current?.abort();
      if (touches.length > 1) return;
      const { clientX, clientY } = touches[0];
      let took = false;
      let soon: ReturnType<typeof setTimeout>;
      const wait = (ms: number) => {
        const over = performance.now() + ms;
        soon = setTimeout(() => {
          if (performance.now() - over > busy) return wait(again);
          if (rolls(currentTarget, timeStamp)) return;
          took = true;
          takes(what, currentTarget);
        }, ms);
      };
      wait(stays);
      const off = () => clearTimeout(soon);
      finger.current = heed(
        touches[0],
        (e) => took && e.preventDefault(),
        (at) => Math.hypot(at.clientX - clientX, at.clientY - clientY) > still && off(),
      );
      finger.current.signal.addEventListener('abort', off);
    },
    onContextMenu(e: MouseEvent) {
      if ((e.nativeEvent as PointerEvent).pointerType === 'touch') e.preventDefault();
    },
  });
}
