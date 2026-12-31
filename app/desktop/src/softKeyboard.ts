import { moving } from './motion.ts';
import { actOf, toField } from './phone.ts';

/**
 * Where the top of the keyboard goes, from the top of the page, as the shell of a phone tells it before anything moves
 * (`Keyboard.kt`): in how many milliseconds, since when, and how much of the way is done at each equal part of that time.
 */
export interface Way {
  from: number;
  to: number;
  time: number;
  since: number;
  curve: readonly number[];
}

/** What the keyboard pushes up. What stands in something that it pushes too has only the rest to go. */
interface Part {
  el: HTMLElement;
  within?: Part;
  /** Where the top of the keyboard reaches it: from there on they go as one. */
  floor: number;
  /** What one reads or writes there, and where that was drawn last. */
  mark: Element;
  at: number;
}

/** What finds its place again by itself in another size tells here how far up it goes once `by` less of it shows. */
export const rises = new WeakMap<Element, (by: number) => number>();

/** How long a page waits for the size that its keyboard leaves it, once that one stands. In milliseconds. */
const late = 500;

/** Where the top of the keyboard is after so many milliseconds. */
export function reached({ from, to, time, curve }: Way, ms: number) {
  if (ms >= time) return to;
  const at = (Math.max(0, ms) / time) * (curve.length - 1);
  const step = Math.floor(at);
  return from + (to - from) * (curve[step] + (at - step) * (curve[step + 1] - curve[step]));
}

/** How far up something is pushed by then. */
export const pushed = (part: { floor: number } | undefined, top: number) => (part ? Math.max(0, part.floor - top) : 0);

const place = (el: Element) => el.getBoundingClientRect();
const read = (el: Element, name: 'bottom' | 'maxHeight' | 'scrollMarginBottom' | 'scrollMarginTop') => parseFloat(getComputedStyle(el)[name]) || 0;

/** What is pinned in this page around something. */
function pinned(page: Element, el: Element | null | undefined) {
  for (; el && el !== page; el = el.parentElement) if (page.contains(el) && getComputedStyle(el).position === 'sticky') return el as HTMLElement;
}

/** How far up a page goes for a field, and for what it is written for, to show over the keyboard. Its first line stays in view. */
function needs(field: Element, page: Element, to: number, act = actOf(field)) {
  const under = (el: Element) => place(el).bottom + read(el, 'scrollMarginBottom') - to;
  const room = place(field).top - read(field, 'scrollMarginTop') - place(page).top;
  return Math.max(0, Math.min(room, Math.max(under(field), act ? under(act) : 0)));
}

/** The same for a dialog. One that is not too high finds its place again whole: on the bottom edge, or in the middle. */
function lifts(dialog: HTMLElement, field: Element, to: number) {
  const { bottom, height } = place(dialog);
  const less = innerHeight - to;
  if (height > read(dialog, 'maxHeight') - less) return needs(field, dialog, to);
  return Math.abs(bottom - innerHeight) < 1 ? less : (less - read(dialog, 'bottom')) / 2;
}

/** All that the keyboard moves once its top goes up to `to`: the dialog of the field, or each column with its foot. */
function cast(field: Element | undefined, to: number): Part[] {
  const part = (el: HTMLElement, floor: number, mark: Element = el, within?: Part): Part => ({ el, floor, mark, within, at: place(mark).top });
  const dialog = field?.closest<HTMLElement>('[role=dialog], [role=alertdialog]');
  if (field && dialog) return [part(dialog, to + lifts(dialog, field, to), field)];
  return [...document.querySelectorAll<HTMLElement>('.scroller')].flatMap((page) => {
    const { top, bottom, left, width } = place(page);
    const seen = (y: number) => {
      const el = document.elementFromPoint(left + width / 2, y);
      return page.contains(el) ? el! : undefined;
    };
    /** Another page can cover it. */
    if (!seen((top + bottom) / 2)) return [];
    const foot = pinned(page, seen(bottom - 1));
    const written = (el: Element) => (field && el.contains(field) ? field : el);
    /** Under the day, all that is left of the talk is its foot: its column goes over the day. */
    if (foot && foot.offsetHeight >= page.clientHeight) return [part(page.parentElement!, bottom, written(foot))];
    const own = field && page.contains(field) && !foot?.contains(field) ? field : undefined;
    const act = own && actOf(own);
    /** What sends a form stays over the keyboard, wherever it stands in its page. */
    const stand = pinned(page, act);
    const up = own ? needs(own, page, to, stand ? undefined : act) : (rises.get(page)?.(Math.max(0, bottom - to)) ?? 0);
    const whole = part(page, to + up, own ?? seen((foot ? place(foot).top : bottom) - 12) ?? page);
    const head = pinned(page, seen(top + 1));
    return [
      whole,
      ...(stand ? [part(stand, place(stand).bottom, stand, whole)] : []),
      /** The message to Fleet leaves its room to an answer: the keyboard covers it. */
      ...(foot && foot !== stand ? [part(foot, own ? 0 : bottom, written(foot), whole)] : []),
      ...(head && head !== foot && head !== stand ? [part(head, 0, head, whole)] : []),
    ];
  });
}

/** How far from its place in the page something was drawn last. */
const off = (part: Part | undefined) => (part?.mark.getClientRects().length ? part.at - place(part.mark).top : 0);

let listens = false;

/**
 * The field, what is read over it and the keyboard go as one, up and down. The page is laid out once: when the keyboard
 * stands, or as it leaves. Where the shell tells nothing, or where nothing is to move, it is there at once.
 */
export function listenToKeyboard() {
  if (listens) return;
  listens = true;
  let way: Way | undefined;
  let parts: Part[] = [];
  let moves: Animation[] = [];
  let field: Element | undefined;
  let [width, height] = [innerWidth, innerHeight];
  let frame = 0;
  let wait = 0;

  const watch = () => {
    for (const part of parts) part.at = place(part.mark).top;
    frame = requestAnimationFrame(watch);
  };
  function stop() {
    cancelAnimationFrame(frame);
    clearTimeout(wait);
    for (const move of moves) move.cancel();
    for (const { el, within } of parts) if (!within) el.parentElement?.removeAttribute('data-clips');
    moves = [];
  }
  function rest() {
    stop();
    way = undefined;
    parts = [];
  }
  function go(next: Way) {
    stop();
    way = next;
    const { from, to, time, since, curve } = next;
    const tops = time > 0 ? curve.map((done) => from + (to - from) * done) : [to];
    const ago = Date.now() - since;
    moves = parts.map(({ el, within, ...part }) => {
      const move = el.animate(
        tops.map((top) => ({ transform: `translateY(${pushed(within, top) - pushed(part, top)}px)` })),
        { duration: time, fill: 'both' },
      );
      move.startTime = performance.now() - ago;
      return move;
    });
    for (const { within } of parts) within?.el.parentElement?.setAttribute('data-clips', '');
    watch();
    /** Once it stands, what it pushed stays there until the page has the size that it leaves. */
    wait = window.setTimeout(rest, time - ago + (to > innerHeight - 1 ? 50 : late));
  }
  function told({ detail }: CustomEvent<Way>) {
    if (!moving()) return;
    if (way) return go({ ...detail, from: reached(way, Date.now() - way.since) });
    const el = document.activeElement;
    if (el?.matches('textarea, input')) field = el;
    if (!field?.isConnected) field = undefined;
    parts = cast(field, Math.min(detail.to, innerHeight));
    go(detail);
  }
  function laid() {
    const [turned, had] = [innerWidth !== width, height];
    [width, height] = [innerWidth, innerHeight];
    if (turned) return rest();
    if (!way) return;
    const on = way;
    stop();
    /** Before it is drawn, and after all that finds its place again in the new size. */
    const sizes = new ResizeObserver(() => {
      sizes.disconnect();
      toField();
      const away = new Map(parts.map((part) => [part, off(part)]));
      if (innerHeight > had) {
        for (const part of parts) part.floor = had - away.get(part)!;
        return go(on);
      }
      const timed = moving();
      for (const part of parts) {
        const by = away.get(part)! - (part.within ? away.get(part.within)! : 0);
        if (timed && Math.abs(by) >= 1) part.el.animate([{ transform: `translateY(${by}px)` }, {}], timed('settle', 'out'));
        part.floor = 0;
      }
      /** It can be on its way back already: the page has one more size to come. */
      if (on.to > innerHeight + 1) go(on);
      else rest();
    });
    sizes.observe(document.body);
  }
  addEventListener('fleet:keyboard', told as EventListener);
  addEventListener('resize', laid);
}
