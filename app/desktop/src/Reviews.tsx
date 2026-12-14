import { usePoll } from './pollClock';
import { Fragment, useMemo, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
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
import { githubDate, heading, sentence } from './Work';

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
    <div data-part="outcome">
      <strong>
        {run.head}
        {latest && run.head !== latest && ' · Ancienne révision'}
      </strong>
      <time> · {dateLabel(run.at)}</time>
      <p>
        {evidence}
        {run.state && ' · ' + label(run.state)}
      </p>
      {local && (
        <p>
          {run.attempts} tentative{run.attempts === 1 ? '' : 's'} · Dernière note uniquement
          {run.note && ' · ' + run.note}
        </p>
      )}
      {!local && (
        <p>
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

function Review({ item, at }: { item: ReturnType<typeof assess>; at: string }) {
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
        <>
          <span className="flex flex-wrap items-baseline justify-between gap-x-5">
            <strong>{title ?? group.pull}</strong>
            {latest && <time>{dateLabel(latest.at!, at)}</time>}
          </span>
          <span className={sentence}>
            {title && <span className="mr-3">{group.pull}</span>}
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
        </>
      }
    >
      {group.requested && <p>Review demandée{group.requested.author && ' par ' + group.requested.author}</p>}
      {group.observations.map((w, i) => (
        <p key={i}>
          Observation · {label(w.state)} · {w.sha || 'Révision inconnue'}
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
}: Scope & {
  retry: () => void;
  active: boolean;
  /** What this space currently lists, for the palette. */
  loaded: RefObject<Loaded[]>;
}) {
  const d = board.desktop;
  const [pages, setPages] = useState<HistoryPage[]>([]);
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
  const sections: [string, typeof items][] = [
    ['À vérifier', items.filter((item) => item.causes.length > 0)],
    ['Suivies par Fleet', items.filter((item) => item.causes.length === 0)],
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
  return (
    <>
      <h1 data-anchor>Reviews</h1>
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
      {sections.map(
        ([name, rows]) =>
          rows.length > 0 && (
            <Fragment key={name}>
              <h2 data-anchor className={heading}>
                {name}
              </h2>
              {rows.map((item) => (
                <Review key={item.group.pull.toLowerCase()} item={item} at={board.at} />
              ))}
            </Fragment>
          ),
      )}
      {!items.length && <p>Aucune review dans ce relevé.</p>}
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
