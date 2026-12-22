import { useSyncExternalStore } from 'react';
import { localStore } from './localKeys';

const name = 'fleet:single-keys';
const watchers = new Set<() => void>();

export const singleKeys = () => localStorage.getItem(name) !== 'off';

/** Speech input types letters: its users need to turn the one-key shortcuts off. */
export function setSingleKeys(on: boolean) {
  if (on) localStore.removeItem(name);
  else localStore.setItem(name, 'off');
  for (const watcher of watchers) watcher();
}

export const useSingleKeys = () =>
  useSyncExternalStore((watcher) => {
    watchers.add(watcher);
    return () => watchers.delete(watcher);
  }, singleKeys);
