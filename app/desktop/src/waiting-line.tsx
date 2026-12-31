import { useLayoutEffect, useRef, useState, useSyncExternalStore, type ReactNode, type RefObject } from 'react';
import { StatusLabel } from '#components/status-label';
import { Turning } from '#components/turning';
import { Button, useLate, type Wait } from '#components/ui/button';
import { cn } from '#lib/utils';
import { failureOf, failures } from './board';
import { clearing } from './inView';

const unsure = 'Fleet l’a peut-être reçu. Le vérifier ne l’envoie pas une deuxième fois.';
/** In a question, « Fermer » says it. */
export const leave = ' Tu peux aller ailleurs.';
/** What is said of an act that says nothing better. */
export const silent = `Fleet n’a pas encore répondu.${leave}`;

/** What a receipt gives when Fleet has what left, and still works on it. */
export const underway = Symbol();

/** `failures` speaks of what is read. */
const sent: Record<string, string> = { unavailable: 'Fleet a échoué', rejected: 'Fleet l’a refusé' };
/** Why something did not reach Fleet, or was not done. */
export const whyNot = (error: unknown) => sent[String(error)] ?? failures[failureOf(error)];

/**
 * What a call gives, or the receipt that a check finds before it. The call has left when it comes here, and nothing
 * here sends it again. `told` is given what the act and its line say meanwhile, then nothing.
 */
export function until<T>(
  call: Promise<T>,
  { says = silent, receipt, told, certain = () => true }: {
    says?: string;
    /** What the reply would have said, when Fleet has what left at that hour. What only reads has none. */
    receipt?: (since: number) => Promise<T | typeof underway | undefined>;
    told: (wait?: Wait) => void;
    /** Whether this failure tells that Fleet did nothing. When it does not, the receipt is read before saying so. */
    certain?: (error: unknown) => boolean;
  },
): Promise<T> {
  const since = Date.now();
  return new Promise<T>((resolve, reject) => {
    let open = true;
    let lost: { error: unknown } | undefined;
    /** Its call is over, and what Fleet has could not be read. */
    let unknown = false;
    let doubt: string | undefined;
    let reads = 0;
    const tell = () => open && told({ since: unknown ? undefined : since, says, doubt, reading: reads > 0, check: receipt && (() => void check(receipt)) });
    const end = (settle: () => void) => {
      if (!open) return;
      open = false;
      told();
      settle();
    };
    async function check(receipt: (since: number) => Promise<T | typeof underway | undefined>) {
      /** What is read before the call was lost can be too early. */
      const over = lost;
      reads++;
      tell();
      const slow = setTimeout(() => {
        doubt = 'Fleet relit son reçu.';
        tell();
      }, 3000);
      try {
        const found = await receipt(since);
        if (found === underway) {
          unknown ||= !!lost;
          doubt = 'Fleet l’a reçu et y travaille encore. Rien ne part deux fois.';
        } else if (found !== undefined) end(() => resolve(found));
        else if (over) end(() => reject(over.error));
        else if (!lost) doubt = 'Fleet n’a encore rien reçu. L’envoi continue, rien ne part deux fois.';
      } catch (error) {
        unknown ||= !!lost;
        doubt = `${whyNot(error)}. ${unsure}`;
      } finally {
        clearTimeout(slow);
        reads--;
        tell();
      }
    }
    tell();
    call.then(
      (reply) => end(() => resolve(reply)),
      (error: unknown) => {
        if (!receipt || certain(error)) return end(() => reject(error));
        /** What Fleet has just received takes a moment to be on its record, and the connection one to come back. */
        setTimeout(() => {
          if (!open) return;
          lost = { error };
          void check(receipt);
        }, 1000);
      },
    );
  });
}

/** The whole seconds since then, up to `still` if they stopped. Who asks is drawn again at each one, and nothing around it. */
function useSeconds(since?: number, still = 0) {
  const gone = () => (since === undefined ? 0 : Math.max(0, (still || Date.now()) - since));
  const [seen, see] = useState(() => ({ since, seconds: Math.floor(gone() / 1000) }));
  useLayoutEffect(() => {
    if (since === undefined || still) return;
    /** Nothing was counted while its page was hidden. */
    see((was) => (was.since === since && was.seconds === Math.floor(gone() / 1000) ? was : { since, seconds: Math.floor(gone() / 1000) }));
    let timer: ReturnType<typeof setTimeout>;
    const next = () => {
      const second = Math.floor(gone() / 1000) + 1;
      timer = setTimeout(() => {
        /** A timer can come a moment before its second, or long after. */
        see({ since, seconds: Math.max(second, Math.floor(gone() / 1000)) });
        next();
      }, second * 1000 - gone());
    };
    next();
    return () => clearTimeout(timer);
  }, [since, still]);
  return seen.since === since ? seen.seconds : 0;
}

/** What is said of a wait, once it lasts. */
const saysOf = (wait: Wait | undefined, seconds: number) => wait && (wait.doubt ?? (seconds >= 15 && wait.check ? unsure : seconds >= 3 ? wait.says : undefined));

/** A screen reader is told what goes on, not each second of it. */
const Since = ({ seconds }: { seconds: number }) => (
  <span aria-hidden className="mr-2 inline-block min-w-[2em] whitespace-nowrap text-foreground tabular-nums">
    {seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min ${String(seconds % 60).padStart(2, '0')}`}
  </span>
);

/** How many questions stand over the page, since when, and the button of the last one. */
let questions = 0;
let stood = 0;
let asker: Element | null = null;
const lines = new Set<() => void>();
const watch = (line: () => void) => {
  lines.add(line);
  return () => void lines.delete(line);
};
const useStill = () => useSyncExternalStore(watch, () => stood);
function useKept<T>(now: T, still: number) {
  const [before, keep] = useState(now);
  if (!still && before !== now) keep(now);
  return still ? before : now;
}
/** What a page says of its acts. Behind a question, which says it itself, it stays as it was. */
export const useBehind = <T,>(now: T) => useKept(now, useStill());

/** In a question: as long as it stands, what the page behind it says stays as it was. */
export function useStands(open: boolean, button: RefObject<Element | null>) {
  useLayoutEffect(() => {
    if (!open) return;
    asker = button.current;
    const count = (by: number) => {
      questions += by;
      stood = questions && (stood || Date.now());
      for (const line of lines) line();
    };
    count(1);
    return () => count(-1);
  }, [open]);
}

/**
 * A line that comes over the act that was pressed, or leaves, takes its room from what is above them: the page goes along
 * by as much as the act moved, if it can, and the act stays under the finger. It stops where the line would go out of sight.
 */
function useStays(line: RefObject<HTMLElement | null>) {
  /** Where the act stood, in its row and on the screen. */
  const last = useRef<{ under: number; top: number; bottom: number }>(undefined);
  useLayoutEffect(() => {
    const row = line.current!.parentElement!;
    const was = last.current;
    last.current = undefined;
    /** The one that was pressed. A question that has just left has not given it the focus back. */
    const act = [document.activeElement, asker].find((one) => row.contains(one));
    const page = row.closest<HTMLElement>('.scroller, [data-part=dialog-body]');
    if (!act || !page) return;
    const stands = () => {
      const { top, bottom } = act.getBoundingClientRect();
      return { under: top - row.getBoundingClientRect().top, top, bottom };
    };
    const { under, top } = stands();
    if (was && was.under !== under) {
      const view = clearing(page);
      const room = Math.max(0, line.current!.getBoundingClientRect().top - view.top);
      /** What is pinned at the foot of the page stops there, and moves by less than what came over it. */
      const by = top > was.top ? under - was.under : top - was.top;
      if (was.bottom > view.top && was.top < view.bottom) page.scrollTop += Math.min(by, room);
    }
    const note = () => void (last.current = stands());
    note();
    page.addEventListener('scroll', note, { passive: true });
    return () => page.removeEventListener('scroll', note);
  });
}

/**
 * A question stands in the middle of a wide window: what comes in its row would move its acts by half as much. It goes
 * along, as far as the window has room, and they stay where they were without the line.
 */
function useHolds(line: RefObject<HTMLElement | null>) {
  const stood = useRef(0);
  useLayoutEffect(() => {
    const row = line.current!.parentElement!;
    const box = row.closest<HTMLElement>('[role=alertdialog]');
    const act = row.querySelector('button');
    if (!box || !act) return;
    const { top, marginTop } = getComputedStyle(box);
    const room = parseFloat(marginTop);
    const stands = parseFloat(top) + room + act.getBoundingClientRect().top - box.getBoundingClientRect().top;
    if (!line.current!.offsetHeight) stood.current = stands;
    box.style.setProperty('--held', `${Math.min(room, Math.max(-room, stood.current - stands))}px`);
  });
}

/**
 * Beside an act: what it waits for, once that lasts, and why it did not leave, in the place of its hint. It ends the row
 * of the act, and stands over it on a phone, unless the keyboard leaves no room there.
 */
export function WaitingLine(now: { wait?: Wait; problem?: string; className?: string; children?: ReactNode; /** It stands in a question. */ asks?: boolean }) {
  const line = useRef<HTMLDivElement>(null);
  /** The question says all this itself, and nothing moves behind it. */
  const stands = useStill();
  const still = now.asks ? 0 : stands;
  const { wait, problem, className, children } = useKept(now, still);
  const seconds = useSeconds(wait?.since, still);
  const says = saysOf(wait, seconds);
  /** Its call is over: it did not leave, or nobody knows. */
  const over = problem ?? (wait?.since === undefined ? says : undefined);
  useStays(line);
  useHolds(line);
  return (
    <>
      {!over && !says && children}
      <div
        key={over ? 'over' : 'wait'}
        ref={line}
        role={over ? 'alert' : 'status'}
        data-part="waiting-line"
        className={cn('-my-1 flex min-w-0 flex-[1_1_15rem] items-baseline self-center text-sm/5 text-pretty text-muted-foreground empty:hidden phone:-order-1 phone:my-0 phone:basis-full thin:order-none thin:basis-60', className)}
      >
        {over ? (
          <StatusLabel as="p" tone={problem ? 'destructive' : 'warning'} className="m-0 pl-[calc(1.1em+0.5rem)] -indent-[calc(1.1em+0.5rem)] whitespace-pre-line">
            {over}
          </StatusLabel>
        ) : (
          says && (
            <>
              <Since seconds={seconds} />
              <span>{says}</span>
            </>
          )
        )}
      </div>
    </>
  );
}

/** Where no act says it: under a message that leaves, or in the place of what is read. */
export function Leaving({ wait, children = 'Envoi…' }: { wait?: Wait; children?: ReactNode }) {
  const late = useLate(true);
  const seconds = useSeconds(wait?.since, useStill());
  const says = saysOf(wait, seconds);
  return (
    <>
      {late && <Turning className="mr-2 inline align-[-0.15em]" />}
      {says ? (
        <>
          <Since seconds={seconds} />
          {says}
        </>
      ) : (
        children
      )}
      {wait?.check && seconds >= 15 && (
        <>
          {' '}
          <Button variant="link" className="border-0 p-0 text-foreground pointer-coarse:-my-3" wait={wait}>
            Vérifier l’envoi
          </Button>
        </>
      )}
    </>
  );
}
