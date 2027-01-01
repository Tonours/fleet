import { useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type Ref } from 'react';
import { StatusLabel, StatusMark } from '#components/status-label';
import { Button, useFalls } from '#components/ui/button';
import { dateLabel } from './board';
import { useHand, useRows, useStill } from './Day';
import type { OrderRow } from './factory';
import { optionalOf, stateOf } from './flow';
import { byDay, finishedProjects, finishedTitle } from './leave';
import { usePoll } from './pollClock';
import type { Work } from './works';

interface Props {
  hasOrders: boolean;
  ordersLoaded: boolean;
  closed: readonly OrderRow[];
  projects: readonly string[];
  project: string | null;
  setProject: (project: string | null) => void;
  hasMore: boolean;
  loadingMore: boolean;
  moreError?: string;
  loadMore: () => void;
  /** Finished non-order works, used only when this daemon has no orders capability. */
  aside: readonly Work[];
  offline: boolean;
  reading: boolean;
  visit: number;
  heading: Ref<HTMLHeadingElement>;
  strip?: ReactNode;
  notes?: ReactNode;
  openOrder: (id: string) => void;
  openWork: (work: Work) => void;
  write?: () => void;
}

/**
 * « Travaux finis »: closed orders grouped by local calendar day and filterable by project,
 * with explicit pagination (`Charger plus`) and truthful « Au moins » totals when older pages remain.
 */
export function Finished({
  hasOrders,
  ordersLoaded,
  closed,
  projects: knownProjects,
  project,
  setProject,
  hasMore,
  loadingMore,
  moreError,
  loadMore,
  aside,
  offline,
  reading,
  visit,
  heading,
  strip,
  notes,
  openOrder,
  openWork,
  write,
}: Props) {
  const { at: now } = usePoll();
  const page = useRef<HTMLElement>(null);
  const over = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const moreFrom = useRef<number | null>(null);
  const names = useId();
  const hand = useHand(visit);

  // Hold the displayed list steady while a pointer, finger, or keyboard focus rests on it,
  // except older rows appended at the tail by « Charger plus », which move nothing above them and show at once.
  const [kept, setKept] = useState(closed);
  const tail =
    hand.on && kept.length > 0 && closed.length > kept.length
      ? (() => {
          const seenIds = new Set(kept.map((row) => row.id));
          const lastIdx = closed.findIndex((row) => row.id === kept[kept.length - 1].id);
          if (lastIdx < 0) return null;
          const appended = closed.slice(lastIdx + 1).filter((row) => !seenIds.has(row.id));
          return appended.length ? [...kept, ...appended] : null;
        })()
      : null;
  if (!hand.on && kept !== closed) setKept(closed);
  else if (tail) setKept(tail);
  const shownClosed = hand.on ? (tail ?? kept) : closed;

  const projectList = useMemo(() => finishedProjects(shownClosed, knownProjects), [shownClosed, knownProjects]);
  const activeProject = project && projectList.includes(project) ? project : null;
  const filtered = useMemo(
    () => (activeProject ? shownClosed.filter((row) => row.project === activeProject) : shownClosed),
    [shownClosed, activeProject],
  );
  const dayGroups = useMemo(() => byDay(filtered, now), [filtered, now]);

  // After « Charger plus » loads the next/last page, move focus to the first newly revealed row instead of jumping to h1.
  useLayoutEffect(() => {
    if (moreFrom.current === null) return;
    if (filtered.length > moreFrom.current) {
      const from = moreFrom.current;
      moreFrom.current = null;
      if (document.activeElement === document.body || document.activeElement?.matches('[data-part=load-more]')) {
        list.current?.querySelectorAll<HTMLElement>('[data-finished-order] button')[from]?.focus({ preventScroll: true });
      }
    } else if (!loadingMore && !hasMore) {
      moreFrom.current = null;
      if (document.activeElement === document.body) {
        const rows = list.current?.querySelectorAll<HTMLElement>('[data-finished-order] button');
        rows?.[rows.length - 1]?.focus({ preventScroll: true });
      }
    }
  }, [filtered.length, loadingMore, hasMore]);

  const walk = useRows(page);
  // Only guard against background list shifts from the daemon, never the owner's own project filter switch.
  const falls = useFalls(shownClosed.map(({ id }) => id).join(','));
  useStill(hand.on, page, over, list);

  return (
    <section
      ref={page}
      aria-labelledby={names}
      data-part="finished"
      data-sheet-page=""
      data-hand={hand.on || undefined}
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
      {...walk}
    >
      {strip && <div data-part="strip">{strip}</div>}
      <div ref={over} data-part="top">
        <header>
          <p className="fact">
            <span>Travaux finis</span>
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
            {reading
              ? 'Lecture des travaux finis…'
              : hasOrders
                ? finishedTitle(filtered.length, hasMore, activeProject, ordersLoaded)
                : finishedTitle(aside.length, false, null)}
          </h1>
        </header>
        {notes}
        {!reading && hasOrders && projectList.length >= 2 && (
          <div role="group" aria-label="Projet" data-part="project-filter" className="only">
            <button
              type="button"
              aria-pressed={activeProject === null}
              onClick={() => {
                hand.release();
                setProject(null);
              }}
            >
              Tous
            </button>
            {projectList.map((name) => (
              <button
                key={name}
                type="button"
                aria-pressed={activeProject === name}
                onClick={() => {
                  hand.release();
                  setProject(name);
                }}
              >
                {name}
              </button>
            ))}
          </div>
        )}
      </div>

      {reading ? (
        <div aria-hidden data-part="ghost">
          {Array.from({ length: 6 }, (_, i) => <i key={i} />)}
        </div>
      ) : hasOrders ? (
        <div
          ref={list}
          data-part="works"
          className="mt-4 border-t border-border"
          {...hand.list}
          onClickCapture={(e) => falls(e) && e.stopPropagation()}
        >
          <div>
            {dayGroups.length > 0 ? (
              dayGroups.map((group) => {
                const id = `day:${group.key}`;
                return (
                  <section key={id} data-group={id} aria-labelledby={names + id}>
                    <h2 id={names + id}>{group.label}</h2>
                    <div className="min-w-0">
                      <ul>
                        {group.rows.map((order) => {
                          const { word, mark } = stateOf(order, 'Son agent');
                          const caution = optionalOf(order);
                          const title = order.title || order.slug;
                          const label = [!activeProject && order.project, order.pr && `#${order.pr.number}`]
                            .filter(Boolean)
                            .join('\u00a0');
                          return (
                            <li key={order.id} data-finished-order={order.id} data-work={`order:${order.id}`}>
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
                                    {title}
                                    {label && (
                                      <span className="font-normal text-muted-foreground">{`\u2002${label}`}</span>
                                    )}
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
                                {caution && (
                                  <span data-part="says" className="fact">
                                    {caution.tone ? (
                                      <StatusLabel tone={caution.tone}>{caution.brief}</StatusLabel>
                                    ) : (
                                      caution.brief
                                    )}
                                  </span>
                                )}
                              </button>
                            </li>
                          );
                        })}
                      </ul>
                    </div>
                  </section>
                );
              })
            ) : (
              <section data-group="empty" aria-label="Travaux finis">
                <h2>Résultat</h2>
                <div className="min-w-0">
                  <p>
                    {!ordersLoaded
                      ? 'Les travaux finis ne sont pas dans ce relevé.'
                      : activeProject
                        ? hasMore
                          ? `Aucun travail fini chargé dans ${activeProject}.`
                          : `Aucun travail fini dans ${activeProject}.`
                        : 'Rien de fini pour l’instant.'}
                  </p>
                </div>
              </section>
            )}
          </div>
          {hasMore && (
            <div className="mt-3 flex flex-wrap items-center gap-3 pt-2">
              <Button
                variant="outline"
                data-part="load-more"
                disabled={loadingMore || offline}
                waiting={loadingMore && 'Lecture…'}
                onClick={() => {
                  moreFrom.current = filtered.length;
                  hand.release();
                  loadMore();
                }}
              >
                Charger plus
              </Button>
              {moreError && (
                <StatusLabel as="p" tone="warning" role="alert" data-part="more-error" className="m-0 text-sm/5">
                  Impossible de charger les ordres plus anciens ({moreError.toLowerCase()}).
                </StatusLabel>
              )}
            </div>
          )}
        </div>
      ) : (
        <div ref={list} data-part="works" className="mt-4 border-t border-border" {...hand.list}>
          <div>
            {aside.length > 0 ? (
              <section data-group="aside" aria-label="Terminés">
                <h2>Terminés</h2>
                <div className="min-w-0">
                  <ul>
                    {aside.map((work) => (
                      <li key={work.key} data-work={work.key}>
                        <button
                          type="button"
                          data-item
                          className="work"
                          onClick={() => {
                            hand.release();
                            openWork(work);
                          }}
                        >
                          <StatusMark tone={work.mark} className="h-lh w-4.5" />
                          <span className="flex min-w-0 grow flex-wrap items-baseline gap-x-3">
                            <span title={work.whole} className="w-min min-w-0 grow font-medium wrap-break-word">
                              {work.name}
                            </span>
                            <span className="fact">{work.word}</span>
                          </span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </div>
              </section>
            ) : (
              <section data-group="empty" aria-label="Travaux finis">
                <h2>Résultat</h2>
                <div className="min-w-0">
                  <p>Aucun travail fini dans ce relevé.</p>
                </div>
              </section>
            )}
          </div>
        </div>
      )}
    </section>
  );
}
