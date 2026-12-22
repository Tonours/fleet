// Both the board and private reads can resize the same content above the
// transcript. Track its position in the scrollable content, per mounted list.
const positions = new WeakMap<HTMLElement, number>();

export function rememberTranscriptTop(list: HTMLElement, main: HTMLElement) {
  const top = list.getBoundingClientRect().top - main.getBoundingClientRect().top + main.scrollTop;
  positions.set(list, top);
  return top;
}

export function anchorTranscript(list: HTMLElement, main: HTMLElement) {
  // Hidden behind another space, it has no position: the last one stays right.
  if (!list.getClientRects().length) return;
  const previous = positions.get(list);
  const current = rememberTranscriptTop(list, main);
  // During a priority visit the reader is scrolling the decision itself.
  // The bookmark restores the transcript when they return.
  if (list.closest('[data-reading-priority]')) return;
  if (previous !== undefined && main.scrollTop > 0 && main.scrollTop >= previous && current !== previous) {
    // At the bottom the browser already clamped scrollTop when the detail shrank.
    if (current < previous && main.scrollHeight - main.clientHeight - main.scrollTop <= 1) return;
    main.scrollTop += current - previous;
  }
}
