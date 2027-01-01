import { isContested, isGiven, isHalted, type FullOrder, type OrderRow } from './factory.ts';
import { asks, objections, owedOf } from './flow.ts';

/** Fingerprint of one objection on one version and review round, computed from the list line alone. */
export const objectionStamp = ({ pr, movedAt, tally }: OrderRow) =>
  `${pr?.head ?? movedAt ?? ''}|${tally.versions}|${tally.logic}|${tally.threat}`;

/** Whether an order's objection card is ready to settle, or waiting on checks first. */
export function objectionModeOf(order: OrderRow): 'settle' | 'checking' | null {
  if (order.closedAt !== null || order.suspended != null) return null;
  if (order.who === 'owner' && !asks(order) && objections(order) > 0) return 'settle';
  if (order.who === 'github' && owedOf(order) === 'decision' && order.evidence.some(isContested)) return 'checking';
  return null;
}

/** Whether a review runs or waits to run on this version. */
export const reviewRuns = (order: OrderRow) =>
  (order.who === 'fleet' && /^review\./.test(order.action)) ||
  order.evidence.some(({ name, state }) => name.startsWith('review.') && state === 'waiting');

/** Whether the owner can set aside an objection on this order right now, on this device. */
export const canSetAside = (order: OrderRow) =>
  order.closedAt === null &&
  order.suspended == null &&
  order.who === 'owner' &&
  !asks(order) &&
  objections(order) > 0 &&
  !!order.pr &&
  !reviewRuns(order);

/** Whether a newer reading invalidates a set-aside objection saved under `stamp`. */
export const forgetsAside = (order: OrderRow, stamp: string) =>
  order.closedAt !== null ||
  order.suspended != null ||
  reviewRuns(order) ||
  objectionStamp(order) !== stamp ||
  (order.who !== 'owner' && !/^reads the PR again/.test(order.action)) ||
  (order.who === 'owner' && objections(order) === 0 && !order.action.startsWith('Fleet is paused: ') && !isHalted(order));

/** Whether the last review says that the change contradicts what the owner asked. */
export const contradicted = (order: OrderRow) =>
  !!order.expectations?.some(({ state }) => state === 'contradicted');

/** Whether every piece of the order is given except the contested review(s) themselves. */
export const everyOtherGiven = (order: OrderRow) =>
  order.evidence.length > 0 &&
  order.evidence.every((piece) => isGiven(piece) || isContested(piece)) &&
  !order.caution &&
  !(order.pr?.weakened?.length) &&
  !(order.pr?.checks?.some(({ state }) => state !== 'passed'));

export type AsideMap = Readonly<Record<string, string>>;

export function readAside(text: string | null): AsideMap {
  if (!text) return {};
  try {
    const raw = JSON.parse(text);
    if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return {};
    const out: Record<string, string> = {};
    for (const [k, v] of Object.entries(raw)) if (typeof v === 'string') out[k] = v;
    return out;
  } catch {
    return {};
  }
}

export const writeAside = (map: AsideMap) => (Object.keys(map).length ? JSON.stringify(map) : null);

/** Enriches one order line with this device's set-aside choice when it still holds for this exact version and round. */
export const withAside = <T extends OrderRow>(order: T, map: AsideMap): T =>
  canSetAside(order) && map[order.id] === objectionStamp(order) ? { ...order, setAside: true } : order;

/** What the owner writes to send a contested objection back to the agent, plus its receipt once confirmed. */
export interface FixDraft {
  text: string;
  /** Reused on retry so Fleet never delivers the same request twice. */
  operation?: string;
  /** The agent that it went to. Another one, or one that stopped, has nothing of it. */
  to?: string;
  /** Version/round stamp this operation or receipt belongs to. */
  stamp?: string;
  /** Fleet confirmed receipt of this message for `stamp` and `to`. */
  sent?: boolean;
  /** Whether the agent takes it at once (Claude or idle) or at the end of its turn (Codex / Pi working). */
  queued?: 'now' | 'later';
}

/** Whether this fix operation or receipt belongs to the current version, round and live agent. */
export const fixWent = (draft: FixDraft | null | undefined, stamp: string, to?: string) =>
  !!to && !!draft?.operation && draft.to === to && draft.stamp === stamp;

const axisLabel: Record<string, string> = { logic: 'de la logique', threat: 'de sécurité' };
const encoder = new TextEncoder();
const utf8Bytes = (text: string) => encoder.encode(text).length;

/** Truncates `text` to at most `max` UTF-8 bytes without splitting a code point, ending with `…` when room allows. */
function cutUtf8(text: string, max: number): string {
  if (utf8Bytes(text) <= max) return text;
  if (max <= 3) return '';
  let out = '';
  let used = 0;
  for (const ch of text) {
    const n = utf8Bytes(ch);
    if (used + n > max - 3) break;
    out += ch;
    used += n;
  }
  return `${out.trimEnd()}…`;
}

const shortenedNote = (n: number) => (n === 1 ? '(1 objection abrégée)' : `(${n} objections abrégées)`);

/** Builds the message sent to the agent when the owner asks to fix contested objection(s) in another version. */
export function fixBody(contested: FullOrder['reviews'], note: string, maxBytes = 8192): string {
  const items = contested.flatMap(({ axis, findings, questions, omitted }) => {
    const all = [...(findings ?? []), ...(questions ?? [])];
    const grave = all.filter(({ severity }) => severity === 'high');
    const blocks = grave.length || omitted ? grave : all;
    const label = axisLabel[axis] ?? axis;
    const prefix = `- Relecture ${label} : `;
    return blocks.map(({ text }) => ({ prefix, text: text.trim() }));
  });
  const lead =
    items.length > 1
      ? 'Corrige ces objections de la relecture dans une autre version :'
      : items.length === 1
        ? 'Corrige cette objection de la relecture dans une autre version :'
        : 'Corrige l’objection de la relecture dans une autre version.';
  const extra = note.trim();
  const suffix = extra ? `\n\n${extra}` : '';
  const full = `${items.length ? `${lead}\n${items.map(({ prefix, text }) => prefix + text).join('\n')}` : lead}${suffix}`;
  if (!items.length || utf8Bytes(full) <= maxBytes) return full;

  const budget = maxBytes - utf8Bytes(suffix);
  const tailBytes = utf8Bytes(shortenedNote(items.length)) + 1;
  const avail = budget - utf8Bytes(lead) - tailBytes;
  if (avail <= 0) return `${lead}\n${shortenedNote(items.length)}${suffix}`;

  const minLine = 16;
  const kept: typeof items = [];
  let minTotal = 0;
  for (const item of items) {
    const need = 1 + utf8Bytes(item.prefix) + Math.min(minLine, utf8Bytes(item.text));
    if (minTotal + need > avail) break;
    kept.push(item);
    minTotal += need;
  }
  const omittedCount = items.length - kept.length;
  if (!kept.length) return `${lead}\n${shortenedNote(items.length)}${suffix}`;

  const lengths = kept.map(({ prefix, text }) => ({ prefixBytes: 1 + utf8Bytes(prefix), textBytes: utf8Bytes(text) }));
  const fixed = new Set<number>();
  let room = avail - lengths.reduce((sum, { prefixBytes }) => sum + prefixBytes, 0);
  while (fixed.size < kept.length) {
    const share = Math.floor(room / (kept.length - fixed.size));
    let added = false;
    for (let i = 0; i < kept.length; i++) {
      if (!fixed.has(i) && lengths[i].textBytes <= share) {
        fixed.add(i);
        room -= lengths[i].textBytes;
        added = true;
      }
    }
    if (!added) break;
  }
  const cutCount = kept.length - fixed.size;
  const shortened = cutCount + omittedCount;
  const share = cutCount > 0 ? Math.floor(room / cutCount) : 0;
  const lines = kept.map((item, i) => item.prefix + (fixed.has(i) ? item.text : cutUtf8(item.text, share)));
  return `${lead}\n${lines.join('\n')}\n${shortenedNote(shortened)}${suffix}`;
}
