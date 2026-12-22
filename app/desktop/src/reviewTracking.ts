/**
 * The title and the status of the open review sit above its tracking and change
 * height with it on screen. Only that is made up for: the tracking itself reads
 * like any other list.
 */
const begins = (main: HTMLElement) =>
  main.querySelector<HTMLElement>('[data-part=workspace] > :not([hidden]) [data-part=review-tracking]');

const place = (el: HTMLElement, main: HTMLElement) => el.getBoundingClientRect().top - main.getBoundingClientRect().top;

/** Where the tracking begins, once the reader has it in view. */
export function trackingPlace(main: HTMLElement) {
  const tracking = begins(main);
  if (!tracking || main.scrollTop === 0) return undefined;
  const top = place(tracking, main);
  return top < main.clientHeight ? top : undefined;
}

export function holdTracking(main: HTMLElement, top: number) {
  const tracking = begins(main);
  if (tracking) main.scrollTop += place(tracking, main) - top;
}
