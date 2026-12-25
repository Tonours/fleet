import { localKeys, localStore } from './localKeys';
import { invoke } from '@tauri-apps/api/core';
import type { Scope, Space, Cursor } from './desktop';
import type { MessageCapability, ProfileIdentity } from './dialogueState';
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
  index: { id: string; label: string }[];
  moreIndex: boolean;
};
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
};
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
  import('./access').AccessAPI &
  import('./blockages').BlockageAPI & {
    personal: import('./PersonalDetail').PersonalRead;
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
    read: [{ cursor: Cursor; space: WireSpace; mark: boolean; from?: number; through?: Cursor }, Return];
    watch: [{ epoch: string; change: Change }, Attention];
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

export function submitsMessage(event: KeyboardEvent) {
  // WebKit can finish composition just before the Enter keydown, retaining
  // only the IME key code on the event that accepts the candidate.
  return event.key === 'Enter' && !event.shiftKey && !event.altKey && !event.isComposing && event.keyCode !== 229;
}

export const cachePrefix = (scope: Pick<Scope, 'target' | 'board'>) =>
  'fleet:dialogue:' + scope.target + ':' + scope.board.desktop.feed.cursor.epoch + ':';

/** The drafts of agents that this device refused to keep, for as long as the window is open. */
export const memory = new Map<string, string>();

export function clearDrafts(scope: Scope) {
  const prefix = cachePrefix(scope);
  for (const key of memory.keys()) if (key.startsWith(prefix)) memory.delete(key);
  for (const key of localKeys()) {
    if (key.startsWith(prefix) && (key.endsWith(':draft') || key.endsWith(':draft-profile'))) {
      localStore.removeItem(key);
    }
  }
}
