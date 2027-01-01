import { PullLink } from './WebLink';
import { Markdown } from './Markdown';
import { usePoll } from './pollClock';
import { PullTitle } from './Titles';
import { PersonalDetail, type ReviewSheetInfo } from './PersonalDetail';
import { CircleCheck, CircleDashed, CircleX } from 'lucide-react';
import { useLayoutEffect, useMemo, useRef, useState, type RefObject } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { dateLabel, failureOf, failures } from './board';
import {
  label,
  pullKey,
  type HistoryPage,
  type Personal as PersonalPull,
  type Scope,
} from './desktop';
import type { Tabs } from './inHand';
import { githubStaleAt, isFullHead, reconcileSheets } from './lonePull';
import type { Loaded } from './Palette';
import type { DiscussionAction } from './Conversation';
import { identity } from './requests';
import {
  assess,
  grouped,
  intervention,
  reviewFailure,
  reviewGaps,
  reviewPartial,
  reviewRequestsCapped,
  unavailable,
  unknownOrder,
  type ReviewAssessment,
  type ReviewGroup,
  type ReviewRun,
} from './reviewState';
import { githubDate } from './Work';
import type { Work } from './works';
import { useHand } from './Day';
import { ReviewTracking } from './ReviewTracking';

export { followedReviews } from './reviewState';

function ReviewStepIcon({ status }: { status: 'ok' | 'bad' | 'wait' }) {
  if (status === 'bad') return <CircleX aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />;
  if (status === 'ok') return <CircleCheck aria-hidden className="mt-0.5 size-4 shrink-0 text-foreground" />;
  return <CircleDashed aria-hidden className="mt-0.5 size-4 shrink-0 text-muted-foreground" />;
}

function Facts({ run, badge = false }: { run: ReviewRun; badge?: boolean }) {
  return (
    <>
      {run.failed && <StatusLabel tone="destructive" badge={badge}>{reviewFailure}</StatusLabel>}
      <span className="block text-foreground">{run.github}</span>
      {run.verifying && <span className="block">Vérification en cours</span>}
      {run.post && <span className="block">{run.reactions && 'Slack · '}{run.post}</span>}
      {run.uncertain
        ? <StatusLabel tone="warning" badge={badge}>{unavailable}</StatusLabel>
        : run.reactions && <span className="block">{run.reactions}</span>}
    </>
  );
}

function Outcome({ run, at, latest }: { run: ReviewRun; at: string; latest?: string }) {
  return (
    <div
      data-part="outcome"
      data-target={'outcome:' + run.id}
      className="rounded-lg border border-border bg-surface-subtle/50 px-4 py-3"
    >
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <strong className="break-all font-mono text-xs text-foreground">
          {run.head}
          {latest && run.head !== latest && (
            <span className="font-sans font-normal text-muted-foreground"> · Ancienne révision</span>
          )}
          {run.state && (
            <span className="font-sans font-normal text-muted-foreground"> · {run.native ? 'Analyse locale' : 'Fil de travail'} · {label(run.state)}</span>
          )}
        </strong>
        <time className="text-xs text-muted-foreground">
          {run.native ? 'Observation' : 'Demande'} · {dateLabel(run.at, at)}
        </time>
      </div>
      <div className="mt-1 text-sm text-muted-foreground">
        <Facts run={run} />
      </div>
      {run.native && (
        <p className="mt-1 mb-0 text-xs text-muted-foreground">
          {run.attempts} tentative{run.attempts === 1 ? '' : 's'} · Dernière note uniquement
        </p>
      )}
      {run.note && <Markdown repo={run.repo} body={run.note} />}
    </div>
  );
}

function Summary({ item }: { item: ReviewAssessment }) {
  const { current, candidates, observationFailed, headline } = item;
  if (current.length > 1) {
    return (
      <span className="mt-1 flex flex-wrap items-center gap-1 text-muted-foreground">
        <span className="w-full">{current.length} essais · {candidates.length === 1 ? 'même révision' : 'plusieurs révisions'}</span>
        {item.opinion && <span className="w-full text-foreground">{item.opinion}</span>}
        {item.causes.map((cause) => (
          <StatusLabel key={cause} badge tone={cause === reviewFailure ? 'destructive' : 'warning'}>
            {cause}
          </StatusLabel>
        ))}
        {current.some((run) => run.verifying) && <span>Vérification en cours</span>}
      </span>
    );
  }
  return (
    <span className="block text-muted-foreground">
      {observationFailed && !current.some((r) => r.failed) && (
        <StatusLabel badge tone="destructive">{reviewFailure}</StatusLabel>
      )}
      {candidates.length > 1 && <StatusLabel badge tone="warning">{unknownOrder}</StatusLabel>}
      {current.map((run) => (
        <span key={run.id} className="mt-1 block">
          {candidates.length > 1 && <span className="block break-all font-mono">{run.head}</span>}
          <Facts run={run} badge />
        </span>
      ))}
      {!current.length && !observationFailed && candidates.length <= 1 && headline}
    </span>
  );
}

function parseReviewTarget(picked: string): { repo: string; number: number } | undefined {
  const match = /^(?:reviews:)?(.+)#(\d+)$/.exec(picked);
  return match ? { repo: match[1], number: Number(match[2]) } : undefined;
}

export interface ReviewArchive {
  items: ReviewAssessment[];
  archive: HistoryPage[];
  next: HistoryPage['next'];
  gaps: string[];
  busy: boolean;
  error: string;
  load: (index: number) => Promise<void>;
}

/**
 * Holds the assessed colleague reviews (requested, tracked, and loaded archive pages)
 * for Aujourd’hui, Palette search, and colleague review sheets.
 */
export function useReviewArchive(
  scope: Scope,
  active: boolean,
  pages: HistoryPage[],
  setPages: (pages: HistoryPage[]) => void,
  retry: () => void,
  loaded: RefObject<Loaded[]>,
): ReviewArchive {
  const { board, target, disabled, stop } = scope;
  const d = board.desktop;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const pending = useRef(false);
  const live = useRef(true);
  const rotation = useRef(0);
  const poll = usePoll(active && pages.length > 0);
  const boundary = d.history.next;
  const key = JSON.stringify(boundary);
  const previous = useRef(key);
  // Never stitch pages to a different continuation, even on a large burst.
  const archive = previous.current === key ? pages : [];
  const next = (archive.at(-1) ?? d.history).next;
  const items = useMemo(
    () => grouped(board, archive.flatMap((page) => page.items)).map(assess),
    [board, archive],
  );
  const gaps = useMemo(() => reviewGaps(d, !!next, reviewRequestsCapped(board)), [board, d, next]);

  useLayoutEffect(() => {
    loaded.current = items.map(({ group, headline, opinion, causes, current }) => ({
      repo: group.repo,
      number: group.number,
      title: group.requested?.title,
      author: group.requested?.author,
      state: [headline, opinion, ...causes, ...current.flatMap((run) => [(run.post || run.reactions) && 'Slack', run.github, run.post, run.reactions])].filter(Boolean).join(' '),
    }));
  }, [items, loaded]);

  useLayoutEffect(() => {
    live.current = true;
    return () => {
      live.current = false;
    };
  }, []);

  async function load(index: number) {
    const before = index === 0 ? boundary : archive[index - 1]?.next;
    if (pending.current || disabled || !before) return;
    pending.current = true;
    setBusy(true);
    try {
      const page = await invoke<HistoryPage>('reviews', { target, before });
      if (!live.current || previous.current !== key) return;
      if (page.reset || page.epoch !== d.history.epoch) {
        setPages([]);
        setError('Historique modifié. Actualise le relevé.');
        retry();
        return;
      }
      const rest =
        JSON.stringify(page.next) === JSON.stringify(archive[index]?.next) ? archive.slice(index + 1) : [];
      setPages([...archive.slice(0, index), page, ...rest]);
      setError('');
    } catch (reason) {
      if (!live.current) return;
      const failure = failureOf(reason);
      if (failure === 'refused') stop(failure);
      else if (failure === 'incompatible') retry();
      else setError(failures[failure]);
    } finally {
      setBusy(false);
      pending.current = false;
    }
  }

  useLayoutEffect(() => {
    if (previous.current !== key) {
      previous.current = key;
      setPages([]);
      if (pages.length) setError('Historique actualisé · Rouvre les anciens essais.');
    } else if (active && pages.length && !pending.current && !disabled) {
      // Bound background traffic to one visible archive page per snapshot.
      void load(rotation.current++ % pages.length);
    }
  }, [d.history, active, poll]);

  return { items, archive, next, gaps, busy, error, load };
}

/**
 * Quiet tracked reviews, GitHub review completeness gaps, and archive pagination,
 * kept folded on Aujourd’hui so the day stays calm while every tracked PR stays one click away.
 */
export function FollowedReviews({
  scope,
  data,
  shown,
  unfolded,
  open,
}: {
  scope: Scope;
  data: ReviewArchive;
  /** The works that Aujourd’hui shows, as it shows them. */
  shown: readonly Work[];
  unfolded: RefObject<readonly string[]>;
  open: (pr: { repo: string; number: number }) => void;
}) {
  const { board, disabled } = scope;
  const d = board.desktop;
  const { items, archive, next, gaps, busy, error, load } = data;
  const requestsUnavailable = !board.prs?.requests;
  const capped = reviewRequestsCapped(board);
  const pulls = shown.flatMap(({ pr }) => pr ?? []).join(' ');
  const followed = useMemo(() => {
    const above = new Set(pulls.split(' '));
    return items
      .filter((item) => item.causes.length > 0 || (!item.group.requested && !above.has(pullKey('personal', item.group))))
      .sort((a, b) => Number(b.causes.length > 0) - Number(a.causes.length > 0));
  }, [items, pulls]);
  const alertedCount = followed.filter((item) => item.causes.length > 0).length;
  const [expanded, setExpanded] = useState(() => unfolded.current.includes('followed-reviews'));
  const [showAll, setShowAll] = useState(false);
  const foldHand = useHand(archive.length);
  const [drawn, setDrawn] = useState(followed);
  const scroller = typeof document !== 'undefined' ? document.querySelector<HTMLElement>('#day-pane [data-part=day]') : null;
  const freeze = foldHand.on && (scroller?.scrollTop ?? 0) === 0;
  const visibleItems = useMemo(() => {
    if (!freeze) return followed;
    const byKey = new Map(followed.map((item) => [pullKey('reviews', item.group), item]));
    return drawn.map((old) => byKey.get(pullKey('reviews', old.group)) ?? old);
  }, [freeze, followed, drawn]);
  useLayoutEffect(() => {
    if (!freeze && drawn !== followed) setDrawn(followed);
  }, [freeze, followed, drawn]);
  const pendingCount = freeze
    ? followed.filter((item) => !drawn.some((old) => pullKey('reviews', old.group) === pullKey('reviews', item.group))).length
    : 0;
  if (!followed.length && !requestsUnavailable && !gaps.length && !next && !error && !archive.length) return null;

  const foldCap = 25;
  const wholeFold = showAll || visibleItems.length <= foldCap + 1;
  const shownRows = wholeFold ? visibleItems : visibleItems.slice(0, foldCap);
  const hiddenRows = visibleItems.length - shownRows.length;

  const hintParts = [
    requestsUnavailable && 'demandes GitHub indisponibles',
    alertedCount > 0 && `${alertedCount} alerte${alertedCount > 1 ? 's' : ''}`,
    capped && 'limité à 50 demandes',
    followed.length > 0 && `${followed.length} PR suivie${followed.length > 1 ? 's' : ''}`,
    !requestsUnavailable && !capped && !followed.length && gaps.length > 0 && 'relevé incomplet',
  ].filter(Boolean);
  const hint = hintParts.length
    ? hintParts.join(' · ')
    : `${d.history.total} enregistrement${d.history.total > 1 ? 's' : ''}`;

  return (
    <Disclosure
      data-part="followed-reviews"
      className="mt-4 border-t border-border pt-3"
      open={expanded}
      onToggle={(e) => {
        const isOpen = e.currentTarget.open;
        setExpanded(isOpen);
        const rest = unfolded.current.filter((key) => key !== 'followed-reviews');
        unfolded.current = isOpen ? [...rest, 'followed-reviews'] : rest;
      }}
      summary={
        <span className="text-sm font-medium text-muted-foreground">
          Suivi des relectures · {hint}
        </span>
      }
    >
      <div className="space-y-3 pt-2">
        {requestsUnavailable && (
          <StatusLabel as="p" tone="warning" className="text-sm/5">
            Demandes GitHub indisponibles · {githubDate(board)}
          </StatusLabel>
        )}
        {gaps.length > 0 && (
          <p data-part="gaps" className="text-sm/5 text-muted-foreground">
            Relevé incomplet · {gaps.join(' · ')}
          </p>
        )}
        {shownRows.length > 0 && (
          <div className="divide-y divide-border" {...foldHand.list}>
            {shownRows.map((item) => {
              const rowKey = pullKey('reviews', item.group);
              return (
                <Button
                  key={rowKey}
                  data-item
                  data-pull={identity(item.group)}
                  data-target={rowKey}
                  variant="ghost"
                  size="row"
                  className="-mx-2 block w-[calc(100%+1rem)] rounded-md px-2 py-2.5 text-left"
                  onClick={() => open(item.group)}
                >
                  {item.group.requested?.title ? (
                    <>
                      <span className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
                        <span className="min-w-0">{item.group.repo}</span>
                        <span className="shrink-0 tabular-nums">#{item.group.number}</span>
                      </span>
                      <span className="block text-sm/5 font-semibold text-foreground">
                        <PullTitle text={item.group.requested.title} />
                      </span>
                    </>
                  ) : (
                    <span className="flex items-baseline justify-between gap-2 text-sm/5">
                      <span className="min-w-0 font-semibold text-foreground">{item.group.repo}</span>
                      <span className="shrink-0 tabular-nums text-xs text-muted-foreground">#{item.group.number}</span>
                    </span>
                  )}
                  <span className="mt-1 block whitespace-normal text-xs">
                    <Summary item={item} />
                  </span>
                </Button>
              );
            })}
            {hiddenRows > 0 && (
              <Button
                variant="link"
                className="border-0 px-0 py-2 text-sm font-normal no-underline"
                onClick={() => setShowAll(true)}
              >
                Voir les {hiddenRows} autres
              </Button>
            )}
          </div>
        )}
        <div className="flex flex-wrap items-center justify-between gap-2 pt-1 text-xs text-muted-foreground">
          <p className="m-0">
            {d.history.total} enregistrement{d.history.total > 1 ? 's' : ''} conservé{d.history.total > 1 ? 's' : ''}
          </p>
          {pendingCount > 0 && (
            <Button variant="link" className="h-auto border-0 px-0 py-1 text-xs no-underline" onClick={foldHand.release}>
              {pendingCount} relecture{pendingCount > 1 ? 's' : ''} de plus
            </Button>
          )}
          {error && <p role="status" className="m-0 text-foreground">{error}</p>}
          {next && (
            <Button
              variant="outline"
              aria-disabled={disabled || busy}
              during="Lecture…"
              onClick={() => load(archive.length)}
            >
              Charger les anciens essais
            </Button>
          )}
        </div>
      </div>
    </Disclosure>
  );
}

/**
 * Pure sheet host for a colleague's pull request.
 * Works identically with or without `personalDetail` or `dialogue`.
 */
export function Reviews({
  board,
  target,
  disabled,
  stop,
  active,
  visible = active,
  items,
  jump,
  held = [],
  tab,
  toDay,
  drop,
  onReading,
  talkAbout,
  onSent,
  ...rest
}: Scope & {
  active: boolean;
  visible?: boolean;
  items: ReviewAssessment[];
  jump?: { target?: string; seq?: number };
  /** What the owner has in hand: each open colleague PR keeps its mounted sheet. */
  held?: Tabs;
  /** The review tab currently shown on the sheet, if any. */
  tab?: string;
  toDay: () => void;
  drop?: () => void;
  onReading: (pull?: string) => void;
  talkAbout?: DiscussionAction;
  onSent?: () => void;
}) {
  const scope: Scope = { board, target, disabled, stop, ...rest };
  const d = board.desktop;
  const [picked, pick] = useState(jump?.target ?? '');
  const [lastJump, setLastJump] = useState<typeof jump>();
  if (lastJump !== jump) {
    setLastJump(jump);
    if (jump?.target?.startsWith('reviews:')) pick(jump.target);
  }
  const requestsRead = useRef(false);
  const knownRequests = useRef(new Map<string, { requested: NonNullable<ReviewGroup['requested']>; at: string }>());
  const missingRef = useRef<HTMLParagraphElement>(null);
  const requests = board.prs?.requests;
  const requestsUnavailable = !requests;
  const partial = reviewPartial(board);
  if (requests) {
    const at = board.prs?.readAt ?? board.at;
    requestsRead.current = true;
    knownRequests.current = new Map(
      requests.map((r) => [pullKey('reviews', r), { requested: { title: r.title, author: r.author }, at }]),
    );
  }

  const [drawn, draw] = useState<readonly { key: number; tab?: string; item: ReviewAssessment }[]>([]);
  const chosen = picked ? items.find((item) => pullKey('reviews', item.group) === picked) : undefined;
  const known = drawn.map(({ item }) => item).find((item) => pullKey('reviews', item.group) === picked);
  const sheetOpen = !!tab;
  /** The reviews that a complete reading no longer had: a partial or unavailable one cannot bring them back. */
  const [gone, lose] = useState<readonly string[]>([]);
  const listed = new Set(items.map((item) => pullKey('reviews', item.group)));
  const followed = partial ? gone : [...gone, ...drawn.map(({ item }) => pullKey('reviews', item.group)), ...(picked ? [picked] : [])];
  const absent = [...new Set(followed)].filter((key) => !listed.has(key));
  if (absent.join() !== gone.join()) lose(absent);
  const selected = !tab ? undefined : (chosen ?? (partial && !absent.includes(picked) ? known : undefined));
  const removed = sheetOpen && !!picked && !selected;
  const showing = sheetOpen && selected ? pullKey('personal', selected.group) : undefined;
  useLayoutEffect(() => {
    if (active) onReading(showing);
  }, [active, onReading, showing]);

  const { kept, page, changed } = reconcileSheets(drawn, {
    held,
    tab,
    visible,
    selected,
    keyOf: (item) => pullKey('reviews', item.group),
    pullOf: (item) => pullKey('personal', item.group),
    fresh: (item) => items.find((next) => pullKey('reviews', next.group) === pullKey('reviews', item.group)),
  });
  if (changed) draw(kept);

  useLayoutEffect(() => {
    if (!active || !sheetOpen || !removed) return;
    const focused = document.activeElement;
    if (focused === document.body || !focused?.getClientRects().length) {
      missingRef.current?.focus({ preventScroll: true });
    }
  }, [active, sheetOpen, removed]);

  function buildReviewProps(item: ReviewAssessment): { pr: PersonalPull; info: ReviewSheetInfo } {
    const { group } = item;
    const cached = requestsUnavailable ? knownRequests.current.get(pullKey('reviews', group)) : undefined;
    const requested = group.requested ?? cached?.requested;
    const requestsAt = requestsUnavailable ? (cached?.at ?? githubStaleAt(board) ?? board.prs?.readAt ?? board.at) : undefined;
    const latestSha = item.candidates.length === 1 && isFullHead(item.candidates[0]) ? item.candidates[0] : null;
    const failed = item.observationFailed || item.current.some((r) => r.failed);
    const done = !requestsUnavailable && item.done;
    const revisionLabel = item.candidates.length > 1 ? unknownOrder : item.candidates.length === 0 ? 'Révision inconnue' : undefined;
    const pr: PersonalPull = {
      repo: group.repo,
      number: group.number,
      title: requested?.title ?? '',
      fact: item.headline,
      head: latestSha,
      updatedAt: item.latest?.at ?? null,
      forYou: !!requested || item.causes.length > 0,
    };
    const tracking = (
      <ReviewTracking>
        <h3 className="m-0 mb-3 text-sm font-semibold text-foreground">Suivi automatique</h3>
        <div className="space-y-4">
          {group.observations.map((w, i) => {
            const bad = w.state === 'failed';
            const ok = w.state === 'done' || w.state === 'reviewed';
            return (
              <div key={'obs:' + i} data-target={'obs:' + i} className="flex items-start gap-3">
                <ReviewStepIcon status={bad ? 'bad' : ok ? 'ok' : 'wait'} />
                <div className="min-w-0 flex-1">
                  <div className="flex items-baseline justify-between gap-3">
                    <strong className={bad ? 'text-sm text-destructive' : 'text-sm text-foreground'}>
                      Observation · {label(w.state)}
                    </strong>
                    {w.seenAt && <time className="text-xs">{dateLabel(w.seenAt, board.at)}</time>}
                  </div>
                  <p className="mt-1 mb-0 break-all font-mono text-xs text-muted-foreground">
                    {w.sha || 'Révision inconnue'}
                  </p>
                </div>
              </div>
            );
          })}
          {item.current.map((run) => (
            <Outcome key={run.id} run={run} at={board.at} />
          ))}
        </div>
        {group.runs.length > item.current.length && (
          <Disclosure className="mt-3" summary="Essais précédents">
            <div className="mt-2 space-y-2">
              {group.runs
                .filter((r) => !item.current.includes(r))
                .map((run) => (
                  <Outcome key={run.id} run={run} at={board.at} latest={item.candidates[0]} />
                ))}
            </div>
          </Disclosure>
        )}
      </ReviewTracking>
    );
    return {
      pr,
      info: {
        requested,
        requestsUnavailable,
        requestsAt,
        headline: item.headline,
        causes: item.causes,
        advice: item.causes.length > 0 ? intervention(item.causes) : '',
        failed,
        done,
        revisionLabel,
        latestAt: item.latest?.at ?? undefined,
        trackingCount: group.observations.length + group.runs.length,
        tracking,
      },
    };
  }

  const parsed = known ? { repo: known.group.repo, number: known.group.number } : parseReviewTarget(picked);
  const labelText = parsed ? `${parsed.repo} #${parsed.number}` : picked.replace(/^reviews:/, '').replace('#', ' #');
  const missingReason = requestsUnavailable && !requestsRead.current
    ? 'ne s’affiche pas : les demandes de review n’ont pas pu être lues.'
    : partial
      ? 'ne figure pas dans cet extrait partiel des relectures.'
      : 'est absente du dernier relevé.';

  return (
    <>
      {sheetOpen && removed && (
        <section
          aria-label="Review introuvable"
          data-part="sheet"
          data-pull={parsed ? identity(parsed) : undefined}
          data-target={picked}
          className="scroller h-full min-w-0 wrap-anywhere"
        >
          <div className="mx-auto max-w-(--measure) px-(--inset) py-6">
            <p ref={missingRef} data-part="missing-pull" role="status" tabIndex={-1} className="mt-0 mb-6 text-sm wrap-anywhere outline-none">
              {labelText} {missingReason}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              {parsed && <PullLink repo={parsed.repo} number={parsed.number} className="phone:inline-flex phone:min-h-11 phone:items-center" />}
              <Button variant="outline" className="phone:min-h-11" onClick={toDay}>
                Retour à Aujourd’hui
              </Button>
              {drop && (
                <Button variant="ghost" className="phone:min-h-11" onClick={drop}>
                  Fermer l’onglet
                </Button>
              )}
            </div>
          </div>
        </section>
      )}
      {kept.map(({ key: sheetKey, item }) => {
        const { pr, info } = buildReviewProps(item);
        return (
          <PersonalDetail
            key={`${sheetKey}:${d.personalDetail ? 1 : 0}`}
            scope={scope}
            omitted={partial && !items.some((next) => pullKey('reviews', next.group) === pullKey('reviews', item.group))}
            pr={pr}
            review={info}
            hidden={!sheetOpen || sheetKey !== page?.key}
            active={active && sheetOpen && sheetKey === page?.key}
            talkAbout={talkAbout}
            onSent={onSent}
          />
        );
      })}
    </>
  );
}
