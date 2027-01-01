/**
 * Pure models for « À ton retour », « Ce soir », and « Travaux finis ».
 * Every number and label comes strictly from what the daemon gives in the board, orders, and return readings.
 */
import type { Decided } from './dialogue';
import type { OrderRow } from './factory.ts';
import { objections } from './flow.ts';
import { capital } from './names.ts';
import { inWords, some, sorted } from './waiting.ts';
import { titleOf, worksOf, type Day, type Kept, type Mine } from './works.ts';

/** One project's waiting works on « À ton retour », with a truthful summary of what they ask. */
export interface ProjectGroup {
  key: string;
  label: string;
  summary: string;
  works: Kept<Mine>[];
}

export type OrdersById = ReadonlyMap<string, OrderRow> | readonly OrderRow[];

const indexOrders = (orders?: OrdersById): ReadonlyMap<string, OrderRow> =>
  !orders ? new Map() : Array.isArray(orders) ? new Map(orders.map((o) => [o.id, o])) : (orders as ReadonlyMap<string, OrderRow>);

/** Whether an open order has an unresolved blocking objection that its owner must settle (not set aside). */
export const hasObjection = (order?: OrderRow): boolean =>
  !!order &&
  order.who === 'owner' &&
  order.closedAt === null &&
  typeof order.suspended !== 'string' &&
  objections(order) > 0 &&
  !order.setAside;

const isObjection = (work: Pick<Mine, 'gesture' | 'order'>, orders: ReadonlyMap<string, OrderRow>): boolean =>
  work.gesture === 'merge' && !!work.order && hasObjection(orders.get(work.order));
const isMerge = (work: Pick<Mine, 'gesture' | 'order'>, orders: ReadonlyMap<string, OrderRow>): boolean =>
  work.gesture === 'merge' && !isObjection(work, orders);
const isAgreement = ({ gesture, leads }: Pick<Mine, 'gesture' | 'leads'>) =>
  gesture === 'answer' && leads.to === 'request' && !!leads.item.check;
const isQuestion = (work: Pick<Mine, 'gesture' | 'leads'>) => work.gesture === 'answer' && !isAgreement(work);

/**
 * Headline of « À ton retour »: counts the exact waiting rows shown, naming how many are ready to merge when some are.
 * Falls back to `titleOf` when there is an outage, nothing waits, or none is ready to merge.
 */
export function returnTitle(day: Pick<Day, 'waits' | 'outage'>, whole = true, orders?: OrdersById): string {
  const { waits, outage } = day;
  if (outage || !waits.length) return titleOf(day, whole);
  const map = indexOrders(orders);
  const merges = waits.filter((work) => isMerge(work, map)).length;
  if (!merges) return titleOf(day, whole);
  const n = waits.length;
  if (merges === n) return capital(`${worksOf(n)} ${n > 1 ? 'sont prêts' : 'est prêt'} à fusionner`);
  return capital(`${worksOf(n)} ${n > 1 ? 't’attendent' : 't’attend'}, dont ${inWords(merges)} à fusionner`);
}

const phrase = (n: number, one: string, many: string) => (n === 1 ? one : `${inWords(n)} ${many}`);

/** Summarizes what a project's waiting rows actually ask, without inventing causes. */
function summarizeProject(works: readonly Kept<Mine>[], orders: ReadonlyMap<string, OrderRow>): string {
  const active = works.filter(({ left }) => !left);
  const list = active.length ? active : works;
  const counts = [
    [list.filter(isQuestion).length, 'une question', 'questions'],
    [list.filter(isAgreement).length, 'un accord', 'accords'],
    [list.filter((work) => isMerge(work, orders)).length, 'un prêt à fusionner', 'prêts à fusionner'],
    [list.filter((work) => isObjection(work, orders)).length, 'une objection à trancher', 'objections à trancher'],
    [list.filter(({ gesture }) => gesture === 'free').length, 'un travail bloqué', 'travaux bloqués'],
    [list.filter(({ gesture }) => gesture === 'read').length, 'une relecture', 'relectures'],
  ] as const;
  const parts = counts.filter(([n]) => n > 0).map(([n, one, many]) => phrase(n, one, many));
  return parts.length ? capital(parts.join(', ')) : '';
}

/** Waiting works grouped by project, preserving first-seen urgency order from `dayOf`. */
export function byProject(waits: readonly Kept<Mine>[], orders?: OrdersById): ProjectGroup[] {
  const byId = indexOrders(orders);
  const map = new Map<string, Kept<Mine>[]>();
  for (const work of waits) {
    const key = work.project ?? '';
    const list = map.get(key);
    if (list) list.push(work);
    else map.set(key, [work]);
  }
  return [...map].map(([key, works]) => ({
    key,
    label: key || 'Sans projet',
    summary: summarizeProject(works, byId),
    works,
  }));
}

/** Truthful sentence for the « Réglé » section, strictly reflecting what `decided` contains. */
export function settledLine(decided: Decided | null | undefined): string | null {
  if (!decided) return null;
  const { items, proposals } = decided;
  if (items.length && proposals) return `Le Chief a tranché ${some(items.length, 'question')} et trié ${sorted(decided)} pour toi.`;
  if (items.length) return `Le Chief a tranché ${some(items.length, 'question')} pour toi.`;
  if (proposals) return `Le Chief a trié ${sorted(decided)} pour toi.`;
  return null;
}
