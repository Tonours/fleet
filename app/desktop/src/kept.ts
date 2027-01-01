import { useSyncExternalStore } from 'react';
import { readTabs, writeTabs, type Tabs } from './inHand';
import { localKeys, localStore } from './localKeys';
import { host } from './phone';

/** Who draws a value that several parts of the page share. `useOf` draws again for what it takes of it alone. */
function watched<T>(get: () => T) {
  const watchers = new Set<() => void>();
  const watch = (watcher: () => void) => {
    watchers.add(watcher);
    return () => watchers.delete(watcher);
  };
  return {
    watch,
    tell: () => watchers.forEach((watcher) => watcher()),
    use: () => useSyncExternalStore(watch, get),
    useOf: <P>(of: (value: T) => P) => useSyncExternalStore(watch, () => of(get())),
  };
}

/** The same value for all the page, until the app closes. */
export function shared<T>(value: T) {
  const get = () => value;
  const { tell, use, useOf } = watched(get);
  return {
    get,
    set(next: T) {
      value = next;
      tell();
    },
    use,
    useOf,
  };
}

const stores = new Map<string, Set<(text: string | null) => void>>();
if (typeof window !== 'undefined')
  window.addEventListener('storage', ({ key, newValue, storageArea }) => {
    if (storageArea && storageArea !== localStorage) return;
    if (key === null) for (const set of stores.values()) set.forEach((hear) => hear(null));
    else stores.get(key)?.forEach((hear) => hear(newValue));
  });

/** A choice of this machine. Writing `null` takes it back. */
export function saved<T>(name: string, read: (text: string | null) => T, write: (value: T) => string | null) {
  /** With the text that this device had of it then. */
  let held: { value: T; text?: string | null } | undefined;
  let refused = false;
  function stored() {
    try {
      const text = localStorage.getItem(name);
      return { value: read(text), text };
    } catch {
      return { value: read(null) };
    }
  }
  const get = () => (held ??= stored()).value;
  const { watch, tell, use, useOf } = watched(get);
  const hear = (text: string | null) => {
    if (held && held.text === text) return;
    try {
      held = { value: read(text), text };
    } catch {
      held = { value: read(null) };
    }
    refused = false;
    tell();
  };
  let set = stores.get(name);
  if (!set) stores.set(name, (set = new Set()));
  set.add(hear);
  const store = {
    watch,
    get,
    set(value: T) {
      const was = held?.text;
      held = { value, text: was };
      refused = false;
      try {
        const text = write(value);
        if (text === null) localStore.removeItem(name);
        else localStore.setItem(name, text);
        held.text = text;
      } catch {
        // Refused or full storage: the choice still holds until the app closes.
        refused = true;
      }
      tell();
    },
    /** Changes what is stored now: another window can have written since. What cannot be read is not written over. */
    change(by: (value: T) => T) {
      let now: T;
      try {
        const text = localStorage.getItem(name);
        now = held && held.text === text ? held.value : read(text);
      } catch {
        held = { ...held, value: by(get()) };
        refused = true;
        return tell();
      }
      store.set(by(now));
    },
    /** Whether this machine has not kept the last one. */
    refused: () => refused,
    use,
    useOf,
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
