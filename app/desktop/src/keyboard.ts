import { useSyncExternalStore } from 'react';

/** More than what a browser hides of its own bars, less than the keyboard of any phone, in pixels. */
const least = 120;

interface Room {
  width: number;
  /** The height without a keyboard. */
  full: number;
  /** A keyboard has its part of it. */
  shared: boolean;
}

/**
 * What a keyboard leaves of the window. It follows the height, never the focus: a field loses its own before the
 * keyboard goes, and what comes back would do it twice. A window that gets lower while nobody writes shares its screen
 * with another one. A phone that turns under a keyboard keeps it until its height grows.
 */
export function roomOf(was: Room, { width, height, writes }: { width: number; height: number; writes: boolean }): Room {
  if (width !== was.width) return { width, full: was.shared ? height + 2 * least : height, shared: was.shared };
  if (height > was.full - least) return { width, full: was.shared ? height : Math.max(was.full, height), shared: false };
  return was.shared || writes ? { ...was, shared: true } : { width, full: height, shared: false };
}

let room: Room | undefined;

function subscribe(changed: () => void) {
  const read = () => {
    const was = (room ??= { width: innerWidth, full: innerHeight, shared: false });
    const writes = !!document.activeElement?.matches('textarea, input:not([type=checkbox], [type=radio])');
    room = matchMedia('(pointer: coarse)').matches
      ? roomOf(was, { width: innerWidth, height: innerHeight, writes })
      : { width: innerWidth, full: innerHeight, shared: false };
    if (room.shared !== was.shared) changed();
  };
  read();
  addEventListener('resize', read);
  return () => removeEventListener('resize', read);
}

/** Whether the keyboard of a phone is open. */
export const useKeyboard = () => useSyncExternalStore(subscribe, () => !!room?.shared);
