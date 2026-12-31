import { useSyncExternalStore } from 'react';
import { readTabs, writeTabs, type Tabs } from './inHand';
import { localKeys, localStore } from './localKeys';
import { host } from './phone';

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
  const watch = (watcher: () => void) => {
    watchers.add(watcher);
    return () => watchers.delete(watcher);
  };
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
    use: () => useSyncExternalStore(watch, get),
    /** What `pick` finds in it: a word, a count, or what it gave before. Who reads that is drawn again when it changes, and not at each letter. */
    useOf: <Part>(pick: (value: T) => Part) => useSyncExternalStore(watch, () => pick(get())),
  };
  return store;
}

/** A choice of this machine that is on until the owner turns it off. */
export const kept = (name: string) => saved(name, (text) => text !== 'off', (on) => (on ? null : 'off'));

interface Hands extends Pick<ReturnType<typeof saved<Tabs>>, 'get' | 'set' | 'use'> {
  /** The orders whose tab was closed since the window opened. */
  closed: Set<string>;
}
let hands = new Map<string, Hands>();
const from = 'fleet:in-hand:';

/** The works in hand of each source. On a phone they are the ones of the computer that it is paired with, by its name. */
export function inHand(target: string) {
  const known = hands.get(target);
  if (known) return known;
  const all = hands;
  const { get, set, use } = saved(from + (host ? `${host}/` : '') + target, readTabs, writeTabs);
  const own: Hands = { get, use, set: (tabs) => void (hands === all && set(tabs)), closed: new Set() };
  hands.set(target, own);
  return own;
}

/**
 * The computer that they tell of is forgotten: this device keeps none, whatever their source. An answer of its that
 * comes later still has the works of then in its hands: it writes nothing.
 */
export function forgetInHand() {
  hands = new Map();
  for (const key of localKeys()) if (key.startsWith(from)) localStore.removeItem(key);
}
