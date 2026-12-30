import { useCallback, useSyncExternalStore } from 'react';

/** Two columns side by side, high enough for the request to stay at the top of the first one. */
export const columns = '(min-width: 75rem) and (min-height: 30rem)';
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
