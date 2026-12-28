import { useSyncExternalStore } from 'react';
import { localStore } from './localKeys';

/** A choice of this machine that is on until the owner turns it off. */
export function kept(name: string) {
  const watchers = new Set<() => void>();
  let on: boolean | undefined;
  function stored() {
    try {
      return localStorage.getItem(name) !== 'off';
    } catch {
      return true;
    }
  }
  const get = () => (on ??= stored());
  return {
    get,
    set(next: boolean) {
      on = next;
      try {
        if (next) localStore.removeItem(name);
        else localStore.setItem(name, 'off');
      } catch {
        // Refused or full storage: the choice still holds until the app closes.
      }
      for (const watcher of watchers) watcher();
    },
    use: () =>
      useSyncExternalStore((watcher) => {
        watchers.add(watcher);
        return () => watchers.delete(watcher);
      }, get),
  };
}
