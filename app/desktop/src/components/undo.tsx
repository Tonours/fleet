import { useEffect, useEffectEvent, useLayoutEffect, useRef } from 'react';
import { command } from '#components/spaces';
import { Button } from '#components/ui/button';
import { behindModal } from '../modal';
import { moving } from '../motion';
import { useLatest } from '../takes';

/** Something that the owner has just done, and can take back. */
export interface Undoable {
  /** Names it: another one takes its place without coming in again. */
  of: string;
  says: string;
  /** Puts it back where it was. The button leaves first: the focus goes with what comes back. */
  act: () => void;
}

/**
 * The way back from what is done at once, on the page where it was done: six seconds, which stop while one points at it or
 * has the keyboard in it. It stands over the foot of its page and takes no room there. It stays drawn, empty, so that a
 * screen reader hears what comes in it. `Ctrl Z` presses it from anywhere but a field.
 */
export function Undo({ done, over, shown }: {
  done?: Undoable;
  /** Nothing is offered any more. */
  over: () => void;
  /** Its page is on screen. */
  shown: boolean;
}) {
  const box = useRef<HTMLDivElement>(null);
  const leaving = useRef<Animation>(undefined);
  useLayoutEffect(() => leaving.current?.cancel(), [done?.of]);
  const gone = useEffectEvent(over);
  useEffect(() => () => gone(), []);
  function fade() {
    const timed = moving();
    if (!timed) return over();
    leaving.current = box.current!.animate([{}, { opacity: 0 }], { ...timed('leave', 'in'), fill: 'forwards' });
    leaving.current.onfinish = over;
  }
  function back() {
    over();
    done!.act();
  }
  const latest = useLatest(shown && done?.of);
  const key = useEffectEvent((e: KeyboardEvent) => {
    if (!shown || e.key.toLowerCase() !== 'z' || e.shiftKey || e.altKey || !(e.ctrlKey || e.metaKey)) return;
    if (e.defaultPrevented || behindModal(e) || (e.target instanceof Element && e.target.closest('input, textarea, [contenteditable=true]'))) return;
    /** Outside a field the browser would undo the last edit in a field that has lost focus. */
    e.preventDefault();
    if (!done || !latest()) return;
    /** One press takes one thing back: what was done before waits for the next one. */
    e.stopImmediatePropagation();
    if (!e.repeat) back();
  });
  useLayoutEffect(() => {
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, []);
  return (
    <div aria-live="polite" className="undo">
      {done && (
        <div ref={box}>
          <span>{done.says}</span>
          <Button variant="ghost" aria-keyshortcuts="Control+Z Meta+Z" onClick={back}>
            Annuler
            <kbd aria-hidden className="font-sans font-normal opacity-70 phone:hidden">
              {command('Z')}
            </kbd>
          </Button>
          <i key={done.of} aria-hidden onAnimationEnd={fade} />
        </div>
      )}
    </div>
  );
}
