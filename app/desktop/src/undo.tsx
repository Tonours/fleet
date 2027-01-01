import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { command } from '#components/spaces';
import { Button } from '#components/ui/button';
import { phone, useMedia } from './media';
import { moving } from './motion';
import { useLatest } from './takes';

/** What was just done, and what takes it back. */
interface Done {
  says: string;
  back: () => void;
  /** Nobody can take it back any more. */
  over: () => void;
}

interface Told {
  key: number;
  says: string;
  done?: Done;
  /** What is left of its time, in milliseconds. */
  left: number;
}

const whole = 6000;
let count = 0;

export type Undoes = ReturnType<typeof useUndo>;

/**
 * One place says what was just done, and offers to take it back as long as its line lasts. What is done next takes its
 * place: what came before stays done.
 */
export function useUndo() {
  const now = useRef<Told>(undefined);
  const [told, show] = useState<Told>();
  const tell = (next?: Told) => {
    now.current = next;
    show(next);
  };
  const end = () => {
    now.current?.done?.over();
    tell();
  };
  const latest = useLatest(told?.done);
  return {
    told,
    latest,
    end,
    offer(done: Done) {
      now.current?.done?.over();
      tell({ key: ++count, says: done.says, done, left: whole });
    },
    /** Whether there was something to take back. */
    take() {
      const done = now.current?.done;
      if (!done) return false;
      tell({ key: ++count, says: 'Remis comme avant', left: 2600 });
      done.back();
      return true;
    },
  };
}

/** Its time goes by while it shows. It stops while one points at it, or has the focus on its act. */
function useTime(told: Told, end: () => void) {
  const [hand, point] = useState(false);
  const [focus, enter] = useState(false);
  /** The act leaves with the focus, and no event tells it. */
  if (!told.done && focus) enter(false);
  const stays = !!told.done && (hand || focus);
  useEffect(() => {
    if (stays) return;
    const since = performance.now();
    const clock = setTimeout(end, told.left);
    return () => {
      clearTimeout(clock);
      told.left -= performance.now() - since;
    };
  }, [told, stays]);
  return {
    'data-stays': stays || undefined,
    onPointerEnter: () => point(true),
    onPointerLeave: () => point(false),
    onFocus: () => enter(true),
    onBlur: () => enter(false),
  };
}

/** What is left of its time. One that shows elsewhere from here on goes on from where it was. */
function Line({ left }: { left: number }) {
  const [animationDelay] = useState(`${left - whole}ms`);
  return <i aria-hidden data-part="time" style={{ animationDelay }} />;
}

/** It fades where it stood: what stays is a picture of it, which nothing reads. */
function fades(el: HTMLElement | null) {
  return () => {
    const timed = moving();
    if (!el || !timed) return;
    const left = el.cloneNode(true) as HTMLElement;
    const { top, left: x, width } = el.getBoundingClientRect();
    left.inert = true;
    left.ariaHidden = 'true';
    Object.assign(left.style, { position: 'fixed', top: `${top}px`, left: `${x}px`, width: `${width}px`, animation: 'none' });
    el.parentElement?.append(left);
    void left.animate([{}, { opacity: 0 }], timed('leave', 'in')).finished.finally(() => left.remove());
  };
}

function Offer({ told, undo: { take, end } }: { told: Told; undo: Undoes }) {
  const thumb = useMedia(phone);
  return (
    <div
      ref={fades}
      className="arrive pointer-events-auto relative flex max-w-full items-center gap-3.5 overflow-hidden rounded-md bg-foreground px-4 py-2.25 text-sm/5 text-balance wrap-anywhere text-background [--from:0.5rem] [--press:var(--press-main)] has-[button]:py-1.25 has-[button]:pr-1.5 phone:has-[button]:py-0.25 phone:has-[button]:pr-0.5"
      {...useTime(told, end)}
      onMouseDown={(e) => e.preventDefault()}
    >
      <span>{told.says}</span>
      {told.done && (
        <>
          <Button
            variant="ghost"
            aria-keyshortcuts="Control+Z Meta+Z"
            className="h-7 shrink-0 rounded-sm border-0 bg-background/14 px-2.5 py-0 text-background outline-background -outline-offset-2 hover:bg-background/24 hover:text-background phone:h-11 phone:rounded-md phone:border-4 phone:bg-clip-padding phone:px-3.5"
            onClick={take}
          >
            Annuler
            {!thumb && (
              <span aria-hidden className="font-normal opacity-72">
                {command('Z')}
              </span>
            )}
          </Button>
          <Line key={told.key} left={told.left} />
        </>
      )}
    </div>
  );
}

/** Keeps it over what stands at the foot of its column, and beside a foot that has a column of its own. */
function clears(area: HTMLElement) {
  const frame = area.parentElement!;
  const met = new Set<Element>();
  const sizes = new ResizeObserver(() => look());
  function look() {
    const room = area.getBoundingClientRect();
    let [low, aside] = [0, 0];
    for (const foot of frame.querySelectorAll('.foot, .bottom-0')) {
      if (area.contains(foot)) continue;
      if (!met.has(foot)) {
        met.add(foot);
        sizes.observe(foot);
      }
      const { left, right, top, height } = foot.getBoundingClientRect();
      if (!height || right <= room.left || left >= room.right || getComputedStyle(foot).visibility === 'hidden') continue;
      if (left > room.left + room.width / 4) aside = Math.max(aside, room.right - left);
      else low = Math.max(low, room.bottom - top);
    }
    area.style.setProperty('--low', `${Math.min(low, room.height / 2)}px`);
    area.style.setProperty('--aside', `${aside}px`);
  }
  const changes = new MutationObserver(look);
  sizes.observe(area);
  changes.observe(frame, { childList: true, subtree: true });
  /** In a low window nothing is pinned: the foot goes by with its page. */
  frame.addEventListener('scroll', look, { capture: true, passive: true });
  look();
  return () => {
    sizes.disconnect();
    changes.disconnect();
    frame.removeEventListener('scroll', look, true);
  };
}

/** Over the page, at its foot. It hides neither a field nor an act that stands there. */
export function Undo({ undo, off }: { undo: Undoes; off: boolean }) {
  const area = useRef<HTMLDivElement>(null);
  const told = off ? undefined : undo.told;
  useLayoutEffect(() => (told ? clears(area.current!) : undefined), [!told]);
  return (
    <div ref={area} role="status" data-part="undo">
      {told && <Offer told={told} undo={undo} />}
    </div>
  );
}

function Short({ told, says, undo: { take, end } }: { told: Told; says: string; undo: Undoes }) {
  return (
    <div className="-my-1 flex flex-wrap items-center gap-x-3 text-base font-medium" {...useTime(told, end)}>
      {told.done ? says : told.says}
      {told.done && (
        <Button variant="outline" onClick={take}>
          Annuler
        </Button>
      )}
    </div>
  );
}

/** The same at the head of a list that stands over the page, in fewer words. */
export const UndoHere = ({ undo, says }: { undo: Undoes; says: string }) => (
  <div role="status" className="empty:hidden">
    {undo.told && <Short told={undo.told} says={says} undo={undo} />}
  </div>
);
