/** The times and the curves of `style.css`, for what a script moves. Nothing when the owner asked for stillness. */
export function moving() {
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const style = getComputedStyle(document.documentElement);
  const read = (name: string) => style.getPropertyValue(`--${name}`).trim();
  return (time: 'leave' | 'settle' | 'pass', curve: 'in' | 'out') => {
    const length = read(time);
    return { duration: parseFloat(length) * (length.endsWith('ms') ? 1 : 1000), easing: read(curve) };
  };
}

/** A page comes from its side: the right one for a page further along the bar, else the left one. */
export function arrive(page: Element | null | undefined, further: boolean) {
  const timed = moving();
  if (timed) page?.animate([{ opacity: 0.3, translate: further ? '16px' : '-16px' }, {}], timed('pass', 'out'));
}

/** The page of what has just started comes from under the one that asked for it. */
export function rise(page: Element | null | undefined) {
  const timed = moving();
  if (timed) page?.animate([{ opacity: 0.3, translate: '0 1.5rem' }, {}], timed('pass', 'out'));
}
