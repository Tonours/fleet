import { createContext, useContext, useSyncExternalStore } from 'react';

// Private details can change between two identical public snapshots.
export function createClock() {
  let tick = { at: '' };
  const listeners = new Set<() => void>();
  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    read: () => tick,
    publish(value: string) {
      tick = { at: value };
      for (const listener of listeners) listener();
    },
  };
}

export const PollClock = createContext(createClock());

const idle = () => () => {};

export function usePoll(active = true) {
  const clock = useContext(PollClock);
  return useSyncExternalStore(active ? clock.subscribe : idle, clock.read);
}
