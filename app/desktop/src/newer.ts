import { useEffectEvent, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import type { Entry } from './session';

/** Room for the first line of a message over the foot of its talk. */
const line = 24;

/**
 * The messages that came under what the owner reads: how many, and the first of them. One is seen once its first line
 * shows over the foot, and a talk that is not `open` shows its last one. It reads where they stand, and moves nothing.
 */
export function useNewer(notes: RefObject<HTMLElement | null>, entries: readonly Entry[], open: boolean) {
  const [newer, tell] = useState<{ first: string; count: number }>();
  /** A reply and a line from the terminal can share an hour, or reach the page out of order. */
  const seen = useRef(new Set<string>());
  const look = () => {
    const talk = notes.current!;
    const said = entries.filter(({ kind }) => kind === 'said' || kind === 'reply' || kind === 'peer');
    const read = new Set<string>();
    const foot = open && talk.nextElementSibling!.getClientRects()[0];
    let below = false;
    const rest = said.filter(({ key }) => {
      if (open && !seen.current.has(key)) {
        if (below) return true;
        const row = talk.querySelector(`[data-target="${CSS.escape(key)}"]`);
        below = !row || !foot || row.getBoundingClientRect().top + line > foot.top;
        if (below) return true;
      }
      read.add(key);
      return false;
    });
    seen.current = read;
    if (rest.length !== (newer?.count ?? 0) || rest[0]?.key !== newer?.first) tell(rest.length ? { first: rest[0].key, count: rest.length } : undefined);
  };
  useLayoutEffect(look);
  const scrolled = useEffectEvent(look);
  useLayoutEffect(() => {
    /** The page scrolls, or its talk in it. */
    if (!open) return;
    const page = notes.current!.closest('[data-part=sheet]')!;
    const sizes = new ResizeObserver(scrolled);
    sizes.observe(page);
    sizes.observe(notes.current!);
    sizes.observe(notes.current!.nextElementSibling!);
    page.addEventListener('scroll', scrolled, { capture: true, passive: true });
    return () => {
      sizes.disconnect();
      page.removeEventListener('scroll', scrolled, { capture: true });
    };
  }, [open]);
  return newer;
}
