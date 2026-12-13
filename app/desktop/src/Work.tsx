import { Fragment, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { CopyButton } from '#components/copy-button';
import { Disclosure } from '#components/disclosure';
import { StatusLabel, type Tone } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { dateLabel, failureOf, failures } from './board';
import type { ReviewResult } from './proofs';
import { Requests } from './Requests';
import {
  label,
  type Attempt,
  type Discuss,
  type HistoryPage,
  type Member,
  type Mission,
  type Reading,
  type Scope,
  type Watch,
} from './desktop';

const tones: Record<string, Tone> = { blocked: 'warning', failed: 'destructive', error: 'destructive' };

/** A state in words. Trouble also carries its icon. */
function State({ value, children }: { value: string; children?: ReactNode }) {
  return (
    <StatusLabel tone={tones[value]}>
      {label(value)}
      {children}
    </StatusLabel>
  );
}

type Row = { board: Reading; mission: Mission; member: Member; discuss: Discuss };
function Agent({ board, mission, member, discuss }: Row) {
  const thread = board.threads.items.find((t) => t.id === member.id);
  const estimate = thread?.progress?.estimate;
  return (
    <Disclosure
      data-anchor
      item
      summary={
        <>
          <span className="flex flex-wrap items-baseline justify-between gap-x-5">
            <strong>{member.pane?.agent || member.slug}</strong>
            <State value={tones[member.state] ? member.state : member.stage}>
              {estimate && (estimate.late ? ' · Estimation dépassée' : ' · ≈ ' + estimate.percent + ' %')}
            </State>
          </span>
          <span className="text-muted-foreground">{member.note || member.fact}</span>
        </>
      }
    >
      <p>
        {member.project} · {label(member.state)} · {label(member.stage)}
        {member.wake && ' · ' + member.wake}
      </p>
      {member.activity?.at && (
        <p>
          {member.activity.tool} · {dateLabel(member.activity.at, board.at)}
          {member.activity.stalled && ' · Sans activité récente'}
        </p>
      )}
      {thread?.noteAt && <p>Dernière note · {dateLabel(thread.noteAt, board.at)}</p>}
      {estimate && <p>Estimation fondée sur {thread.progress?.sample} tâches comparables.</p>}
      {member.session && <Session id={member.session} harness={member.pane?.harness} />}
      <Button data-action="discuss" variant="outline" onClick={() => discuss(mission.id, mission.name)}>
        En parler
      </Button>
    </Disclosure>
  );
}

function Session({ id, harness }: { id: string; harness?: string }) {
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
      <p>
        Session {id}
        {harness && ' · ' + harness}
      </p>
      <CopyButton value={id} label="Copier l’ID" />
    </div>
  );
}

const heading = 'mt-7 mb-1 text-[0.8125rem] font-semibold text-foreground';

export function Fleet({ board, discuss }: { board: Reading; discuss: Discuss }) {
  const { agents, missions, others, moreLive } = board.desktop;
  /** An agent already shown at work names its mission. */
  const busy = (agent: (typeof agents)[number]) =>
    missions.find((m) =>
      m.members.some((x) => x.pane?.agent === agent.name && (!agent.project || x.project === agent.project)),
    )?.name;
  return (
    <>
      <h1 data-anchor>Flotte</h1>
      {moreLive > 0 && <p data-anchor>{moreLive} sujets actifs ou tickets hors du relevé.</p>}
      {/* Every row stays a direct child of the space: scroll anchoring relies on it. */}
      {missions.map((m) => (
        <Fragment key={m.id}>
          <div
            data-anchor
            data-mission={m.id}
            className="flex flex-wrap items-baseline justify-between gap-x-4"
          >
            <h2 className={heading}>{m.name}</h2>
            {!m.members.length && (
              <Button data-item data-action="discuss" variant="outline" onClick={() => discuss(m.id, m.name)}>
                En parler
              </Button>
            )}
          </div>
          {!m.members.length && <p data-anchor>{m.fact || 'Aucun agent sur cette mission.'}</p>}
          {m.members.map((member) => (
            <Agent key={member.id} board={board} mission={m} member={member} discuss={discuss} />
          ))}
        </Fragment>
      ))}
      {others.length > 0 && (
        <h2 data-anchor className={heading}>
          Sessions sans mission
        </h2>
      )}
      {others.map((p) => (
        <Disclosure
          data-anchor
          item
          key={p.session}
          summary={
            <span className="flex flex-wrap items-baseline justify-between gap-x-5">
              <strong>{p.name}</strong>
              <State value={p.state} />
            </span>
          }
        >
          <Session id={p.session} />
        </Disclosure>
      ))}
      <h2 data-anchor className={heading}>
        {agents.length} agent{agents.length === 1 ? '' : 's'} dans le relevé
      </h2>
      {agents.map((a) => (
        <Disclosure
          data-anchor
          item
          key={JSON.stringify([a.project, a.name])}
          summary={
            <>
              <span className="flex flex-wrap items-baseline justify-between gap-x-5">
                <strong>{a.name}</strong>
                <State value={a.state} />
              </span>
              <span className="text-muted-foreground">
                {[a.project, busy(a) ?? 'Sans mission'].filter(Boolean).join(' · ')}
              </span>
            </>
          }
        >
          <p>{a.fact}</p>
        </Disclosure>
      ))}
    </>
  );
}

const actions: Record<string, string> = {
  merge: 'À fusionner',
  feedback: 'Retours à traiter',
  blocked: 'CI ou conflits',
  announce: 'À annoncer',
  waiting: 'En attente de review',
  progress: 'En cours',
};

type PersonalProps = Scope & {
  active: boolean;
  /** Show only what moved in the last hour. */
  recent: boolean;
  setRecent: (recent: boolean) => void;
  inspect?: ReviewResult;
  /** Open the request of a pull request, whatever GitHub says. */
  consult?: ReviewResult;
};
export function Personal({ active, recent, setRecent, inspect, consult, ...scope }: PersonalProps) {
  const { board } = scope;
  const { prs } = board;
  const rows = (prs?.groups ?? []).flatMap((group) => group.items);
  const requests = consult && (
    <Requests scope={scope} active={active} listed={inspect ? rows : []} consult={consult} />
  );
  if (!prs)
    return (
      <>
        <h1>Mes PR</h1>
        <StatusLabel as="p" tone="warning">
          Lecture GitHub indisponible. Fleet réessaie à chaque relevé.
        </StatusLabel>
        {requests}
      </>
    );
  const now = Date.parse(board.at);
  const groups = (prs.groups ?? []).map((group) => ({
    ...group,
    items: group.items.filter((pr) => {
      const age = now - Date.parse(pr.updatedAt ?? '');
      return !recent || !Number.isFinite(age) || age <= 3600000;
    }),
  }));
  return (
    <>
      <div data-anchor className="flex flex-wrap items-center justify-between gap-x-5">
        <h1>Mes PR</h1>
        <label className="flex cursor-pointer items-center gap-1.5 text-[0.8125rem] text-muted-foreground">
          <input
            type="checkbox"
            className="m-0 accent-foreground"
            aria-keyshortcuts="H"
            checked={recent}
            onChange={(e) => setRecent(e.currentTarget.checked)}
          />
          Dernière heure
          <Kbd aria-hidden>H</Kbd>
        </label>
      </div>
      <p data-anchor>
        {prs.read} PR lues sur {prs.total}
        {prs.readAt && ' · ' + dateLabel(prs.readAt, board.at)}
      </p>
      {requests}
      {!groups.some((g) => g.items.length) && <p>Aucune PR dans cette sélection.</p>}
      {groups
        .filter((g) => g.items.length)
        .map((g) => (
          <section key={g.key} data-anchor>
            <h2 className={heading}>{actions[g.key] || g.key}</h2>
            {g.items.map((pr) => (
              <Disclosure
                item
                key={pr.repo + '#' + pr.number}
                summary={
                  <>
                    <span className="flex flex-wrap items-baseline justify-between gap-x-5">
                      <strong>{pr.title}</strong>
                      <time>{pr.updatedAt ? dateLabel(pr.updatedAt, board.at) : 'Date inconnue'}</time>
                    </span>
                    <span className="flex flex-wrap gap-x-4 text-muted-foreground">
                      <span>
                        {pr.repo} #{pr.number}
                      </span>
                      <span>{pr.fact}</span>
                      {pr.forYou && <span className="font-medium text-foreground">Pour toi</span>}
                    </span>
                  </>
                }
              >
                <p>Révision {pr.head ?? 'inconnue'}</p>
                {inspect && (
                  <Button variant="outline" onClick={() => inspect({ repo: pr.repo, number: pr.number })}>
                    Voir le résultat
                  </Button>
                )}
              </Disclosure>
            ))}
          </section>
        ))}
    </>
  );
}

interface ReviewGroup {
  title: string;
  requested?: string;
  runs: Attempt[];
  observations: Watch[];
}

function grouped(board: Reading, history: Attempt[]) {
  const groups = new Map<string, ReviewGroup>();
  function get(row: { repo: string; number: number }) {
    const key = row.repo.toLowerCase() + '#' + row.number;
    if (!groups.has(key))
      groups.set(key, { title: row.repo + ' #' + row.number, runs: [], observations: [] });
    return groups.get(key)!;
  }
  for (const w of board.desktop.watch) get(w).observations.push(w);
  const unique = new Map<string, Attempt>();
  for (const a of [...history, ...board.desktop.history.items]) unique.set(a.id, a);
  for (const a of [...unique.values()].sort((a, b) => b.at.localeCompare(a.at) || b.id.localeCompare(a.id)))
    get(a).runs.push(a);
  for (const pr of board.prs?.requests ?? []) get(pr).requested = pr.title ?? 'Review demandée';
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

function Review({ group, at, partial }: { group: ReviewGroup; at: string; partial: boolean }) {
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
  const short = (sha: string) =>
    [...candidates].some((other) => other !== sha && other.slice(0, 9) === sha.slice(0, 9))
      ? sha
      : sha.slice(0, 9);
  const revisions = [...candidates].map(
    (sha) =>
      short(sha) + (current.some((r) => r.head === sha && r.approved) ? ' · Approuvée sur GitHub' : ''),
  );
  return (
    <Disclosure
      data-anchor
      item
      summary={
        <>
          <span className="subject">
            <strong>{group.title}</strong>
            {latest && <time>{dateLabel(latest.at!, at)}</time>}
          </span>
          <span className="change">
            {revisions.length > 1
              ? 'Ordre inconnu · ' + revisions.join(' / ')
              : revisions.length
                ? 'Révision observée · ' + revisions[0]
                : 'Révision inconnue'}
            {partial && ' · Historique partiel'}
            {group.runs.some((r) => r.delivery === 'unavailable') && ' · Incident Slack'}
          </span>
        </>
      }
    >
      {group.requested && <p>{group.requested}</p>}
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
            .filter((r) => !candidates.has(r.head))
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
}: Scope & { retry: () => void; active: boolean }) {
  const d = board.desktop;
  const [pages, setPages] = useState<HistoryPage[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const pending = useRef(false);
  const live = useRef(true);
  const rotation = useRef(0);
  const boundary = d.history.next;
  const key = JSON.stringify(boundary);
  const previous = useRef(key);
  // Never stitch pages to a different continuation, even on a large burst.
  const archive = previous.current === key ? pages : [];
  const next = (archive.at(-1) ?? d.history).next;
  const requests = board.prs?.requests;
  const groups = grouped(
    board,
    archive.flatMap((page) => page.items),
  );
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
  }, [d.history, active]);
  return (
    <>
      <h1 data-anchor>Reviews</h1>
      <p data-anchor>
        {!requests
          ? 'Demandes GitHub indisponibles'
          : requests.length >= 50
            ? '50+ demandes · liste limitée aux 50 plus anciennes'
            : requests.length +
              (requests.length === 1 ? ' demande' : ' demandes') +
              ' parmi les 50 plus anciennes'}
      </p>
      {d.watchError && <p data-anchor>Observations indisponibles.</p>}
      {d.watchMore > 0 && <p data-anchor>{d.watchMore} observations hors du relevé.</p>}
      {d.requestsMore > 0 && <p data-anchor>{d.requestsMore} demandes hors du tableau de bord.</p>}
      <h2 data-anchor>{d.history.total} enregistrements conservés</h2>
      {groups.map((g) => (
        <Review key={g.title.toLowerCase()} group={g} at={board.at} partial={!!next} />
      ))}
      {error && <p role="status">{error}</p>}
      {next && (
        <Button
          variant="outline"
          className="my-2"
          aria-disabled={disabled || busy}
          onClick={() => void load(archive.length)}
        >
          Anciens essais
        </Button>
      )}
    </>
  );
}
