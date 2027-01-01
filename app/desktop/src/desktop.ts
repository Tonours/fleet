import type { Snapshot } from './board';
import type { MessageCapability } from './dialogueState';
export type { MessageCapability } from './dialogueState';

export interface Cursor {
  epoch: string;
  seq: number;
  witness: string | null;
}
export interface Link {
  root?: string | null;
  id: string;
  incomplete: boolean;
}
export interface Entry {
  seq: number;
  at: string;
  kind: string;
  thread: string | null;
  root?: string | null;
  project: string | null;
  slug: string | null;
  mission: string | null;
  incomplete: boolean;
  subject: string;
  text: string;
}
export interface FeedPage {
  version: 1;
  cursor: Cursor;
  reset: boolean;
  truncated: boolean;
  older: boolean;
  newer: boolean;
  first: number | null;
  last: number | null;
  events: Entry[];
  links: Record<string, Link>;
}
export interface HistoryKey {
  epoch: string;
  at: string;
  id: string;
}
export interface Attempt {
  id: string;
  repo: string;
  number: number;
  head: string;
  at: string;
  state: string | null;
  attempts: number | null;
  note: string | null;
  verdict: string | null;
  approved: boolean;
  posted: boolean;
  delivery: string | null;
  verifying: boolean;
}
export interface HistoryPage {
  version: 1;
  epoch: string;
  reset: boolean;
  items: Attempt[];
  next: HistoryKey | null;
  total: number;
}
export interface Watch {
  repo: string;
  number: number;
  sha: string | null;
  seenSha: string | null;
  seenAt: string | null;
  updatedAt: string | null;
  state: string;
}
export interface WorkResult {
  source: 'ci' | 'check';
  reference: string;
  revision: string;
  label: string;
  completed: number | null;
  observed: number;
}
export interface WorkActivity {
  phase: 'code' | 'tests' | 'review' | 'waiting';
  nextStep: string;
  correction: string | null;
  observed: number;
  dependencies: { failed?: boolean; kind: 'agent' | 'owner' | 'internal' | 'external'; target: string; reason: string; since: number }[];
}
export interface Member {
  generation?: string | null;
  privateRoot?: string | null;
  work?: WorkActivity | null;
  success?: WorkResult | null;
  id: string;
  slug: string;
  project: string;
  state: string;
  stage: string;
  fact: string;
  /** The fact without its signals or the agent's note. An older daemon does not send it. */
  base?: string | null;
  /** Branch checked out in this thread's worktree. Null or absent on discussion threads and older daemons. */
  branch?: string | null;
  /** Whether a resolved thread still holds its worktree. Absent on older daemons. */
  kept?: boolean;
  note: string | null;
  session: string | null;
  wake: string | null;
  pane: { agent: string | null; harness: string; state: string } | null;
  activity: { tool: string | null; at: string | null; stalled: boolean } | null;
  /** The title stays once the PR has left the list. An older daemon does not send it. */
  pr: { number: number; title?: string | null; state: string; url: string | null } | null;
}
export interface Mission {
  ticket?: { identifier: string; title: string; url: string | null } | null;
  root?: string | null;
  success?: WorkResult | null;
  id: string;
  name: string;
  fact: string;
  members: Member[];
  decisions: string[];
}
export interface Personal {
  repo: string;
  number: number;
  title: string;
  fact: string;
  head: string | null;
  updatedAt: string | null;
  forYou: boolean;
}
export interface Desktop {
  githubOrgs?: string[];
  chiefActions?: boolean;
  messageCapability?: MessageCapability | null;
  missionActivity?: boolean;
  dialogue?: boolean;
  agentDialogue?: boolean;
  agentStream?: boolean;
  /** Reading an agent worktree's draft change before push (`desktop-agent-change`). */
  agentChange?: boolean;
  agentSend?: boolean;
  advice?: boolean;
  approveAdvice?: boolean;
  /** Start the Chief's context after the latest turn, like `fleet fresh`. */
  chiefFresh?: boolean;
  /** The daemon can stop the answer of one message. */
  chiefStop?: boolean;
  /** The daemon can list the skills of its host. */
  skills?: boolean;
  decisions?: boolean;
  planning?: boolean;
  proofs?: boolean;
  personalDetail?: boolean;
  /** Reading the bounded log excerpt of one failed check on `desktop-personal`. */
  checkLog?: boolean;
  sinceRead?: boolean;
  reviewRequest?: boolean;
  /** The owner's whole queue, negotiated apart from every other private method. */
  attention?: boolean;
  /** Reading a pending proposal and deciding it, negotiated apart from the queue that lists it. */
  proposals?: boolean;
  /** The trust of Claude Code per repository, negotiated apart from the queue. */
  access?: boolean;
  /** The blocked pane agents, negotiated apart from the two others. */
  blockages?: boolean;
  /** The factory orders, negotiated apart too. */
  orders?: boolean;
  /** What the owner asks of an order or of a project's line, negotiated apart too. */
  lines?: boolean;
  /** Showing the terminal of an agent in herdr, negotiated apart too. */
  jump?: boolean;
  version: 1;
  feed: FeedPage;
  history: HistoryPage;
  missions: Mission[];
  agents: { name: string; project: string | null; state: string; fact: string }[];
  others: { session: string; name: string; state: string }[];
  moreLive: number;
  moreWork: number;
  hidden: number;
  requestsMore: number;
  watch: Watch[];
  watchMore: number;
  watchError: boolean;
}
export type Reading = Snapshot & { desktop: Desktop };
export type Scope = {
  denyPrivate: () => void;
  stop: (reason: import('./board').Failure) => void;
  target: import('./board').Target;
  board: Reading;
  disabled: boolean;
  /** Why the last reading failed, in words. It is not always the connection. */
  lost: string | null;
};
export type Discuss = (id: string, label: string, thread?: string, root?: string) => void;

export const spaces = {
  day: 'Aujourd’hui',
  factory: 'Usine',
  personal: 'Ta PR',
  reviews: 'Relecture',
  machine: 'Machine',
  settled: 'Le Chief',
  agent: 'Agent',
  back: 'À ton retour',
  evening: 'Ce soir',
  finished: 'Travaux finis',
};
export type Space = keyof typeof spaces;
/** Pages drawn in the day sheet beside the Chief, opened from their own entries rather than the views menu. */
export type SheetSpace = 'day' | 'machine' | 'settled' | 'back' | 'evening' | 'finished';
const sheetSpaces: ReadonlySet<Space> = new Set<SheetSpace>(['day', 'machine', 'settled', 'back', 'evening', 'finished']);
/** The page of a machine, the sheet pages, an open agent page, and pull request sheets open from their own entries: none has a place in the views menu. */
export type InBar = Exclude<Space, Exclude<SheetSpace, 'day'> | 'agent' | 'personal' | 'reviews'>;
/** The spaces of the bar, in its order. Without a daemon that has orders there is no factory. */
export const spacesOf = ({ orders }: Pick<Desktop, 'orders'>) =>
  (Object.keys(spaces) as Space[]).filter(
    (space): space is InBar =>
      (space === 'day' || (!sheetSpaces.has(space) && space !== 'agent' && space !== 'personal' && space !== 'reviews')) &&
      (space !== 'factory' || !!orders),
  );
/** The conversation stands beside its page, or its field alone under it. */
export const isSheet = (space: Space): space is SheetSpace => sheetSpaces.has(space);
export const isSheetLabel = (label?: string) => !!label && [...sheetSpaces].some((space) => spaces[space] === label);
const letters: Record<string, Space> = { a: 'day', f: 'settled', u: 'factory' };
/** The space that a key opens: its letter, or its place in the bar, from 0. */
export function spaceAt(key: string, all: Space[], dialogue = false): Space | undefined {
  const space = Object.hasOwn(letters, key) ? letters[key] : /^\d$/.test(key) ? all[Number(key)] : undefined;
  return space && (all.includes(space) || (space === 'settled' && dialogue)) ? space : undefined;
}
/** The key that opens a space, as printed on the keyboard. */
export const keyOf = (space: Space, all: Space[]) => String(all.indexOf(space));

/** Nothing more will come from it. */
export const isFinished = ({ state, stage }: Member) => ['resolved', 'failed'].includes(state) || stage === 'done';

/** The daemon takes a message for it: not while it starts, nor once it is over. */
export const hears = ({ state }: Member) => ['working', 'blocked', 'sleeping'].includes(state);

/** The lists show this agent: it is not over, and something says that it exists. */
export function isIncludedMember(member: Member): boolean {
  if (isFinished(member)) return false;
  return (
    member.pane != null ||
    member.session != null ||
    member.work != null ||
    ['working', 'blocked', 'sleeping', 'starting'].includes(member.state)
  );
}

/** Whether the lists show this agent of the catalogue: not before its first run, nor once the last one went well. */
export const isListedAgent = ({ state }: Desktop['agents'][number]) => state !== 'none' && state !== 'ok';

/** One pull request in one space. GitHub ignores the case of a repository. */
export const pullKey = (space: 'personal' | 'reviews', pr: { repo: string; number: number }) =>
  space + ':' + pr.repo.toLowerCase() + '#' + pr.number;

export interface AgentPull {
  repo: string;
  number: number;
  url: string;
}

const pullUrlPattern = /^https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/pull\/([1-9]\d*)\/?$/i;

/** The pull request that a link names. */
export function pullAt(url?: string | null): AgentPull | null {
  const match = url && pullUrlPattern.exec(url);
  return match ? { repo: match[1], number: Number(match[2]), url } : null;
}

/** The pull request that a thread holds, when its link names the same one. */
export function memberPull({ pr }: Member): AgentPull | null {
  const pull = pullAt(pr?.url);
  return pull?.number === pr?.number ? pull : null;
}

/** The GitHub overview row that shows a pull request, and the key of its group. */
export function listedPull(pull: { repo: string; number: number } | null, board: Snapshot) {
  if (!pull) return null;
  for (const { key, items } of board.prs?.groups ?? []) {
    const row = items.find((item) => item.number === pull.number && pullKey('personal', item) === pullKey('personal', pull));
    if (row) return { group: key, row };
  }
  return null;
}

export const labels: Record<string, string> = {
  working: 'En cours',
  sleeping: 'En veille',
  blocked: 'Bloqué',
  resolved: 'Terminé',
  failed: 'En échec',
  starting: 'Démarrage',
  idle: 'Disponible',
  running: 'En cours',
  progress: 'En cours',
  checks: 'Vérifications',
  review: 'En review',
  done: 'Terminé',
  needs: 'En attente',
  waiting: 'En attente',
  reviewed: 'Examinée',
  skipped: 'Ignorée',
  active: 'En activité',
  quiet: 'Au repos',
  ready: 'Prêt',
  stopped: 'Arrêté',
  triage: 'À trier',
  unknown: 'État inconnu',
  none: 'Jamais exécuté',
  ok: 'Dernier passage réussi',
  error: 'Dernier passage en échec',
  OPEN: 'Ouverte',
  MERGED: 'Fusionnée',
  CLOSED: 'Fermée',
};
export function label(value: string) {
  return Object.hasOwn(labels, value) ? labels[value] : value;
}
