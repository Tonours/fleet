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
import type { DiscussionAction } from './Conversation';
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
  runs: ReviewRun[];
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
    get(a).runs.push(projectReview(a));
  for (const pr of board.prs?.requests ?? []) get(pr).requested = pr;
  return [...groups.values()];
}

const verdicts: Record<string, string> = {
  'changes-requested': 'Modifications demandées',
  commented: 'Commentaire',
  clean: 'Rien à signaler',
  inconclusive: 'Sans conclusion',
  approve: 'Favorable',
  comment: 'Commentaire',
  'request-changes': 'Modifications demandées',
};

const reviewFailure = 'Échec de la relecture';
const unavailable = 'Réactions indisponibles';
const unknownOrder = 'Ordre inconnu';

function projectReview(run: Attempt) {
  const native = run.attempts !== null;
  const failed = run.state === 'failed' || run.verdict === 'failed';
  const github = run.approved
    ? 'Approbation GitHub confirmée'
    : run.verdict && run.verdict !== 'failed' && run.verdict !== 'approved'
      ? (native ? 'Avis local · ' : 'GitHub · Avis rapporté · ') + (verdicts[run.verdict] || run.verdict)
      : 'GitHub · Aucune approbation confirmée';
  const slack = !native && run.delivery !== null;
  const uncertain = slack && run.delivery === 'unavailable';
  const reactions = !slack ? null
    : uncertain ? unavailable
    : run.delivery === 'done' ? 'Traitement des réactions terminé'
    : run.delivery === 'pending' ? 'Réactions en attente'
    : 'État des réactions inconnu';
  const post = native ? null
    : !slack ? 'Aucune publication Slack prévue'
    : !run.posted ? 'Publication non confirmée'
    : uncertain ? 'Envoi enregistré · présence du message à revérifier'
    : 'Envoi enregistré';
  return { ...run, native, failed, github, reactions, post, uncertain };
}

type ReviewRun = ReturnType<typeof projectReview>;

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

function Outcome({ run, latest }: { run: ReviewRun; latest?: string }) {
  return (
    <div
      data-passage={run.id}
      data-part="outcome"
      className="rounded-md border border-border bg-surface-subtle/50 px-3.5 py-2.5"
    >
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-0.5">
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
          {run.native ? 'Observation' : 'Demande'} · {dateLabel(run.at)}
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
  const observationFailed = group.observations.some((w) => w.state === 'failed');
  const failed = observationFailed || current.some((r) => r.failed);
  const uncertain = current.some((r) => r.uncertain);
  const unconfirmed = current.some(run => !run.native && run.delivery !== null && !run.posted &&
    !!(run.verdict || run.approved) && !run.verifying);
  const causes = [
    failed && reviewFailure,
    uncertain && unavailable,
    !uncertain && unconfirmed && 'Publication non confirmée',
    candidates.size > 1 && unknownOrder,
  ].filter((cause) => cause !== false);
  // The recorded time may denote a request, not the verdict. Never use it to pick a winning opinion.
  const opinions = new Map<string, ReviewRun>();
  for (const run of current) {
    const verdict = run.verdict;
    const meaning = run.approved ? verdicts.approve
      : verdict && verdict !== 'failed' && verdict !== 'approved' ? verdicts[verdict] ?? verdict : null;
    if (!meaning) continue;
    // An agreeing local note must not displace a reported GitHub opinion.
    if (!opinions.has(meaning) || !run.native) opinions.set(meaning, run);
  }
  const opinion = opinions.size > 1 ? 'Avis divergents' : opinions.values().next().value?.github;
  const headline = failed ? reviewFailure
    : candidates.size > 1 ? 'Révision courante à confirmer'
    : opinion ? opinion
    : current.some((r) => r.verifying) ? 'Vérification en cours'
    : current.length > 1 ? 'Plusieurs essais sur cette révision'
    : group.observations.some((w) => w.state === 'running') ? 'Analyse en cours'
    : 'Suivi automatique';
  return { group, latest, candidates: [...candidates], current, causes, headline, opinion, observationFailed };
}

function Summary({ item }: { item: ReturnType<typeof assess> }) {
  const { current, candidates, observationFailed, headline } = item;
  // A row can cover many runs on the same head. Keep each receipt with its own
  // verdict in the detail, and preserve every kind of alert in the list.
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

function intervention(causes: string[]) {
  return causes.map((cause) => {
    if (cause === unavailable || cause === 'Publication non confirmée') return 'Vérifier la présence du message dans Slack.';
    if (cause === unknownOrder) return 'Confirmer la révision actuelle sur GitHub.';
    return 'Examiner l’échec de la relecture.';
  }).join(' ');
}

function Review({
  item,
  at,
  talkAbout,
}: {
  item: ReturnType<typeof assess>;
  at: string;
  talkAbout?: DiscussionAction;
}) {
  const { group, latest, candidates, current } = item;
  const short = (sha: string) =>
    candidates.some((other) => other !== sha && other.slice(0, 9) === sha.slice(0, 9))
      ? sha
      : sha.slice(0, 9);
  const revisions = candidates.map(short);
  const title = group.requested?.title;
  const requestedAt = latest && current.some((r) => !r.native && r.at === latest.at);
  return (
    <Disclosure
      data-anchor
      className="group/review"
      data-target={pullKey('reviews', group)}
      item
      summary={
        <span className="review-summary">
          <span className="min-w-0">
            <PullTitle text={title || group.pull} />
            {title && <span className="mt-0.5 block font-mono text-xs text-muted-foreground">{group.pull}</span>}
          </span>
          {latest ? <time>{requestedAt && 'Demande · '}{dateLabel(latest.at!, at)}</time> : <span aria-hidden />}
          <span className={sentence + ' mt-0 min-[64rem]:mt-0'}>
            <span className={current.length === 1 && candidates.length === 1 && !item.observationFailed ? 'group-open/review:hidden' : undefined}>
              <Summary item={item} />
            </span>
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
          Review demandée{group.requested.author && ' · Auteur de la PR · ' + group.requested.author}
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
      {item.causes.length > 0 && <p className="text-sm/5">{intervention(item.causes)}</p>}
      {talkAbout && (
        <div className="mt-2">
          <Button
            variant="outline"
            onClick={() =>
              talkAbout.open({
                label: `Review ${group.pull}`,
                canonical: `review:${group.repo}#${group.number}`,
              })
            }
          >
            {talkAbout.label}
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
  jump,
  readAnother,
  talkAbout,
}: Scope & {
  retry: () => void;
  active: boolean;
  /** What this space currently lists, for the palette. */
  loaded: RefObject<Loaded[]>;
  jump?: { target?: string };
  /** Called when this space shows another review than the last one read. */
  readAnother: () => void;
  talkAbout?: DiscussionAction;
}) {
  const desktop = useDesktop();
  const d = board.desktop;
  const [pages, setPages] = useState<HistoryPage[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [query, setQuery] = useState('');
  const [onlyCheck, setOnlyCheck] = useState(false);
  const [selectedPull, setSelectedPull] = useState('');
  const [lastJump, setLastJump] = useState<typeof jump>();
  if (lastJump !== jump) {
    setLastJump(jump);
    if (jump?.target?.startsWith('reviews:')) setSelectedPull(jump.target);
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
      [
        item.group.pull,
        item.group.requested?.title,
        item.group.requested?.author,
        item.headline,
        ...item.causes,
        ...item.current.flatMap((run) => [run.github, run.reactions && 'Slack', run.post, run.reactions]),
      ].join(' '),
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
  // Pin even the initial detail. Only a deliberate change of filter or destination
  // can choose another row when a reading changes the order or drops the selection.
  const ordered = sections.flatMap(([, list]) => list);
  const selected = selectedPull
    ? ordered.find(item => pullKey('reviews', item.group) === selectedPull)
    : ordered[0];
  const group = selected?.group;
  useLayoutEffect(() => {
    if (active && desktop && d.dialogue && group && !selectedPull) {
      setSelectedPull(pullKey('reviews', group));
    }
  }, [active, desktop, d.dialogue, group, selectedPull]);
  // Only the reader changes the review shown here. Another one is read from its title.
  const shown = active && desktop && d.dialogue && group ? pullKey('reviews', group) : undefined;
  const lastShown = useRef(shown);
  useLayoutEffect(() => {
    if (!shown || shown === lastShown.current) return;
    if (lastShown.current) readAnother();
    lastShown.current = shown;
  }, [shown, readAnother]);
  const missing = selectedPull && !selected && (
    <p role="status" className="px-5 py-4 text-sm/5">
      {items.some(item => pullKey('reviews', item.group) === selectedPull)
        ? 'Cette review ne correspond plus au filtre.'
        : 'Review absente du dernier relevé.'}
    </p>
  );
  function search(text: string) {
    setQuery(text);
    setSelectedPull('');
  }
  function filter(check: boolean) {
    setOnlyCheck(check);
    setSelectedPull('');
  }
  if (desktop && d.dialogue && items.length > 0) {
    const latestSha = selected?.candidates.length === 1 ? selected.candidates[0] : undefined;
    const shortSha = latestSha ? latestSha.slice(0, 9) : undefined;
    return (
      <div
        data-anchor
        data-part="reviews-desk"
        data-interactive="true"
        className="decision-desk grid grid-cols-[clamp(292px,23cqw,400px)_minmax(0,1fr)_clamp(260px,21cqw,360px)]"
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
            <StatusLabel as="p" tone="warning" className="mx-1 mb-2 text-sm/5">
              Demandes GitHub indisponibles · {githubDate(board)}
            </StatusLabel>
          )}
          {gaps.length > 0 && (
            <p data-part="gaps" className="mx-1 mb-2 text-sm/5">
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
                  onChange={(e) => search(e.target.value)}
                />
              </div>
              {(attentionCount > 0 || onlyCheck) && (
                <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Filtrer par état">
                  <Button
                    variant="ghost"
                    aria-pressed={!onlyCheck}
                    className="h-7 px-2 text-xs aria-pressed:bg-surface-strong aria-pressed:font-semibold aria-pressed:text-foreground"
                    onClick={() => filter(false)}
                  >
                    Toutes ({items.length})
                  </Button>
                  <Button
                    variant="ghost"
                    aria-pressed={onlyCheck}
                    className="h-7 px-2 text-xs aria-pressed:bg-surface-strong aria-pressed:font-semibold aria-pressed:text-foreground"
                    onClick={() => filter(true)}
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
                      const key = pullKey('reviews', item.group);
                      const activeRow = selected === item;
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
                          <span className="mt-1 block whitespace-normal text-xs">
                            <Summary item={item} />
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
        {missing}
        {selected && group && <Fragment key={pullKey('reviews', group)}>
          <section
            aria-label="Détail de la review"
            className="min-w-0 px-[clamp(1.5rem,3cqw,4rem)] pb-10 min-h-[calc(100dvh-6.625rem)]"
          >
            <div data-part="review-detail" className="mx-auto max-w-[54rem]">
              <div className="flex h-14 items-center justify-between gap-3 text-xs text-muted-foreground">
                <span className="flex min-w-0 items-center gap-1.5">
                  <span className="truncate">{group.repo}</span>
                  <ChevronRight aria-hidden className="size-3.5 shrink-0" />
                  <span className="font-medium text-foreground"><PullLink repo={group.repo} number={group.number} /></span>
                </span>
                <time className="shrink-0">Relevé à {dateLabel(board.at, board.at)}</time>
              </div>
              <div className="pt-3 pb-6">
                <div data-passage="title">
                  <PullTitle text={group.requested?.title || group.pull} detail />
                </div>
                {group.requested?.author && (
                  <p data-passage="author" className="mt-1.5 mb-0 text-sm text-muted-foreground">
                    Auteur de la PR · {group.requested.author}
                  </p>
                )}
                <h3 data-passage="status" className="mt-5 mb-0 text-base/6 font-semibold text-foreground">{selected.headline}</h3>
                <p data-passage="intervention" className="mt-1 mb-0 max-w-[65ch] text-[0.9375rem]/6 text-foreground">
                  {intervention(selected.causes) || 'Aucune alerte dans ce relevé.'}
                </p>
              </div>
              <div className="border-t border-border pt-6">
                <h3 className="m-0 mb-5 text-sm font-semibold text-foreground">Suivi automatique</h3>
                <div className="space-y-5">
                  {group.observations.map((w, i) => {
                    const bad = w.state === 'failed';
                    const ok = w.state === 'done' || w.state === 'reviewed';
                    return (
                      <div key={'obs:' + i} data-passage={'obs:' + i} className="flex items-start gap-3.5">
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
                  {selected.current.map((run) => (
                    <Outcome key={run.id} run={run} />
                  ))}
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
            className="sticky top-0 h-[calc(100dvh-6.625rem)] overflow-y-auto overscroll-contain bg-surface-subtle px-[clamp(1.25rem,1.8cqw,2.25rem)] pb-8"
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
            <div className="mt-5 pt-1">
              <h3 className="text-sm font-semibold text-foreground">Révision observée</h3>
              <p className="mt-1 font-mono text-xs text-muted-foreground">{shortSha ?? (selected.candidates.length ? unknownOrder : 'Inconnue')}</p>
            </div>
            {talkAbout && (
              <div className="mt-5 pt-1">
                <h3 className="text-sm font-semibold text-foreground">Chief of Staff</h3>
                <Button
                  variant="soft"
                  className="mt-2.5"
                  onClick={() =>
                    talkAbout.open({
                      label: `Review ${group.pull}`,
                      canonical: `review:${group.repo}#${group.number}`,
                    })
                  }
                >
                  {talkAbout.label}
                  <ArrowUpRight aria-hidden className="size-3.5" />
                </Button>
              </div>
            )}
          </aside>
        </Fragment>}
      </div>
    );
  }

  return (
    <>
      <h1 data-anchor data-reviews-wide="">Reviews</h1>
      <p data-anchor>PR de tes collègues</p>
      {desktop && missing}
      {requests ? (
        <p data-anchor>
          {requests.length >= 50
            ? '50+ demandes · liste limitée aux 50 plus anciennes'
            : requests.length +
              (requests.length === 1 ? ' demande' : ' demandes') +
              ' parmi les 50 plus anciennes'}
        </p>
      ) : (
        <StatusLabel as="p" tone="warning" data-anchor className="text-sm/5">
          Demandes GitHub indisponibles · {githubDate(board)}
        </StatusLabel>
      )}
      {gaps.length > 0 && (
        <p data-anchor data-part="gaps" className="text-sm/5">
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
              onChange={(e) => search(e.target.value)}
            />
          </div>
          {(attentionCount > 0 || onlyCheck) && (
            <div className="flex flex-wrap items-center gap-1" role="group" aria-label="Filtrer par état">
              <Button
                variant="ghost"
                aria-pressed={!onlyCheck}
                className={!onlyCheck ? 'bg-surface-strong text-foreground' : undefined}
                onClick={() => filter(false)}
              >
                Toutes ({items.length})
              </Button>
              <Button
                variant="ghost"
                aria-pressed={onlyCheck}
                className={onlyCheck ? 'bg-surface-strong text-foreground' : undefined}
                onClick={() => filter(true)}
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
