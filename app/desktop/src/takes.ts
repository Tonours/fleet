import { useLayoutEffect, useRef } from 'react';

/** What can be taken back now, the last one done at the end. */
const all: object[] = [];

/**
 * Whether what was done here, as long as it is there to take back, is the last thing done in this window. One press of the
 * keys takes back that one only, whichever page hears them first.
 */
export function useLatest(done: unknown) {
  const own = useRef({});
  useLayoutEffect(() => {
    if (!done) return;
    const one = own.current;
    all.push(one);
    return () => void all.splice(all.lastIndexOf(one), 1);
  }, [done]);
  return () => all.at(-1) === own.current;
}
