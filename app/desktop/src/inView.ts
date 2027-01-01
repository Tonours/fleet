import { moving } from './motion.ts';

/** Whether some of the control shows: neither scrolled away nor under the message box. */
export function inView(target: HTMLElement) {
  const { left, top, width, height } = target.getBoundingClientRect();
  return [2, height / 2, height - 2].some((y) => target.contains(document.elementFromPoint(left + width / 2, top + y)));
}

/** A field comes into view with what it says of its limit, which stands under it: as far as it from what covers the page. */
export function reveal(field: HTMLElement) {
  field.scrollIntoView({ block: 'nearest' });
  const says = document.getElementById(field.dataset.says ?? '');
  if (!says) return;
  says.style.scrollMarginBottom = getComputedStyle(field).scrollMarginBottom;
  says.scrollIntoView({ block: 'nearest' });
}

/** A control shows with its words. */
export const rowOf = (control: HTMLElement) => control.closest('label') ?? control;

/** Bring a control back when it was wholly out of view. A key must not act on what one cannot see. */
export function broughtBack(target: HTMLElement) {
  const row = rowOf(target);
  if (inView(row)) return 'visible';
  row.closest('[data-part=ask-decision]')?.scrollIntoView({ block: 'nearest' });
  row.scrollIntoView({ block: 'nearest' });
  return inView(row) ? 'revealed' : 'covered';
}

/** What shows of the reading area, between what is pinned at its top and the field pinned at its foot. */
export function clearing(main: HTMLElement) {
  let { top, bottom } = main.getBoundingClientRect();
  for (const part of main.querySelectorAll<HTMLElement>('[data-part=head], [data-part=factory-head], .order-steps, .order-who, .foot')) {
    if (!part.getClientRects().length || getComputedStyle(part).position !== 'sticky') continue;
    const box = part.getBoundingClientRect();
    if (part.matches('.foot')) bottom = Math.min(bottom, box.top);
    else top = Math.max(top, box.bottom);
  }
  return { top, bottom };
}

/** Brings what stands from `first` to `last` on the screen into what shows of its page, which goes no further than that. */
function brings(page: HTMLElement, first: number, last: number) {
  const { top, bottom } = clearing(page);
  page.scrollTop += Math.min(first - top, Math.max(0, last - bottom));
}

/** A line of code that a key goes to shows with two others over it and under it. */
export function showLine(line: HTMLElement) {
  const { top, bottom, height } = line.getBoundingClientRect();
  brings(line.closest<HTMLElement>('.scroller')!, top - 2 * height, bottom + 2 * height);
}

/** The line or picture pin that a correction is about: it stands over it, or is level with it. */
export function lineOf(card: Element) {
  const level = card.getAttribute('data-level');
  if (level)
    return (
      card.closest('.scroller')?.querySelector<HTMLElement>(
        `[data-line][data-target="${CSS.escape(level)}"], [data-pin][data-target="${CSS.escape(level)}"]`,
      ) ?? undefined
    );
  const id = card.getAttribute('data-remark');
  if (id) {
    const pin = card.closest('[data-step=result]')?.querySelector<HTMLElement>(`[data-pin="${CSS.escape(id)}"]`);
    if (pin) return pin;
  }
  let over = card.previousElementSibling;
  while (over?.matches('[data-part=remark]')) over = over.previousElementSibling;
  return over instanceof HTMLElement && over.matches('[data-line]') ? over : undefined;
}

/**
 * The box of a correction shows whole with its line or pin, 12 px from the edge of the page, or over what fades above a foot that is
 * pinned there. With no room for both it is the box, and its end in a page that is lower yet.
 */
export function showRemark(card: HTMLElement) {
  const page = card.closest<HTMLElement>('.scroller')!;
  const target = lineOf(card);
  const pan = target?.closest<HTMLElement>('.result-pan');
  if (pan && target) {
    const pRect = pan.getBoundingClientRect();
    const tRect = target.getBoundingClientRect();
    pan.scrollLeft += tRect.left + tRect.width / 2 - (pRect.left + pRect.width / 2);
  }
  const { top, bottom } = clearing(page);
  const beside = card.matches('[data-level]') && target?.getBoundingClientRect();
  /** In the margin the foot covers no line, and the box goes up over it as far as it can. */
  if (beside) {
    page.scrollTop += Math.min(beside.top - top, Math.max(0, beside.bottom - page.getBoundingClientRect().bottom));
    const { top: first, bottom: last } = card.getBoundingClientRect();
    return brings(page, first, last);
  }
  const box = card.getBoundingClientRect();
  const first = target?.getBoundingClientRect().top ?? box.top;
  const room = bottom - top;
  /** Give up the space over the foot before letting the header cover the line. */
  const gap = bottom < page.getBoundingClientRect().bottom ? 24 : 12;
  const last = box.bottom + Math.min(gap, Math.max(0, room - (box.bottom - first)));
  brings(page, Math.max(first, last - room), last);
}

/**
 * How much further than `from` its page goes for a field to stay where it was on the screen, `by` lower on that page as
 * it now is. Its first line, which stood `under` what is pinned, still shows if it did.
 */
export function along(page: HTMLElement, field: Element, by: number, under: number, from: number) {
  const room = field.getBoundingClientRect().top + page.scrollTop - from - clearing(page).top;
  return under > -1 ? Math.min(by, Math.max(0, room)) : by;
}

/**
 * Whether the field that the owner writes in holds its page, which shows down to `bottom`: half of it shows, or it is
 * over what does. Further down it would move what they read.
 */
export function leads(field: Element, bottom: number) {
  const { top, height } = field.getBoundingClientRect();
  return top + height / 2 < bottom;
}

/** With columns the request is pinned over the page: it scrolls in its own box, if it has to, and all of that box shows. */
export const isPinned = (opening: Element) => getComputedStyle(opening).position === 'absolute';

/** What scrolls a request, and what shows of it there: over its own act, once it stays at the foot. */
function around(request: Element) {
  const main = request.closest<HTMLElement>('main, [data-part=day], [data-part=sheet]')!;
  const { top, bottom } = clearing(main);
  const acts = request.querySelector<HTMLElement>('.acts');
  const pinned = acts && getComputedStyle(acts).position === 'sticky' ? acts : undefined;
  return { scroller: main, top, bottom: bottom - (pinned?.offsetHeight ?? 0), pinned };
}

/** What a request asks: its title, its whole text when no title can tell it, or each question that is read again. */
function wordsOf(request: Element) {
  const texts = [...request.querySelectorAll('[data-part=request-text]')];
  return texts.length ? texts : [...request.querySelectorAll('h2')].slice(0, 1);
}

/** What must show of some words to read them. */
const enough = (words: Element) => Math.min(words.getBoundingClientRect().height, 40);

/** What a request asks, by what shows of it now: its only question, or each one that is read again. */
export function questionsOf(request: Element) {
  const { top, bottom } = around(request);
  const shows = (words: Element) => {
    const box = words.getBoundingClientRect();
    return Math.min(box.bottom, bottom) - Math.max(box.top, top) >= enough(words);
  };
  const all = wordsOf(request);
  return { shown: all.filter(shows), hidden: all.filter((words) => !shows(words)) };
}

/** Whether a request shows some of what it asks. */
export function asks(request: Element) {
  const { shown, hidden } = questionsOf(request);
  return shown.length > 0 || !hidden.length;
}

/** Whether a request says what it asks: by its own words, or in the line of its button while this one stays at the foot. */
export function says(request: Element) {
  if (asks(request)) return true;
  const { top, bottom, pinned } = around(request);
  const act = pinned?.getBoundingClientRect();
  return !!act && act.bottom > top && act.top < bottom + act.height;
}

/** Whether the owner still has a request under their eyes: some of what it asks, or a button that answers it. */
export const isRead = (request: Element) =>
  asks(request) || [...request.querySelectorAll<HTMLElement>('[data-part=request-acts] button')].some(inView);

/** The room that the line over the button gives back once its question is in view. */
function lent(request: Element, button: Element) {
  const again = request.querySelector('[data-part=asked-again]');
  const over = again?.getClientRects().length ? button.getBoundingClientRect().top - again.getBoundingClientRect().top : 0;
  return Math.max(0, over);
}

/** Where a request stands: its first line, the end of what it asks first, and its button, or what this button stays under.
 *  `room` is the height that shows of it once it is back. */
function stands(request: Element) {
  const all = wordsOf(request);
  const [words = request] = all;
  const tail = all.at(-1) ?? words;
  const button = request.querySelector('[data-part=request-acts] button') ?? request;
  const view = around(request);
  const over = view.pinned?.previousElementSibling;
  const above = over && (over.getBoundingClientRect().height ? over : request.querySelector('[data-part=question-answers]'));
  const pad = view.bottom - view.top < 420 ? 8 : 24;
  const asked = words.getBoundingClientRect().bottom - enough(words);
  const linked = all.length > 1;
  const askedEnd = linked ? tail.getBoundingClientRect().top + enough(tail) : asked + enough(words);
  return {
    ...view,
    room: view.bottom + lent(request, button) - view.top,
    words,
    linked,
    first: request.getBoundingClientRect().top - pad,
    asked,
    askedEnd,
    last: above ? above.getBoundingClientRect().bottom : button.getBoundingClientRect().bottom + pad,
  };
}

/** The answer that has the keyboard, on its row. */
function heldRow(request: Element) {
  const held = document.activeElement;
  return held instanceof HTMLElement && request.contains(held) && !held.closest('.acts') ? rowOf(held) : undefined;
}

/** An answer shows over the button with some room under it. */
const under = (row: Element) => row.getBoundingClientRect().bottom + 8;

/**
 * Whether what a request asks and what sends its answer can show together: with this one at the bottom of the view, the
 * end of what it asks is under its top. A button that stays by itself always can for one question, and for linked ones
 * only when every question fits together; the answer that has the keyboard may not. A scroll stops up to a pixel away.
 */
export function holds(request: Element) {
  const { room, pinned, asked, askedEnd, last } = stands(request);
  const row = heldRow(request);
  const end = !pinned ? last : row?.matches('.choice-row') ? Math.max(under(row), askedEnd) : askedEnd;
  return end - asked < room - 1;
}

/** What it takes for a request to show whole, or undefined when it has no room to. */
function whole({ top, room, first, last }: ReturnType<typeof stands>) {
  return last - first <= room ? Math.min(first - top, Math.max(0, last - top - room)) : undefined;
}

/**
 * Brings a request back with the button that answers it, the first one of its line, or with the answer given when this
 * button stays by itself: whole, or by the end of what it asks. When they cannot show together, by its first line, or by
 * one of its questions, which then shows as much as it can.
 */
export function bringBack(request: Element, question?: Element) {
  const view = stands(request);
  const { scroller, top, room, pinned, words, linked, first, asked, askedEnd, last } = view;
  const row =
    heldRow(request)?.closest('.choice-row') ??
    [...request.querySelectorAll('.choice-row:is(:has(:checked), [data-on])')].at(-1);
  const end = !pinned ? last : row ? Math.max(under(row), askedEnd) : linked ? askedEnd : undefined;
  const by = whole(view) ?? (end !== undefined && end - asked < room - 1 ? Math.max(first - top, end - top - room) : undefined);
  if (by !== undefined) return void (scroller.scrollTop += by);
  const shown = question ?? words;
  const { top: start, height } = shown.getBoundingClientRect();
  /** Over the keyboard of a phone held sideways, what it asks would be cut under its first line. */
  const fits = shown === words && start - first + (height > room ? enough(shown) : height) <= room;
  scroller.scrollTop += (fits ? first : start - Math.min(24, Math.max(0, room - height))) - top;
}

/**
 * After a pick, the page goes up by what is missing: the whole request, or else the answer just picked, over the button.
 * After a press it is seen to move. After a key it has moved, as the next one may already come.
 */
export function revealPick(request: Element) {
  const view = stands(request);
  const row = heldRow(request);
  const top = whole(view) ?? (row ? Math.max(0, under(row) - view.bottom) : 0);
  if (top) view.scroller.scrollBy({ top, behavior: request.closest('[data-pointer-focus]') && moving() ? 'smooth' : 'instant' });
}
