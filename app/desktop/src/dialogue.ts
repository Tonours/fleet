import { localKeys, localStore } from './localKeys.ts';
import { invoke } from '@tauri-apps/api/core';
import type { Delivery } from './decisions';
import type { Scope, Space, Cursor } from './desktop';
import type { MessageCapability, ProfileIdentity } from './dialogueState';
import { host } from './phone.ts';
import type { Writing } from './writing';
export type Subject = { id: string; label: string; thread?: string; root?: string; saved?: string };
export type LiveStep = {
  id: string;
  kind: 'thinking' | 'tool' | 'text';
  title: string;
  detail?: string | null;
  status: 'running' | 'done' | 'error';
};
export type LiveProgress = {
  steps: LiveStep[];
  text: string;
};
export type Turn = {
  operation: string;
  conversation: string;
  previous: number;
  seq: number;
  message: string;
  recipient: string;
  sent: number;
  state: 'pending' | 'answered' | 'failed' | 'interrupted';
  reply: string | null;
  finished: number | null;
  profileIdentity?: ProfileIdentity | null;
  live?: LiveProgress | null;
  steps?: LiveStep[] | null;
};
/** The owner stopped this answer: the daemon keeps what was written, if only an empty text. A restart leaves none. */
export const stoppedByOwner = (turn: Pick<Turn, 'state' | 'reply'>) => turn.state === 'interrupted' && turn.reply !== null;
export type Watch = {
  conversation: string;
  thread: string;
  label: string;
  deadline: number | null;
  source: string | null;
  action: string | null;
  state: 'missing' | 'complete' | 'active' | 'failed';
  checked: number;
  success: number;
  alert: 'unknown' | 'sent' | null;
};
export type Attention = { quiet: boolean; watches: Watch[] };
export type ProfileOption = {
  id: string;
  provider: 'claude' | 'codex' | 'pi' | string;
  model: string;
  effort?: string | null;
  default?: boolean;
  messageCapability?: MessageCapability | null;
};
export type Page = Attention & {
  reviews?: import('./Followup').ReviewWatch[];
  profiles?: ProfileOption[];
  id: string;
  label: string;
  root: string | null;
  parent: string | null;
  available: boolean;
  messageCapability?: MessageCapability | null;
  turns: Turn[];
  more: boolean;
  /** What the owner answered between these turns, in the Chief's conversation only. Absent from older daemons. */
  answers?: Answered[];
  index: { id: string; label: string }[];
  moreIndex: boolean;
};
/** The question of an agent and its answer. An agent that Fleet deleted since keeps its id and loses its name. */
export type Answered = {
  id: string;
  /** What it was sent with: the decision of its receipt, or its own id when it was answered alone. */
  decision: string;
  at: string;
  thread: string | null;
  asker: string | null;
  question: string;
  answer: string;
  /** What became of it, in the words of its receipt. Null when no agent waits for it. */
  state: Delivery | null;
};
/** A question answered for the owner. `why` is the text given with an option. */
export type DecidedItem = Omit<Answered, 'decision' | 'state'> & {
  by: 'chief' | 'coordinator' | 'specialist';
  why: string | null;
};
/** `least` comes from the app: it joined two readings and one proposal can be in both, so there are at least this many. */
export type Decided = { proposals: number; items: DecidedItem[]; least?: boolean };
/** Closed categories of a return fact. None of them claims a verified repair. */
export type ReturnCategory =
  | 'relaunch'
  | 'approved'
  | 'rejected'
  | 'settled'
  | 'answered'
  | 'resolved'
  | 'decision'
  | 'progress'
  | 'failure'
  | 'update'
  | 'unclassified';
export type ReturnFact = { seq: number; at: string; category: ReturnCategory };
/** One subject: a safe slug or a local pseudonym. Actor and next check stay unknown until proven. */
export type ReturnGroup = {
  key: string;
  kind: 'thread' | 'proposal' | 'question' | 'mission';
  label: string;
  actor: null;
  check: null;
  facts: ReturnFact[];
};
/** The first facts of the interval. `Lu` on it covers `(from, through]` only. */
export type ReturnPage = {
  version: 1;
  from: number;
  through: Cursor;
  hasMore: boolean;
  gap: boolean;
  summary: string | null;
  shown: number;
  total: number;
  groups: ReturnGroup[];
};
export type Return = {
  from: number;
  summary: string | null;
  autonomous?: number;
  archive: { at: number; text: string }[];
  /** Absent from older daemons, which keep the aggregate meaning. */
  page?: ReturnPage;
  /** What was decided for the owner, over the interval of `moved`. Absent from older daemons. */
  decided?: Decided;
  /** What moved since the last reading. Absent from older daemons, which only have `page`. */
  moved?: Moved;
};
/** An agent that moved. `state`, `pr` and `failed` tell its present once the snapshot no longer has it. */
export type MovedThread = {
  thread: string;
  /** Its coordinator, else itself. An open agent has one only while that one is open, a closed agent keeps it. */
  root: string;
  label: string;
  state: 'starting' | 'working' | 'blocked' | 'sleeping' | 'resolved' | 'failed';
  /** How a closed agent ended: `owner` is a stop. Null while it is open. */
  resolution?: 'merged' | 'closed' | 'done' | 'owner' | null;
  /** The checks of its PR are red now. The list of the owner's PRs tells a conflict. */
  failed: boolean;
  /** The journal row of its last fact, which orders the names, and the time of that fact. */
  last: number;
  at: string;
  /** The title stays once the PR has left the list of the owner. */
  pr: { number: number; title?: string | null; state: 'open' | 'merged' | 'closed'; url: string } | null;
};
export type MovedPull = { url: string; subject: string; at: string };
/** The interval goes from the last reading, or without one from 24 hours before the cursor, to `through`. */
export type Moved = {
  since: string;
  /** Where a mark may end, beside `page.through`. */
  through: Cursor;
  /** Facts remain after `through`: the next opening tells them. */
  more: boolean;
  /** A part of the history of this interval is missing. */
  gap: boolean;
  /** Agents that moved and that Fleet has deleted since. */
  deleted: number;
  /** PRs that moved and that no agent holds. */
  prs: number;
  /** Identities of unheld PRs that moved, newest first. Optional for older daemons. */
  pulls?: readonly MovedPull[];
  threads: MovedThread[];
};

/** The daemon cuts a text there, in characters. */
const longest = 2000;
const written = (value: unknown, limit = longest): value is string =>
  typeof value === 'string' && [...value].length <= limit;
const named = (value: unknown, limit = 256) => written(value, limit) && value !== '';
const dated = (value: unknown) => written(value, 40) && Number.isFinite(Date.parse(value));
const counted = (value: unknown): value is number => Number.isSafeInteger(value) && Number(value) >= 0;

const exchanged = (item: Omit<Answered, 'decision' | 'state'> | null) =>
  !!item &&
  named(item.id, 128) &&
  dated(item.at) &&
  (item.thread === null || named(item.thread)) &&
  (item.asker === null || named(item.asker)) &&
  written(item.question) &&
  written(item.answer);

/** The most answers that the daemon tells on one page, the latest. */
export const mostAnswers = 200;
/** No longer than the daemon makes it, each one once. */
const listed = <T extends { id: string }>(items: T[] | undefined, fits: (item: T) => boolean, most = 50) =>
  Array.isArray(items) &&
  items.length <= most &&
  items.every(fits) &&
  new Set(items.map((item) => item.id)).size === items.length;

const states: Answered['state'][] = ['delivered', 'pending', 'unreachable', null];
/** The list as the daemon promises it, else nothing: what holds it still shows. */
export const answersOf = (answers: Answered[] | undefined) =>
  listed(answers, (item) => exchanged(item) && named(item.decision, 128) && states.includes(item.state), mostAnswers)
    ? answers
    : undefined;

const authors: DecidedItem['by'][] = ['chief', 'coordinator', 'specialist'];
export const decidedOf = (decided: Decided | undefined) =>
  counted(decided?.proposals) &&
  listed(decided?.items, (item) => exchanged(item) && authors.includes(item.by) && (item.why === null || written(item.why)))
    ? decided
    : undefined;

/** A reading ends at its cursor, or before it when facts remain. A row-less journal keeps a null witness when both match. */
export const ends = (through: Cursor, more: boolean, from: number, cursor: Cursor) =>
  counted(through.seq) &&
  (named(through.witness, 128) || (!more && through.witness === null && cursor.witness === null)) &&
  through.epoch === cursor.epoch &&
  through.seq >= from &&
  (more ? through.seq < cursor.seq : through.seq === cursor.seq && through.witness === cursor.witness);

const threadStates: MovedThread['state'][] = ['starting', 'working', 'blocked', 'sleeping', 'resolved', 'failed'];
const pulls = ['open', 'merged', 'closed'];
const resolutions = ['merged', 'closed', 'done', 'owner'];
export const movedOf = (moved: Moved | undefined, from: number, cursor: Cursor) =>
  !!moved?.through &&
  dated(moved.since) &&
  typeof moved.more === 'boolean' &&
  typeof moved.gap === 'boolean' &&
  ends(moved.through, moved.more, from, cursor) &&
  counted(moved.deleted) &&
  counted(moved.prs) &&
  (moved.pulls === undefined ||
    (Array.isArray(moved.pulls) &&
      moved.pulls.length <= 100 &&
      moved.pulls.every((p) => named(p?.url) && named(p.subject) && dated(p.at)))) &&
  Array.isArray(moved.threads) &&
  moved.threads.length <= 100 &&
  new Set(moved.threads.map((t) => t?.thread)).size === moved.threads.length &&
  moved.threads.every(
    (t) =>
      named(t?.thread, 128) &&
      named(t.root) &&
      named(t.label) &&
      threadStates.includes(t.state) &&
      (t.resolution == null || resolutions.includes(t.resolution)) &&
      typeof t.failed === 'boolean' &&
      counted(t.last) &&
      t.last > from &&
      t.last <= moved.through.seq &&
      dated(t.at) &&
      (t.pr === null ||
        (counted(t.pr?.number) &&
          pulls.includes(t.pr.state) &&
          named(t.pr.url) &&
          (t.pr.title == null || named(t.pr.title)))),
  )
    ? moved
    : undefined;
export type Change =
  | { kind: 'policy'; quiet: boolean }
  | { kind: 'stop'; conversation: string }
  | {
      kind: 'start';
      conversation: string;
      thread: string;
      deadline: number | null;
      source: string | null;
      action: string | null;
    };
export type Message = {
  conversation: string;
  operation: string;
  previous: number;
  message: string;
  epoch: string;
  profile?: string;
  fingerprint?: string;
};
export type AgentTarget = { thread: string; generation: string; root: string };
export type AgentLine = {
  id: string;
  at: number;
  source: 'task' | 'agent' | 'terminal' | 'outgoing' | 'incoming';
  peer?: string | null;
  text: string;
};
export type AgentStream = { lines: AgentLine[]; more: boolean; matched: boolean; partial: boolean };
/** Said in the place of the words of an agent, on a host that does not read its session. */
export const directOnly = 'Seuls les messages directs sont disponibles sur cet hôte.';
export type AgentEvent = Pick<import('./desktop').Entry, 'seq'|'at'|'kind'|'subject'|'text'>;
export type AgentThread = AgentTarget & { seq: number; sent: number };
export type AgentMessage = {
  seq: number;
  operation: string;
  mission: string;
  thread: string;
  generation: string;
  message: string;
  sent: number;
  received: number | null;
  reply: string | null;
  answered: number | null;
};
export type Advice = {
  turn: Turn | null;
  root?: string | null;
  proposal?: { revision: string; instruction: string; effect: string; targets: string[] } | null;
  deliveries?: Record<string, string> | null;
};
export type WireSpace = 'feed' | 'personal' | 'reviews';
export type API = import('./ReviewRequest').ReviewAPI &
  import('./proofs').ProofAPI &
  import('./planning').PlanningAPI &
  import('./decisions').DecisionAPI &
  import('./queue').QueueAPI &
  import('./proposals').ProposalAPI &
  import('./access').AccessAPI &
  import('./blockages').BlockageAPI &
  import('./factory').OrderAPI &
  import('./line').LineAPI & {
    personal: import('./usePull').PersonalRead;
    'agent-stream': [{ epoch: string; target: AgentTarget; before?: string }, AgentStream];
    'agent-history': [
      { epoch: string; target?: AgentTarget; before?: number;eventBefore?:number },
      { threads?: AgentThread[]; events?: AgentEvent[]; earlier?:boolean; messages: AgentMessage[]; more: boolean; live: boolean },
    ];
    'agent-message': [
      { epoch: string; target: AgentTarget; operation: string; message?: string },
      { message: AgentMessage | null },
    ];
    conversation: [
      {
        epoch: string;
        conversation?: string;
        open?: { key: string; thread?: string; root?: string };
        before?: number;
        offset?: number;
      },
      Page,
    ];
    message: [Message, { turn: Turn | null }];
    advice: [{ epoch: string; thread: string; operation: string }, Advice];
    'approve-advice': [{ epoch: string; operation: string; revision: string }, Advice];
    operation: [{ epoch: string; operation: string }, Advice];
    fresh: [{ epoch: string; conversation: string }, { fresh: number }];
    stop: [{ epoch: string; operation: string }, { turn: Turn | null }];
    skills: [Record<string, never>, { skills: import('./naming').Skills }];
    read: [{ cursor: Cursor; space: WireSpace; mark: boolean; from?: number; through?: Cursor }, Return];
    watch: [{ epoch: string; change: Change }, Attention];
    /** herdr shows the terminal of this session. */
    jump: [{ session: string }, { session: string }];
  };

export function exchange<K extends keyof API>(
  scope: Scope,
  method: K,
  params: API[K][0],
): Promise<API[K][1]> {
  return invoke<API[K][1]>('exchange', { target: scope.target, request: { [method]: params } }).catch(
    (error: unknown) => {
      // Refusal applies to this connection even if the initiating space has closed.
      if (error === 'refused') scope.denyPrivate();
      throw error;
    },
  );
}

export type AttachmentUpload = { name: string; mime: string; data: string };
export type SavedAttachment = { name: string; mime: string; size: number; path: string };

export function saveAttachments(
  scope: Scope,
  operation: string,
  files: AttachmentUpload[],
): Promise<SavedAttachment[]> {
  return invoke<SavedAttachment[]>('save_attachments', { target: scope.target, operation, files });
}

export function readAttachmentPreview(path: string): Promise<string> {
  return invoke<string>('read_attachment_preview', { path });
}

export const operationId = () => crypto.getRandomValues(new Uint32Array(4)).join('-');

/**
 * A key that belongs to an input method, whatever it means elsewhere. WebKit can finish the composition just before
 * the key that accepts or drops a candidate: only this code is left on it.
 */
export const composing = (event: KeyboardEvent) => event.isComposing || event.keyCode === 229;

const enter = (event: KeyboardEvent) => event.key === 'Enter' && !event.shiftKey && !event.altKey && !composing(event);

/** The keyboard of a phone has no Shift with Enter: there it always starts a line, and the button sends. */
export const submitsMessage = (event: KeyboardEvent) => !host && enter(event);

/** The keys that send or launch from any field, on a computer and on the keyboard that a phone is given. */
export const launches = (event: KeyboardEvent) => enter(event) && (event.ctrlKey || event.metaKey);

export const cachePrefix = (scope: Pick<Scope, 'target' | 'board'>) =>
  'fleet:dialogue:' + scope.target + ':' + scope.board.desktop.feed.cursor.epoch + ':';

/** What this device refused to keep of the drafts for each agent, for as long as the window is open. */
export const memory = new Map<string, Writing>();

export function clearDrafts(scope: Scope) {
  const prefix = cachePrefix(scope);
  for (const key of memory.keys()) if (key.startsWith(prefix)) memory.delete(key);
  for (const key of localKeys()) {
    if (key.startsWith(prefix) && (key.endsWith(':draft') || key.endsWith(':draft-profile'))) {
      localStore.removeItem(key);
    }
  }
}
