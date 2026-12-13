import { invoke } from '@tauri-apps/api/core';
import type { Scope, Space, Cursor } from './desktop';

export type Subject = { id: string; label: string; thread?: string; root?: string; saved?: string };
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
export type Page = Attention & {
  reviews?: import('./Followup').ReviewWatch[];
  id: string;
  label: string;
  root: string | null;
  parent: string | null;
  available: boolean;
  turns: Turn[];
  more: boolean;
  index: { id: string; label: string }[];
  moreIndex: boolean;
};
export type Return = { from: number; summary: string | null; archive: { at: number; text: string }[] };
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
};
export type Advice = {
  turn: Turn | null;
  mission?: string | null;
  proposal?: { revision: string; instruction: string; effect: string; targets: string[] } | null;
  deliveries?: Record<string, string> | null;
};
export type API = import('./ReviewRequest').ReviewAPI &
  import('./proofs').ProofAPI &
  import('./planning').PlanningAPI &
  import('./decisions').DecisionAPI & {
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
    advice: [{ epoch: string; thread: string; mission: string; operation: string }, Advice];
    'approve-advice': [{ epoch: string; operation: string; revision: string }, Advice];
    operation: [{ epoch: string; operation: string }, Advice];
    read: [{ cursor: Cursor; space: Space; mark: boolean; from?: number }, Return];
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

export const operationId = () => crypto.getRandomValues(new Uint32Array(4)).join('-');

export const cachePrefix = (scope: Scope) =>
  'fleet:dialogue:' + scope.target + ':' + scope.board.desktop.feed.cursor.epoch + ':';

export function clearDrafts(scope: Scope) {
  for (const key of Object.keys(localStorage)) {
    if (key.startsWith(cachePrefix(scope)) && key.endsWith(':draft')) localStorage.removeItem(key);
  }
}
