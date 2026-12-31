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
const read = (el: Element, name: 'marginTop' | 'maxHeight' | 'paddingBottom' | 'scrollMarginBottom' | 'scrollMarginTop' | 'top') => parseFloat(getComputedStyle(el)[name]) || 0;

/** The room between the last words of a page and its foot. The keyboard takes it before it pushes them. */
export function spare(foot: Element) {
  const shown = (el: Element | null) => {
    while (el && !el.clientHeight) el = el.previousElementSibling;
    return el;
  };
  const over = shown(foot.previousElementSibling);
  const last = shown(over?.lastElementChild ?? null);
  return read(foot, 'marginTop') + (over && last ? Math.max(0, place(over).bottom - read(over, 'paddingBottom') - place(last).bottom) : 0);
}

/** What is pinned at this side of a page, around something in it. */
function pinned(page: Element, el: Element | null | undefined, side: 'top' | 'bottom') {
  if (!page.contains(el ?? null)) return;
  for (; el && el !== page; el = el.parentElement) {
    const style = getComputedStyle(el);
    if (style.position === 'sticky' && style[side] !== 'auto') return el as HTMLElement;
  }
}

const part = (el: HTMLElement, floor: number, mark: Element = el, within?: Part): Part => ({ el, floor, mark, within, at: place(mark).top });

/** What a phone held sideways, and any phone, have less of over their keyboard, in pixels (`thin` and `half` in style.css). */
const [thin, half] = [320, 640];

/** What the words of a field lose of their way once their box is laid out for the room that is left: as it was the last time. */
const learned = new WeakMap<Element, { width: number; by: number }>();

/** A column goes up under what stands over it: as far as what it follows does, or as its field needs. Its foot goes with the keyboard. */
function inPage(page: HTMLElement, field: Element | undefined, to: number): Part[] {
  const { top, bottom, left, width } = place(page);
  const seen = (y: number) => {
    const el = document.elementFromPoint(left + width / 2, y);
    return page.contains(el) ? el : null;
  };
  /** Another page can cover it. */
  if (!seen((top + bottom) / 2)) return [];
  const foot = pinned(page, field, 'bottom') ?? pinned(page, seen(bottom - 1), 'bottom');
  const words = foot && field && foot.contains(field) ? field : undefined;
  const was = words && learned.get(words);
  const floor = bottom - (was?.width === innerWidth ? was.by : 0);
  /** Under the day, all that is left of the talk is its foot: its column goes over the day. */
  if (foot && foot.offsetHeight >= page.clientHeight) return [part(page.parentElement!, floor, words ?? foot)];
  const head = pinned(page, seen(top + 1), 'top');
  const pins = (whole: Part) => (head ? [part(head, 0, head, whole)] : []);
  const by = Math.max(0, floor - to);
  if (!field || words || !page.contains(field)) {
    const whole = part(page, to + (rises.get(page)?.(by) ?? 0), seen((foot ? place(foot).top : bottom) - 12) ?? page);
    /** Beside the sheet of an order, its talk scrolls by itself over the field. */
    const talk = foot?.previousElementSibling;
    const own = talk && getComputedStyle(talk).overflowY !== 'visible' && rises.get(talk);
    return [
      whole,
      ...(foot ? [part(foot, floor, words ?? foot, whole)] : []),
      ...(own ? [part(talk.lastElementChild as HTMLElement, to + own(by), talk.lastElementChild!, whole)] : []),
      ...pins(whole),
    ];
  }
  const act = actOf(field);
  const acts = to < thin ? act?.closest<HTMLElement>('.acts') : undefined;
  /** What stays over the keyboard: what sends a form, the acts of an answer that has only a few lines, or the message to Fleet. */
  const stand = acts ?? pinned(page, act, 'bottom');
  const over = foot && to >= half ? foot.offsetHeight : 0;
  const under = (el: Element, room = read(el, 'scrollMarginBottom')) => place(el).bottom + room + over - to;
  const need = Math.max(0, under(field, acts && acts.offsetHeight + 4), act && !stand ? under(act) : 0);
  const whole = part(page, to + Math.max(0, Math.min(need, place(field).top - read(field, 'scrollMarginTop') - top)), field);
  return [
    whole,
    ...(stand ? [part(stand, place(stand).bottom, stand, whole)] : []),
    ...(foot && foot !== stand ? [part(foot, over && bottom, foot, whole)] : []),
    ...pins(whole),
  ];
}

/**
 * A dialog has its place again in what is left: on the bottom edge, or in the middle. One that is too high for it gets
 * lower: its foot goes with the keyboard, and what it holds as far as its field needs.
 */
function inDialog(dialog: HTMLElement, field: Element, to: number): Part[] {
  const { top, bottom, height } = place(dialog);
  const less = innerHeight - to;
  const onEdge = Math.abs(bottom - innerHeight) < 1;
  /** The bar of Android has its room there until the keyboard covers it. */
  const bar = read(document.getElementById('app')!, 'paddingBottom');
  const high = Math.min(height - (onEdge ? bar : 0), read(dialog, 'maxHeight') - (onEdge ? less : 0.94 * less - bar));
  const above = read(dialog, 'top');
  const end = onEdge ? to : (to + above + high) / 2;
  const whole = part(dialog, to + Math.max(0, top - end + high));
  const foot = dialog.querySelector<HTMLElement>('[data-part=dialog-foot], [data-part=sends]');
  const goes = foot ? place(foot).bottom - (onEdge ? bar : 0) - end : 0;
  const need = place(field).bottom + 4 + (foot ? foot.offsetHeight - (onEdge ? bar : 0) : 0) - end;
  const up = Math.max(whole.floor - to, need);
  const body = field.closest('[data-part=dialog-body]');
  return [
    whole,
    ...(foot && !foot.contains(field) ? [part(foot, to + goes, foot, whole)] : []),
    ...[...(body?.children ?? [])].map((el) => part(el as HTMLElement, to + up, field, whole)),
  ];
}

/** All that the keyboard moves once its top goes up to `to`: the dialog of the field, or each column. */
function cast(field: Element | undefined, to: number) {
  const dialog = field?.closest<HTMLElement>('[role=dialog], [role=alertdialog]');
  if (field && dialog) return inDialog(dialog, field, to);
  return [...document.querySelectorAll<HTMLElement>('.scroller')].flatMap((page) => inPage(page, field, to));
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
