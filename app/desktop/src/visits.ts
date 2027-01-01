import { useEffect, useEffectEvent, useState } from 'react';
import { localStore } from './localKeys';

/** The app opens again for an owner who left it for 30 minutes. */
const isBack = (left: number, now: number) => now - left >= 30 * 60_000;

const opened = 'fleet:opened';

function lastOpened() {
  try {
    return localStorage.getItem(opened);
  } catch {
    return null;
  }
}

/**
 * A visit starts when the app opens and when the owner is back. `before` is the one before on this device:
 * without storage, the app says hello each time.
 */
export function useVisit(now: string, back: () => void) {
  const [visit, start] = useState(() => ({ count: 1, before: lastOpened() }));
  useEffect(() => {
    try {
      localStore.setItem(opened, now);
    } catch {}
  }, [visit]);
  const returned = useEffectEvent(() => {
    start(({ count }) => ({ count: count + 1, before: lastOpened() }));
    back();
  });
  useEffect(() => {
    let left: number | undefined;
    const leave = () => {
      left ??= Date.now();
    };
    const come = () => {
      if (left !== undefined && isBack(left, Date.now())) returned();
      left = undefined;
    };
    const show = () => (document.hidden ? leave() : come());
    window.addEventListener('blur', leave);
    window.addEventListener('focus', come);
    document.addEventListener('visibilitychange', show);
    return () => {
      window.removeEventListener('blur', leave);
      window.removeEventListener('focus', come);
      document.removeEventListener('visibilitychange', show);
    };
  }, []);
  return visit;
}
