// Both the board and private reads can resize the same content above the
// transcript. Track its position in the scrollable content, per mounted list.
const positions = new WeakMap<HTMLElement, number>();

export function rememberTranscriptTop(list: HTMLElement, main: HTMLElement) {
  const top = list.getBoundingClientRect().top - main.getBoundingClientRect().top + main.scrollTop;
  positions.set(list, top);
  return top;
}

export function anchorTranscript(list: HTMLElement, main: HTMLElement) {
  const previous = positions.get(list);
  const current = rememberTranscriptTop(list, main);
  if (previous !== undefined && main.scrollTop > 0 && main.scrollTop >= previous && current !== previous) {
    main.scrollTop += current - previous;
  }
}
