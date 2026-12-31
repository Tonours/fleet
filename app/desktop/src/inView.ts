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
  if (inView(row)) return false;
  row.closest('[data-part=ask-decision]')?.scrollIntoView({ block: 'nearest' });
  row.scrollIntoView({ block: 'nearest' });
  // Still out of view: something covers it, and no key would ever reach it.
  return inView(row);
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

/** The line that a correction is about: it stands over it, or is level with it. */
export function lineOf(card: Element) {
  const level = card.getAttribute('data-level');
  if (level) return card.closest('.scroller')!.querySelector<HTMLElement>(`[data-line][data-target="${CSS.escape(level)}"]`) ?? undefined;
  let over = card.previousElementSibling;
  while (over?.matches('[data-part=remark]')) over = over.previousElementSibling;
  return over instanceof HTMLElement && over.matches('[data-line]') ? over : undefined;
}

/**
 * The box of a correction shows whole with its line, 12 px from the edge of the page, or over what fades above a foot that is
 * pinned there. With no room for both it is the box, and its end in a page that is lower yet.
 */
export function showRemark(card: HTMLElement) {
  const page = card.closest<HTMLElement>('.scroller')!;
  const { top, bottom } = clearing(page);
  const beside = card.matches('[data-level]') && lineOf(card)?.getBoundingClientRect();
  /** In the margin the foot covers no line, and the box goes up over it as far as it can. */
  if (beside) {
    page.scrollTop += Math.min(beside.top - top, Math.max(0, beside.bottom - page.getBoundingClientRect().bottom));
    const { top: first, bottom: last } = card.getBoundingClientRect();
    return brings(page, first, last + 12);
  }
  const box = card.getBoundingClientRect();
  const last = box.bottom + (bottom < page.getBoundingClientRect().bottom ? 24 : 12);
  const first = [lineOf(card)?.getBoundingClientRect().top ?? box.top, box.top].find((start) => last - start <= bottom - top);
  brings(page, first ?? last - bottom + top, last);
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

/** What scrolls a request, and what shows of it there: over its own acts, once they stay over the keyboard. */
function around(request: Element) {
  const main = request.closest<HTMLElement>('main, [data-part=day]')!;
  const opening = request.closest('[data-part=opening]');
  const own = opening && isPinned(opening) && request.closest('[data-part=priority]');
  const { top, bottom } = own ? own.getBoundingClientRect() : clearing(main);
  const acts = request.querySelector('.acts');
  const pinned = acts && getComputedStyle(acts).position === 'sticky' ? acts.clientHeight : 0;
  return { scroller: own || main, top, bottom: bottom - pinned, pinned };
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

/** Whether the owner still has a request under their eyes: some of what it asks, or a button that answers it. */
export const isRead = (request: Element) =>
  asks(request) || [...request.querySelectorAll<HTMLElement>('[data-part=request-acts] button')].some(inView);

/** Where a request stands in what shows of it: its first line, the end of what it asks first, and its button. */
function stands(request: Element) {
  const [words = request] = wordsOf(request);
  const button = request.querySelector('[data-part=request-acts] button') ?? request;
  return {
    ...around(request),
    words,
    first: request.getBoundingClientRect().top - 24,
    asked: words.getBoundingClientRect().bottom - enough(words),
    last: button.getBoundingClientRect().bottom + 24,
  };
}

/**
 * Whether what a request asks and the button that answers can show together: with this button at the bottom of
 * the view, where it can also stay by itself, the end of what it asks is under its top. A scroll stops up to a pixel away.
 */
export function holds(request: Element) {
  const { top, bottom, pinned, words, asked, last } = stands(request);
  return (pinned ? enough(words) : last - asked) < bottom - top - 1;
}

/**
 * Brings a request back with the button that answers it, the first one of its line: whole, or by the end of what
 * it asks. When they cannot show together, or when this button stays by itself, by its first line, or by one of its
 * questions, which then shows as much as it can. After a pick only whole, or the answer just picked would leave the view.
 */
export function bringBack(request: Element, after = false, question?: Element) {
  const { scroller, top, bottom, pinned, words, first, last } = stands(request);
  const room = bottom - top;
  if (last - first <= room) return void (scroller.scrollTop += Math.min(first - top, Math.max(0, last - bottom)));
  if (after) return;
  if (!pinned && holds(request)) return void (scroller.scrollTop += last - bottom);
  const asked = question ?? words;
  const { top: start, height } = asked.getBoundingClientRect();
  /** Over the keyboard of a phone held sideways, what it asks would be cut under its first line. */
  const under = asked === words && start - first + (height > room ? enough(asked) : height) <= room;
  scroller.scrollTop += (under ? first : start - Math.min(24, Math.max(0, room - height))) - top;
}
