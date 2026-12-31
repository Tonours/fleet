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
  /** The hour of the last one that was seen. */
  const seen = useRef(-Infinity);
  const look = () => {
    const talk = notes.current!;
    const foot = talk.nextElementSibling!.getClientRects();
    const said = entries.filter(({ kind, time }) => (kind === 'said' || kind === 'reply') && time > seen.current);
    if (!open) seen.current = said.at(-1)?.time ?? seen.current;
    else if (said.length && foot.length)
      for (const { key, time } of said) {
        const row = talk.querySelector(`[data-target="${CSS.escape(key)}"]`);
        if (!row || row.getBoundingClientRect().top + line > foot[0].top) break;
        seen.current = time;
      }
    const rest = said.filter(({ time }) => time > seen.current);
    if (rest.length !== (newer?.count ?? 0) || rest[0]?.key !== newer?.first) tell(rest.length ? { first: rest[0].key, count: rest.length } : undefined);
  };
  useLayoutEffect(look);
  const scrolled = useEffectEvent(look);
  useLayoutEffect(() => {
    /** The page scrolls, or its talk in it. */
    const page = notes.current!.closest('[data-part=sheet]')!;
    page.addEventListener('scroll', scrolled, { capture: true, passive: true });
    return () => page.removeEventListener('scroll', scrolled, { capture: true });
  }, []);
  return newer;
}
