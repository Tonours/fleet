import { waitingFor } from './activity.ts';
import { dated, dateLabel, type Target } from './board.ts';
import {
  hears, isFinished, isIncludedMember, isListedAgent, memberPull,
  type AgentPull, type Member, type Mission, type Reading, type WorkResult,
} from './desktop.ts';
import { memberState, silence } from './facts.ts';
import { shortName, wholeName } from './names.ts';

export type AgentSource = 'member' | 'other' | 'catalogue';
export type AgentTone = 'success' | 'warning' | 'destructive' | 'muted';

/** Exact local identity for an unambiguous mission member within one target, daemon connection and epoch. */
export interface AgentExactRef {
  target: Target;
  connection: string | null;
  epoch: string;
  missionId: string;
  memberId: string;
  generation: string;
  session: string | null;
  sleeping: boolean;
  finished: boolean;
  privateRoot: string | null;
  /** Placed on another machine: read-only from this hub. */
  remote?: boolean;
  agentName: string;
}

export interface VerifiedResult {
  source: WorkResult['source'];
  sourceLabel: string;
  reference: string;
  revision: string;
  shortRevision: string;
  label: string;
  completedAt: number | null;
  observedAt: number;
}

export interface DeclaredDependency {
  kind: 'agent' | 'owner' | 'internal' | 'external';
  label: string;
  reason: string;
  since: number | null;
  sinceInvalid: boolean;
  failed: boolean;
}

export interface AgentTicket {
  identifier: string;
  title: string;
  url: string;
}

export interface ObservedAgent {
  /** Stable React/list key for rendering; never a fabricated protocol identity. */
  key: string;
  source: AgentSource;
  sourceLabel: string;
  /** Exact detail only when unambiguous thread and generation have a session, a verified parent, or a remote placement; else dated section. */
  route: 'detail' | 'section';
  exactRef: AgentExactRef | null;
  /** Mission thread behind a member activity, so a reply naming it can open it. */
  thread: { mission: string; member: string; generation: string | null } | null;
  /** The short name, and the whole one with its ticket when the short one leaves something out. */
  name: string;
  fullName: string | null;
  project: string | null;
  /** Safe disambiguator when homonyms share the same name and project/source. */
  discriminator: string | null;
  /** What it is at now: its present fact, else its terminal. Never its note. */
  present: string;
  /** What the terminal, a long silence and the announced phase add to the present fact. */
  beside: string[];
  /** What Fleet sees of its terminal, never what the agent announced. */
  statusLabel: string;
  terminalStateLabel: string | null;
  threadStateLabel: string | null;
  /** How long it has given no sign, once the daemon calls it stalled. */
  silence: string | null;
  /** « Phase annoncée · Tests »: these are its own words. */
  phaseLabel: string | null;
  workObservedAt: number | null;
  workObservedInvalid: boolean;
  nextStep: string | null;
  correction: string | null;
  dependencies: DeclaredDependency[];
  verifiedResult: VerifiedResult | null;
  pull: AgentPull | null;
  ticket: AgentTicket | null;
  missionTitle: string | null;
  slugTitle: string | null;
  harness: string | null;
  tool: string | null;
  toolAt: number | null;
  /** True ONLY for an observed live working activity on a fresh, unpaused, connected reading. */
  livePositive: boolean;
  /** It works no more: its page is there to read, and nothing can be written to it. */
  finished: boolean;
  /** Its state lets it get a message. One that starts gets none yet. */
  hears: boolean;
  tone: AgentTone;
  searchText: string;
  sortRank: number;
}

export interface ObservedContext {
  offline: boolean;
  target: Target;
  connection: string | null;
  /** Keep sleeping threads, which the lists hide; an open discussion must still find its own. */
  sleeping?: boolean;
  /** Keep the threads that have finished too: « Tous les sujets » has them, and their page stays open. */
  finished?: boolean;
}

export interface ObservedRoster {
  items: ObservedAgent[];
  at: string;
  timeLabel: string;
  /** The same after « relevé »: « de 22:00 », « du 22 déc., 22:00 ». */
  ofTime: string;
  stale: boolean;
  offline: boolean;
  paused: boolean;
  partial: boolean;
  emptyNotice: string;
  staleNotice: string | null;
  partialNotice: string | null;
}

const phaseLabels: Record<'code' | 'tests' | 'review' | 'waiting', string> = {
  code: 'Code',
  tests: 'Tests',
  review: 'Review',
  waiting: 'En attente',
};

const threadStateLabels: Record<string, string> = {
  working: 'Fil actif',
  blocked: 'Fil bloqué',
  sleeping: 'Fil en veille',
  starting: 'Fil en démarrage',
  resolved: 'Fil terminé',
  failed: 'Fil en échec',
};

const paneStateLabels: Record<string, string> = {
  working: 'Terminal actif',
  blocked: 'Bloqué',
  idle: 'Inactif',
  done: 'Terminal terminé',
  gone: 'Terminal absent',
  unreadable: 'Terminal illisible',
  unknown: 'État inconnu',
};

/** Reject raw filesystem paths, control characters, or process/session tokens from display names. */
export function safeAgentName(raw: string | null | undefined): string | null {
  if (typeof raw !== 'string') return null;
  const trimmed = raw.trim();
  if (!trimmed || trimmed.length > 120) return null;
  if (/[\p{Cc}]/u.test(trimmed)) return null;
  if (/[\\/]/.test(trimmed) || trimmed.startsWith('~') || trimmed.startsWith('.')) return null;
  if (/^[a-zA-Z]:/.test(trimmed) || /^(?:pid|tmux|sess|session):/i.test(trimmed)) return null;
  return trimmed;
}

/** Accept only positive safe integer epoch milliseconds that are not in the future relative to the snapshot. */
export function validateWorkTimestamp(ms: number | null | undefined, nowMs: number): number | null {
  if (typeof ms !== 'number' || !Number.isSafeInteger(ms) || ms <= 0) return null;
  if (!Number.isFinite(nowMs)) return null;
  if (!Number.isFinite(new Date(ms).getTime())) return null;
  if (ms > nowMs) return null;
  return ms;
}

/** Validate a member-owned verified result. Never accept future or inverted timestamps. */
export function validateWorkResult(result: WorkResult | null | undefined, nowMs: number): VerifiedResult | null {
  if (!result || (result.source !== 'ci' && result.source !== 'check')) return null;
  const observedAt = validateWorkTimestamp(result.observed, nowMs);
  if (observedAt === null) return null;
  let completedAt: number | null = null;
  if (result.completed != null) {
    completedAt = validateWorkTimestamp(result.completed, nowMs);
    if (completedAt === null || completedAt > observedAt) return null;
  }
  const revision = typeof result.revision === 'string' ? result.revision.trim() : '';
  const label = typeof result.label === 'string' ? result.label.trim() : '';
  const reference = typeof result.reference === 'string' ? result.reference.trim() : '';
  if (!revision && !label) return null;
  return {
    source: result.source,
    sourceLabel: result.source === 'ci' ? 'CI' : 'Contrôle',
    reference,
    revision,
    shortRevision: revision.slice(0, 7),
    label: label || reference || 'Vérification',
    completedAt,
    observedAt,
  };
}

function missionTicket(mission: Mission): AgentTicket | null {
  const ticket = mission.ticket;
  if (!ticket?.url || !/^https:\/\/[^/\s]+/i.test(ticket.url)) return null;
  return { identifier: ticket.identifier, title: ticket.title, url: ticket.url };
}

function parseIsoPast(raw: string | null | undefined, nowMs: number): number | null {
  if (!raw) return null;
  const ms = Date.parse(raw);
  if (!Number.isFinite(ms) || ms <= 0 || !Number.isFinite(nowMs) || ms > nowMs) return null;
  return ms;
}

const blockedThreadLabel = 'Fil bloqué';

function named(recorded: string, board: Reading) {
  const name = shortName(recorded, board);
  const whole = wholeName(recorded, board);
  return { name, fullName: whole.toLowerCase() === name.toLowerCase() ? null : whole };
}

function threadOnlyBlock(member: Member) {
  return member.state === 'blocked' && member.stage !== 'done' && member.pane?.state !== 'blocked';
}

function describeMemberStatus(
  member: Member,
  at: string,
  stale: boolean,
): { statusLabel: string; terminalStateLabel: string; livePositive: boolean; tone: AgentTone; sortRank: number } {
  const paneState = member.pane?.state ?? null;
  const terminalStateLabel = paneState
    ? (paneStateLabels[paneState] ?? 'État inconnu')
    : 'Terminal non observé';

  if (isFinished(member)) {
    const statusLabel = threadStateLabels[member.state] ?? 'Fil terminé';
    return { statusLabel, terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 4 };
  }
  if (threadOnlyBlock(member)) {
    return { statusLabel: blockedThreadLabel, terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 0 };
  }
  if (paneState === 'blocked') {
    return { statusLabel: 'Bloqué', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 0 };
  }
  if (paneState === 'unreadable') {
    return { statusLabel: 'Terminal illisible', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 0 };
  }
  if (paneState === 'gone') {
    return { statusLabel: 'Terminal absent', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 0 };
  }
  if (paneState !== null && (paneState === 'unknown' || !Object.hasOwn(paneStateLabels, paneState))) {
    return { statusLabel: 'État inconnu', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 0 };
  }
  if (paneState === 'idle') {
    return { statusLabel: 'Inactif', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 3 };
  }
  if (paneState === 'done') {
    return { statusLabel: 'Terminal terminé', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 3 };
  }
  if (member.state === 'sleeping') {
    return { statusLabel: 'En veille', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 3 };
  }
  if (member.state === 'starting') {
    return { statusLabel: 'Démarrage', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 3 };
  }
  if (!paneState && member.remote && member.state === 'working' && member.base !== 'No agent running') {
    return { statusLabel: 'Actif au relevé', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 2 };
  }
  if (!paneState) {
    return { statusLabel: 'État inconnu', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 0 };
  }
  if (member.state !== 'working') {
    return { statusLabel: 'État du fil inconnu', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 0 };
  }
  if (member.activity?.stalled) {
    return { statusLabel: silence(member.activity, at), terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 1 };
  }
  // paneState === 'working' && member.state === 'working'
  if (stale) {
    return { statusLabel: 'Actif au relevé', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 2 };
  }
  return { statusLabel: 'En cours', terminalStateLabel, livePositive: true, tone: 'success', sortRank: 2 };
}

function describeOtherStatus(
  state: string,
  stale: boolean,
): { statusLabel: string; terminalStateLabel: string; livePositive: boolean; tone: AgentTone; sortRank: number } {
  const terminalStateLabel = paneStateLabels[state] ?? 'État inconnu';
  if (state === 'blocked') {
    return { statusLabel: 'Bloqué', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 4 };
  }
  if (state === 'unreadable') {
    return { statusLabel: 'Terminal illisible', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 4 };
  }
  if (state === 'gone') {
    return { statusLabel: 'Terminal absent', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 4 };
  }
  if (state === 'idle') {
    return { statusLabel: 'Inactif', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 5 };
  }
  if (state === 'done') {
    return { statusLabel: 'Terminal terminé', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 5 };
  }
  if (state === 'working') {
    if (stale) {
      return { statusLabel: 'Actif au relevé', terminalStateLabel, livePositive: false, tone: 'muted', sortRank: 5 };
    }
    return { statusLabel: 'En cours', terminalStateLabel, livePositive: true, tone: 'success', sortRank: 5 };
  }
  return { statusLabel: 'État inconnu', terminalStateLabel, livePositive: false, tone: 'warning', sortRank: 4 };
}

function describeCatalogueStatus(
  state: string,
  stale: boolean,
): { statusLabel: string; livePositive: boolean; tone: AgentTone; sortRank: number } {
  if (state === 'error') {
    return { statusLabel: 'Dernier passage en échec', livePositive: false, tone: 'destructive', sortRank: 6 };
  }
  if (state === 'blocked') {
    return { statusLabel: 'Bloqué', livePositive: false, tone: 'warning', sortRank: 6 };
  }
  if (state === 'waiting') {
    return { statusLabel: 'En attente', livePositive: false, tone: 'warning', sortRank: 6 };
  }
  if (state === 'running' || state === 'working') {
    if (stale) {
      return { statusLabel: 'Actif au relevé', livePositive: false, tone: 'muted', sortRank: 7 };
    }
    return { statusLabel: 'Exécution en cours', livePositive: true, tone: 'success', sortRank: 7 };
  }
  return { statusLabel: 'État inconnu', livePositive: false, tone: 'warning', sortRank: 6 };
}

/** What this window has read that has no id to show, each with a number: a key that names none of them by its raw identity. */
const numbers = new Map<string, number>();
function numberOf(...identity: (string | null | undefined)[]) {
  const raw = JSON.stringify(identity);
  const number = numbers.get(raw) ?? numbers.size + 1;
  numbers.set(raw, number);
  return String(number);
}

/**
 * Project all observed agent activities from the current board snapshot.
 * Keeps mission members, unattached panes (`desktop.others`), and catalogue ticks/one-shots
 * (`desktop.agents`) strictly independent: never joins by name/project and never borrows proofs.
 */
export function observedAgents(board: Reading, ctx: ObservedContext): ObservedRoster {
  const nowMs = Date.parse(board.at);
  const timeLabel = dateLabel(board.at, board.at);
  const ofTime = dated('de', board.at, board.at);
  const stale = ctx.offline || board.paused;
  // No source reads a terminal: a late one says nothing against an agent at work.
  const cut = board.desktop.moreLive > 0 || board.desktop.moreWork > 0;
  const partial = cut || board.sources.some((s) => s.stale);
  const epoch = board.desktop.feed.cursor.epoch;

  // The same worker in multiple missions is ambiguous, even if each mission ID is unique.
  const exactCounts = new Map<string, number>();
  const activeMembers: { mission: Mission; member: Member }[] = [];
  for (const mission of board.desktop.missions) {
    for (const member of mission.members) {
      if (!(isFinished(member) ? ctx.finished : isIncludedMember(member))) continue;
      activeMembers.push({ mission, member });
      if (mission.id && member.id && member.generation) {
        const sig = JSON.stringify([member.id, member.generation]);
        exactCounts.set(sig, (exactCounts.get(sig) ?? 0) + 1);
      }
    }
  }

  const items: ObservedAgent[] = [];
  /** A row keeps its key when another one leaves, and two alike have two keys. */
  const alike = new Map<string, number>();
  const keyOf = (...words: (string | null)[]) => {
    const same = JSON.stringify(words);
    const n = alike.get(same) ?? 0;
    alike.set(same, n + 1);
    return `${same}#${n}`;
  };

  // 1. Mission members (each retains ONLY its own pane, work, dependencies, PR, and verified thread result).
  for (const { mission, member } of activeMembers) {
    if (member.state === 'sleeping' && !ctx.sleeping) continue;
    const recorded =
      safeAgentName(member.pane?.agent === member.session ? null : member.pane?.agent) ??
      safeAgentName(member.slug) ??
      'Agent sans nom';
    // Two projects can use one slug: the id finds the PR of this thread.
    const { name, fullName } = named(recorded === member.slug ? member.id : recorded, board);
    const project = safeAgentName(member.project);
    const work = member.work ?? null;
    const workObservedAt = work ? validateWorkTimestamp(work.observed, nowMs) : null;
    const workObservedInvalid = !!work && workObservedAt === null;
    const phase = work && phaseLabels[work.phase];
    const phaseLabel = phase ? `Phase annoncée · ${phase}` : null;
    const { statusLabel, terminalStateLabel, livePositive, tone, sortRank } = describeMemberStatus(member, board.at, stale || cut);
    const { kind, text: present } = memberState(member, board, statusLabel);
    // Neither its fact nor its thread hides that the agent gives no sign.
    const silent = member.activity?.stalled ? silence(member.activity, board.at) : null;
    // A thread is blocked by the question that it asks: once is enough.
    const said = [present, kind === 'waiting' && blockedThreadLabel];
    const beside = [...new Set([statusLabel, silent, !workObservedInvalid && phaseLabel])]
      .flatMap((label) => (!label || said.includes(label) ? [] : label));
    const dependencies: DeclaredDependency[] = (work?.dependencies ?? []).map((dep) => {
      const since = validateWorkTimestamp(dep.since, nowMs);
      return {
        kind: dep.kind,
        label: waitingFor(mission, dep, board),
        reason: dep.reason,
        since,
        sinceInvalid: dep.since != null && since === null,
        failed: !!dep.failed,
      };
    });

    // Strictly member.success — NEVER mission.success (family result)!
    const verifiedResult = validateWorkResult(member.success ?? null, nowMs);
    const pull = memberPull(member);
    const ticket = missionTicket(mission);
    const mTitle = wholeName(mission.name, board);
    const sTitle = wholeName(member.id, board);

    const hasExactIdentity = !!(
      ctx.connection &&
      epoch &&
      mission.id &&
      member.id &&
      member.generation &&
      (member.session || member.privateRoot || member.remote) &&
      exactCounts.get(JSON.stringify([member.id, member.generation])) === 1
    );
    const exactRef: AgentExactRef | null = hasExactIdentity
      ? {
          target: ctx.target,
          connection: ctx.connection,
          epoch,
          missionId: mission.id,
          memberId: member.id,
          generation: member.generation!,
          session: member.session,
          sleeping: member.state === 'sleeping',
          finished: isFinished(member),
          privateRoot: member.privateRoot ?? null,
          ...(member.remote ? { remote: true } : {}),
          agentName: recorded,
        }
      : null;

    const searchParts = [
      name,
      fullName,
      recorded,
      member.slug,
      project,
      present,
      statusLabel,
      ...beside,
      terminalStateLabel,
      phaseLabel,
      work?.nextStep,
      work?.correction,
      ...dependencies.flatMap(({ label, reason }) => [label, reason]),
      mTitle,
      sTitle,
      pull ? `#${pull.number} ${pull.repo}#${pull.number}` : null,
      ticket ? `${ticket.identifier} ${ticket.title}` : null,
      verifiedResult ? `${verifiedResult.label} ${verifiedResult.revision} ${verifiedResult.sourceLabel}` : null,
      'agent agents mission',
    ];

    items.push({
      key: keyOf('member', mission.id, member.id),
      source: 'member',
      sourceLabel: 'Mission',
      route: exactRef ? 'detail' : 'section',
      exactRef,
      thread: { mission: mission.id, member: member.id, generation: member.generation ?? null },
      name,
      fullName,
      project,
      discriminator: null,
      present,
      beside,
      statusLabel,
      terminalStateLabel,
      threadStateLabel: threadStateLabels[member.state] ?? 'État du fil inconnu',
      silence: silent,
      phaseLabel,
      workObservedAt,
      workObservedInvalid,
      nextStep: work?.nextStep || null,
      correction: work?.correction || null,
      dependencies,
      verifiedResult,
      pull,
      ticket,
      missionTitle: mTitle,
      slugTitle: sTitle,
      harness: safeAgentName(member.pane?.harness),
      tool: member.activity?.tool || null,
      toolAt: parseIsoPast(member.activity?.at, nowMs),
      livePositive,
      finished: isFinished(member),
      hears: hears(member),
      tone,
      searchText: searchParts.filter(Boolean).join(' '),
      sortRank,
    });
  }

  const outsideMission = {
    finished: false,
    hears: false,
    beside: [],
    thread: null,
    threadStateLabel: null,
    silence: null,
    phaseLabel: null,
    workObservedAt: null,
    workObservedInvalid: false,
    nextStep: null,
    correction: null,
    dependencies: [],
    verifiedResult: null,
    pull: null,
    ticket: null,
    missionTitle: null,
    slugTitle: null,
    harness: null,
    tool: null,
    toolAt: null,
  };

  // 2. Unattached open panes (`desktop.others`): never invent project or expose raw session/process IDs.
  board.desktop.others.forEach((other) => {
    const recorded = (other.name !== other.session && safeAgentName(other.name)) || 'Session hors mission';
    const { name, fullName } = named(recorded, board);
    const { statusLabel, terminalStateLabel, livePositive, tone, sortRank } = describeOtherStatus(other.state, stale || cut);
    items.push({
      ...outsideMission,
      key: keyOf('other', numberOf('pane', other.session)),
      source: 'other',
      sourceLabel: 'Panneau hors mission',
      route: 'section',
      exactRef: null,
      name,
      fullName,
      project: null,
      discriminator: null,
      present: statusLabel,
      statusLabel,
      terminalStateLabel,
      livePositive,
      tone,
      searchText: [name, fullName, recorded, statusLabel, terminalStateLabel, 'panneau hors mission agent agents']
        .filter(Boolean)
        .join(' '),
      sortRank,
    });
  });

  // 3. Catalogue entries (`desktop.agents`): last tick or one-shot, strictly separate from panes.
  board.desktop.agents.filter(isListedAgent).forEach((agent) => {
    const status = describeCatalogueStatus(agent.state, stale || cut);
    const recorded = safeAgentName(agent.name) ?? 'Agent catalogue';
    const { name, fullName } = named(recorded, board);
    const project = safeAgentName(agent.project);
    items.push({
      ...outsideMission,
      // Each one is a file of the configuration, `agents/<name>.md`: no two have the same raw name. Two can read the
      // same once cleaned, so the raw one is the key.
      key: keyOf('catalogue', numberOf('catalogue', agent.name, agent.project)),
      source: 'catalogue',
      sourceLabel: 'Catalogue',
      route: 'section',
      exactRef: null,
      name,
      fullName,
      project,
      discriminator: null,
      present: status.statusLabel,
      statusLabel: status.statusLabel,
      terminalStateLabel: null,
      livePositive: status.livePositive,
      tone: status.tone,
      searchText: [name, fullName, recorded, project, status.statusLabel, 'catalogue tick one-shot agent agents']
        .filter(Boolean)
        .join(' '),
      sortRank: status.sortRank,
    });
  });

  // Deterministic stable sort before assigning homonym ordinals.
  items.sort(
    (a, b) =>
      a.sortRank - b.sortRank ||
      a.name.localeCompare(b.name, 'fr') ||
      (a.project ?? '').localeCompare(b.project ?? '', 'fr') ||
      a.source.localeCompare(b.source) ||
      a.key.localeCompare(b.key),
  );

  // Disambiguate homonyms sharing (source, name, project) with safe ordinals (never invented IDs).
  const groups = new Map<string, ObservedAgent[]>();
  for (const item of items) {
    const groupKey = JSON.stringify([item.source, item.name.toLowerCase(), item.project?.toLowerCase()]);
    const bucket = groups.get(groupKey);
    if (bucket) bucket.push(item);
    else groups.set(groupKey, [item]);
  }
  for (const bucket of groups.values()) {
    if (bucket.length <= 1) continue;
    bucket.forEach((item, idx) => {
      item.discriminator = `activité ${idx + 1} sur ${bucket.length}`;
      item.searchText = `${item.searchText} ${item.discriminator}`;
    });
  }

  const staleNotice = ctx.offline
    ? `Dernier relevé ${ofTime}. Ces informations ne sont pas en direct.`
    : board.paused
      ? `Fleet en pause · relevé ${ofTime}.`
      : null;
  const partialNotice = partial
    ? `Relevé partiel ${ofTime} : d’autres activités peuvent être absentes.`
    : null;
  const emptyNotice =
    stale || partial
      ? 'Aucune activité visible. Ce relevé ne prouve pas le repos.'
      : 'Aucun agent en cours dans ce relevé. Cela ne prouve pas le repos.';

  return {
    items,
    at: board.at,
    timeLabel,
    ofTime,
    stale,
    offline: ctx.offline,
    paused: board.paused,
    partial,
    emptyNotice,
    staleNotice,
    partialNotice,
  };
}

/** Unambiguous key for an exact observed agent across missions and generations. */
export const exactSubjectKey = (ref: AgentExactRef) => JSON.stringify([ref.missionId, ref.memberId, ref.generation]);

/** Its whole name and its project. */
export const inFull = ({ fullName, name, project }: ObservedAgent) => [fullName ?? name, project].filter(Boolean).join(' · ');

/** What it is at now, and that it gives no sign when something else comes first. */
export const standing = ({ present, silence }: ObservedAgent) => [...new Set([present, silence ?? present])].join(' · ');

/** Its short name. With what tells it apart when another one of the list has the same. */
export function toldApart(item: ObservedAgent, items: readonly ObservedAgent[]): string {
  const namesakes = items.filter(({ key, name }) => key !== item.key && name === item.name);
  if (!namesakes.length) return item.name;
  const whole = inFull(item);
  const same = namesakes.filter((one) => inFull(one) === whole);
  if (!same.length) return whole;
  /** Each list numbers its own: one of another list can have the same number, or none either. */
  const list = same.some(({ discriminator }) => discriminator === item.discriminator) && item.sourceLabel;
  return [whole, list, item.discriminator].filter(Boolean).join(' · ');
}

/**
 * Revalidate an exact local agent reference against the current board, target, connection and epoch.
 * Returns the matching ObservedAgent ONLY when target, connection, epoch, mission, member, generation and
 * private root all match unambiguously, and its session and recorded agent name too while both readings
 * have a session. One that sleeps has none, and wakes with a new one. One that has finished stays itself.
 * Never falls back to a neighbor.
 */
export function revalidateAgentRef(
  board: Reading,
  ref: AgentExactRef,
  ctx: ObservedContext,
): ObservedAgent | null {
  return exactAgent(ref, observedAgents(board, { ...ctx, sleeping: true, finished: true }).items, board, ctx);
}

/** The same, in the agents of this board that are already read: sleeping and finished ones are among them. */
export function exactAgent(
  ref: AgentExactRef,
  agents: readonly ObservedAgent[],
  board: Reading,
  { target, connection }: Pick<ObservedContext, 'target' | 'connection'>,
): ObservedAgent | null {
  if (ref.target !== target) return null;
  if (ref.connection !== connection) return null;
  if (ref.epoch !== board.desktop.feed.cursor.epoch) return null;
  const matches = agents.filter((item) => {
    const next = item.exactRef;
    if (!next) return false;
    if (Boolean(next.remote) !== Boolean(ref.remote)) return false;
    const remote = Boolean(next.remote);
    // Only a verified sleeping or finished state may drop or reacquire a session;
    // a session-less working reading never bridges session s1 to a replacement session s2.
    const sameSession =
      (remote && !next.session && !ref.session) ||
      (next.session === ref.session &&
        next.agentName === ref.agentName &&
        (!!next.session || (next.sleeping === ref.sleeping && next.finished === ref.finished))) ||
      (!next.session && (next.sleeping || next.finished)) ||
      (!ref.session && (ref.sleeping || ref.finished) && !!next.session);
    return (
      next.missionId === ref.missionId &&
      next.memberId === ref.memberId &&
      next.generation === ref.generation &&
      next.privateRoot === ref.privateRoot &&
      sameSession
    );
  });
  return matches.length === 1 ? matches[0] : null;
}

/**
 * Resolve a thread slug or id named in a reply to its observed activity, sleeping and finished threads included.
 * A name shared by two mission members, or absent from the observed activities, stays unresolved.
 */
export function threadLinks(board: Reading, ctx: ObservedContext): (token: string) => ObservedAgent | null {
  const owners = new Map<string, string[]>();
  /** These work no more: only an exact detail opens one. */
  const still = new Set<string>();
  for (const mission of board.desktop.missions) {
    for (const member of mission.members) {
      const owner = JSON.stringify([mission.id, member.id]);
      if (member.state === 'sleeping' || isFinished(member)) still.add(owner);
      for (const token of new Set([member.slug, member.id])) {
        if (token) owners.set(token, [...(owners.get(token) ?? []), owner]);
      }
    }
  }
  const items = new Map<string, ObservedAgent>();
  for (const item of observedAgents(board, { ...ctx, sleeping: true, finished: true }).items) {
    if (item.thread) items.set(JSON.stringify([item.thread.mission, item.thread.member]), item);
  }
  return (token) => {
    const found = owners.get(token);
    if (found?.length !== 1) return null;
    const item = items.get(found[0]) ?? null;
    return item && still.has(found[0]) && !item.exactRef ? null : item;
  };
}
