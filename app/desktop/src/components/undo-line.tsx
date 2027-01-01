import { useEffect, useEffectEvent, useLayoutEffect, useRef, type ReactNode } from 'react';
import { moving } from '../motion';
import { useLatest } from '../takes';
import { Button } from './ui/button';

/** One undo at a time. Its six seconds run only while the hand and the keyboard are away. */
export function Notice({ children, undo, forget }: { children: ReactNode; undo: () => void; forget: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const timed = moving();
    if (timed) box.current!.animate([{ opacity: 0, translate: '0 8px' }, {}], timed('settle', 'out'));
  }, []);
  const restore = useEffectEvent(undo);
  const latest = useLatest(true);
  useEffect(() => {
    const el = box.current!;
    let left = 6000;
    let since: number | undefined;
    let timer: ReturnType<typeof setTimeout>;
    const run = () => {
      if ((matchMedia('(hover: hover)').matches && el.matches(':hover')) || el.matches(':focus-within')) {
        if (since !== undefined) left -= performance.now() - since;
        clearTimeout(timer);
        since = undefined;
      } else if (since === undefined) {
        since = performance.now();
        timer = setTimeout(forget, left);
      }
    };
    const key = (e: KeyboardEvent) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== 'z' || e.defaultPrevented || !latest()) return;
      if (
        !el.getClientRects().length ||
        !(e.target instanceof HTMLElement) ||
        e.target.closest('input, textarea, [contenteditable], [role=dialog], [role=menu]')
      )
        return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (!e.repeat) restore();
    };
    const events = ['pointerenter', 'pointerleave', 'focusin', 'focusout'];
    for (const event of events) el.addEventListener(event, run);
    document.addEventListener('keydown', key);
    run();
    return () => {
      clearTimeout(timer);
      for (const event of events) el.removeEventListener(event, run);
      document.removeEventListener('keydown', key);
    };
  }, []);
  return (
    <div ref={box} role="status" className="flex flex-wrap items-center gap-2 text-sm/5">
      {children}
      <Button variant="outline" onClick={undo}>
        Annuler{' '}
        <kbd aria-hidden className="font-sans phone:hidden">
          {/Mac|iP/.test(navigator.userAgent) ? '⌘' : 'Ctrl+'}Z
        </kbd>
      </Button>
    </div>
  );
}
