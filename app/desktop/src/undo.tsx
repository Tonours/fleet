import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState, type PointerEvent, type ReactNode } from 'react';
import { command } from '#components/spaces';
import { Button } from '#components/ui/button';
import { composing } from './dialogue';
import { phone, useMedia } from './media';
import { behindModal } from './modal';
import { moving } from './motion';

/** What was just done, and what takes it back. */
interface Done {
  says: string;
  back: () => void;
  /** Nobody can take it back any more. */
  over: () => void;
}

/** Something that the owner has just done on a page, and can take back there. */
export interface Undoable {
  /** Names it: another one takes its place without coming in again. */
  of: string;
  says: string;
  /** Puts it back where it was. The button leaves first: the focus goes with what comes back. */
  act: () => void;
}

interface Told {
  key: number;
  says: string;
  done?: Done;
  /** What is left of its time, in milliseconds. */
  left: number;
}

interface Entry {
  can: (e: KeyboardEvent) => boolean;
  take: () => boolean;
}

const whole = 6000;
const textField = 'input:not([type=checkbox], [type=radio], [type=button], [type=submit], [type=reset]), textarea';
let count = 0;

/** What can be taken back right now, the last one done at the end. */
const stack: Entry[] = [];
let listening = false;

function isTextField(target: EventTarget | null) {
  return target instanceof HTMLElement && (target.matches(textField) || target.isContentEditable);
}

function inMenu(e: Event) {
  return e.target instanceof Element && !!e.target.closest('[role=menu]');
}

function remove(entry: Entry) {
  const at = stack.lastIndexOf(entry);
  if (at === -1) return;
  stack.splice(at, 1);
  if (!stack.length && listening) {
    document.removeEventListener('keydown', onKeyDown);
    listening = false;
  }
}

function onKeyDown(e: KeyboardEvent) {
  if (
    composing(e) ||
    e.defaultPrevented ||
    !(e.ctrlKey || e.metaKey) ||
    e.shiftKey ||
    e.altKey ||
    e.key.toLowerCase() !== 'z' ||
    isTextField(e.target)
  )
    return;
  for (let i = stack.length - 1; i >= 0; i--) {
    const entry = stack[i]!;
    if (!entry.can(e)) continue;
    /** Outside a field the browser would undo the last edit in a field that has lost focus. */
    e.preventDefault();
    /** One press takes one thing back: what was done before waits for the next one. */
    if (!e.repeat && entry.take()) remove(entry);
    return;
  }
}

function add(entry: Entry) {
  stack.push(entry);
  if (!listening) {
    document.addEventListener('keydown', onKeyDown);
    listening = true;
  }
}

/** Outside a field, the browser's native undo/redo would edit a field that has lost focus. */
if (typeof document !== 'undefined') {
  document.addEventListener(
    'beforeinput',
    (e) => {
      if (
        (e.inputType === 'historyUndo' || e.inputType === 'historyRedo') &&
        e.target instanceof Element &&
        (!document.activeElement || !e.target.contains(document.activeElement))
      )
        e.preventDefault();
    },
    true,
  );
}

/** Registers one undoable act in the window's shared stack while `token` is truthy. Changing `token` moves it to the top. */
function useUndoKey(token: unknown, can: (e: KeyboardEvent) => boolean, take: () => boolean) {
  const ready = useEffectEvent(can);
  const run = useEffectEvent(take);
  useLayoutEffect(() => {
    if (!token) return;
    const entry: Entry = { can: ready, take: run };
    add(entry);
    return () => remove(entry);
  }, [token]);
}

export type Undoes = ReturnType<typeof useUndo>;

/**
 * One place says what was just done, and offers to take it back as long as its line lasts. What is done next takes its
 * place: what came before stays done.
 */
export function useUndo(inModal = false) {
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
  const take = () => {
    const done = now.current?.done;
    if (!done) return false;
    tell({ key: ++count, says: 'Remis comme avant', left: 2600 });
    done.back();
    return true;
  };
  useUndoKey(told?.done ? told.key : undefined, (e) => (inModal || !behindModal(e)) && !inMenu(e), take);
  return {
    told,
    end,
    offer(done: Done) {
      now.current?.done?.over();
      tell({ key: ++count, says: done.says, done, left: whole });
    },
    /** Whether there was something to take back. */
    take,
  };
}

/** Its time goes by while it shows. It stops while one points at it, or has the focus on its act. */
function useTime(told: { left: number }, pauseable: boolean, end: () => void) {
  const [hand, point] = useState(false);
  const [focus, enter] = useState(false);
  /** The act leaves with the focus, and no event tells it. */
  if (!pauseable && focus) enter(false);
  const stays = pauseable && (hand || focus);
  const stop = useEffectEvent(end);
  useEffect(() => {
    if (stays) return;
    const since = performance.now();
    const clock = setTimeout(stop, Math.max(0, told.left));
    return () => {
      clearTimeout(clock);
      told.left -= performance.now() - since;
    };
  }, [told, stays]);
  return {
    'data-stays': stays || undefined,
    onPointerEnter: (e: PointerEvent) => e.pointerType !== 'touch' && point(true),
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
      {...useTime(told, !!told.done, end)}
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
    <div className="-my-1 flex flex-wrap items-center gap-x-3 text-base font-medium" {...useTime(told, !!told.done, end)}>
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

/**
 * The way back from what is done at once, on the page where it was done: six seconds, which stop while one points at it or
 * has the keyboard in it. It stands over the foot of its page and takes no room there. It stays drawn, empty, so that a
 * screen reader hears what comes in it. `Ctrl Z` presses it from anywhere but a field.
 */
export function UndoIn({
  done,
  over,
  shown,
}: {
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
    leaving.current?.cancel();
    over();
    done!.act();
  }
  useUndoKey(
    done?.of,
    (e) => shown && !behindModal(e) && !inMenu(e) && !!box.current?.getClientRects().length,
    () => {
      if (!done) return false;
      back();
      return true;
    },
  );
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

/** One undo at a time, in line with its own controls. Its six seconds run only while the hand and the keyboard are away. */
export function UndoLine({ children, undo, forget }: { children: ReactNode; undo: () => void; forget: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [time] = useState(() => ({ left: whole }));
  useLayoutEffect(() => {
    const timed = moving();
    if (timed) box.current!.animate([{ opacity: 0, translate: '0 8px' }, {}], timed('settle', 'out'));
  }, []);
  useUndoKey(
    true,
    (e) => !behindModal(e) && !inMenu(e) && !!box.current?.getClientRects().length,
    () => {
      undo();
      return true;
    },
  );
  return (
    <div ref={box} role="status" className="flex flex-wrap items-center gap-2 text-sm/5" {...useTime(time, true, forget)}>
      {children}
      <Button variant="outline" aria-keyshortcuts="Control+Z Meta+Z" onClick={undo}>
        Annuler{' '}
        <kbd aria-hidden className="font-sans phone:hidden">
          {command('Z')}
        </kbd>
      </Button>
    </div>
  );
}
