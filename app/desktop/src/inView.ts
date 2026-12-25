/** Whether some of the control shows: neither scrolled away nor under the message box. */
export function inView(target: HTMLElement) {
  const { left, top, width, height } = target.getBoundingClientRect();
  return [2, height / 2, height - 2].some((y) => target.contains(document.elementFromPoint(left + width / 2, top + y)));
}

/** Bring a control back when it was wholly out of view. A key must not act on what one cannot see. */
export function broughtBack(target: HTMLElement) {
  const row = target.closest('label') ?? target;
  if (inView(row)) return false;
  row.closest('[data-part=ask-decision]')?.scrollIntoView({ block: 'nearest' });
  row.scrollIntoView({ block: 'nearest' });
  // Still out of view: something covers it, and no key would ever reach it.
  return inView(row);
}

/**
 * Brings the question of an answer just picked back, whole: its button stands clear of what fades above the field.
 * When it is too high for that nothing moves, or the answer would leave the view.
 */
export function bringBack(answers: HTMLElement) {
  const main = answers.closest('main');
  const card = answers.closest('[data-part=ask-decision]');
  if (!main || !card) return;
  const { top, bottom } = clearing(main);
  const box = card.getBoundingClientRect();
  if (box.height + 16 > bottom - top) return;
  main.scrollTop += Math.min(box.top - 8 - top, Math.max(0, box.bottom + 8 - bottom));
}

/** What shows of the reading area, between the head pinned at its top and the field pinned at its foot. */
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
