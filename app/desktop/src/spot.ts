/** A control of a page that can be drawn anew before its owner is back: it is found by its id, else by what it says. */
interface Spot {
  tag: string;
  id: string;
  says: string;
  /** Which one of those that say the same. */
  nth: number;
}

/** What its owner left in a page, so that it looks the same when they come back. */
export interface Left {
  /** What had the focus, there or beside it. */
  focus?: HTMLElement;
  spot?: Spot;
  unfolded: readonly Spot[];
  /** Another work that the same page shows can unfold these meanwhile. */
  folded: readonly HTMLDetailsElement[];
}

/**
 * What it says, in its row. What opens or unfolds a row goes by what the row is about: its words change with each
 * reading.
 */
function words(el: Element) {
  const row = el.closest<HTMLElement>('[data-target]')?.dataset.target ?? '';
  return el.matches('[data-target], [data-target] > summary') ? row : row + (el.getAttribute('aria-label') ?? el.textContent ?? '');
}
const shows = (el: Element) => el.getClientRects().length > 0;
/** It still shows, and can have the focus. */
export const takes = (el?: HTMLElement | null): el is HTMLElement => !!el?.isConnected && shows(el) && !el.matches(':disabled');
const twins = (page: Element, { tag, says }: Pick<Spot, 'tag' | 'says'>) =>
  [...page.querySelectorAll<HTMLElement>(tag)].filter((el) => words(el) === says && shows(el));

function spotOf(page: Element, el: HTMLElement): Spot {
  const spot = { tag: el.localName, id: el.id, says: words(el) };
  return { ...spot, nth: twins(page, spot).indexOf(el) };
}

/** The same control, or none: never another one in its place. */
const found = (page: Element, spot: Spot) =>
  (spot.id && page.querySelector<HTMLElement>(`#${CSS.escape(spot.id)}`)) || twins(page, spot)[spot.nth];

export const leave = (page: Element, focus?: HTMLElement): Left => ({
  focus,
  spot: focus && page.contains(focus) ? spotOf(page, focus) : undefined,
  unfolded: [...page.querySelectorAll<HTMLElement>('details[open] > summary')].filter(shows).map((one) => spotOf(page, one)),
  folded: [...page.querySelectorAll<HTMLDetailsElement>('details:not([open])')],
});

/** Folds and unfolds what was, then says what takes the focus, if it still shows and can. */
export function comeBack(page: Element, { focus, spot, unfolded, folded }: Left) {
  for (const one of folded) one.open = false;
  for (const one of unfolded) {
    const details = found(page, one)?.parentElement;
    if (details instanceof HTMLDetailsElement) details.open = true;
  }
  const last = focus?.isConnected && shows(focus) ? focus : spot && found(page, spot);
  return takes(last) ? last : undefined;
}
