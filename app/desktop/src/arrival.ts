import { useLayoutEffect, useRef, type MouseEvent, type PointerEvent, type RefObject } from 'react';

/**
 * What takes the place of something else by itself hears no press that began in its first 300 ms, nor the Enter key before
 * 400: they were for what stood there. A tap is told once the finger has gone, so its start counts. `data-awake` says that
 * it hears both. `shows` is what shows there, undefined before it is read, and `comes` whether something else stood there
 * before it. Gives what hears the presses first.
 */
export function useArrival(card: RefObject<HTMLElement | null>, shows: unknown, comes: boolean) {
  const takesPlace = useRef(comes);
  const came = useRef(-Infinity);
  /** When the press on its way began. It is unknown when that was on something else. */
  const began = useRef<number>(undefined);
  useLayoutEffect(() => {
    const page = card.current;
    if (!page) return;
    const wake = () => void (page.dataset.awake = '');
    if (!takesPlace.current) {
      takesPlace.current = shows !== undefined;
      return wake();
    }
    came.current = performance.now();
    delete page.dataset.awake;
    const timer = setTimeout(wake, 400);
    return () => clearTimeout(timer);
  }, [shows]);
  return {
    onPointerDownCapture: (e: PointerEvent) => void (began.current = e.timeStamp),
    onClickCapture: (e: MouseEvent) => {
      const start = began.current ?? e.timeStamp;
      began.current = undefined;
      if (!e.detail || start - came.current > 300) return;
      e.preventDefault();
      e.stopPropagation();
    },
  };
}
