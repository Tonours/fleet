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
