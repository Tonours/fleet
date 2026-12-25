// Both the board and private reads can resize the same content above the
// transcript. Track its position in the scrollable content, per mounted list.
const positions = new WeakMap<HTMLElement, number>();

export function rememberTranscriptTop(list: HTMLElement, main: HTMLElement) {
  const top = list.getBoundingClientRect().top - main.getBoundingClientRect().top + main.scrollTop;
  positions.set(list, top);
  return top;
}

/** `place`: where the reader was before the page changed, for a caller that knows it. */
export function anchorTranscript(list: HTMLElement, main: HTMLElement, place = 0) {
  // Hidden behind another space, it has no position: the last one stays right.
  if (!list.getClientRects().length) return;
  const previous = positions.get(list);
  const current = rememberTranscriptTop(list, main);
  // During a priority visit the reader is scrolling the decision itself.
  // The bookmark restores the transcript when they return.
  if (list.closest('[data-reading-priority]')) return;
  if (previous === undefined || current === previous || main.scrollTop <= 0) return;
  if (current < previous && main.scrollHeight - main.clientHeight - main.scrollTop <= 1) {
    // At the bottom the browser already clamped scrollTop when the detail shrank. For a reader who was above
    // the end, that can be a part of the way only.
    if (place > main.scrollTop && place >= previous)
      main.scrollTop = Math.min(main.scrollTop, place + current - previous);
  } else if (main.scrollTop >= previous) main.scrollTop += current - previous;
}
