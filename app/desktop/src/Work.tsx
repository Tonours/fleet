import { Revision } from './Revision';
import { PullLink } from './WebLink';
import { usePoll } from './pollClock';
import { memberState, pullState, statusText } from './facts';
import { missionDisplay, missionTitle, PullTitle } from './Titles';
import { PersonalDetail } from './PersonalDetail';
import type { DiscussionAction } from './Conversation';
import {
  ArrowUpRight,
  ChevronDown,
  ChevronRight,
  CircleCheck,
  Clock3,
  MessageCircle,
  Search,
  UsersRound,
} from 'lucide-react';
import { Fragment, useMemo, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { CopyButton } from '#components/copy-button';
import { Disclosure } from '#components/disclosure';
import { StatusLabel, type BadgeTone } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Input } from '#components/ui/input';
import { Kbd } from '#components/ui/kbd';
import { NativeSelect } from '#components/ui/native-select';
import { cn } from '#lib/utils';
import { waitingFor } from './activity';
import { dateLabel } from './board';
import type { ReviewResult } from './proofs';
import { Requests } from './ExistingRequests';
import { host } from './phone';
import { useSingleKeys } from './singleKeys';
import { identity } from './requests';
import {
  label,
  pullKey,
  type Discuss,
  type Member,
  type Mission,
  type Reading,
  type Scope,
} from './desktop';

/** The second line of a row. */
export const sentence = 'block text-sm text-muted-foreground';

const tones: Record<string, BadgeTone> = { blocked: 'warning', failed: 'destructive', error: 'destructive' };

const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

const memberStateValue = (a: Member) =>
  a.state === 'resolved' ? 'resolved' : tones[a.state] ? a.state : a.stage;

const memberNeedsAttention = (a: Member) =>
  a.state !== 'resolved' &&
  (Boolean(tones[a.state]) || Boolean(tones[a.stage]) || /checks failed|contrôles en échec/i.test(a.fact));

const isResolvedOnlyMission = (m: Mission) =>
  m.members.length > 0 && m.members.every((a) => a.state === 'resolved');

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

/** A state in words. Trouble alone takes a badge and its icon, so it stands out of the list. */
function State({ value, alert = false, children }: { value: string; alert?: boolean; children?: ReactNode }) {
  const tone: BadgeTone | undefined = tones[value] ?? (alert ? 'warning' : undefined);
  return (
    <StatusLabel tone={tone} badge={!!tone} className={tone ? undefined : 'text-xs/5 text-muted-foreground'}>
      {label(value)}
      {children}
    </StatusLabel>
  );
}

type Contact = { writeAgent?: import('./AgentDialogue').WriteAgent };
type Row = Contact & { thread?: Reading['threads']['items'][number]; board: Reading; mission: Mission; member: Member; last: boolean; discuss: Discuss };
function Agent({ thread, board, mission, member, last, discuss, writeAgent }: Row) {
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
          <State
            value={memberStateValue(member)}
            alert={member.state !== 'resolved' && /checks failed|contrôles en échec/i.test(member.fact)}
          >
            {estimate && (estimate.late ? ' · Estimation dépassée' : ' · ≈ ' + estimate.percent + ' %')}
          </State>
          <span className={sentence}>{memberState(member, board).text}</span>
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
            <p key={dep.kind + ':' + dep.target}>{waitingFor(mission, dep, board)} · {dep.reason} · {dateLabel(dep.since, board.at)}</p>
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

export const heading = 'mt-6 mb-1 text-sm font-semibold text-foreground';

export function Fleet({
  board,
  discuss,
  writeAgent,
  openPr,
  archive,
  resetFilter = 0,
}: Contact & {
  archive?: ReactNode;
  board: Reading;
  discuss: Discuss;
  openPr?: (pr: { repo: string; number: number }) => void;
  resetFilter?: number;
}) {
  const desktop = useDesktop();
  const { agents, missions, others, moreLive } = board.desktop;
  const threads = useMemo(() => new Map(board.threads.items.map((t) => [t.id, t])), [board.threads.items]);
  const assignments = useMemo(() => {
    const names = new Map<string, Mission>();
    for (const mission of missions) {
      for (const member of mission.members) {
        if (!member.pane) continue;
        for (const project of [member.project, null]) {
          const key = JSON.stringify([member.pane.agent, project]);
          if (!names.has(key)) names.set(key, mission);
        }
      }
    }
    return names;
  }, [missions]);
  const resolvedOnlyCount = missions.filter(isResolvedOnlyMission).length;
  const liveCount = missions.length - resolvedOnlyCount;
  const defaultFilter: 'all' | 'live' | 'attention' | 'active' | 'resolved' =
    missions.length > 6 && resolvedOnlyCount > 0 && liveCount > 0 ? 'live' : 'all';
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<'all' | 'live' | 'attention' | 'active' | 'resolved'>(defaultFilter);
  const [projectFilter, setProjectFilter] = useState('');
  const [selectedKey, setSelectedKey] = useState('');
  const [lastReset, setLastReset] = useState(resetFilter);
  if (lastReset !== resetFilter) {
    setLastReset(resetFilter);
    setQuery('');
    setFilter('all');
    setProjectFilter('');
  }
  const projects = [...new Set(missions.flatMap((m) => m.members.map((a) => a.project)).filter(Boolean))].sort();
  const showProjectFilter = projects.length > 1 && missions.length > 6;
  if (projectFilter && (!showProjectFilter || !projects.includes(projectFilter))) {
    setProjectFilter('');
  }
  const words = plain(query).split(/\s+/).filter(Boolean);
  const needsAttention = (m: Mission) => m.members.some(memberNeedsAttention);
  const isActive = (m: Mission) =>
    m.members.some((a) => ['working', 'blocked', 'starting', 'queued'].includes(a.state));
  const filteredMissions = missions.filter((m) => {
    if (filter === 'live' && isResolvedOnlyMission(m)) return false;
    if (filter === 'resolved' && !isResolvedOnlyMission(m)) return false;
    if (filter === 'attention' && !needsAttention(m)) return false;
    if (filter === 'active' && !isActive(m)) return false;
    if (projectFilter && !m.members.some((a) => a.project === projectFilter)) return false;
    if (!words.length) return true;
    const info = missionDisplay(m, board);
    const text = plain(
      [
        m.name,
        missionTitle(m.name),
        info.title,
        info.subtitle ?? '',
        m.fact,
        ...m.members.flatMap((a) => [a.slug, a.project, a.pane?.agent ?? '', a.note ?? '', a.fact]),
      ].join(' '),
    );
    return words.every((w) => text.includes(w));
  });
  const attentionCount = missions.filter(needsAttention).length;
  const activeCount = missions.filter(isActive).length;
  const showFilters = missions.length > 6 || query.length > 0 || filter !== 'all' || projectFilter.length > 0;
  const stateChips = (
    [
      ...(resolvedOnlyCount > 0 && liveCount > 0 ? ([['live', `En cours (${liveCount})`]] as const) : []),
      ['all', `Toutes (${missions.length})`],
      ['attention', `À vérifier (${attentionCount})`],
      ['active', `Actives (${activeCount})`],
      ...(resolvedOnlyCount > 0 ? ([['resolved', `Terminées (${resolvedOnlyCount})`]] as const) : []),
    ] as const
  );

  // Desktop 3-pane workspace matching Fleet-Desktop.html (`proto-2-flotte.png`) when connected to a full daemon.
  if (desktop && board.desktop.dialogue && missions.length > 0) {
    const entries = filteredMissions.flatMap((m) =>
      m.members.length
        ? m.members.map((member) => ({ key: 'member:' + member.id, mission: m, member }))
        : [{ key: 'mission:' + m.id, mission: m, member: undefined as Member | undefined }],
    );
    const chosen = entries.find((e) => e.key === selectedKey) ?? entries[0];
    const chosenMission = chosen?.mission;
    const chosenMember = chosen?.member;
    const chosenInfo = chosenMission ? missionDisplay(chosenMission, board) : undefined;
    const chosenThread = chosenMember ? threads.get(chosenMember.id) : undefined;
    const chosenEstimate = chosenThread?.progress?.estimate;
    const chosenStage = chosenMember ? label(memberStateValue(chosenMember)) : undefined;
    return (
      <div
        data-anchor
        data-part="fleet-desk"
        data-interactive="true"
        className="decision-desk grid grid-cols-[clamp(292px,23cqw,400px)_minmax(0,1fr)_clamp(260px,21cqw,360px)]"
      >
        <aside
          aria-label="Liste de la flotte"
          className="sticky top-0 flex h-[100cqh] flex-col border-r border-border px-3.5 pb-4"
        >
          <div className="flex h-14 shrink-0 items-center justify-between gap-2 px-2">
            <h1 className="m-0 text-base font-semibold tracking-[-0.02em] text-foreground">Flotte</h1>
            {archive}
          </div>
          {showFilters && (
            <div className="mb-2 shrink-0 space-y-2 px-1">
              <div className="relative">
                <Search
                  aria-hidden
                  className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted-foreground"
                />
                <Input
                  type="search"
                  aria-label="Filtrer la flotte"
                  placeholder="Filtrer missions, agents, PR…"
                  className="bg-background pl-8"
                  value={query}
                  onChange={(e) => setQuery(e.currentTarget.value)}
                />
              </div>
              {showProjectFilter && (
                <NativeSelect
                  aria-label="Filtrer par projet"
                  className="w-full bg-background text-xs"
                  value={projectFilter}
                  onChange={(e) => setProjectFilter(e.currentTarget.value)}
                >
                  <option value="">Tous les projets ({projects.length})</option>
                  {projects.map((p) => (
                    <option key={p} value={p}>
                      {p}
                    </option>
                  ))}
                </NativeSelect>
              )}
              <div role="group" aria-label="Filtre d’état" className="flex flex-wrap gap-1">
                {stateChips.map(([id, text]) => (
                  <Button
                    key={id}
                    variant="ghost"
                    aria-pressed={filter === id}
                    className="h-7 px-2 text-xs aria-pressed:bg-secondary aria-pressed:font-semibold aria-pressed:text-foreground"
                    onClick={() => setFilter(id)}
                  >
                    {text}
                  </Button>
                ))}
              </div>
            </div>
          )}
          <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-0.5">
            {moreLive > 0 && <p className="px-2 text-xs">{moreLive} sujets actifs hors du relevé.</p>}
            {filteredMissions.length === 0 && (
              <p role="status" className="px-2 py-3 text-xs">
                Aucune mission ne correspond à ce filtre.
              </p>
            )}
            {filteredMissions.map((m) => {
              const info = missionDisplay(m, board);
              const groupHeading =
                info.project && plain(info.project) !== plain(info.title)
                  ? `${info.project} · ${info.title}`
                  : info.title;
              return (
                <div key={m.id} data-mission={m.id} className="mb-3.5">
                  <h2
                    data-target={'mission:' + m.id}
                    tabIndex={-1}
                    title={m.name}
                    className="m-0 mt-2 mb-1 flex items-baseline justify-between gap-2 px-2.5 text-xs font-medium text-muted-foreground"
                  >
                    <span className="truncate">{groupHeading}</span>
                    {info.pr && <span className="shrink-0 tabular-nums">#{info.pr.number}</span>}
                  </h2>
                  {!m.members.length ? (
                    <Button
                      data-item
                      variant="ghost"
                      size="row"
                      aria-current={chosen?.key === 'mission:' + m.id ? 'true' : undefined}
                      className="mb-0.5 block px-2.5 py-2 hover:shadow-none focus-visible:shadow-none aria-[current=true]:bg-secondary"
                      onClick={() => setSelectedKey('mission:' + m.id)}
                    >
                      <span className="block text-sm font-medium text-foreground">{info.title}</span>
                      <span className={sentence}>{statusText(m.fact) || 'Aucun agent sur cette mission.'}</span>
                    </Button>
                  ) : (
                    m.members.map((member) => {
                      const key = 'member:' + member.id;
                      const agentName = member.pane?.agent || missionTitle(member.slug);
                      const status = memberStateValue(member);
                      const alert = member.state !== 'resolved' && /checks failed|contrôles en échec/i.test(member.fact);
                      return (
                        <Button
                          key={member.id}
                          data-item
                          data-target={key}
                          variant="ghost"
                          size="row"
                          aria-current={chosen?.key === key ? 'true' : undefined}
                          className="mb-0.5 block px-2.5 py-2.5 hover:shadow-none focus-visible:shadow-none aria-[current=true]:bg-secondary"
                          onClick={() => setSelectedKey(key)}
                        >
                          <span className="flex items-baseline justify-between gap-2">
                            <span className="min-w-0 truncate text-xs text-muted-foreground">{agentName}</span>
                            <span className="shrink-0 whitespace-nowrap">
                              <State value={status} alert={alert} />
                            </span>
                          </span>
                          <strong className="mt-0.5 block line-clamp-2 text-sm font-semibold text-foreground">
                            {memberState(member, board).text}
                          </strong>
                        </Button>
                      );
                    })
                  )}
                </div>
              );
            })}
            {others.length > 0 && (
              <Disclosure className="mt-3 border-t border-b-0 pt-2" summary={`Sessions sans mission (${others.length})`}>
                {others.map((p) => (
                  <div key={p.session} data-target={'session:' + p.session} className="py-1.5">
                    <div className="flex items-baseline justify-between gap-2 text-xs">
                      <strong className="text-foreground">{p.name}</strong>
                      <State value={p.state} />
                    </div>
                    <Session id={p.session} />
                  </div>
                ))}
              </Disclosure>
            )}
            {agents.length > 0 && (
              <Disclosure
                className="mt-2 border-t border-b-0 pt-2"
                summary={`${agents.length} agent${agents.length === 1 ? '' : 's'} dans le relevé`}
              >
                {agents.map((a) => (
                  <div key={JSON.stringify([a.project, a.name])} data-target={'agent:' + JSON.stringify([a.project, a.name])} className="py-1.5">
                    <div className="flex items-baseline justify-between gap-2 text-xs">
                      <strong className="text-foreground">{a.name}</strong>
                      <State value={a.state} />
                    </div>
                    <p className="m-0 text-xs">{a.fact}</p>
                  </div>
                ))}
              </Disclosure>
            )}
          </div>
        </aside>
        <section
          aria-label="Détail de l’agent"
          className="min-w-0 px-[clamp(1.5rem,3cqw,4rem)] pb-10 min-h-[100cqh]"
        >
          {chosenMission && chosenInfo ? (
            <div className="mx-auto max-w-(--measure)">
              <div className="flex h-14 items-center justify-between gap-3 text-xs text-muted-foreground">
                <div className="flex min-w-0 items-center gap-2">
                  <span className="truncate">{chosenMember?.project || chosenInfo.project || 'Flotte'}</span>
                  <ChevronRight aria-hidden className="size-3.5 shrink-0" />
                  <span className="truncate font-medium text-foreground">
                    {chosenMember
                      ? (chosenMember.pane?.agent || missionTitle(chosenMember.slug)) +
                        (chosenStage ? ' · ' + chosenStage : '')
                      : chosenInfo.title}
                  </span>
                </div>
                <time className="shrink-0">Relevé à {dateLabel(board.at, board.at)}</time>
              </div>
              <div className="pt-3 pb-5">
                <h2 className="m-0 text-2xl font-semibold tracking-[-0.03em] text-foreground">
                  {(() => {
                    if (!chosenMember) return chosenInfo.title;
                    const memberName = chosenMember.pane?.agent || missionTitle(chosenMember.slug);
                    return plain(memberName) === plain(chosenMission.name) &&
                      plain(chosenInfo.title) !== plain(chosenMission.name)
                      ? chosenInfo.title
                      : memberName;
                  })()}
                </h2>
                <p className="mt-2 mb-0 max-w-[65ch] text-base text-muted-foreground">
                  {chosenMember
                    ? memberState(chosenMember, board).text
                    : statusText(chosenMission.fact) || 'Aucun agent sur cette mission.'}
                </p>
                {chosenInfo.subtitle && (
                  <p className="mt-1 mb-0 font-mono text-xs text-muted-foreground">{chosenInfo.subtitle}</p>
                )}
              </div>
              {chosenMember && (
                <div className="space-y-1 border-t border-border pt-4">
                  <div className="flex items-center justify-between gap-3 py-2 text-sm">
                    <span className="flex items-center gap-2 text-muted-foreground">
                      <CircleCheck aria-hidden className="size-4 shrink-0" />
                      <span>
                        {chosenMember.project} · {label(chosenMember.state)} · {label(chosenMember.stage)}
                        {chosenMember.wake && ' · ' + chosenMember.wake}
                      </span>
                    </span>
                    <State
                      value={memberStateValue(chosenMember)}
                      alert={chosenMember.state !== 'resolved' && /checks failed|contrôles en échec/i.test(chosenMember.fact)}
                    >
                      {chosenEstimate &&
                        (chosenEstimate.late ? ' · Estimation dépassée' : ' · ≈ ' + chosenEstimate.percent + ' %')}
                    </State>
                  </div>
                  {chosenMember.work?.dependencies.map((dep) => (
                    <div
                      key={dep.kind + ':' + dep.target}
                      className="flex items-baseline justify-between gap-3 py-2 text-sm text-foreground"
                    >
                      <span>
                        <strong>{waitingFor(chosenMission, dep, board)}</strong> · {dep.reason}
                      </span>
                      <time className="shrink-0 text-xs">{dateLabel(dep.since, board.at)}</time>
                    </div>
                  ))}
                  {chosenMember.work?.correction && (
                    <div className="py-2 text-sm text-foreground">
                      <strong>En correction</strong> · {chosenMember.work.correction}
                    </div>
                  )}
                  {chosenMember.work?.nextStep && (
                    <div className="py-2 text-sm text-muted-foreground">
                      <strong className="text-foreground">Prochaine étape</strong> · {chosenMember.work.nextStep}
                    </div>
                  )}
                  {chosenMember.activity?.at && (
                    <div className="flex items-baseline justify-between gap-3 py-2 text-sm text-muted-foreground">
                      <span>
                        {chosenMember.activity.tool || 'Activité'}
                        {chosenMember.activity.stalled && ' · Sans activité récente'}
                      </span>
                      <time className="shrink-0 text-xs">{dateLabel(chosenMember.activity.at, board.at)}</time>
                    </div>
                  )}
                  {chosenThread?.noteAt && (
                    <div className="flex items-baseline justify-between gap-3 py-2 text-sm text-muted-foreground">
                      <span>Dernière note</span>
                      <time className="shrink-0 text-xs">{dateLabel(chosenThread.noteAt, board.at)}</time>
                    </div>
                  )}
                  {chosenEstimate && (
                    <p className="pt-1 text-xs text-muted-foreground">
                      Estimation fondée sur {chosenThread?.progress?.sample} tâches comparables.
                    </p>
                  )}
                </div>
              )}
              <div className="mt-6 flex flex-wrap items-center gap-2.5 border-t border-border pt-5">
                {chosenMember && writeAgent && chosenMember.generation && chosenMission.root && (
                  <Button
                    variant="outline"
                    onClick={(event) => {
                      event.currentTarget.focus({ preventScroll: true });
                      writeAgent(chosenMission, chosenMember);
                    }}
                  >
                    <MessageCircle aria-hidden className="size-4" />
                    Fil privé de {chosenMember.pane?.agent || missionTitle(chosenMember.slug)}
                  </Button>
                )}
                <Button
                  data-action="discuss"
                  variant="outline"
                  onClick={() => discuss(chosenMission.id, chosenMission.name)}
                >
                  En parler avec Fleet
                </Button>
                {chosenInfo.pr && openPr && (
                  <Button variant="ghost" onClick={() => openPr(chosenInfo.pr!)}>
                    Voir la PR #{chosenInfo.pr.number}
                    <ArrowUpRight aria-hidden className="size-4" />
                  </Button>
                )}
              </div>
            </div>
          ) : (
            <p className="py-10 text-sm text-muted-foreground">Sélectionne un agent ou une mission dans la liste.</p>
          )}
        </section>
        <aside
          aria-label="Mission"
          className="sticky top-0 h-[100cqh] overflow-y-auto overscroll-contain border-l border-border px-[clamp(1.25rem,1.8cqw,2.25rem)] pb-8"
        >
          <div className="flex h-14 items-center gap-2 text-xs text-muted-foreground">
            <UsersRound aria-hidden className="size-4" />
            <span>Mission</span>
          </div>
          {chosenMission && chosenInfo && (
            <>
              <h2 className="m-0 mt-2 text-base font-semibold tracking-tight text-foreground">{chosenInfo.title}</h2>
              {chosenInfo.project && <p className="mt-1 text-sm text-muted-foreground">{chosenInfo.project}</p>}
              {chosenInfo.pr && openPr && (
                <Button
                  variant="ghost"
                  className="mt-2 -ml-2 h-8 px-2 text-xs font-medium text-foreground"
                  onClick={() => openPr(chosenInfo.pr!)}
                >
                  PR #{chosenInfo.pr.number} · {pullState(chosenInfo.pr.fact, board)}
                  <ArrowUpRight aria-hidden className="size-3.5" />
                </Button>
              )}
              {chosenStage && (
                <div className="mt-5 border-t border-border pt-4">
                  <h3 className="text-sm font-semibold text-foreground">Étape</h3>
                  <p className="mt-1 text-sm text-muted-foreground">{chosenStage}</p>
                </div>
              )}
              {chosenMember?.success && (
                <div className="mt-5 border-t border-border pt-4">
                  <h3 className="text-sm font-semibold text-foreground">Dernier succès</h3>
                  <p className="mt-1 text-sm text-muted-foreground">{chosenMember.success.label}</p>
                  <p className="mt-0.5 flex items-center gap-1 text-xs text-muted-foreground">
                    <Clock3 aria-hidden className="size-3.5" />
                    {dateLabel(chosenMember.success.completed ?? chosenMember.success.observed, board.at)}
                  </p>
                </div>
              )}
              {chosenMission.members.length > 1 && (
                <div className="mt-5 border-t border-border pt-4">
                  <h3 className="text-sm font-semibold text-foreground">Même mission</h3>
                  <div className="mt-1.5 flex flex-col items-start gap-1">
                    {chosenMission.members
                      .filter((m) => m.id !== chosenMember?.id)
                      .map((m) => (
                        <Button
                          key={m.id}
                          variant="ghost"
                          className="-ml-2 h-8 px-2 text-sm font-medium text-foreground"
                          onClick={() => setSelectedKey('member:' + m.id)}
                        >
                          {m.pane?.agent || missionTitle(m.slug)}
                          <ArrowUpRight aria-hidden className="size-3.5" />
                        </Button>
                      ))}
                  </div>
                </div>
              )}
              {chosenMember?.session && (
                <div className="mt-5 border-t border-border pt-4">
                  <h3 className="text-sm font-semibold text-foreground">Session</h3>
                  <div className="mt-1.5">
                    <Session id={chosenMember.session} harness={chosenMember.pane?.harness} />
                  </div>
                </div>
              )}
              <div className="mt-5 border-t border-border pt-4">
                <Button
                  variant="ghost"
                  className="-ml-2 h-8 px-2 text-xs font-medium text-foreground"
                  onClick={() => discuss(chosenMission.id, chosenMission.name)}
                >
                  Ouvrir la conversation
                  <ArrowUpRight aria-hidden className="size-3.5" />
                </Button>
              </div>
            </>
          )}
        </aside>
      </div>
    );
  }

  return (
    <>
      <div
        data-anchor
        data-fleet-wide={missions.length > 0 ? '' : undefined}
        className="flex flex-wrap items-baseline justify-between gap-3"
      >
        <h1>Flotte</h1>
        {archive}
      </div>
      {showFilters && (
        <div data-anchor className="mt-3 mb-2 flex flex-wrap items-center gap-2">
          <div className="relative min-w-48 flex-1 max-w-sm">
            <Search
              aria-hidden
              className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted-foreground"
            />
            <Input
              type="search"
              aria-label="Filtrer la flotte"
              placeholder="Filtrer les missions et agents…"
              className="pl-8"
              value={query}
              onChange={(e) => setQuery(e.currentTarget.value)}
            />
          </div>
          {showProjectFilter && (
            <NativeSelect
              aria-label="Filtrer par projet"
              className="w-auto text-xs"
              value={projectFilter}
              onChange={(e) => setProjectFilter(e.currentTarget.value)}
            >
              <option value="">Tous les projets</option>
              {projects.map((p) => (
                <option key={p} value={p}>
                  {p}
                </option>
              ))}
            </NativeSelect>
          )}
          <div role="group" aria-label="Filtre d’état" className="flex flex-wrap gap-1">
            {stateChips.map(([id, text]) => (
              <Button
                key={id}
                variant="ghost"
                aria-pressed={filter === id}
                className="h-8 px-2.5 text-xs aria-pressed:bg-secondary aria-pressed:font-semibold aria-pressed:text-foreground"
                onClick={() => setFilter(id)}
              >
                {text}
              </Button>
            ))}
          </div>
        </div>
      )}
      {moreLive > 0 && <p data-anchor>{moreLive} sujets actifs ou tickets hors du relevé.</p>}
      {missions.length > 0 && filteredMissions.length === 0 && (
        <p data-anchor role="status">
          Aucune mission ne correspond à ce filtre.
        </p>
      )}
      {/* Every row stays a direct child of the space: scroll anchoring relies on it. */}
      {filteredMissions.map((m) => {
        const info = missionDisplay(m, board);
        const hiddenHeading =
          m.members.length === 1 &&
          (m.members[0].pane?.agent || m.members[0].slug) === m.name &&
          !info.pr;
        return (
          <Fragment key={m.id}>
            <div
              data-anchor
              data-mission={m.id}
              className={
                hiddenHeading
                  ? 'sr-only focus-within:not-sr-only'
                  : 'flex flex-wrap items-baseline justify-between gap-x-4'
              }
            >
              <h2 data-target={'mission:' + m.id} tabIndex={-1} className={heading} title={m.name}>
                {info.title}
                {info.subtitle && (
                  <span className="ml-2 font-mono text-xs font-normal text-muted-foreground">{info.subtitle}</span>
                )}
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
                thread={threads.get(member.id)}
                board={board}
                mission={m}
                member={member}
                last={i === m.members.length - 1 && !hiddenHeading}
                writeAgent={writeAgent}
                discuss={discuss}
              />
            ))}
          </Fragment>
        );
      })}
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
                {[a.project, missionTitle(assignments.get(JSON.stringify([a.name, a.project || null]))?.name ?? 'Sans mission')].filter(Boolean).join(' · ')}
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
export function isRecent(pr: { updatedAt: string | null }, at: string) {
  const age = Date.parse(at) - Date.parse(pr.updatedAt ?? '');
  return !Number.isFinite(age) || age <= 3600000;
}

type PersonalProps = Scope & {
  visible: boolean;
  active: boolean;
  /** Show only what moved in the last hour. */
  recent: boolean;
  setRecent: (recent: boolean) => void;
  resetFilter?: number;
  /** Synchronously select a PR before layout focus runs (e.g. from the palette on compact screens). */
  jump?: { pull: string; seq: number };
  inspect?: ReviewResult;
  /** Open the request of a pull request, whatever GitHub says. */
  consult?: ReviewResult;
  discuss?: Discuss;
  talkAbout?: DiscussionAction;
};
export function Personal({
  active,
  visible,
  recent,
  setRecent,
  resetFilter = 0,
  jump,
  inspect,
  consult,
  discuss,
  talkAbout,
  ...scope
}: PersonalProps) {
  const { board } = scope;
  const { prs } = board;
  const [picked, pick] = useState('');
  const [prQuery, setPrQuery] = useState('');
  const [listOpen, setListOpen] = useState(false);
  const [lastReset, setLastReset] = useState(resetFilter);
  if (lastReset !== resetFilter) {
    setLastReset(resetFilter);
    setPrQuery('');
  }
  const [lastJump, setLastJump] = useState(jump?.seq ?? 0);
  if (jump && jump.seq !== lastJump) {
    setLastJump(jump.seq);
    if (picked !== jump.pull) pick(jump.pull);
  }
  const toggleRef = useRef<HTMLButtonElement>(null);
  const collapsedByPick = useRef(false);
  useLayoutEffect(() => {
    if (!listOpen && collapsedByPick.current) {
      collapsedByPick.current = false;
      toggleRef.current?.focus({ preventScroll: true });
    }
  }, [listOpen]);
  const letters = useSingleKeys();
  const prWords = plain(prQuery).split(/\s+/).filter(Boolean);
  const { at } = usePoll(visible && recent);
  const recentGroups = useMemo(() => (prs?.groups ?? []).map((group) => ({
    ...group,
    items: group.items.filter((pr) => !recent || isRecent(pr, at)),
  })), [prs, recent, at]);
  const allRows = recentGroups.flatMap((group) => group.items);
  const groups = recentGroups.map((group) => ({
    ...group,
    items: prWords.length
      ? group.items.filter((pr) => {
          const text = plain([pr.title, pr.repo, '#' + pr.number, pr.fact, statusText(pr.fact)].join(' '));
          return prWords.every((w) => text.includes(w));
        })
      : group.items,
  }));
  // A row hidden by the filter leads nowhere: its request has to stay in the other list.
  const rows = groups.flatMap((group) => group.items);
  const totalListed = (prs?.groups ?? []).reduce((n, g) => n + g.items.length, 0);
  const [last, remember] = useState<(typeof rows)[number]>();
  const chosen = prs?.groups?.flatMap(group => group.items).find(row => identity(row) === picked);
  // An incomplete poll cannot establish that the selected PR has left the list.
  const missing =
    !prs ||
    (prs.read < prs.total &&
      !chosen &&
      last &&
      identity(last) === picked);
  const removed = !missing && !chosen && last && identity(last) === picked;
  const selected = missing ? last : removed ? undefined : chosen ?? rows[0] ?? allRows[0];
  const selection = selected && identity(selected);
  useLayoutEffect(() => {
    if (active && board.desktop.personalDetail && prs) {
      if (!removed) remember(selected);
      if (selection) pick(selection);
    }
  }, [active, board.desktop.personalDetail, prs, selected, selection, removed]);
  const listed = inspect ? rows : [];
  const requests = consult && (
    <Requests scope={scope} active={active} listed={listed} consult={consult} />
  );
  const head = (
    <div data-part="head" className={board.desktop.personalDetail ? undefined : '-mx-(--inset)'}>
      <h1 className="mr-auto outline-none">Mes PR</h1>
      {prs && (
        <label className="flex cursor-pointer items-center gap-2 pointer-coarse:-my-0.5">
          <input
            type="checkbox"
            className="m-0 accent-foreground"
            aria-keyshortcuts={letters ? 'H' : undefined}
            checked={recent}
            onChange={(e) => setRecent(e.currentTarget.checked)}
          />
          Dernière heure
          {letters && !host && <Kbd aria-hidden>H</Kbd>}
        </label>
      )}
    </div>
  );
  const reading = !prs ? (
    <StatusLabel as="p" tone="warning" className="m-0">
      Lecture GitHub indisponible · {githubDate(board)}
    </StatusLabel>
  ) : (
    <>
      <p data-anchor className="m-0">
        {prs.read} PR lues sur {prs.total}
        {prs.readAt && ' · ' + dateLabel(prs.readAt, board.at)}
      </p>
      {(totalListed > 6 || prQuery.length > 0) && (
        <div className="relative mt-3">
          <Search
            aria-hidden
            className="pointer-events-none absolute top-2 left-2.5 size-4 text-muted-foreground"
          />
          <Input
            type="search"
            aria-label="Filtrer mes PR"
            placeholder="Filtrer les PR…"
            className="pl-8"
            value={prQuery}
            onChange={(e) => setPrQuery(e.currentTarget.value)}
          />
        </div>
      )}
    </>
  );
  if (board.desktop.personalDetail) {
    const collapsible = totalListed > 6;
    const showList = !collapsible || listOpen;
    return (
      <div
        data-anchor
        data-interactive="true"
        data-part="personal-desk"
        className="decision-desk min-[64rem]:grid min-[64rem]:grid-cols-[var(--list)_minmax(0,1fr)]"
      >
        <aside
          aria-label="Liste des PR"
          className="border-b border-border pb-6 min-[64rem]:sticky min-[64rem]:top-0 min-[64rem]:h-[100cqh] min-[64rem]:scroller min-[64rem]:border-r min-[64rem]:border-b-0 overscroll-contain"
        >
          {head}
          <div className="px-(--inset) pt-6">
            {reading}
            {collapsible && (
              <Button
                ref={toggleRef}
                variant="outline"
                aria-expanded={listOpen}
                className="mt-3 min-[64rem]:hidden"
                onClick={() => setListOpen(!listOpen)}
              >
                {prQuery.trim() ? `PR filtrées · ${rows.length}/${totalListed}` : `Liste des PR · ${rows.length}`}
                <ChevronDown className={listOpen ? 'size-4 rotate-180' : 'size-4'} />
              </Button>
            )}
          </div>
          <div className={showList ? 'mt-1 max-[64rem]:max-h-[42dvh] max-[64rem]:overflow-y-auto' : 'hidden min-[64rem]:block'}>
            {groups
              .filter((group) => group.items.length)
              .map((group) => (
                <section key={group.key}>
                  <h2 className="mt-6 mb-1 flex items-baseline justify-between px-(--inset) text-xs font-semibold text-muted-foreground">
                    <span>{actions[group.key] || group.key}</span>
                    <span aria-hidden className="font-normal tabular-nums">
                      {group.items.length}
                    </span>
                  </h2>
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
                        if (collapsible && listOpen) {
                          collapsedByPick.current = true;
                          setListOpen(false);
                        }
                      }}
                      aria-current={selected === pr ? 'true' : undefined}
                      className="desk-row"
                    >
                      <span className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
                        <span className="min-w-0">
                          {pr.repo}
                          {pr.forYou && ' · Pour toi'}
                        </span>
                        <span className="shrink-0 tabular-nums">#{pr.number}</span>
                      </span>
                      <PullTitle text={pr.title} />
                      <span
                        className={cn(
                          sentence,
                          'mt-1',
                          /checks failed|contrôles en échec/i.test(pr.fact) && 'text-destructive font-medium',
                        )}
                      >
                        {pullState(pr.fact, board)} · {pr.updatedAt ? dateLabel(pr.updatedAt, board.at) : 'Date inconnue'}
                      </span>
                    </Button>
                  ))}
                </section>
              ))}
            {prs && rows.length === 0 && <p className="px-(--inset) py-3">Aucune PR dans cette sélection.</p>}
          </div>
          {requests && <div className="px-(--inset)">{requests}</div>}
        </aside>
        {removed ? (
          <p data-part="missing-pull" role="status" tabIndex={-1} className="mx-(--inset) my-6 self-start text-sm wrap-anywhere">
            {last.repo} #{last.number} est absente du dernier relevé. Sélectionne une autre PR dans la liste.
          </p>
        ) : selected ? (
          <PersonalDetail
            key={identity(selected)}
            scope={scope}
            omitted={!!missing}
            outsideHour={!missing && recent && !isRecent(selected, at)}
            pr={selected}
            active={active}
            inspect={missing ? undefined : inspect}
            discuss={discuss}
            talkAbout={talkAbout}
          />
        ) : (
          prs && <p className="px-(--inset) py-6">Aucune PR dans cette sélection.</p>
        )}
      </div>
    );
  }
  return (
    <>
      {head}
      <div data-part="feed-column" className="max-w-(--measure) py-6">
      {reading}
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
                    <span className="flex flex-wrap items-baseline justify-between gap-x-4">
                      <PullTitle text={pr.title} />
                      <time>{pr.updatedAt ? dateLabel(pr.updatedAt, board.at) : 'Date inconnue'}</time>
                    </span>
                    <span className={cn(sentence, 'flex flex-wrap gap-x-3')}>
                      <span>
                        {pr.repo} #{pr.number}
                      </span>
                      <span>{pullState(pr.fact, board)}</span>
                      {pr.forYou && <StatusLabel badge>Pour toi</StatusLabel>}
                    </span>
                  </>
                }
              >
                <p><PullLink repo={pr.repo} number={pr.number} /> · <Revision head={pr.head} peers={allRows.map(row => row.head)} /></p>
                <div className="flex flex-wrap gap-2">
                  {inspect && (
                    <Button variant="outline" onClick={() => inspect({ repo: pr.repo, number: pr.number })}>
                      Voir le résultat
                    </Button>
                  )}
                  {talkAbout && (
                    <Button
                      variant="outline"
                      onClick={() =>
                        talkAbout.open({
                          label: `la PR #${pr.number} · ${pr.repo}`,
                          canonical: `pr:${pr.repo}#${pr.number}`,
                        })
                      }
                    >
                      {talkAbout.label}
                    </Button>
                  )}
                </div>
              </Disclosure>
            ))}
          </section>
        ))}
      </div>
    </>
  );
}
