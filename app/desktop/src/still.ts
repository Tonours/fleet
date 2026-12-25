import { useLayoutEffect, useRef, type RefObject } from 'react';

/** Where a row is in what scrolls. */
const offset = (box: HTMLElement, row: Element) =>
  row.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;

/**
 * What is read stays in its place when something comes, leaves or changes height above it: Safari does not see to
 * that. A box that shows again has its place back. What holds the view is the first row in it, by its `data-target`:
 * a reading can draw the same one somewhere else. At the top nothing is held: what comes there shows. All that
 * scrolls is in one element.
 */
export function useStill(box: RefObject<HTMLElement | null>) {
  const place = useRef<{ top: number; row?: string; at: number }>({ top: 0, at: 0 });
  const away = useRef(false);

  const shows = () => !!box.current?.getClientRects().length;
  const read = () => {
    const el = box.current!;
    if (!shows()) return;
    const edge = el.getBoundingClientRect().top;
    const first = [...el.querySelectorAll<HTMLElement>('[data-target]')].find((row) => row.getBoundingClientRect().bottom > edge);
    place.current = { top: el.scrollTop, row: first?.dataset.target, at: first ? offset(el, first) : 0 };
  };
  const hold = () => {
    const el = box.current!;
    if (!shows()) {
      away.current = true;
      return;
    }
    const { top, row, at } = place.current;
    if (away.current) el.scrollTop = top;
    away.current = false;
    const first = top > 0 && row !== undefined && el.querySelector(`[data-target="${CSS.escape(row)}"]`);
    if (first) el.scrollTop += offset(el, first) - at;
    read();
  };

  useLayoutEffect(hold);
  useLayoutEffect(() => {
    const el = box.current!;
    /** An image that loads, a file that unfolds, a column that shows again. */
    const sizes = new ResizeObserver(hold);
    for (const one of [el, el.firstElementChild!]) sizes.observe(one);
    el.addEventListener('scroll', read, { passive: true });
    return () => {
      sizes.disconnect();
      el.removeEventListener('scroll', read);
    };
  }, []);
  return {
    /** It starts again from its first line, or will when it shows again. */
    toTop: () => {
      place.current = { top: 0, at: 0 };
      if (shows()) box.current!.scrollTop = 0;
    },
    /** Nothing was read further down. One that comes back into view has its place first. */
    atTop: () => shows() && !(away.current ? place.current.top : box.current!.scrollTop),
  };
}
