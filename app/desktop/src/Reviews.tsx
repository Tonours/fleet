import { PullLink } from './WebLink';
import { Markdown } from './Markdown';
import { usePoll } from './pollClock';
import { PullTitle } from './Titles';
import { PersonalDetail, type ReviewSheetInfo } from './PersonalDetail';
import {
  CircleCheck,
  CircleDashed,
  CircleX,
  Search,
} from 'lucide-react';
import { Fragment, useMemo, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { useBack, type BackGesture } from './back';
import { dateLabel, failureOf, failures } from './board';
import {
  label,
  pullKey,
  type Attempt,
  type HistoryPage,
  type Personal as PersonalPull,
  type Reading,
  type Scope,
  type Watch,
} from './desktop';
import { composing } from './dialogue';
import type { Tabs } from './inHand';
import { githubStaleAt, isFullHead, reconcileSheets } from './lonePull';
import { behindModal } from './modal';
import type { Loaded } from './Palette';
import type { DiscussionAction } from './Conversation';
import { identity } from './requests';
import { githubDate, heading, sentence } from './Work';
import { ReviewTracking } from './ReviewTracking';

const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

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
  const done =
    !failed &&
    (current.some((r) => r.approved || (!!r.verdict && r.verdict !== 'failed')) ||
      group.observations.some((w) => w.state === 'done' || w.state === 'reviewed'));
  return { group, latest, candidates: [...candidates], current, causes, headline, opinion, observationFailed, done };
}

/** The pull requests that Fleet follows, and whether the review of each one came to its end with nothing left to check. */
export const followedReviews = (board: Reading, history: Attempt[]) =>
  new Map(
    grouped(board, history)
      .filter(({ runs, observations }) => runs.length + observations.length > 0)
      .map((group) => {
        const { done, causes } = assess(group);
        return [pullKey('personal', group), done && !causes.length] as const;
      }),
  );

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
            {title && <span className="mt-1 block font-mono text-xs text-muted-foreground">{group.pull}</span>}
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
        <Outcome key={r.id} run={r} at={at} />
      ))}
      {group.runs.length > current.length && (
        <Disclosure item summary="Essais précédents">
          {group.runs
            .filter((r) => !candidates.includes(r.head))
            .map((run) => (
              <Outcome key={run.id} run={run} at={at} latest={latest?.head ?? undefined} />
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
                label: `la PR ${group.pull}`,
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
  visible = active,
  loaded,
  pages,
  setPages,
  jump,
  held = [],
  tab,
  open: openReview,
  chose,
  onReading,
  talkAbout,
  onSent,
  ...rest
}: Scope & {
  retry: () => void;
  active: boolean;
  visible?: boolean;
  /** What this space currently lists, for the palette. */
  loaded: RefObject<Loaded[]>;
  /** The older attempts that it was asked for: the bar tells of them too. */
  pages: HistoryPage[];
  setPages: (pages: HistoryPage[]) => void;
  jump?: { target?: string; seq?: number; here?: boolean };
  /** What the owner has in hand: each open colleague PR keeps its mounted sheet. */
  held?: Tabs;
  /** The review tab currently shown on the sheet, if any. */
  tab?: string;
  /** Opens a colleague PR from a row of « Reviews » as a work on the shared sheet. */
  open?: (pr: { repo: string; number: number }) => void;
  /** The owner leaves the open review sheet for the list. */
  chose: () => void;
  onReading: (pull?: string) => void;
  talkAbout?: DiscussionAction;
  onSent?: () => void;
}) {
  const scope: Scope = { board, target, disabled, stop, ...rest };
  const d = board.desktop;
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [query, setQuery] = useState('');
  const [onlyCheck, setOnlyCheck] = useState(false);
  const [picked, pick] = useState(jump?.target ?? '');
  const [lastJump, setLastJump] = useState<typeof jump>();
  if (lastJump !== jump) {
    setLastJump(jump);
    if (jump?.target?.startsWith('reviews:')) pick(jump.target);
    if (!jump?.here) {
      setQuery('');
      setOnlyCheck(false);
    }
  }
  const requestsRead = useRef(false);
  const knownRequests = useRef(new Map<string, { requested: NonNullable<ReviewGroup['requested']>; at: string }>());
  const listRef = useRef<HTMLDivElement>(null);
  const missingRef = useRef<HTMLParagraphElement>(null);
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
  const requestsUnavailable = !requests;
  if (requests) {
    const at = board.prs?.readAt ?? board.at;
    requestsRead.current = true;
    knownRequests.current = new Map(
      requests.map((r) => [pullKey('reviews', r), { requested: { title: r.title, author: r.author }, at }]),
    );
  }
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

  const [drawn, draw] = useState<readonly { key: number; tab?: string; item: (typeof items)[number] }[]>([]);
  const chosen = picked ? items.find((item) => pullKey('reviews', item.group) === picked) : undefined;
  const known = drawn.map(({ item }) => item).find((item) => pullKey('reviews', item.group) === picked);
  const sheetOpen = !!d.dialogue && !!tab;
  // An unavailable requests poll cannot establish that an open review left the list,
  // but a request already removed by a complete reading must never come back on a later null.
  const selected = !tab ? undefined : (chosen ?? (requestsUnavailable && known && knownRequests.current.has(picked) ? known : undefined));
  const selection = selected && pullKey('reviews', selected.group);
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

  const backToList = () => {
    const targetPull = selection ?? picked;
    flushSync(chose);
    const row = targetPull
      ? listRef.current?.querySelector<HTMLElement>(`button[data-target="${CSS.escape(targetPull)}"]`)
      : undefined;
    (row ?? listRef.current?.querySelector<HTMLElement>('h1'))?.focus({ preventScroll: true });
  };
  const up = jump?.here ? backToList : undefined;
  const upGesture: BackGesture | undefined = up
    ? {
        kind: 'page',
        peek: () => ({
          open() {
            if (matchMedia('(min-width: 75rem)').matches) return null;
            const split = listRef.current?.closest<HTMLElement>('[data-part=split]');
            const mainPane = listRef.current?.closest<HTMLElement>('#main-pane');
            if (!split || !mainPane) return null;
            return { container: split, front: mainPane, under: null };
          },
          close() {},
        }),
      }
    : undefined;
  useBack(active && !!d.dialogue && sheetOpen && removed && !!up, () => up!(), 'sheet', upGesture);
  useLayoutEffect(() => {
    if (!active || !d.dialogue || !sheetOpen || !removed) return;
    const focused = document.activeElement;
    if (focused === document.body || !focused?.getClientRects().length) {
      missingRef.current?.focus({ preventScroll: true });
    }
  }, [active, d.dialogue, sheetOpen, removed]);

  function search(text: string) {
    setQuery(text);
    chose();
  }
  function filter(check: boolean) {
    setOnlyCheck(check);
    chose();
  }
  const byState = (attentionCount > 0 || onlyCheck) && (
    <div role="group" aria-label="Filtrer par état" className="flex w-fit max-w-full flex-wrap rounded-md bg-accent p-0.5">
      {([['Toutes', items.length, false], ['À vérifier', attentionCount, true]] as const).map(([name, count, check]) => (
        <Button
          key={name}
          variant="ghost"
          aria-pressed={onlyCheck === check}
          className="rounded-sm px-2.5 py-0.75 -outline-offset-2 aria-pressed:bg-switched aria-pressed:text-foreground aria-pressed:shadow-(--switched-depth) forced-colors:aria-pressed:underline"
          onClick={() => filter(check)}
        >
          {name} ({count})
        </Button>
      ))}
    </div>
  );

  function buildReviewProps(item: (typeof items)[number]): { pr: PersonalPull; info: ReviewSheetInfo } {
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
          {!group.observations.length && !item.current.length && (
            <p className="m-0 text-sm text-muted-foreground">Aucun passage enregistré pour cette révision.</p>
          )}
        </div>
        {group.runs.length > item.current.length && (
          <Disclosure className="mt-4 border-t border-b-0 pt-3" item summary="Essais précédents">
            {group.runs
              .filter((r) => !item.candidates.includes(r.head))
              .map((run) => (
                <Outcome key={run.id} run={run} at={board.at} latest={item.latest?.head ?? undefined} />
              ))}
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
        causes: item.causes,
        failed,
        done,
        headline: item.headline,
        advice: intervention(item.causes),
        revisionLabel,
        trackingCount: group.observations.length + item.current.length,
        latestAt: item.latest?.at ?? undefined,
        tracking,
      },
    };
  }

  if (d.dialogue) {
    return (
      <>
        <div
          ref={listRef}
          hidden={sheetOpen}
          data-anchor
          data-interactive="true"
          data-part="reviews-desk"
        >
          <div data-part="head" className="-mx-(--inset)">
            <h1 tabIndex={-1} className="mr-auto outline-none">Reviews</h1>
            <span aria-hidden className="text-sm text-muted-foreground tabular-nums">
              {items.length}
            </span>
          </div>
          <div data-part="feed-column" className="max-w-(--measure) py-6">
            {requests ? (
              <p data-anchor className="m-0 text-sm text-muted-foreground">
                {requests.length >= 50
                  ? '50+ demandes · liste limitée aux 50 plus anciennes'
                  : requests.length +
                    (requests.length === 1 ? ' demande' : ' demandes') +
                    ' parmi les 50 plus anciennes'}
              </p>
            ) : (
              <StatusLabel as="p" tone="warning" className="m-0 text-sm/5">
                Demandes GitHub indisponibles · {githubDate(board)}
              </StatusLabel>
            )}
            {gaps.length > 0 && (
              <p data-part="gaps" className="mt-2 mb-0 text-sm/5">
                Relevé incomplet · {gaps.join(' · ')}
              </p>
            )}
            {(items.length > 6 || query.length > 0 || onlyCheck) && (
              <div className="mt-3 space-y-2">
                <div className="relative">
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
                {byState}
              </div>
            )}
            <div className="mt-2">
              {sections.map(
                ([name, rows]) =>
                  rows.length > 0 && (
                    <section key={name}>
                      <h2 className="mt-6 mb-1 flex items-baseline justify-between text-xs font-semibold text-muted-foreground">
                        <span>{name}</span>
                        <span aria-hidden className="font-normal tabular-nums">
                          {rows.length}
                        </span>
                      </h2>
                      {rows.map((item) => {
                        const rowKey = pullKey('reviews', item.group);
                        const activeRow = selection === rowKey;
                        return (
                          <Button
                            key={rowKey}
                            data-item
                            data-pull={identity(item.group)}
                            data-target={rowKey}
                            variant="ghost"
                            size="row"
                            aria-current={activeRow ? 'true' : undefined}
                            className="desk-row -mx-3 w-[calc(100%+1.5rem)] rounded-md"
                            onClick={() => {
                              pick(rowKey);
                              openReview?.(item.group);
                            }}
                          >
                            <span className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
                              <span className="min-w-0">{item.group.repo}</span>
                              <span className="shrink-0 tabular-nums">#{item.group.number}</span>
                            </span>
                            <span className="block text-sm/5 font-semibold text-foreground">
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
              {!items.length && <p className="py-3">Aucune review dans ce relevé.</p>}
              {items.length > 0 && !filtered.length && (
                <p role="status" className="py-3 text-sm">
                  Aucune review ne correspond à ce filtre.
                </p>
              )}
            </div>
            <div className="mt-6 border-t border-border pt-3 text-xs text-muted-foreground">
              <p className="m-0">{d.history.total} enregistrements conservés</p>
              {error && <p role="status">{error}</p>}
              {next && (
                <Button
                  variant="outline"
                  className="mt-2"
                  aria-disabled={disabled || busy}
                  during="Lecture…"
                  onClick={() => load(archive.length)}
                >
                  Charger les anciens essais
                </Button>
              )}
            </div>
          </div>
        </div>
        {sheetOpen && removed && (
          <section
            aria-label="Review introuvable"
            data-part="sheet"
            data-target={picked}
            className="scroller h-full min-w-0 wrap-anywhere"
            onKeyDown={(e) => {
              if (e.key !== 'Escape' || e.defaultPrevented || composing(e.nativeEvent) || behindModal(e.nativeEvent) || !up) return;
              e.preventDefault();
              up();
            }}
          >
            <div className="order-sheet max-w-(--measure)">
              <p ref={missingRef} data-part="missing-pull" role="status" tabIndex={-1} className="my-6 text-sm wrap-anywhere outline-none">
                {known ? `${known.group.repo} #${known.group.number}` : picked.replace(/^reviews:/, '').replace('#', ' #')}{' '}
                {requestsUnavailable && !requestsRead.current
                  ? 'ne s’affiche pas : les demandes de review n’ont pas pu être lues.'
                  : 'est absente du dernier relevé.'}
                {up ? ' Retourne à Reviews pour choisir une autre review.' : ''}
              </p>
              <div>
                <Button variant="outline" onClick={up ?? backToList}>
                  {up ? 'Retour à Reviews' : 'Ouvrir Reviews'}
                </Button>
              </div>
            </div>
          </section>
        )}
        {kept.map(({ key: sheetKey, item }) => {
          const { pr, info } = buildReviewProps(item);
          return (
            <PersonalDetail
              key={sheetKey}
              scope={scope}
              omitted={false}
              outsideHour={false}
              pr={pr}
              review={info}
              hidden={!sheetOpen || sheetKey !== page?.key}
              active={active && sheetOpen && sheetKey === page?.key}
              up={up}
              upGesture={upGesture}
              talkAbout={talkAbout}
              onSent={onSent}
            />
          );
        })}
      </>
    );
  }

  return (
    <>
      <div data-part="head" className="-mx-(--inset)">
        <h1 className="outline-none">Reviews</h1>
      </div>
      <div data-part="feed-column" className="max-w-[72rem] py-6">
      <p data-anchor className="mt-0">PR de tes collègues</p>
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
      {picked && !chosen && (
        <p role="status" className="my-2 text-sm/5">
          Review absente du dernier relevé.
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
          {byState}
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
          during="Lecture…"
          onClick={() => load(archive.length)}
        >
          Charger les anciens essais
        </Button>
      )}
      </div>
    </>
  );
}
