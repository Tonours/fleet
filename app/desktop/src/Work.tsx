import { missionTitle, PullTitle, statusText } from './Titles';
import { PersonalDetail } from './PersonalDetail';
import { Fragment, useLayoutEffect, useState, type ReactNode } from 'react';
import { CopyButton } from '#components/copy-button';
import { Disclosure } from '#components/disclosure';
import { StatusLabel, type BadgeTone } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { cn } from '#lib/utils';
import { waitingFor } from './activity';
import { dateLabel } from './board';
import type { ReviewResult } from './proofs';
import { Requests } from './ExistingRequests';
import { identity } from './requests';
import {
  label,
  missionOf,
  pullKey,
  type Discuss,
  type Member,
  type Mission,
  type Reading,
  type Scope,
} from './desktop';

/** The second line of a row. */
export const sentence = 'block text-[0.8125rem]/5 text-muted-foreground';

const tones: Record<string, BadgeTone> = { blocked: 'warning', failed: 'destructive', error: 'destructive' };

/** A state in words. Trouble alone takes a badge and its icon, so it stands out of the list. */
function State({ value, children }: { value: string; children?: ReactNode }) {
  const tone: BadgeTone | undefined = tones[value];
  return (
    <StatusLabel tone={tone} badge={!!tone} className={tone ? undefined : 'text-xs/5 text-muted-foreground'}>
      {label(value)}
      {children}
    </StatusLabel>
  );
}

type Contact = { writeAgent?: import('./AgentDialogue').WriteAgent };
type Row = Contact & { board: Reading; mission: Mission; member: Member; last: boolean; discuss: Discuss };
function Agent({ board, mission, member, last, discuss, writeAgent }: Row) {
  const thread = board.threads.items.find((t) => t.id === member.id);
  const estimate = thread?.progress?.estimate;
  return (
    <Disclosure
      data-anchor
      data-target={'member:' + member.id}
      item
      className={last ? 'border-0 mb-2' : undefined}
      summary={
        <span className="agent-summary">
          <strong>{member.pane?.agent || missionTitle(member.slug)}</strong>
          <State value={tones[member.state] ? member.state : member.stage}>
            {estimate && (estimate.late ? ' · Estimation dépassée' : ' · ≈ ' + estimate.percent + ' %')}
          </State>
          <span className={sentence}>{member.note || statusText(member.fact)}</span>
        </span>
      }
    >
      <p>
        {member.project} · {label(member.state)} · {label(member.stage)}
        {member.wake && ' · ' + member.wake}
      </p>
      {member.work && (
        <>
          {member.work.dependencies.map(dep => (
            <p key={dep.kind + ':' + dep.target}>{waitingFor(mission, dep)} · {dep.reason} · {dateLabel(dep.since, board.at)}</p>
          ))}
          {member.work.correction && <p>En correction · {member.work.correction}</p>}
          <p>Prochaine étape · {member.work.nextStep}</p>
        </>
      )}
      {member.activity?.at && (
        <p>
          {member.activity.tool} · {dateLabel(member.activity.at, board.at)}
          {member.activity.stalled && ' · Sans activité récente'}
        </p>
      )}
      {thread?.noteAt && <p>Dernière note · {dateLabel(thread.noteAt, board.at)}</p>}
      {estimate && <p>Estimation fondée sur {thread.progress?.sample} tâches comparables.</p>}
      {member.session && <Session id={member.session} harness={member.pane?.harness} />}
      <div className="flex flex-wrap gap-2">
        {writeAgent && member.generation && mission.root && (
          <Button
            variant="outline"
            onClick={(event) => {
              // WebKit does not focus a clicked button. Save it as the return point.
              event.currentTarget.focus({ preventScroll: true });
              writeAgent(mission, member);
            }}
          >
            Fil privé de {member.pane?.agent || missionTitle(member.slug)}
          </Button>
        )}
        <Button data-action="discuss" variant="outline" onClick={() => discuss(mission.id, mission.name)}>
          En parler
        </Button>
      </div>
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

export const heading = 'mt-6 mb-1 text-[0.8125rem]/5 font-semibold text-foreground';

export function Fleet({
  board,
  discuss,
  writeAgent,
  archive,
}: Contact & { archive?: ReactNode; board: Reading; discuss: Discuss }) {
  const { agents, missions, others, moreLive } = board.desktop;
  return (
    <>
      <div data-anchor className="flex flex-wrap items-baseline justify-between gap-3">
        <h1>Flotte</h1>
        {archive}
      </div>
      {moreLive > 0 && <p data-anchor>{moreLive} sujets actifs ou tickets hors du relevé.</p>}
      {/* Every row stays a direct child of the space: scroll anchoring relies on it. */}
      {missions.map((m) => (
        <Fragment key={m.id}>
          <div
            data-anchor
            data-mission={m.id}
            className={m.members.length === 1 && (m.members[0].pane?.agent || m.members[0].slug) === m.name
              ? 'sr-only focus-within:not-sr-only'
              : 'flex flex-wrap items-baseline justify-between gap-x-4'}
          >
            <h2 data-target={'mission:' + m.id} tabIndex={-1} className={heading}>
              {missionTitle(m.name)}
            </h2>
            {!m.members.length && (
              <Button data-item data-action="discuss" variant="outline" onClick={() => discuss(m.id, m.name)}>
                En parler
              </Button>
            )}
          </div>
          {!m.members.length && <p data-anchor>{statusText(m.fact) || 'Aucun agent sur cette mission.'}</p>}
          {m.members.map((member, i) => (
            <Agent
              key={member.id}
              board={board}
              mission={m}
              member={member}
              last={i === m.members.length - 1}
              writeAgent={writeAgent}
              discuss={discuss}
            />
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
          data-target={'session:' + p.session}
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
          data-target={'agent:' + JSON.stringify([a.project, a.name])}
          summary={
            <>
              <span className="flex flex-wrap items-baseline justify-between gap-x-5">
                <strong>{a.name}</strong>
                <State value={a.state} />
              </span>
              <span className={sentence}>
                {[a.project, missionTitle(missionOf(missions, a)?.name ?? 'Sans mission')].filter(Boolean).join(' · ')}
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

/** When GitHub last answered. Fleet reads it again by itself, so there is nothing to retry here. */
export function githubDate(board: Reading) {
  const at = board.prs?.readAt ?? board.sources.find((s) => s.name.toLowerCase() === 'github')?.readAt;
  return at ? 'Dernière lecture · ' + dateLabel(at, board.at) : 'Dernière lecture · date inconnue';
}

const actions: Record<string, string> = {
  merge: 'À fusionner',
  feedback: 'Retours à traiter',
  blocked: 'CI ou conflits',
  announce: 'À annoncer',
  waiting: 'En attente de review',
  progress: 'En cours',
};

/** Moved in the last hour, or at an unknown date. */
export function isRecent(pr: { updatedAt: string | null }, board: Reading) {
  const age = Date.parse(board.at) - Date.parse(pr.updatedAt ?? '');
  return !Number.isFinite(age) || age <= 3600000;
}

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
  const [picked, pick] = useState('');
  const groups = (prs?.groups ?? []).map((group) => ({
    ...group,
    items: group.items.filter((pr) => !recent || isRecent(pr, board)),
  }));
  // A row hidden by the filter leads nowhere: its request has to stay in the other list.
  const rows = groups.flatMap((group) => group.items);
  const [last, remember] = useState<(typeof rows)[number]>();
  const chosen = rows.find((row) => identity(row) === picked);
  // An incomplete poll cannot establish that the selected PR has left the list.
  const missing = !prs || (prs.read < prs.total && !chosen && last && identity(last) === picked &&
    (!recent || isRecent(last, board)));
  const selected = missing ? last : chosen ?? rows[0];
  const selection = selected && identity(selected);
  useLayoutEffect(() => {
    if (active && board.desktop.personalDetail && prs) {
      remember(selected);
      if (selection) pick(selection);
    }
  }, [active, board.desktop.personalDetail, prs, selected, selection]);
  const listed = inspect ? rows : [];
  const requests = consult && (
    <Requests scope={scope} active={active} listed={listed} consult={consult} />
  );
  const header = !prs ? (
    <>
      <h1>Mes PR</h1>
      <StatusLabel as="p" tone="warning">
        Lecture GitHub indisponible · {githubDate(board)}
      </StatusLabel>
    </>
  ) : (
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
    </>
  );
  if (board.desktop.personalDetail) {
    return (
      <div
        data-anchor
        data-interactive="true"
        data-part="personal-desk"
        className="decision-desk min-[64rem]:grid min-[64rem]:grid-cols-[clamp(292px,23vw,448px)_minmax(0,1fr)]"
      >
        <aside
          aria-label="Liste des PR"
          className="min-[64rem]:sticky min-[64rem]:top-0 max-h-[36dvh] overflow-y-auto overscroll-contain border-border bg-surface-subtle p-5 min-[64rem]:max-h-[calc(100dvh-6.5rem)] min-[64rem]:border-r"
        >
          {header}
          {groups
            .filter((group) => group.items.length)
            .map((group) => (
              <section key={group.key}>
                <h2 className={heading}>{actions[group.key] || group.key}</h2>
                {group.items.map((pr) => (
                  <Button
                    variant="ghost"
                    size="row"
                    data-item
                    data-pull={identity(pr)}
                    data-target={pullKey('personal', pr)}
                    key={identity(pr)}
                    onClick={(event) => {
                      if (selection !== identity(pr)) event.currentTarget.closest('main')?.scrollTo(0, 0);
                      pick(identity(pr));
                    }}
                    aria-current={selected === pr ? 'true' : undefined}
                    className="block p-3 aria-[current=true]:bg-surface-strong"
                  >
                    <span className={sentence}>
                      {pr.repo} #{pr.number} {pr.forYou && '· Pour toi'}
                    </span>
                    <PullTitle text={pr.title} />
                    <span className={sentence}>
                      {statusText(pr.fact)} · {pr.updatedAt ? dateLabel(pr.updatedAt, board.at) : 'Date inconnue'}
                    </span>
                  </Button>
                ))}
              </section>
            ))}
          {requests}
        </aside>
        {selected ? (
          <PersonalDetail
            key={identity(selected)}
            scope={scope}
            omitted={!!missing}
            pr={selected}
            active={active}
            inspect={missing ? undefined : inspect}
          />
        ) : (
          prs && <p className="p-6">Aucune PR dans cette sélection.</p>
        )}
      </div>
    );
  }
  return (
    <>
      {header}
      {requests}
      {prs && !groups.some((g) => g.items.length) && <p>Aucune PR dans cette sélection.</p>}
      {groups
        .filter((g) => g.items.length)
        .map((g) => (
          <section key={g.key} data-anchor>
            <h2 className={heading}>{actions[g.key] || g.key}</h2>
            {g.items.map((pr) => (
              <Disclosure
                item
                key={pr.repo + '#' + pr.number}
                data-target={pullKey('personal', pr)}
                data-pull={identity(pr)}
                summary={
                  <>
                    <span className="flex flex-wrap items-baseline justify-between gap-x-5">
                      <PullTitle text={pr.title} />
                      <time>{pr.updatedAt ? dateLabel(pr.updatedAt, board.at) : 'Date inconnue'}</time>
                    </span>
                    <span className={cn(sentence, 'flex flex-wrap gap-x-3')}>
                      <span>
                        {pr.repo} #{pr.number}
                      </span>
                      <span>{statusText(pr.fact)}</span>
                      {pr.forYou && <StatusLabel badge>Pour toi</StatusLabel>}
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
