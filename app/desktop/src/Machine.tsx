import { CircleAlert } from 'lucide-react';
import { useId, useMemo, useRef, useState, type ReactNode, type Ref, type RefObject } from 'react';
import { Go } from '#components/request';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import type { ObservedAgent } from './agents';
import {
  dated,
  dateLabel,
  failures,
  guidance,
  isSilent,
  machines,
  observed,
  sourceName,
  type Failure,
  type Snapshot,
  type SourceFreshness,
  type Target,
} from './board';
import { many, Rows, useHand, useMoves, useRowMenu, useRows, useStill } from './Day';
import type { WorkActs } from './FactoryLine';
import { LineAct } from './ListSection';
import { usePoll } from './pollClock';
import { holding, onMachine, type Day, type Work } from './works';

/** How old each reading of a machine is, then what the last one leaves out. */
export function Readings({ board, error, freshness, works = 0 }: {
  board: Snapshot;
  error: Failure | null;
  freshness: SourceFreshness;
  /** How many works show over it, null when some can lack. */
  works?: number | null;
}) {
  const { at } = usePoll();
  const hour = (value: string) => (
    <time dateTime={value} className="text-inherit">
      {dateLabel(value, new Date().toISOString(), undefined, true)}
    </time>
  );
  const row = 'flex flex-wrap items-baseline justify-between gap-x-4 py-1';
  const whole = board.paused
    ? 'État relevé pendant la pause.'
    : works === null || freshness.staleSources.length
      ? ''
      : freshness.confirmedIdle && !works
        ? 'Repos confirmé · toutes les sources sont à jour et aucune décision ni vérification n’est en attente.'
        : 'Relevé complet.';
  const says = freshness.partialReasons.join(' ') || (error ? '' : whole);
  return (
    <>
      <ul className="max-w-105 pt-1">
        <li className={row}>
          <span className="font-medium">Travaux et agents</span>
          <span className="text-muted-foreground">{hour(at)}</span>
        </li>
        {board.sources.map((source) => (
          <li key={source.name} className={row}>
            <span className="font-medium">{sourceName(source)}</span>
            {!observed(source) ? (
              <StatusLabel tone="warning">aucune lecture</StatusLabel>
            ) : source.stale ? (
              <StatusLabel tone="warning">{hour(source.readAt!)}, plus rien depuis</StatusLabel>
            ) : (
              <span className="text-muted-foreground">{hour(source.readAt!)}</span>
            )}
          </li>
        ))}
      </ul>
      {says && <p>{says}</p>}
    </>
  );
}

/**
 * The page of a machine: whether it answers, what it works on, what is stuck there, and how old each of its readings is.
 * Once it gives no sign any more, what it last said stays, with its hour and what to do.
 */
export function Machine({ target, board, error, freshness, day, agents, acts, skew, reading, whole, visit, unfolded, heading, strip, run, notes, lists, kept, retry, open, create, write, shown = true, hidden }: {
  target: Target;
  board: Snapshot;
  /** Why it could not be read again. */
  error: Failure | null;
  freshness: SourceFreshness;
  day: Day;
  agents: readonly ObservedAgent[];
  acts: WorkActs;
  /** The hour of the daemon, against the one of this window. */
  skew: number;
  /** The orders are still on their way: the works are not all there yet. */
  reading: boolean;
  /** Every order was read, or this Fleet has none. One that refuses them to this window is not said at rest. */
  whole: boolean;
  /** Counts the visits: another one starts without a hand on the list. */
  visit: number;
  /** What the owner unfolded, kept while another page shows. */
  unfolded: RefObject<readonly string[]>;
  heading?: Ref<HTMLHeadingElement>;
  /** What stops Fleet there while it answers. */
  strip?: ReactNode;
  /** What the owner can run there. */
  run?: ReactNode;
  /** What is missing from the works. */
  notes?: ReactNode;
  /** The private lists, each a section. */
  lists?: ReactNode;
  /** A draft of the owner waits here. */
  kept: boolean;
  retry: () => unknown;
  open: (work: Work) => void;
  /** Writes a new work. */
  create?: () => void;
  /** Goes to the field for the Chief. */
  write?: () => void;
  /** False while hidden or peeking behind a back gesture. */
  shown?: boolean;
  /** Hidden while kept mounted in `<Activity mode="hidden">`. */
  hidden?: boolean;
}) {
  const { at } = usePoll();
  const adviceTellsRetry = error === 'unavailable' || error === 'locked';
  const page = useRef<HTMLElement>(null);
  const over = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const first = useRef<HTMLElement>(null);
  const ghosts = useRef<HTMLDivElement>(null);
  const again = useRef<HTMLButtonElement>(null);
  const names = useId();
  const hand = useHand(visit);
  /** A pointer or a finger on a private list. It stays under it, while the works and the list over it go on. */
  const other = useHand(visit);
  const [aimed, aim] = useState<HTMLElement | null>(null);
  const { onPointerMove, onPointerLeave, onTouchStart } = other.list;
  const now = useMemo(() => onMachine(day, agents), [day, agents]);
  const [drawn, draw] = useState(now);
  if (!hand.on && drawn !== now) draw(now);
  const [all, unfold] = useState(unfolded.current.includes('machine'));
  /** The works after the first ones were asked for, or one of them was opened: it is still there on the way back. */
  const spread = () => {
    unfolded.current = [...unfolded.current, 'machine'];
    unfold(true);
  };
  /** What came since the hand did goes after the rows that were there: none moves. */
  const { going: rows, came } = hand.on ? holding(drawn, now) : { ...now, came: [] };
  const works = [...rows, ...came];
  useStill(hand.on && !other.on, page, over, list);
  useStill(other.on && aimed, page, first, list, { current: aimed });
  useMoves(list, ghosts, new Set(works.map(({ key }) => key)));
  const press = (work: Work) => {
    if (!all && works.findIndex(({ key }) => key === work.key) >= many) spread();
    open(work);
  };
  const row = useRowMenu(works, hand, press, acts, shown);
  const walk = useRows(page);
  return (
    <section
      ref={page}
      aria-labelledby={names}
      data-part="machine"
      data-hand={hand.on || other.on || undefined}
      data-kept-hidden={hidden || undefined}
      inert={!shown || undefined}
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
      {...walk}
    >
      {strip && <div data-part="strip">{strip}</div>}
      <div ref={over} data-part="health" className="group/decision">
        <header>
          <p className="fact">
            <span className="flex flex-wrap gap-x-4">
              Machine
              {!error && (
                <LineAct during="Lecture…" onClick={retry}>
                  Lire à nouveau
                </LineAct>
              )}
            </span>
          </p>
          <h1
            ref={heading}
            id={names}
            tabIndex={-1}
            data-enter={error && ''}
            className="outline-none"
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || !(error || write)) return;
              e.preventDefault();
              if (error) again.current?.click();
              else write?.();
            }}
          >
            {machines[target]}
          </h1>
        </header>
        {error ? (
          <>
            <div data-part="strip">
              <p role="status" className="font-medium text-warning">
                <CircleAlert aria-hidden className="mr-2 inline size-4 align-[-0.2em]" />
                {isSilent(error) ? 'Ne répond plus' : failures[error]} {dated('depuis', at, new Date().toISOString())}
              </p>
              <p>
                {isSilent(error)
                  ? 'Ses agents continuent peut-être. Ce que tu lis ici date de sa dernière réponse.'
                  : 'Ce que tu lis ici date de son dernier relevé.'}
              </p>
              <p>
                {guidance(error, target)}
                {kept && <span data-part="draft-preserved"> Ton brouillon est gardé.</span>}
              </p>
              {run}
            </div>
            <div className="mt-3.5 flex flex-wrap items-center gap-x-4 gap-y-2">
              <Go ref={again} able during="Nouvel essai…" onClick={retry}>
                Réessayer
              </Go>
              {!adviceTellsRetry && <span className="text-muted-foreground">Sinon, nouvel essai automatique.</span>}
            </div>
          </>
        ) : (
          <p>{board.paused ? 'Fleet répond. Pendant la pause, vérifie l’heure de chaque lecture.' : 'Fleet répond.'}</p>
        )}
      </div>
      <div ref={list} data-part="works">
        <section ref={first} data-group="going" aria-labelledby={names + 'works'} {...hand.list}>
          <h2 id={names + 'works'}>Travaux</h2>
          <div className="min-w-0">
            {reading ? (
              <div aria-hidden data-part="ghost">
                {Array.from({ length: 3 }, (_, i) => <i key={i} />)}
              </div>
            ) : works.length ? (
              <Rows
                works={works}
                most={many}
                all={all || rows.length <= many + 1}
                unfold={spread}
                skew={skew}
                offline={!!error}
                row={row}
                press={press}
              />
            ) : (
              <p>
                Aucun travail dans ce relevé.{' '}
                {create && (
                  <Button variant="link" className="border-0 p-0 phone:min-h-11" onClick={create}>
                    En lancer un
                  </Button>
                )}
              </p>
            )}
            {notes}
          </div>
        </section>
        <div
          data-part="lists"
          onPointerOver={({ target }) => aim((target as Element).closest<HTMLElement>('[data-part=lists] > section'))}
          {...{ onPointerMove, onPointerLeave, onTouchStart }}
        >
          {lists}
        </div>
        <section aria-labelledby={names + 'readings'}>
          <h2 id={names + 'readings'}>Lectures</h2>
          <div className="min-w-0">
            <Readings board={board} error={error} freshness={freshness} works={whole ? works.length : null} />
          </div>
        </section>
        <div ref={ghosts} aria-hidden inert className="pointer-events-none absolute inset-0" />
      </div>
      {row.menu}
    </section>
  );
}
