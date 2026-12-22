/** What is read in the open review, by name: its elements do not survive a rebuilt page. */
export interface Passage {
  name: string;
  offset: number;
}

const blocks = (main: HTMLElement) =>
  [
    ...main.querySelectorAll<HTMLElement>(
      '[data-part=workspace] > :not([hidden]) [data-part=review-detail] [data-passage]',
    ),
  ].filter((el) => el.getClientRects().length > 0);

const place = (el: HTMLElement, main: HTMLElement) => el.getBoundingClientRect().top - main.getBoundingClientRect().top;

/**
 * The passages in view, the best one to hold first. One that begins in view comes
 * before one cut by the top edge, which can grow and push what follows out of sight.
 */
export function reviewPassages(main: HTMLElement): Passage[] {
  const view = main.getBoundingClientRect();
  const seen = blocks(main).filter((el) => {
    const rect = el.getBoundingClientRect();
    return rect.bottom > view.top && rect.top < view.bottom;
  });
  const passages = seen.map((el) => ({ name: el.dataset.passage!, offset: place(el, main) }));
  return [...passages.filter((p) => p.offset >= 0), ...passages.filter((p) => p.offset < 0)];
}

/** Puts back the first of these passages that is still there. */
export function holdPassage(main: HTMLElement, passages: Passage[]) {
  const now = new Map(blocks(main).map((el) => [el.dataset.passage!, el]));
  const held = passages.find((p) => now.has(p.name));
  if (held) main.scrollTop += place(now.get(held.name)!, main) - held.offset;
}
