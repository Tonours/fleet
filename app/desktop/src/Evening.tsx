import { useId, useMemo, useRef, useState, type ReactNode, type Ref, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { Go } from '#components/request';
import { StatusMark } from '#components/status-label';
import { Button, firstClick, useFalls } from '#components/ui/button';
import { dateLabel, dayAndHour } from './board';
import { many, Rows, useHand, useMoves, useRowMenu, useRows, useStill } from './Day';
import type { Scope } from './desktop';
import type { OrderRow } from './factory';
import { useAct, type WorkActs } from './FactoryLine';
import { objections, stateOf } from './flow';
import { doneToday, eveningAct, eveningTitle, willHalt } from './leave';
import { Since } from './OrderFlow';
import { usePoll } from './pollClock';
import { Ring } from './Ring';
import { WaitingLine } from './waiting-line';
import { haltOf, holding, worksIn, worksOf, type Day, type Held, type Kept, type Mine, type Work } from './works';

interface Props {
  scope: Scope;
  day: Day;
  acts: WorkActs;
  closed: readonly OrderRow[];
  hasMoreClosed: boolean;
  skew: number;
  offline: boolean;
  reading: boolean;
  whole: boolean;
  visit: number;
  unfolded: RefObject<readonly string[]>;
  heading: Ref<HTMLHeadingElement>;
  strip?: ReactNode;
  notes?: ReactNode;
  open: (work: Work) => void;
  openOrder: (id: string) => void;
  repair: () => void;
  openFinished?: () => void;
  write?: () => void;
}

const canRetryOrder = (scope: Scope, order: OrderRow | undefined, offline: boolean) =>
  !!order &&
  !offline &&
  !scope.board.paused &&
  !!scope.board.desktop.lines &&
  order.closedAt === null &&
  order.who === 'owner' &&
  objections(order) === 0 &&
  !!order.hold?.includes('`fleet order retry ');

/** Direct retry button wired to `useAct` so it shares cross-page receipts, never double-sends, and shows wait/failure inline. */
function RetryButton({
  scope,
  order,
  offline,
  acted,
  primary,
  onStart,
}: {
  scope: Scope;
  order: OrderRow;
  offline: boolean;
  acted: () => void;
  primary: boolean;
  onStart: () => void;
}) {
  const { busy, wait, problem, send } = useAct(scope, acted, { row: order, listed: order, label: () => 'Relancer' });
  const off = offline || scope.board.paused || busy || !!wait;
  return (
    <div className="flex flex-col items-end gap-1.5 max-[30rem]:items-stretch">
      <Button
        variant={primary ? 'default' : 'outline'}
        data-item
        atOnce
        disabled={off}
        waiting={busy && 'Relance…'}
        wait={wait}
        onClick={firstClick(() => {
          onStart();
          void send({ act: 'retry', id: order.id });
        })}
      >
        Relancer
      </Button>
      <WaitingLine wait={wait} problem={problem} className="m-0 text-right max-[30rem]:text-left" />
    </div>
  );
}

/**
 * « Ce soir »: what would stop overnight without the owner, what continues without them, and what finished today.
 * Never invents last agent words, predicted hours, or daily tallies the daemon does not record.
 */
export function Evening({
  scope,
  day,
  acts,
  closed,
  hasMoreClosed,
  skew,
  offline,
  reading,
  whole,
  visit,
  unfolded,
  heading,
  strip,
  notes,
  open,
  openOrder,
  repair,
  openFinished,
  write,
}: Props) {
  const { at: now } = usePoll();
  const page = useRef<HTMLElement>(null);
  const over = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const ghosts = useRef<HTMLDivElement>(null);
  const names = useId();
  const hand = useHand(visit);
  const [drawn, draw] = useState(day);
  if (!hand.on && drawn !== day) draw(day);
  const seen: Held = hand.on ? holding(drawn, day) : { ...day, more: 0, came: [] };
  const [groups, unfold] = useState(unfolded.current);

  // Remember every halting work seen on this visit so one that restarts or is settled stays in place showing its new state.
  const [tracked, setTracked] = useState<readonly Mine[]>(() => day.waits.filter(willHalt));
  const [trackedVisit, setTrackedVisit] = useState(visit);
  if (trackedVisit !== visit) {
    setTrackedVisit(visit);
    setTracked(day.waits.filter(willHalt));
  } else if (!hand.on) {
    const liveHalts = day.waits.filter(willHalt);
    const missing = liveHalts.filter((w) => !tracked.some((t) => t.key === w.key));
    if (missing.length) setTracked([...tracked, ...missing]);
  }

  const liveAll = useMemo(() => new Map(worksIn(day).map((w) => [w.key, w])), [day]);
  const liveHalts = useMemo(() => new Map(day.waits.filter(willHalt).map((w) => [w.key, w])), [day]);
  const openById = useMemo(() => new Map((acts.orders ?? []).map((o) => [o.id, o])), [acts.orders]);

  const beforeRows = useMemo(
    () =>
      tracked.map((initial) => {
        const active = liveHalts.get(initial.key);
        const nowWork = active ?? liveAll.get(initial.key);
        return {
          key: initial.key,
          work: active ?? nowWork ?? initial,
          active,
          stops: !!active,
          order: initial.order ? openById.get(initial.order) : undefined,
        };
      }),
    [tracked, liveHalts, liveAll, openById],
  );

  const activeStopCount = beforeRows.filter(({ stops }) => stops).length;
  const firstActiveKey = beforeRows.find(({ stops }) => stops)?.key;

  const allBefore = groups.includes('evening-before') || beforeRows.length <= many + 1;
  const shownBefore = allBefore ? beforeRows : beforeRows.slice(0, many);

  const todayDone = useMemo(() => doneToday(closed, now, hasMoreClosed), [closed, now, hasMoreClosed]);
  const allDone = groups.includes('evening-done') || todayDone.rows.length <= many + 1;
  const shownDone = allDone ? todayDone.rows : todayDone.rows.slice(0, many);

  const ended = (id?: string) => seen.aside.some(({ order }) => order === id);
  const halted = seen.halted.map((work) => ({ ...work, says: '', end: ended(work.order) ? work.word : '' }));

  const press = (work: Work) => {
    hand.release();
    open(work);
  };
  const shown: Kept<Work | Mine>[] = [...seen.waits, ...seen.going, ...seen.halted];
  const row = useRowMenu(shown, hand, press, acts);
  const walk = useRows(page);
  const falls = useFalls(beforeRows.map(({ key, stops }) => `${key}:${stops ? 1 : 0}`).join(','));

  useStill(hand.on, page, over, list);
  useMoves(list, ghosts, new Set(shown.map(({ key }) => key)));

  return (
    <section
      ref={page}
      aria-labelledby={names}
      data-part="evening"
      data-sheet-page=""
      data-hand={hand.on || undefined}
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
      {...walk}
    >
      {strip && <div data-part="strip">{strip}</div>}
      <div ref={over} data-part="top">
        <header>
          <p className="fact">
            <span>{dayAndHour(now)}</span>
          </p>
          <h1
            ref={heading}
            id={names}
            tabIndex={-1}
            className="outline-none"
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || !write) return;
              e.preventDefault();
              write();
            }}
          >
            {reading ? 'Lecture de la soirée…' : eveningTitle(activeStopCount, !!seen.outage && !seen.outage.left, whole)}
          </h1>
        </header>
        {notes}
        {!reading && seen.outage && (
          <section data-part="lead" data-left={seen.outage.left || undefined} aria-label="À réparer" {...hand.list}>
            <h2>
              <StatusMark tone={seen.outage.left ? 'resting' : 'destructive'} className="h-lh w-4.5" />
              <span className="font-medium">La commande de Fleet</span>
            </h2>
            <p>
              {seen.outage.left
                ? 'Elle se lance de nouveau.'
                : `Elle ne se lance plus\u00a0: ${worksOf(seen.outage.held.length)} ${seen.outage.held.length > 1 ? 'l’attendent' : 'l’attend'}.`}
            </p>
            <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
              <Go able={!seen.outage.left} onClick={seen.outage.left ? undefined : repair} className="aria-disabled:opacity-100">
                Voir ce qui bloque
              </Go>
            </div>
          </section>
        )}
      </div>

      {reading ? (
        <div aria-hidden data-part="ghost">
          {Array.from({ length: 6 }, (_, i) => <i key={i} />)}
        </div>
      ) : (
        <div
          ref={list}
          data-part="works"
          className="mt-4 border-t border-border"
          {...hand.list}
          onClickCapture={(e) => falls(e) && e.stopPropagation()}
        >
          <div>
            {beforeRows.length > 0 && (
              <section data-group="before" aria-labelledby={names + 'before'}>
                <h2 id={names + 'before'}>Avant de partir</h2>
                <div className="min-w-0">
                  <ul>
                    {shownBefore.map(({ key, work, active, stops, order }) => {
                      const retryable = stops && canRetryOrder(scope, order, offline);
                      const act = active ? eveningAct(active, retryable) : null;
                      const primary = key === firstActiveKey;
                      const tone = offline && work.mark === 'running' ? 'resting' : work.mark;
                      const since = active?.since;
                      return (
                        <li
                          key={key}
                          data-evening-stop={key}
                          data-left={!stops || undefined}
                          className="evening-way"
                        >
                          <div className="flex min-w-0 items-start gap-3">
                            {work.at === undefined ? (
                              <StatusMark tone={stops ? tone : 'running'} className="h-lh w-4.5 shrink-0" />
                            ) : (
                              <Ring at={work.at} tone={stops ? tone : 'running'} className="h-lh shrink-0" />
                            )}
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-baseline gap-x-2">
                                <span title={work.whole} className="font-medium text-foreground wrap-break-word">
                                  {work.name}
                                </span>
                                {(work.project || work.pull) && (
                                  <span className="text-muted-foreground">
                                    {[work.project, work.pull && `#${work.pull}`].filter(Boolean).join('\u00a0')}
                                  </span>
                                )}
                              </div>
                              <p className="mt-0.5 mb-0 text-sm/5 text-muted-foreground">
                                {stops ? (
                                  <>
                                    {work.says}
                                    {since !== undefined && !offline && (
                                      <>
                                        {' · '}depuis <Since at={since} skew={skew} />
                                      </>
                                    )}
                                  </>
                                ) : (
                                  work.word || 'Ne s’arrête plus'
                                )}
                              </p>
                            </div>
                          </div>
                          {stops && act ? (
                            act.kind === 'retry' && order ? (
                              <RetryButton
                                scope={scope}
                                order={order}
                                offline={offline}
                                acted={acts.acted}
                                primary={primary}
                                onStart={hand.release}
                              />
                            ) : (
                              <Button
                                variant={primary ? 'default' : 'outline'}
                                data-item
                                className="shrink-0"
                                onClick={() => press(work)}
                              >
                                {act.label}
                              </Button>
                            )
                          ) : (
                            <StatusMark tone="running" className="h-lh w-4.5 shrink-0 justify-self-end" />
                          )}
                        </li>
                      );
                    })}
                  </ul>
                  {!allBefore && (
                    <Button
                      variant="link"
                      className="border-0 px-0 py-2 no-underline phone:min-h-11"
                      onClick={({ currentTarget }) => {
                        const rows = currentTarget.previousElementSibling;
                        flushSync(() => unfold((unfolded.current = [...groups, 'evening-before'])));
                        rows?.children[many]?.querySelector<HTMLElement>('button')?.focus({ preventScroll: true });
                      }}
                    >
                      {beforeRows.length - many} autres
                    </Button>
                  )}
                </div>
              </section>
            )}

            <section data-group="tonight" aria-labelledby={names + 'tonight'}>
              <h2 id={names + 'tonight'}>Cette nuit</h2>
              <div className="min-w-0">
                {seen.going.length > 0 ? (
                  <Rows
                    works={seen.going}
                    most={many}
                    all={groups.includes('evening-tonight')}
                    unfold={() => unfold((unfolded.current = [...groups, 'evening-tonight']))}
                    skew={skew}
                    offline={offline}
                    row={row}
                    press={press}
                  />
                ) : (
                  <p>Aucun travail ne continue sans toi ce soir.</p>
                )}
              </div>
            </section>

            {halted.length > 0 && (
              <section data-group="halted" aria-labelledby={names + 'halted'}>
                <h2 id={names + 'halted'}>À l’arrêt</h2>
                <div className="min-w-0">
                  <p data-left={halted.every(({ left }) => left) || undefined}>{haltOf(halted.filter(({ end }) => !end))}</p>
                  <Rows
                    works={halted}
                    most={many}
                    all={groups.includes('evening-halted')}
                    unfold={() => unfold((unfolded.current = [...groups, 'evening-halted']))}
                    skew={skew}
                    offline={offline}
                    row={row}
                    press={press}
                  />
                </div>
              </section>
            )}
          </div>

          <div>
            <section data-group="done" aria-labelledby={names + 'done'}>
              <h2 id={names + 'done'}>Fait</h2>
              <div className="min-w-0">
                {todayDone.rows.length > 0 ? (
                  <>
                    <ul>
                      {shownDone.map((order) => {
                        const { word, mark } = stateOf(order, 'Son agent');
                        const name = order.title || order.slug;
                        const label = [order.project, order.pr && `#${order.pr.number}`].filter(Boolean).join('\u00a0');
                        return (
                          <li key={order.id} data-done-order={order.id}>
                            <button
                              type="button"
                              data-item
                              className="work done-row"
                              onClick={() => {
                                hand.release();
                                openOrder(order.id);
                              }}
                            >
                              <StatusMark tone={mark} className="h-lh w-4.5" />
                              <span className="flex min-w-0 grow flex-wrap items-baseline gap-x-3">
                                <span className="w-min min-w-0 grow font-medium wrap-break-word">
                                  {name}
                                  {label && <span className="font-normal text-muted-foreground">{`\u2002${label}`}</span>}
                                </span>
                                <span className="fact flex shrink-0 items-baseline gap-x-3">
                                  <span>{word}</span>
                                  {order.closedAt !== null && (
                                    <time dateTime={new Date(order.closedAt).toISOString()} className="tabular-nums">
                                      {dateLabel(order.closedAt, now)}
                                    </time>
                                  )}
                                </span>
                              </span>
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                    {!allDone && (
                      <Button
                        variant="link"
                        className="border-0 px-0 py-2 no-underline phone:min-h-11"
                        onClick={({ currentTarget }) => {
                          const rows = currentTarget.previousElementSibling;
                          flushSync(() => unfold((unfolded.current = [...groups, 'evening-done'])));
                          rows?.children[many]?.querySelector<HTMLElement>('button')?.focus({ preventScroll: true });
                        }}
                      >
                        {todayDone.rows.length - many} autres
                      </Button>
                    )}
                    {todayDone.more && (
                      <p>
                        Au moins {todayDone.rows.length} travaux finis aujourd’hui.
                        {openFinished && (
                          <>
                            {' '}
                            <Button
                              variant="link"
                              className="border-0 p-0 text-foreground phone:min-h-11"
                              onClick={openFinished}
                            >
                              Voir tous les travaux finis
                            </Button>
                          </>
                        )}
                      </p>
                    )}
                  </>
                ) : (
                  <p>Rien de fini aujourd’hui pour l’instant.</p>
                )}
              </div>
            </section>
          </div>
          <div ref={ghosts} aria-hidden inert className="pointer-events-none absolute inset-0" />
        </div>
      )}
      {row.menu}
    </section>
  );
}
