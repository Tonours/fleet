import { PullLink } from './WebLink';
import { Markdown } from './Markdown';
import { usePoll } from './pollClock';
import { PullTitle } from './Titles';
import {
  ArrowUpRight,
  ChevronRight,
  CircleCheck,
  CircleDashed,
  CircleX,
  GitPullRequest,
  Search,
} from 'lucide-react';
import { Fragment, useMemo, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { dateLabel, failureOf, failures } from './board';
import {
  label,
  pullKey,
  type Attempt,
  type HistoryPage,
  type Reading,
  type Scope,
  type Watch,
} from './desktop';
import type { Loaded } from './Palette';
import type { ChatReference } from './Conversation';
import { githubDate, heading, sentence } from './Work';

const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

function useDesktop() {
  const [desktop, setDesktop] = useState(() =>
    typeof matchMedia === 'function' ? matchMedia('(min-width: 64rem)').matches : false,
  );
  useEffect(() => {
    if (typeof matchMedia !== 'function') return;
    const mq = matchMedia('(min-width: 64rem)');
    const sync = () => setDesktop(mq.matches);
    sync();
    mq.addEventListener('change', sync);
    return () => mq.removeEventListener('change', sync);
  }, []);
  return desktop;
}

function reviewHeadline(item: ReturnType<typeof assess>) {
  if (item.causes.includes('Incident Slack')) return 'Livraison Slack à vérifier.';
  if (item.causes.includes('Échec')) return 'Échec de la relecture automatique.';
  if (item.causes.includes('Ordre inconnu')) return 'Révision courante à confirmer.';
  if (item.current.some((r) => r.verifying)) return 'Fleet vérifie la livraison dans Slack.';
  if (item.current.some((r) => r.approved)) return 'Approbation GitHub confirmée.';
  if (item.group.observations.some((w) => w.state === 'running')) return 'Analyse en cours.';
  return 'Suivi automatique.';
}

function reviewStatusShort(item: ReturnType<typeof assess>) {
  if (item.causes.length) return item.causes.join(' · ');
  if (item.current.some((r) => r.verifying)) return 'Livraison Slack en vérification';
  if (item.current.some((r) => r.approved)) return 'Approuvée sur GitHub';
  if (item.group.observations.some((w) => w.state === 'running')) return 'Analyse en cours';
  const verdict = item.current[0]?.verdict;
  if (verdict) return verdicts[verdict] || verdict;
  return 'Suivie par Fleet';
}

function ReviewStepIcon({ status }: { status: 'ok' | 'bad' | 'wait' }) {
  if (status === 'bad') return <CircleX aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />;
  if (status === 'ok') return <CircleCheck aria-hidden className="mt-0.5 size-4 shrink-0 text-foreground" />;
  return <CircleDashed aria-hidden className="mt-0.5 size-4 shrink-0 text-muted-foreground" />;
}

interface ReviewGroup {
  pull: string;
  repo: string;
  number: number;
  /** GitHub asks the owner for this review. Only then are the title and the author known. */
  requested?: { title?: string; author?: string };
  runs: Attempt[];
  observations: Watch[];
}

function grouped(board: Reading, history: Attempt[]) {
  const groups = new Map<string, ReviewGroup>();
  function get(row: { repo: string; number: number }) {
    const key = row.repo.toLowerCase() + '#' + row.number;
    const { repo, number } = row;
    if (!groups.has(key))
      groups.set(key, { pull: repo + ' #' + number, repo, number, runs: [], observations: [] });
    return groups.get(key)!;
  }
  for (const w of board.desktop.watch) get(w).observations.push(w);
  const unique = new Map<string, Attempt>();
  for (const a of [...history, ...board.desktop.history.items]) unique.set(a.id, a);
  for (const a of [...unique.values()].sort((a, b) => b.at.localeCompare(a.at) || b.id.localeCompare(a.id)))
    get(a).runs.push(a);
  for (const pr of board.prs?.requests ?? []) get(pr).requested = pr;
  return [...groups.values()];
}

const verdicts: Record<string, string> = {
  'changes-requested': 'Modifications demandées',
  commented: 'Commentaire',
  inconclusive: 'Sans conclusion',
  failed: 'Échec',
  approve: 'Favorable',
  comment: 'Commentaire',
  'request-changes': 'Modifications demandées',
};

function Outcome({ run, latest }: { run: Attempt; latest?: string }) {
  const local = run.attempts !== null;
  const evidence = run.approved
    ? 'Approbation GitHub confirmée'
    : run.verifying
      ? 'Vérification en cours'
      : run.verdict
        ? (local ? 'Avis local · ' : 'Avis rapporté · ') + (verdicts[run.verdict] || run.verdict)
        : 'Aucune approbation confirmée';
  return (
    <div
      data-part="outcome"
      className="rounded-md border border-border bg-surface-subtle/50 px-3.5 py-2.5"
    >
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
        <strong className="font-mono text-xs text-foreground">
          {run.head}
          {latest && run.head !== latest && (
            <span className="font-sans font-normal text-muted-foreground"> · Ancienne révision</span>
          )}
        </strong>
        <time className="text-xs text-muted-foreground">· {dateLabel(run.at)}</time>
      </div>
      <p className="mt-1 mb-0 text-sm text-foreground">
        {evidence}
        {run.state && <span className="text-muted-foreground"> · {label(run.state)}</span>}
      </p>
      {local && (
        <p className="mt-1 mb-0 text-xs text-muted-foreground">
          {run.attempts} tentative{run.attempts === 1 ? '' : 's'} · Dernière note uniquement
        </p>
      )}
      {run.note && <Markdown repo={run.repo} body={run.note} />}
      {!local && (
        <p className="mt-1 mb-0 text-xs text-muted-foreground">
          {run.delivery === null
            ? 'Aucune publication Slack prévue'
            : (run.posted ? 'Message Slack publié' : 'Publication Slack non confirmée') +
              (run.delivery === 'unavailable'
                ? ' · Réactions indisponibles'
                : run.delivery === 'done'
                  ? ' · Réactions livrées'
                  : ' · Réactions en attente')}
        </p>
      )}
    </div>
  );
}

/** Which revisions may be the current one, and why a person should look. */
function assess(group: ReviewGroup) {
  const heads = [
    ...group.observations.map((w) => ({ head: w.seenSha, at: w.seenAt })),
    ...group.runs.map((r) => ({ head: r.head, at: r.at })),
  ]
    .filter((x) => x.head && x.at)
    .sort((a, b) => b.at!.localeCompare(a.at!));
  const latest = heads[0];
  // A watcher's transition time cannot establish the order of pushes.
  const candidates = new Set<string>();
  for (const h of heads) if (h.at === latest.at && h.head) candidates.add(h.head);
  for (const watch of group.observations) {
    if (watch.sha) candidates.add(watch.sha);
    if (!watch.seenAt && watch.seenSha) candidates.add(watch.seenSha);
  }
  const current = group.runs.filter((r) => candidates.has(r.head));
  // An incident or a failure on an older revision is read in its own attempt.
  const causes = [
    current.some((r) => r.delivery === 'unavailable') && 'Incident Slack',
    (current.some((r) => r.state === 'failed' || r.verdict === 'failed') ||
      group.observations.some((w) => w.state === 'failed')) &&
      'Échec',
    candidates.size > 1 && 'Ordre inconnu',
  ].filter((cause) => cause !== false);
  return { group, latest, candidates: [...candidates], current, causes };
}

function Review({
  item,
  at,
  talkAbout,
}: {
  item: ReturnType<typeof assess>;
  at: string;
  talkAbout?: (ref: ChatReference) => void;
}) {
  const { group, latest, candidates, current, causes } = item;
  const short = (sha: string) =>
    candidates.some((other) => other !== sha && other.slice(0, 9) === sha.slice(0, 9))
      ? sha
      : sha.slice(0, 9);
  const revisions = candidates.map(
    (sha) =>
      short(sha) + (current.some((r) => r.head === sha && r.approved) ? ' · Approuvée sur GitHub' : ''),
  );
  const title = group.requested?.title;
  return (
    <Disclosure
      data-anchor
      data-target={pullKey('reviews', group)}
      item
      summary={
        <span className="review-summary">
          <span className="min-w-0">
            <PullTitle text={title ?? group.pull} />
            {title && <span className="mt-0.5 block font-mono text-xs text-muted-foreground">{group.pull}</span>}
          </span>
          {latest ? <time>{dateLabel(latest.at!, at)}</time> : <span aria-hidden />}
          <span className={sentence + ' mt-0 min-[64rem]:mt-0'}>
            {causes.length > 0 && (
              <>
                <StatusLabel badge tone="warning">
                  {causes.join(' · ')}
                </StatusLabel>{' '}
                ·{' '}
              </>
            )}
            {revisions.length > 1
              ? revisions.join(' / ')
              : revisions.length
                ? 'Révision observée · ' + revisions[0]
                : 'Révision inconnue'}
          </span>
        </span>
      }
    >
      <PullLink repo={group.repo} number={group.number} />
      {group.requested && (
        <p className="text-sm text-foreground">
          Review demandée{group.requested.author && ' par ' + group.requested.author}
        </p>
      )}
      {group.observations.map((w, i) => (
        <p key={i} className="text-sm text-foreground">
          Observation · {label(w.state)} ·{' '}
          <span className="font-mono text-xs">{w.sha || 'Révision inconnue'}</span>
        </p>
      ))}
      {current.map((r) => (
        <Outcome key={r.id} run={r} />
      ))}
      {group.runs.length > current.length && (
        <Disclosure item summary="Essais précédents">
          {group.runs
            .filter((r) => !candidates.includes(r.head))
            .map((run) => (
              <Outcome key={run.id} run={run} latest={latest?.head ?? undefined} />
            ))}
        </Disclosure>
      )}
      {talkAbout && (
        <div className="mt-2">
          <Button
            variant="outline"
            onClick={() =>
              talkAbout({
                label: `Review ${group.pull}`,
                canonical: `review:${group.repo}#${group.number}`,
              })
            }
          >
            En parler à Fleet
          </Button>
        </div>
      )}
    </Disclosure>
  );
}

export function Reviews({
  board,
  target,
  disabled,
  stop,
  retry,
  active,
  loaded,
  resetFilter = 0,
  talkAbout,
}: Scope & {
  retry: () => void;
  active: boolean;
  /** What this space currently lists, for the palette. */
  loaded: RefObject<Loaded[]>;
  resetFilter?: number;
  talkAbout?: (ref: ChatReference) => void;
}) {
  const desktop = useDesktop();
  const d = board.desktop;
  const [pages, setPages] = useState<HistoryPage[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [query, setQuery] = useState('');
  const [onlyCheck, setOnlyCheck] = useState(false);
  const [selectedPull, setSelectedPull] = useState('');
  const [lastReset, setLastReset] = useState(resetFilter);
  if (lastReset !== resetFilter) {
    setLastReset(resetFilter);
    setQuery('');
    setOnlyCheck(false);
  }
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
  const requests = board.prs?.requests;
  const items = useMemo(() => grouped(
    board,
    archive.flatMap((page) => page.items),
  ).map(assess), [board, archive]);
  useLayoutEffect(() => {
    loaded.current = items.map(({ group }) => ({
      repo: group.repo,
      number: group.number,
      title: group.requested?.title,
    }));
  }, [items, loaded]);
  const words = plain(query).split(/\s+/).filter(Boolean);
  const filtered = items.filter((item) => {
    if (onlyCheck && !item.causes.length) return false;
    if (!words.length) return true;
    const hay = plain(
      [item.group.pull, item.group.requested?.title ?? '', item.group.requested?.author ?? '', ...item.causes].join(
        ' ',
      ),
    );
    return words.every((w) => hay.includes(w));
  });
  const attentionCount = items.filter((item) => item.causes.length > 0).length;
  const sections: [string, typeof items][] = [
    ['À vérifier', filtered.filter((item) => item.causes.length > 0)],
    ['Suivies par Fleet', filtered.filter((item) => item.causes.length === 0)],
  ];
  // Everything this screen does not show, said once.
  const gaps = [
    next && 'Historique partiel',
    d.watchError && 'Observations indisponibles',
    d.watchMore > 0 && d.watchMore + ' observations hors du relevé',
    d.requestsMore > 0 && d.requestsMore + ' demandes hors du tableau de bord',
  ].filter(Boolean);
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
  // Desktop 3-pane workspace matching Fleet-Desktop.html (`proto-4-reviews.png`).
  if (desktop && d.dialogue && items.length > 0) {
    const ordered = sections.flatMap(([, list]) => list);
    const selected =
      ordered.find((item) => item.group.pull.toLowerCase() === selectedPull) ?? ordered[0] ?? items[0];
    const group = selected.group;
    const latestSha = selected.latest?.head ?? selected.candidates[0];
    const shortSha = latestSha ? latestSha.slice(0, 9) : undefined;
    return (
      <div
        data-anchor
        data-part="reviews-desk"
        data-interactive="true"
        className="decision-desk grid grid-cols-[clamp(292px,23vw,400px)_minmax(0,1fr)_clamp(260px,21vw,360px)]"
      >
        <aside
          aria-label="Liste des reviews"
          className="sticky top-0 flex h-[calc(100dvh-6.625rem)] flex-col bg-surface-subtle px-3.5 pb-4"
        >
          <div className="flex h-14 shrink-0 items-center justify-between gap-2 px-2">
            <h1 className="m-0 text-[1.0625rem] font-semibold tracking-[-0.02em] text-foreground">Reviews</h1>
            <span aria-hidden className="text-xs text-muted-foreground tabular-nums">
              {items.length}
            </span>
          </div>
          {!requests && (
            <StatusLabel as="p" tone="warning" className="mx-1 mb-2 text-xs">
              Demandes GitHub indisponibles · {githubDate(board)}
            </StatusLabel>
          )}
          {gaps.length > 0 && (
            <p data-part="gaps" className="mx-1 mb-2 text-xs">
              Relevé incomplet · {gaps.join(' · ')}
            </p>
          )}
          {(items.length > 6 || query.length > 0 || onlyCheck) && (
            <div className="mb-2 shrink-0 space-y-2 px-1">
              <div className="relative">
                <Search
                  aria-hidden
                  className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted-foreground"
                />
                <Input
                  type="search"
                  aria-label="Filtrer les reviews"
                  placeholder="Filtrer les reviews…"
                  className="bg-background pl-8"
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
              </div>
              {(attentionCount > 0 || onlyCheck) && (
                <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Filtrer par état">
                  <Button
                    variant="ghost"
                    aria-pressed={!onlyCheck}
                    className="h-7 px-2 text-xs aria-pressed:bg-surface-strong aria-pressed:font-semibold aria-pressed:text-foreground"
                    onClick={() => setOnlyCheck(false)}
                  >
                    Toutes ({items.length})
                  </Button>
                  <Button
                    variant="ghost"
                    aria-pressed={onlyCheck}
                    className="h-7 px-2 text-xs aria-pressed:bg-surface-strong aria-pressed:font-semibold aria-pressed:text-foreground"
                    onClick={() => setOnlyCheck(true)}
                  >
                    À vérifier ({attentionCount})
                  </Button>
                </div>
              )}
            </div>
          )}
          <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-0.5">
            {sections.map(
              ([name, rows]) =>
                rows.length > 0 && (
                  <section key={name} className="mb-4">
                    <h2 className="m-0 mt-2 mb-1.5 flex items-baseline justify-between px-2.5 text-xs font-medium text-muted-foreground">
                      <span>{name}</span>
                      <span aria-hidden className="tabular-nums">
                        {rows.length}
                      </span>
                    </h2>
                    {rows.map((item) => {
                      const key = item.group.pull.toLowerCase();
                      const activeRow = selected.group.pull.toLowerCase() === key;
                      const bad = item.causes.length > 0;
                      const ok = !bad && item.current.some((r) => r.approved);
                      return (
                        <Button
                          key={key}
                          data-item
                          data-target={pullKey('reviews', item.group)}
                          variant="ghost"
                          size="row"
                          aria-current={activeRow ? 'true' : undefined}
                          className="desk-row"
                          onClick={() => setSelectedPull(key)}
                        >
                          <span className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
                            <span className="truncate">{item.group.repo}</span>
                            <span className="shrink-0 tabular-nums">#{item.group.number}</span>
                          </span>
                          <span className="mt-0.5 block text-sm/5 font-semibold text-foreground">
                            {item.group.requested?.title ? (
                              <PullTitle text={item.group.requested.title} />
                            ) : (
                              item.group.pull
                            )}
                          </span>
                          <span
                            className={
                              'mt-1 flex items-center gap-1.5 text-xs ' +
                              (bad ? 'font-medium text-destructive' : 'text-muted-foreground')
                            }
                          >
                            <ReviewStepIcon status={bad ? 'bad' : ok ? 'ok' : 'wait'} />
                            <span className="truncate">{reviewStatusShort(item)}</span>
                          </span>
                        </Button>
                      );
                    })}
                  </section>
                ),
            )}
            {!filtered.length && (
              <p role="status" className="px-2 py-3 text-xs">
                Aucune review ne correspond à ce filtre.
              </p>
            )}
          </div>
          <div className="mt-2 shrink-0 border-t border-border pt-2.5 px-2 text-xs text-muted-foreground">
            <p className="m-0">{d.history.total} enregistrements conservés</p>
            {error && <p role="status">{error}</p>}
            {next && (
              <Button
                variant="soft"
                className="mt-2 h-8 text-xs"
                aria-disabled={disabled || busy}
                onClick={() => void load(archive.length)}
              >
                Charger les anciens essais
              </Button>
            )}
          </div>
        </aside>
        <section
          aria-label="Détail de la review"
          className="min-w-0 px-[clamp(1.5rem,3vw,4rem)] pb-10 min-h-[calc(100dvh-6.625rem)]"
        >
          <div className="mx-auto max-w-[54rem]">
            <div className="flex h-14 items-center justify-between gap-3 text-xs text-muted-foreground">
              <span className="flex min-w-0 items-center gap-1.5">
                <span className="truncate">{group.repo}</span>
                <ChevronRight aria-hidden className="size-3.5 shrink-0" />
                <span className="font-medium text-foreground"><PullLink repo={group.repo} number={group.number} /></span>
              </span>
              <time className="shrink-0">Relevé à {dateLabel(board.at, board.at)}</time>
            </div>
            <div className="pt-3 pb-6">
              <h2 className="m-0 text-[clamp(1.625rem,2.1vw,2.35rem)] leading-[1.18] font-semibold tracking-[-0.035em] text-foreground">
                {reviewHeadline(selected)}
              </h2>
              <p className="mt-2.5 mb-0 max-w-[65ch] text-[0.9375rem]/6 text-muted-foreground">
                {group.requested?.author
                  ? `Review demandée par ${group.requested.author}.`
                  : selected.causes.length > 0
                    ? `À vérifier · ${selected.causes.join(' · ')}.`
                    : 'Fleet suit automatiquement cette révision.'}
              </p>
            </div>
            <div className="border-t border-border pt-6">
              <h3 className="m-0 mb-5 text-sm font-semibold text-foreground">Suivi automatique</h3>
              <div className="space-y-5">
                {group.observations.map((w, i) => {
                  const bad = w.state === 'failed';
                  const ok = w.state === 'done' || w.state === 'reviewed';
                  return (
                    <div key={'obs:' + i} className="flex items-start gap-3.5">
                      <ReviewStepIcon status={bad ? 'bad' : ok ? 'ok' : 'wait'} />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-baseline justify-between gap-3">
                          <strong className={bad ? 'text-sm text-destructive' : 'text-sm text-foreground'}>
                            Observation · {label(w.state)}
                          </strong>
                          {w.seenAt && <time className="text-xs">{dateLabel(w.seenAt, board.at)}</time>}
                        </div>
                        <p className="mt-0.5 mb-0 font-mono text-xs text-muted-foreground">
                          {w.sha || 'Révision inconnue'}
                        </p>
                      </div>
                    </div>
                  );
                })}
                {selected.current.map((run) => {
                  const bad =
                    run.state === 'failed' || run.verdict === 'failed' || run.delivery === 'unavailable';
                  const ok = !bad && (run.approved || run.delivery === 'done');
                  const title = run.approved
                    ? 'Approbation publiée'
                    : run.verifying
                      ? 'Vérification Slack en cours'
                      : run.verdict
                        ? verdicts[run.verdict] || run.verdict
                        : 'Analyse enregistrée';
                  return (
                    <div key={run.id} className="flex items-start gap-3.5">
                      <ReviewStepIcon status={bad ? 'bad' : ok ? 'ok' : 'wait'} />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-baseline justify-between gap-3">
                          <strong className={bad ? 'text-sm text-destructive' : 'text-sm text-foreground'}>
                            {title}
                          </strong>
                          <time className="text-xs">{dateLabel(run.at, board.at)}</time>
                        </div>
                        <p className="mt-1 mb-0 text-sm text-muted-foreground">
                          GitHub · <code className="font-mono text-xs">{run.head.slice(0, 9)}</code>
                          {run.state && ` · ${label(run.state)}`}
                        </p>
                        {run.note && <Markdown repo={run.repo} body={run.note} />}
                        {run.attempts === null && (
                          <p className="mt-0.5 mb-0 text-xs text-muted-foreground">
                            {run.delivery === null
                              ? 'Aucune publication Slack prévue'
                              : (run.posted ? 'Message Slack publié' : 'Publication Slack non confirmée') +
                                (run.delivery === 'unavailable'
                                  ? ' · Réactions indisponibles'
                                  : run.delivery === 'done'
                                    ? ' · Réactions livrées'
                                    : ' · Réactions en attente')}
                          </p>
                        )}
                      </div>
                    </div>
                  );
                })}
                {!group.observations.length && !selected.current.length && (
                  <p className="text-sm text-muted-foreground">Aucun passage enregistré pour cette révision.</p>
                )}
              </div>
              {group.runs.length > selected.current.length && (
                <Disclosure className="mt-6 border-t border-b-0 pt-3" item summary="Essais précédents">
                  {group.runs
                    .filter((r) => !selected.candidates.includes(r.head))
                    .map((run) => (
                      <Outcome key={run.id} run={run} latest={selected.latest?.head ?? undefined} />
                    ))}
                </Disclosure>
              )}
            </div>
          </div>
        </section>
        <aside
          aria-label="PR d’un collègue"
          className="sticky top-0 h-[calc(100dvh-6.625rem)] overflow-y-auto overscroll-contain bg-surface-subtle px-[clamp(1.25rem,1.8vw,2.25rem)] pb-8"
        >
          <div className="flex h-14 items-center gap-2 text-xs text-muted-foreground">
            <GitPullRequest aria-hidden className="size-4" />
            <span>PR d’un collègue</span>
          </div>
          <h2 className="m-0 mt-2 text-lg font-semibold tracking-tight text-foreground">{group.pull}</h2>
          {group.requested?.title && (
            <div className="mt-1 text-sm text-muted-foreground">
              <PullTitle text={group.requested.title} />
            </div>
          )}
          {group.requested?.author && (
            <div className="mt-5 pt-1">
              <h3 className="text-sm font-semibold text-foreground">Auteur</h3>
              <p className="mt-1 text-sm text-muted-foreground">{group.requested.author}</p>
            </div>
          )}
          <div className="mt-5 pt-1">
            <h3 className="text-sm font-semibold text-foreground">Dernier commit</h3>
            <p className="mt-1 font-mono text-xs text-muted-foreground">{shortSha ?? 'Inconnu'}</p>
          </div>
          <div className="mt-5 pt-1">
            <h3 className="text-sm font-semibold text-foreground">Intervention</h3>
            <p className="mt-1 text-sm text-muted-foreground">
              {selected.causes.length > 0
                ? `À vérifier · ${selected.causes.join(' · ')}.`
                : 'Aucune action de ta part. Fleet poursuit le suivi.'}
            </p>
          </div>
          {talkAbout && (
            <div className="mt-5 pt-1">
              <h3 className="text-sm font-semibold text-foreground">Chief of Staff</h3>
              <Button
                variant="soft"
                className="mt-2.5"
                onClick={() =>
                  talkAbout({
                    label: `Review ${group.pull}`,
                    canonical: `review:${group.repo}#${group.number}`,
                  })
                }
              >
                En parler à Fleet
                <ArrowUpRight aria-hidden className="size-3.5" />
              </Button>
            </div>
          )}
        </aside>
      </div>
    );
  }

  return (
    <>
      <h1 data-anchor data-reviews-wide="">Reviews</h1>
      <p data-anchor>PR de tes collègues</p>
      {requests ? (
        <p data-anchor>
          {requests.length >= 50
            ? '50+ demandes · liste limitée aux 50 plus anciennes'
            : requests.length +
              (requests.length === 1 ? ' demande' : ' demandes') +
              ' parmi les 50 plus anciennes'}
        </p>
      ) : (
        <StatusLabel as="p" tone="warning" data-anchor>
          Demandes GitHub indisponibles · {githubDate(board)}
        </StatusLabel>
      )}
      {gaps.length > 0 && (
        <p data-anchor data-part="gaps">
          Relevé incomplet · {gaps.join(' · ')}
        </p>
      )}
      {(items.length > 6 || query.length > 0 || onlyCheck) && (
        <div className="my-4 flex flex-wrap items-center gap-2">
          <div className="relative min-w-[14rem] flex-1 max-w-sm">
            <Search
              aria-hidden
              className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted-foreground"
            />
            <Input
              type="search"
              aria-label="Filtrer les reviews"
              placeholder="Filtrer les reviews…"
              className="pl-8"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          {(attentionCount > 0 || onlyCheck) && (
            <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Filtrer par état">
              <Button
                variant="ghost"
                aria-pressed={!onlyCheck}
                className={!onlyCheck ? 'bg-surface-strong text-foreground' : undefined}
                onClick={() => setOnlyCheck(false)}
              >
                Toutes ({items.length})
              </Button>
              <Button
                variant="ghost"
                aria-pressed={onlyCheck}
                className={onlyCheck ? 'bg-surface-strong text-foreground' : undefined}
                onClick={() => setOnlyCheck(true)}
              >
                À vérifier ({attentionCount})
              </Button>
            </div>
          )}
        </div>
      )}
      {sections.map(
        ([name, rows]) =>
          rows.length > 0 && (
            <Fragment key={name}>
              <h2 data-anchor className={heading}>
                {name}
              </h2>
              {rows.map((item) => (
                <Review key={item.group.pull.toLowerCase()} item={item} at={board.at} talkAbout={talkAbout} />
              ))}
            </Fragment>
          ),
      )}
      {!items.length && <p>Aucune review dans ce relevé.</p>}
      {items.length > 0 && !filtered.length && <p role="status">Aucune review ne correspond à ce filtre.</p>}
      <h2 data-anchor className={heading}>
        Historique
      </h2>
      <p data-anchor>{d.history.total} enregistrements conservés</p>
      {error && <p role="status">{error}</p>}
      {next && (
        <Button
          variant="outline"
          className="my-2"
          aria-disabled={disabled || busy}
          onClick={() => void load(archive.length)}
        >
          Charger les anciens essais
        </Button>
      )}
    </>
  );
}
