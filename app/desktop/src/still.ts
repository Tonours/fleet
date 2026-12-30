import { useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { momentum } from './momentum';

/** Where a row is in what scrolls. */
const offset = (box: HTMLElement, row: Element) =>
  row.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;

/**
 * What is read stays in its place when something comes, leaves or changes height above it: Safari does not see to
 * that. A box that shows again has its place back. What holds the view is the first row in it, by its `data-target`:
 * a reading can draw the same one somewhere else. At the top nothing is held: what comes there shows. Once asked for
 * its end, it follows it until the owner goes up or presses something in it, and again once they are back there. All
 * that scrolls is in one element.
 */
export function useStill(box: RefObject<HTMLElement | null>, reorder = false) {
  const place = useRef<{ top: number; end: number; rows: Array<{ row: string; at: number }> }>({ top: 0, end: 0, rows: [] });
  const away = useRef(false);
  /** Its end, once it was asked for. */
  const follows = useRef<boolean>(undefined);
  const [rolls] = useState(momentum);
  const waits = useRef(0);

  const shows = () => !!box.current?.getClientRects().length;
  const end = () => box.current!.scrollHeight - box.current!.clientHeight;
  const left = () => end() - box.current!.scrollTop;
  const read = () => {
    const el = box.current!;
    if (!shows()) return;
    const { top: edge, bottom } = el.getBoundingClientRect();
    const candidates = [...el.querySelectorAll<HTMLElement>('[data-target]')];
    if (!reorder) {
      const first = candidates.find((row) => row.getBoundingClientRect().bottom > edge);
      place.current = {
        top: el.scrollTop,
        end: end(),
        rows: first?.dataset.target !== undefined ? [{ row: first.dataset.target, at: offset(el, first) }] : [],
      };
      return;
    }
    const rows = candidates
      .filter((row) => {
        const rect = row.getBoundingClientRect();
        return rect.bottom > edge && rect.top < bottom && row.dataset.target !== undefined;
      })
      .map((row) => ({ row: row.dataset.target!, at: offset(el, row) }));
    place.current = { top: el.scrollTop, end: end(), rows };
  };
  const hold = () => {
    const el = box.current!;
    if (!shows()) {
      away.current = true;
      return;
    }
    const { top, end: ended, rows } = place.current;
    if (away.current) el.scrollTop = top;
    away.current = false;
    /** The owner went up a moment ago, and its event is still to come. */
    const up = top - el.scrollTop;
    /** The page stays where it is until the event of that step comes, or does not. */
    if (follows.current && rolls.carries(up) && rolls.early(up)) {
      cancelAnimationFrame(waits.current);
      waits.current = requestAnimationFrame(hold);
      return;
    }
    if (follows.current && !rolls.carries(up) && up >= 48 && left() >= 48) follows.current = false;
    /** They came back to the end, as it was or as it is, and that event is still to come. */
    if (follows.current === false && up < 0 && (left() < 48 || Math.abs(ended - el.scrollTop) < 48)) follows.current = true;
    /** What got shorter was not scrolled. */
    if (left() > 1) rolls.scrolled(up);
    if (follows.current) el.scrollTop = el.scrollHeight;
    else if (top > 0 && rows.length) {
      const deltas = rows.flatMap(({ row, at }) => {
        const node = el.querySelector(`[data-target="${CSS.escape(row)}"]`);
        return node ? [offset(el, node) - at] : [];
      });
      if (deltas.length) {
        // Anchor to the shift shared by the most visible rows so a single row relocating
        // to another section never drags the scroll position along with it.
        let best = deltas[0];
        let bestCount = 0;
        for (const d of deltas) {
          const count = deltas.filter((other) => Math.abs(other - d) < 1).length;
          if (count > bestCount || (count === bestCount && Math.abs(d) < Math.abs(best))) {
            best = d;
            bestCount = count;
          }
        }
        if (best) el.scrollTop += best;
      }
    }
    read();
  };

  useLayoutEffect(hold);
  useLayoutEffect(() => {
    const el = box.current!;
    /** An image that loads, a file that unfolds, a column that shows again. */
    const sizes = new ResizeObserver(hold);
    for (const one of [el, el.firstElementChild!]) sizes.observe(one);
    const scrolled = () => {
      const by = el.scrollTop - place.current.top;
      if (follows.current && shows() && rolls.carries(-by)) return hold();
      if (shows()) rolls.scrolled(-by);
      if (follows.current !== undefined && by && shows()) follows.current = left() < 48 && (by > 0 || follows.current);
      read();
    };
    const press = ({ target }: Event) => {
      if ((target as Element).closest('button, summary, a') && follows.current) follows.current = false;
    };
    const wheel = (act: WheelEvent) => {
      rolls.wheel(act);
      if (el.scrollTop < place.current.top - 1 && follows.current) scrolled();
    };
    el.addEventListener('scroll', scrolled, { passive: true });
    el.addEventListener('click', press);
    el.addEventListener('wheel', wheel, { passive: true });
    for (const act of ['keydown', 'pointerdown']) el.addEventListener(act, rolls.ends);
    return () => {
      cancelAnimationFrame(waits.current);
      sizes.disconnect();
      el.removeEventListener('click', press);
      el.removeEventListener('wheel', wheel);
      for (const act of ['keydown', 'pointerdown']) el.removeEventListener(act, rolls.ends);
      el.removeEventListener('scroll', scrolled);
    };
  }, []);
  return {
    /** Re-anchors scroll synchronously after a child subtree commits DOM changes. */
    hold,
    /** It starts again from its first line, or will when it shows again. */
    toTop: () => {
      follows.current = undefined;
      place.current = { top: 0, end: 0, rows: [] };
      if (shows()) box.current!.scrollTop = 0;
    },
    /** It goes to its last line, and to each one that comes after it. */
    toEnd: () => {
      rolls.sends();
      rolls.leaves();
      follows.current = true;
      hold();
    },
    /** Nothing was read further down. One that comes back into view has its place first. */
    atTop: () => shows() && !(away.current ? place.current.top : box.current!.scrollTop),
  };
}
