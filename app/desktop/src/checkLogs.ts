import { pullAt } from './desktop.ts';
import type { OrderRow } from './factory.ts';
import { checkRank, showBidi } from './pull.ts';
import type { CheckLog, PersonalRead } from './usePull';

/** Maximum UTF-8 byte length accepted by `desktop-personal` for `check`. */
export const MAX_CHECK_NAME_BYTES = 1024;

const encoder = new TextEncoder();

export interface CheckLogTarget {
  repo: string;
  number: number;
  head: string;
}

export type CheckLogExcerpt = Omit<CheckLog, 'name' | 'status'>;

export type CheckLogState =
  | { kind: 'idle' }
  | { kind: 'loading' }
  | { kind: 'ready'; log: CheckLogExcerpt }
  | { kind: 'no-actions'; log: CheckLogExcerpt }
  | { kind: 'empty'; log: CheckLogExcerpt }
  | { kind: 'unavailable'; offline: boolean }
  | { kind: 'changed' }
  | { kind: 'refused' };

/** Full 40-character hexadecimal commit SHA required by `desktop-personal`. */
export const isFullSha = (head?: string | null): head is string => !!head && /^[0-9a-f]{40}$/i.test(head);

/** Whether a GitHub check status in `PersonalDetail` is a failure. */
export const isFailedCheckStatus = (status: string) => checkRank(status) === 0;

/** Whether a check name fits within the protocol byte limit. */
export const canReadCheckName = (name: string) => name.length > 0 && encoder.encode(name).length <= MAX_CHECK_NAME_BYTES;

/** Normalizes a safe https check address without credentials, or returns null. */
export function safeCheckUrl(url?: string | null): string | null {
  if (!url || url.length > 4096 || !/^https:\/\/[^/]/i.test(url) || /[\s\\\p{Cc}\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/u.test(url)) {
    return null;
  }
  try {
    const parsed = new URL(url);
    return parsed.hostname && !parsed.username && !parsed.password ? parsed.toString() : null;
  } catch {
    return null;
  }
}

/** Pull request target from an order row, or null when repository, number or head is missing. */
export function orderCheckTarget(order: Pick<OrderRow, 'pr'>): CheckLogTarget | null {
  const { pr } = order;
  if (!pr || !isFullSha(pr.head)) return null;
  const pull = pullAt(pr.url);
  if (!pull || pull.number !== pr.number) return null;
  return { repo: pull.repo, number: pr.number, head: pr.head };
}

/** Pull request target from a personal or review pull request sheet. */
export function pullCheckTarget(pr: { repo: string; number: number; head: string | null }): CheckLogTarget | null {
  if (!pr.repo || !Number.isSafeInteger(pr.number) || pr.number <= 0 || !isFullSha(pr.head)) return null;
  return { repo: pr.repo, number: pr.number, head: pr.head };
}

/** Cache key binding one check log read to its connection, journal epoch, revision, run address and check name. */
export function checkLogKey(
  scope: { target: string; epoch: string },
  target: CheckLogTarget,
  name: string,
  url?: string | null,
): string {
  return `${scope.target}\0${scope.epoch}\0${target.repo.toLowerCase()}#${target.number}@${target.head}\0${name}\0${url ?? ''}`;
}

function isCheckLog(value: unknown): value is CheckLog {
  if (!value || typeof value !== 'object') return false;
  const log = value as Record<string, unknown>;
  return (
    typeof log.name === 'string' &&
    typeof log.status === 'string' &&
    (log.url === null || typeof log.url === 'string') &&
    typeof log.actions === 'boolean' &&
    (log.step === null || typeof log.step === 'string') &&
    Array.isArray(log.failedSteps) &&
    log.failedSteps.every((step) => typeof step === 'string') &&
    Array.isArray(log.lines) &&
    log.lines.every((line) => typeof line === 'string') &&
    typeof log.truncated === 'boolean'
  );
}

/** Interprets and validates a `desktop-personal` check-log reply against the requested commit. */
export function interpretCheckLogReply(
  reply: PersonalRead[1] | undefined,
  target: CheckLogTarget,
): Exclude<CheckLogState, { kind: 'idle' | 'loading' }> {
  if (!reply || typeof reply !== 'object') return { kind: 'unavailable', offline: false };
  if (reply.state === 'changed') return { kind: 'changed' };
  if (reply.state === 'refused') return { kind: 'refused' };
  if (reply.state !== 'ok') return { kind: 'unavailable', offline: false };
  if (reply.head !== target.head) return { kind: 'changed' };
  if (!isCheckLog(reply.log)) return { kind: 'unavailable', offline: false };

  const cleaned: CheckLogExcerpt = {
    url: reply.log.url,
    actions: reply.log.actions,
    step: reply.log.step === null ? null : showBidi(reply.log.step),
    failedSteps: reply.log.failedSteps.map(showBidi),
    lines: reply.log.lines.map(showBidi),
    truncated: reply.log.truncated,
  };
  if (!cleaned.actions) return { kind: 'no-actions', log: cleaned };
  if (cleaned.lines.length === 0) return { kind: 'empty', log: cleaned };
  return { kind: 'ready', log: cleaned };
}

/** Picks the safe link for a check log panel and detects when the log belongs to another same-named check. */
export function resolveCheckLogLink(
  state: CheckLogState,
  checkUrl: string | null | undefined,
  sharedName: boolean,
  fallbackUrl?: string | null,
): { url: string | null; mismatch: 'other' | 'ambiguous' | null } {
  const rowUrl = safeCheckUrl(checkUrl);
  const fallback = safeCheckUrl(fallbackUrl);
  if (state.kind === 'no-actions') {
    const logUrl = safeCheckUrl(state.log.url);
    return { url: (sharedName && rowUrl ? rowUrl : logUrl ?? rowUrl) ?? fallback, mismatch: null };
  }
  const hasLog = state.kind === 'ready' || state.kind === 'empty';
  const logUrl = hasLog ? safeCheckUrl(state.log.url) : null;
  if (hasLog && sharedName && rowUrl && logUrl && rowUrl !== logUrl) {
    return { url: rowUrl, mismatch: 'other' };
  }
  if (hasLog && sharedName && (!rowUrl || !logUrl)) {
    return { url: logUrl ?? rowUrl ?? fallback, mismatch: 'ambiguous' };
  }
  return { url: logUrl ?? rowUrl ?? fallback, mismatch: null };
}

/** Formats sanitized log lines for plain-text rendering and clipboard copy. */
export const checkLogText = (lines: readonly string[]) => lines.join('\n');
