import { useId, useMemo, useRef, useState, type ReactNode, type Ref, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { Go } from '#components/request';
import { StatusLabel, StatusMark, type Tone } from '#components/status-label';
import { Button, useFalls } from '#components/ui/button';
import { dated, dateLabel, dayAndHour } from './board';
import { many, Rows, useHand, useMoves, useRowMenu, useRows, useStill } from './Day';
import type { Decided } from './dialogue';
import type { OrderRow } from './factory';
import type { WorkActs } from './FactoryLine';
import { byProject, returnTitle, settledLine } from './leave';
import type { Reach } from './Moved';
import { hold, type Column, type Line } from './opening';
import { usePoll } from './pollClock';
import { holding, worksOf, type Day, type Held, type Kept, type Mine, type Work } from './works';

const few = 5;
const movedTone: Record<NonNullable<Line['kind']>, Tone> = {
  failed: 'destructive',
  silent: 'warning',
  done: 'success',
  closed: 'muted',
  going: 'muted',
};

interface Props {
  day: Day;
  orders?: readonly OrderRow[];
  acts: WorkActs;
  skew: number;
  offline: boolean;
  reading: boolean;
  whole: boolean;
  visit: number;
  unfolded: RefObject<readonly string[]>;
  heading: Ref<HTMLHeadingElement>;
  strip?: ReactNode;
  notes?: ReactNode;
  /** What moved since the last mark (`opening.ts`), undefined while loading, null when unavailable. */
  moved: Column | null | undefined;
  movedLate?: string;
  movedError: boolean;
  reloadMoved: () => void;
  /** Older daemon recap card, shown when `moved` is null. */
  recapSummary?: ReactNode;
  /** What the Chief settled in the interval. */
  decided: Decided | null | undefined;
  reach: Reach;
  open: (work: Work) => void;
  repair: () => void;
  openChiefPage?: () => void;
  write?: () => void;
}

/**
 * « À ton retour »: what waits for the owner grouped by project, what moved since the last reading,
 * and what the Chief settled in between. Nothing is invented when the daemon does not know it.
 */
export function Back({
  day,
  orders,
  acts,
  skew,
  offline,
  reading,
  whole,
  visit,
  unfolded,
  heading,
  strip,
  notes,
  moved,
  movedLate,
  movedError,
  reloadMoved,
  recapSummary,
  decided,
  reach,
  open,
  repair,
  openChiefPage,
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

  const [heldMoved, keepMoved] = useState(moved);
  const shownMoved = hand.on && heldMoved && moved ? hold(heldMoved, moved) : moved;
  if (shownMoved === moved && heldMoved !== moved) keepMoved(moved);

  const projects = useMemo(() => byProject(seen.waits, orders), [seen.waits, orders]);
  const originals = useMemo(() => new Map(seen.waits.map((w) => [w.key, w])), [seen.waits]);
  const press = (work: Work) => {
    hand.release();
    open(originals.get(work.key) ?? work);
  };
  const shown: Kept<Work | Mine>[] = [...seen.waits, ...seen.going, ...seen.halted];
  const row = useRowMenu(shown, hand, press, acts);
  const walk = useRows(page);
  const falls = useFalls(`${projects.map((p) => p.works.map((w) => w.key).join(',')).join('|')}|${shownMoved?.lines.length ?? 0}`);

  useStill(hand.on, page, over, list);
  useMoves(list, ghosts, new Set(seen.waits.map(({ key }) => key)));

  const came = [
    !!day.outage && !seen.outage && '1 panne',
    seen.more > 0 && `${seen.more} ${seen.more > 1 ? 'travaux' : 'travail'}`,
  ].filter(Boolean).join(' et ');

  const settled = settledLine(decided);
  const movedLines = shownMoved?.lines ?? [];
  const allMoved = groups.includes('back-moved') || movedLines.length <= many + 1;
  const visibleMoved = allMoved ? movedLines : movedLines.slice(0, many);
  const showMoved = moved !== null || !!recapSummary || movedError;

  return (
    <section
      ref={page}
      aria-labelledby={names}
      data-part="back"
      data-sheet-page=""
      data-hand={hand.on || undefined}
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
      {...walk}
    >
      {strip && <div data-part="strip">{strip}</div>}
      <div ref={over} data-part="top">
        <header>
          <p className="fact">
            <span className="flex flex-wrap gap-x-4">
              <span>{dayAndHour(now)}</span>
              {shownMoved?.since && <span>{shownMoved.since}</span>}
              {hand.on && came && (
                <button
                  type="button"
                  data-part="more"
                  className="-mx-2 -my-0.75 inline-flex min-h-6 cursor-pointer items-center gap-1.5 rounded-sm px-2 font-medium text-foreground hover:bg-secondary phone:-my-3.25 phone:min-h-11"
                  onPointerMove={hand.list.onPointerMove}
                  onPointerLeave={hand.list.onPointerLeave}
                  onClick={({ currentTarget }) => {
                    currentTarget.focus({ preventScroll: true });
                    hand.release();
                  }}
                >
                  <StatusMark tone="attention" className="size-3.5" />
                  {came} de plus
                </button>
              )}
            </span>
          </p>
          <h1
            ref={heading}
            id={names}
            tabIndex={-1}
            className="outline-none"
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.repeat || !write) return;
              e.preventDefault();
              write();
            }}
          >
            {reading ? 'Lecture de la reprise…' : returnTitle(seen, whole, orders)}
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
            {projects.map((group) => {
              const id = `project:${group.key || 'none'}`;
              const displayWorks = group.key ? group.works.map((w) => ({ ...w, project: undefined })) : group.works;
              return (
                <section key={id} data-group={id} aria-labelledby={names + id}>
                  <h2 id={names + id}>{group.label}</h2>
                  <div className="min-w-0">
                    {group.summary && <p data-part="project-summary">{group.summary}</p>}
                    <Rows
                      works={displayWorks}
                      most={few}
                      all={groups.includes(id)}
                      unfold={() => unfold((unfolded.current = [...groups, id]))}
                      skew={skew}
                      offline={offline}
                      row={row}
                      press={press}
                    />
                  </div>
                </section>
              );
            })}
            {!projects.length && !seen.outage && (
              <section data-group="empty" aria-label="En attente">
                <h2>En attente</h2>
                <div className="min-w-0">
                  <p>Rien ne t’attend pour l’instant.</p>
                </div>
              </section>
            )}
          </div>

          <div>
            {showMoved && (
              <section data-group="moved" aria-labelledby={names + 'moved'}>
                <h2 id={names + 'moved'}>Ce qui a bougé</h2>
                <div className="min-w-0">
                  {movedLate && (
                    <StatusLabel as="p" tone="warning" className="m-0 py-2 text-sm/5">
                      Relevé {dated('jusqu’à', movedLate, now)}
                    </StatusLabel>
                  )}
                  {moved === undefined ? (
                    movedError ? (
                      <div className="flex flex-wrap items-center justify-between gap-2 py-2">
                        <StatusLabel as="p" tone="warning" role="alert" className="m-0 text-sm/5">
                          Reprise à vérifier.
                        </StatusLabel>
                        <Button variant="outline" disabled={offline} during="Lecture…" onClick={reloadMoved}>
                          Recharger
                        </Button>
                      </div>
                    ) : (
                      <p>{offline ? 'Indisponible hors connexion.' : 'Lecture…'}</p>
                    )
                  ) : moved === null ? (
                    recapSummary ?? <p>Ce Fleet ne détaille pas ce qui a bougé depuis ta dernière lecture.</p>
                  ) : movedLines.length > 0 ? (
                    <>
                      {movedError && (
                        <div className="flex flex-wrap items-center justify-between gap-2 py-2">
                          <StatusLabel as="p" tone="warning" role="alert" className="m-0 text-sm/5">
                            Reprise à vérifier.
                          </StatusLabel>
                          <Button variant="outline" disabled={offline} during="Lecture…" onClick={reloadMoved}>
                            Recharger
                          </Button>
                        </div>
                      )}
                      <ul>
                        {visibleMoved.map((line) => {
                          const act = line.opens ? reach(line.opens)?.open : undefined;
                          const tone: Tone = line.kind ? movedTone[line.kind] : 'muted';
                          const content = (
                            <>
                              <StatusMark tone={tone} className="h-lh w-4.5" />
                              <span className="flex min-w-0 grow flex-wrap items-baseline gap-x-3">
                                <span title={line.whole} className="w-min min-w-0 grow font-medium wrap-break-word">
                                  {line.title}
                                </span>
                                {line.at && (
                                  <time dateTime={line.at} className="fact">
                                    {dateLabel(line.at, now)}
                                  </time>
                                )}
                              </span>
                              {line.fact && <span data-part="says" className="fact">{line.fact}</span>}
                            </>
                          );
                          return (
                            <li key={line.key} data-moved={line.key}>
                              {act ? (
                                <button
                                  type="button"
                                  data-item
                                  className="work"
                                  onClick={() => {
                                    hand.release();
                                    act();
                                  }}
                                >
                                  {content}
                                </button>
                              ) : (
                                <div className="work cursor-default hover:bg-transparent">{content}</div>
                              )}
                            </li>
                          );
                        })}
                      </ul>
                      {!allMoved && (
                        <Button
                          variant="link"
                          className="border-0 px-0 py-2 no-underline phone:min-h-11"
                          onClick={({ currentTarget }) => {
                            const rows = currentTarget.previousElementSibling;
                            flushSync(() => unfold((unfolded.current = [...groups, 'back-moved'])));
                            rows?.children[many]?.querySelector<HTMLElement>('button')?.focus({ preventScroll: true });
                          }}
                        >
                          {movedLines.length - many} autres
                        </Button>
                      )}
                    </>
                  ) : (
                    <p>Rien d’autre n’a bougé depuis ta dernière lecture.</p>
                  )}
                </div>
              </section>
            )}

            {settled && (
              <section data-group="settled" aria-labelledby={names + 'settled'}>
                <h2 id={names + 'settled'}>Réglé</h2>
                <div className="min-w-0">
                  <p>
                    {settled}
                    {openChiefPage && (decided?.items.length ?? 0) > 0 && (
                      <>
                        {' '}
                        <Button
                          variant="link"
                          className="border-0 p-0 text-foreground phone:min-h-11"
                          onClick={openChiefPage}
                        >
                          Voir lesquelles
                        </Button>
                      </>
                    )}
                  </p>
                </div>
              </section>
            )}
          </div>
          <div ref={ghosts} aria-hidden inert className="pointer-events-none absolute inset-0" />
        </div>
      )}
      {row.menu}
    </section>
  );
}
