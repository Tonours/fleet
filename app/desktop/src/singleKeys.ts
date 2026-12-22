import { useSyncExternalStore } from 'react';
import { localStore } from './localKeys';

const name = 'fleet:single-keys';
const watchers = new Set<() => void>();

let on: boolean | undefined;

function stored() {
  try {
    return localStorage.getItem(name) !== 'off';
  } catch {
    return true;
  }
}

export const singleKeys = () => (on ??= stored());

/** Speech input types letters: its users need to turn the one-key shortcuts off. */
export function setSingleKeys(next: boolean) {
  on = next;
  try {
    if (next) localStore.removeItem(name);
    else localStore.setItem(name, 'off');
  } catch {
    // Refused or full storage: the choice still holds until the app closes.
  }
  for (const watcher of watchers) watcher();
}

export const useSingleKeys = () =>
  useSyncExternalStore((watcher) => {
    watchers.add(watcher);
    return () => watchers.delete(watcher);
  }, singleKeys);
