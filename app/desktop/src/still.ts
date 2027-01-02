import { useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { hand } from './hand';
import { moving } from './motion';
import { rises, spare } from './softKeyboard';
import { strut } from './strut';

/** Where a row is in what scrolls. */
const offset = (box: HTMLElement, row: Element) =>
  row.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;

/** Native `<details>` hides its closed body with `content-visibility: hidden`, which still has client rects in Chromium. */
const visible = (node: Element) => node.getClientRects().length > 0 && !node.closest('details:not([open]) > :not(summary)');

/** A pinned header still covers the page while focus temporarily removes its scroll padding. */
function covered(box: HTMLElement) {
  const style = getComputedStyle(box);
  return parseFloat(style.getPropertyValue('--covers')) || parseFloat(style.scrollPaddingTop) || 0;
}

/**
 * What is read stays in its place when something comes, leaves or changes height above it: Safari does not see to
 * that. A box that shows again has its place back. What holds the view is the first row in it, by its `data-target`:
 * a reading can draw the same one somewhere else. At the top nothing is held: what comes there shows. A field where one
 * writes holds it before them all, and at the top too. Once asked for its end, it follows it until the owner goes up or
 * presses something in it, and again once they are back there. It stops where what comes would take its own first line
 * out of the view, or what the owner asked. The card of another work at its foot is nothing of it. All that scrolls is
 * in one element. Where rows stand side by side, `reads` names the one to hold before the others.
 */
export function useStill(box: RefObject<HTMLElement | null>, reorder = false, reads?: () => string | undefined) {
  const place = useRef<{ top: number; end: number; rows: Array<{ row: string; at: number }>; writes?: boolean }>({ top: 0, end: 0, rows: [] });
  const height = useRef(0);
  const away = useRef(false);
  /** Its end, once it was asked for. */
  const follows = useRef<boolean>(undefined);
  /** It was asked for, and the view is still to get there: a hidden box does once it shows. */
  const sent = useRef(false);
  /** Where its end was when the view was last placed: a scroll can read what grew before the view follows it. */
  const placed = useRef(0);
  const [owner] = useState(hand);
  /** Keeps it as long as it was while it changes. */
  const support = useRef<ReturnType<typeof strut>>(undefined);
  /** The next look at a box that a key is about to move. */
  const waits = useRef(0);
  /** What the owner asked, and the first row that came under all the others since the view was last placed. */
  const asked = useRef<string>(undefined);
  const comes = useRef<string>(undefined);

  const shows = () => !!box.current?.getClientRects().length;
  const end = () => box.current!.scrollHeight - box.current!.clientHeight;
  const left = () => end() - box.current!.scrollTop;
  /** Where the view stands to read a row from its first line. */
  const stand = (row?: string, following = false) => {
    const el = box.current!;
    const node = row !== undefined && el.querySelector(`[data-target="${CSS.escape(row)}"]`);
    if (!node) return Infinity;
    const top = offset(el, node) - covered(el);
    if (following && top < el.scrollTop - 1) return Infinity;
    return Math.max(0, top - 14);
  };
  /** Its end, or before it the first line that what comes there would take away. */
  const goal = () => {
    if (comes.current === undefined) return end();
    return Math.min(end(), stand(asked.current, true), stand(comes.current, true));
  };
  const read = () => {
    const el = box.current!;
    if (!shows()) return;
    height.current = el.clientHeight;
    support.current?.holds();
    const { top: start, bottom } = el.getBoundingClientRect();
    /** What stays over the rows covers the ones that went under it. */
    const over = covered(el);
    const edge = start + (over ? over + 1 : 0);
    const candidates = [...el.querySelectorAll<HTMLElement>('[data-target]')];
    if (!reorder) {
      const at = document.activeElement;
      const own = at instanceof HTMLTextAreaElement && el.contains(at) ? at.closest<HTMLElement>('[data-target], [data-level]') : null;
      /** What stands in a margin goes with the row that it is level with. */
      const field = own?.dataset.level ? candidates.find((row) => row.dataset.target === own.dataset.level) : own;
      const under = candidates.filter((row) => visible(row) && row.getBoundingClientRect().bottom > edge);
      const leaf = under.filter(
        (row) => !(row.getBoundingClientRect().top < edge && under.some((other) => other !== row && row.contains(other))),
      );
      const wanted = reads?.();
      const first =
        field ??
        ((wanted !== undefined && under.find((row) => row.dataset.target === wanted)) ||
          leaf.find((row) => row.getBoundingClientRect().top < bottom) ||
          under[0]);
      /** When it leaves, the next one that shows holds the view. */
      const rows = first ? [first, ...under.filter((row) => row !== first && row.getBoundingClientRect().top < bottom)] : [];
      place.current = { top: el.scrollTop, end: end(), rows: rows.map((row) => ({ row: row.dataset.target!, at: offset(el, row) })), writes: !!field };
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
  const hold = (come?: string, keep?: string) => {
    comes.current ??= come;
    const el = box.current!;
    if (!shows()) {
      away.current = true;
      return;
    }
    const { top, end: ended, rows, writes } = place.current;
    if (away.current) el.scrollTop = top;
    away.current = false;
    if (follows.current && owner.starts) {
      cancelAnimationFrame(waits.current);
      waits.current = requestAnimationFrame(() => hold());
      return;
    }
    /** The owner went up a moment ago, and its event is still to come. */
    const from = el.scrollTop;
    /** When a phone gives back the room of its keyboard, the browser can shorten the scroll before the resize. */
    const up = height.current === el.clientHeight ? top - from : 0;
    owner.went(up);
    support.current?.yields();
    if (follows.current && (owner.climbs || (!owner.holds && up >= 48 && left() >= 48))) follows.current = false;
    /** They came back to the end, as it was or as it is, and that event is still to come. */
    if (follows.current === false && up < 0 && (left() < 48 || Math.abs(ended - el.scrollTop) < 48)) follows.current = true;
    /** Nothing came, and the owner has just gone up a little: that first step is theirs, and takes them no further. */
    const edge = end();
    const same = !sent.current && !owner.holds && comes.current === undefined && from <= top && edge === ended && edge <= placed.current;
    if (follows.current && !same) {
      const to = goal();
      sent.current = false;
      follows.current = to === end();
      el.scrollTop = follows.current ? el.scrollHeight : to;
    } else if (!follows.current && rows.length) {
      /** When a gap fills, hold the first line below it, even at the top. */
      const next = keep && rows.find(({ row }) => row === keep);
      const anchors = next ? [next] : top > 0 || writes ? rows : [];
      const there = anchors.flatMap(({ row, at }) => {
        const node = el.querySelector(`[data-target="${CSS.escape(row)}"]`);
        return node && visible(node) ? [offset(el, node) - at] : [];
      });
      const deltas = reorder ? there : there.slice(0, 1);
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
        const base = reorder && height.current !== el.clientHeight ? top : from;
        if (el.scrollTop !== base + best) el.scrollTop = base + best;
      }
    }
    if (comes.current !== undefined) asked.current = undefined;
    comes.current = undefined;
    read();
    placed.current = end();
  };

  useLayoutEffect(() => hold());
  useLayoutEffect(() => {
    const el = box.current!;
    /** An image that loads, a file that unfolds, a column that shows again. */
    const sizes = new ResizeObserver(() => hold());
    const content = el.firstElementChild!;
    for (const one of [el, content]) sizes.observe(one);
    support.current = strut(el, content);
    /** Followed to its end, it goes up with what stands at its foot, once the room over that one is taken. */
    rises.set(el, (by) => {
      const foot = el.querySelector('.foot') ?? (el.nextElementSibling?.matches('.foot') ? el.nextElementSibling : null);
      return follows.current ? Math.max(0, by - (foot ? spare(foot) : 0)) : 0;
    });
    const scrolled = () => {
      if (follows.current && shows() && height.current !== el.clientHeight) return hold();
      const by = el.scrollTop - place.current.top;
      owner.went(-by);
      if (follows.current && shows() && owner.holds) return hold();
      if (follows.current !== undefined && by && shows())
        follows.current = !owner.climbs && left() < 48 && (by > 0 || follows.current);
      read();
    };
    const press = ({ target }: Event) => {
      if ((target as Element).closest('button:not([data-part=call] *), summary, a, [data-line]') && follows.current) follows.current = false;
    };
    el.addEventListener('scroll', scrolled, { passive: true });
    el.addEventListener('click', press);
    el.addEventListener('focusin', read);
    el.addEventListener('focusout', read);
    const free = owner.attach(el);
    return () => {
      /** A page that is kept leaves with its effects, and Safari forgets where it was. */
      away.current = true;
      cancelAnimationFrame(waits.current);
      free();
      support.current?.remove();
      sizes.disconnect();
      el.removeEventListener('click', press);
      el.removeEventListener('focusin', read);
      el.removeEventListener('focusout', read);
      el.removeEventListener('scroll', scrolled);
    };
  }, [box]);
  return {
    /** Re-anchors scroll synchronously after a child subtree commits DOM changes, and says what came under all it had. */
    hold,
    /** It starts again from its first line, or from where it was left, or will when it shows again. */
    toTop: (top = 0) => {
      follows.current = undefined;
      sent.current = false;
      place.current = { top, end: 0, rows: [] };
      if (shows()) box.current!.scrollTop = top;
    },
    /** It goes to its last line, and to each one that comes after it, as long as the row that `asks` shows. */
    toEnd: (asks?: string) => {
      owner.sends();
      owner.leaves();
      asked.current = asks;
      comes.current = undefined;
      follows.current = true;
      sent.current = true;
      hold();
    },
    /** It goes to a row under the view, and reads it from its first line. */
    lead: (row: string) => {
      if (shows()) box.current!.scrollTo({ top: Math.min(end(), stand(row)), behavior: moving() ? 'smooth' : 'instant' });
    },
    /** Where the view stands right now: following its end, or anchored at its first visible row. */
    where: () => ({ end: !!follows.current, row: place.current.rows[0]?.row, top: place.current.top }),
    /** Goes straight to a row without animation, stopping end-following. */
    at: (row?: string, top = 0) => {
      follows.current = false;
      sent.current = false;
      place.current = { top, end: 0, rows: [] };
      if (!shows()) return;
      const target = row !== undefined ? stand(row) : Infinity;
      box.current!.scrollTop = Number.isFinite(target) ? Math.min(end(), target) : top;
      read();
    },
    /** Nothing was read further down. One that comes back into view has its place first. */
    atTop: () => shows() && !(away.current ? place.current.top : box.current!.scrollTop),
  };
}
