import { isContested, isGiven, isHalted, type FullOrder, type OrderRow } from './factory.ts';
import { asks, objections } from './flow.ts';

/** Fingerprint of one objection on one version and review round, computed from the list line alone. */
export const objectionStamp = ({ pr, movedAt, tally }: OrderRow) =>
  `${pr?.head ?? movedAt ?? ''}|${tally.versions}|${tally.logic}|${tally.threat}`;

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
  /** Version/round stamp this operation or receipt belongs to. */
  stamp?: string;
  /** Fleet confirmed receipt of this message for `stamp`. */
  sent?: boolean;
  /** Whether the agent takes it at once (Claude or idle) or at the end of its turn (Codex / Pi working). */
  queued?: 'now' | 'later';
}

const axisLabel: Record<string, string> = { logic: 'de la logique', threat: 'de sécurité' };

/** Builds the message sent to the agent when the owner asks to fix contested objection(s) in another version. */
export function fixBody(contested: FullOrder['reviews'], note: string): string {
  const items = contested.flatMap(({ axis, findings, questions, omitted }) => {
    const all = [...(findings ?? []), ...(questions ?? [])];
    const grave = all.filter(({ severity }) => severity === 'high');
    const blocks = grave.length || omitted ? grave : all;
    const label = axisLabel[axis] ?? axis;
    return blocks.map(({ text }) => `- Relecture ${label} : ${text.trim()}`);
  });
  const head =
    items.length > 1
      ? `Corrige ces objections de la relecture dans une autre version :\n${items.join('\n')}`
      : items.length === 1
        ? `Corrige cette objection de la relecture dans une autre version :\n${items[0]}`
        : 'Corrige l’objection de la relecture dans une autre version.';
  const extra = note.trim();
  return extra ? `${head}\n\n${extra}` : head;
}
