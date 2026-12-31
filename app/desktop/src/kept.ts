import { useSyncExternalStore } from 'react';
import { localStore } from './localKeys';

/** A choice of this machine. Writing `null` takes it back. */
export function saved<T>(name: string, read: (text: string | null) => T, write: (value: T) => string | null) {
  const watchers = new Set<() => void>();
  let held: { value: T } | undefined;
  let refused = false;
  function stored() {
    try {
      return read(localStorage.getItem(name));
    } catch {
      return read(null);
    }
  }
  const get = () => (held ??= { value: stored() }).value;
  const store = {
    get,
    set(value: T) {
      held = { value };
      refused = false;
      try {
        const text = write(value);
        if (text === null) localStore.removeItem(name);
        else localStore.setItem(name, text);
      } catch {
        // Refused or full storage: the choice still holds until the app closes.
        refused = true;
      }
      for (const watcher of watchers) watcher();
    },
    /** Changes what is stored now: another window can have written since. What cannot be read is not written over. */
    change(by: (value: T) => T) {
      let now: T;
      try {
        now = read(localStorage.getItem(name));
      } catch {
        held = { value: by(get()) };
        refused = true;
        for (const watcher of watchers) watcher();
        return;
      }
      store.set(by(now));
    },
    /** Whether this machine has not kept the last one. */
    refused: () => refused,
    use: () =>
      useSyncExternalStore((watcher) => {
        watchers.add(watcher);
        return () => watchers.delete(watcher);
      }, get),
  };
  return store;
}

/** A choice of this machine that is on until the owner turns it off. */
export const kept = (name: string) => saved(name, (text) => text !== 'off', (on) => (on ? null : 'off'));
