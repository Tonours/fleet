import { useCallback, useSyncExternalStore } from 'react';

/** Two columns side by side, high enough for the request to stay at the top of the first one. */
export const columns = '(min-width: 75rem) and (min-height: 30rem)';
/** The day has room for the conversation at its side, and not only for its field (`beside` in style.css). */
export const beside = '(min-width: 56.25rem), (min-width: 40rem) and (max-height: 35rem)';
/** A phone in one column: what opens over the page comes from under the thumb (`upright` in style.css). */
export const upright = '(pointer: coarse) and (width < 40rem), (pointer: coarse) and (width < 56.25rem) and (height > 35rem)';
/** A page without the room for all that its foot says: one line of it shows, and opens. */
export const folded = '(width < 56.25rem), (max-height: 35rem)';
/** The `phone` of style.css. */
export const phone = '(width <= 32.5rem), (pointer: coarse)';

export function useMedia(query: string) {
  const subscribe = useCallback(
    (changed: () => void) => {
      const list = matchMedia(query);
      list.addEventListener('change', changed);
      return () => list.removeEventListener('change', changed);
    },
    [query],
  );
  return useSyncExternalStore(subscribe, () => matchMedia(query).matches);
}
