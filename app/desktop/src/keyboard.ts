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

interface Reading {
  width: number;
  height: number;
  writes: boolean;
  /** Its screen is held the other way since the last reading. */
  turned: boolean;
}

/**
 * What a keyboard leaves of the window. It follows the height, never the focus: a field loses its own before the
 * keyboard goes, and what comes back would do it twice. A window that gets lower while nobody writes shares its screen
 * with another one. Once a phone has turned, its width is the height to compare with, but for the bars of its system:
 * a keyboard that is there then stays until the height grows.
 */
export function roomOf(was: Room, { width, height, writes, turned }: Reading): Room {
  if (width !== was.width) {
    const shared = height <= (turned ? was.width : was.full) - least && (was.shared || writes);
    return { width, full: !shared ? height : turned ? height + 2 * least : was.full, shared };
  }
  if (height > was.full - least) return { width, full: was.shared ? height : Math.max(was.full, height), shared: false };
  return was.shared || writes ? { ...was, shared: true } : { width, full: height, shared: false };
}

let room: Room | undefined;
/** How its screen was held then, in degrees. */
let angle = 0;

function subscribe(changed: () => void) {
  const read = () => {
    const was = (room ??= { width: innerWidth, full: innerHeight, shared: false });
    const writes = !!document.activeElement?.matches('textarea, input:not([type=checkbox], [type=radio])');
    const held = screen.orientation?.angle ?? 0;
    const turned = (held - angle) % 180 !== 0;
    angle = held;
    room = matchMedia('(pointer: coarse)').matches
      ? roomOf(was, { width: innerWidth, height: innerHeight, writes, turned })
      : { width: innerWidth, full: innerHeight, shared: false };
    if (room.shared !== was.shared) changed();
  };
  read();
  addEventListener('resize', read);
  return () => removeEventListener('resize', read);
}

/** Whether the keyboard of a phone is open. */
export const useKeyboard = () => useSyncExternalStore(subscribe, () => !!room?.shared);
