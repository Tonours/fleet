/** Whether some of the control shows: neither scrolled away nor under the message box. */
export function inView(target: HTMLElement) {
  const { left, top, width, height } = target.getBoundingClientRect();
  return [2, height / 2, height - 2].some((y) => target.contains(document.elementFromPoint(left + width / 2, top + y)));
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
  for (const part of main.querySelectorAll<HTMLElement>('[data-part=head], .foot')) {
    if (!part.getClientRects().length || getComputedStyle(part).position !== 'sticky') continue;
    const box = part.getBoundingClientRect();
    if (part.matches('.foot')) bottom = Math.min(bottom, box.top);
    else top = Math.max(top, box.bottom);
  }
  return { top, bottom };
}

/** With columns the request is pinned over the page: it scrolls in its own box, if it has to, and all of that box shows. */
export const isPinned = (opening: Element) => getComputedStyle(opening).position === 'absolute';

/** What scrolls a request, and what shows of it there. */
function around(request: Element) {
  const main = request.closest<HTMLElement>('main, [data-part=day]')!;
  const opening = request.closest('[data-part=opening]');
  const own = opening && isPinned(opening) && request.closest('[data-part=priority]');
  if (!own) return { scroller: main, ...clearing(main) };
  const { top, bottom } = own.getBoundingClientRect();
  return { scroller: own, top, bottom };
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
    first: request.getBoundingClientRect().top - 24,
    asked: words.getBoundingClientRect().bottom - enough(words),
    last: button.getBoundingClientRect().bottom + 24,
  };
}

/**
 * Whether what a request asks and the button that answers can show together: with this button at the bottom of
 * the view, the end of what it asks is under its top. A scroll stops up to a pixel away.
 */
export function holds(request: Element) {
  const { top, bottom, asked, last } = stands(request);
  return last - asked < bottom - top - 1;
}

/**
 * Brings a request back with the button that answers it, the first one of its line: whole, or by the end of what
 * it asks. When they cannot show together, by its first line, or by one of its questions. After a pick only whole,
 * or the answer just picked would leave the view.
 */
export function bringBack(request: Element, after = false, question = wordsOf(request)[0]) {
  const { scroller, top, bottom, first, last } = stands(request);
  if (last - first <= bottom - top) scroller.scrollTop += Math.min(first - top, Math.max(0, last - bottom));
  else if (after) return;
  else if (holds(request)) scroller.scrollTop += last - bottom;
  else scroller.scrollTop += (question === wordsOf(request)[0] ? first : question.getBoundingClientRect().top - 24) - top;
}
