/**
 * Pure models for « À ton retour », « Ce soir », and « Travaux finis ».
 * Every number and label comes strictly from what the daemon gives in the board, orders, and return readings.
 */
import { dayLabel } from './board.ts';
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

/** Whether a waiting work will stop overnight without the owner's input (questions, blocks, blocking objections). */
export function willHalt(work: Pick<Mine, 'gesture' | 'order'>, orders?: OrdersById): boolean {
  if (work.gesture === 'answer' || work.gesture === 'free') return true;
  return isObjection(work, indexOrders(orders));
}

/** Headline of « Ce soir »: counts the exact halting works that still need input before leaving. */
export function eveningTitle(stops: number, outage: boolean, whole = true, paused = false): string {
  if (outage) {
    if (!stops) return 'La commande de Fleet est à l’arrêt';
    return stops === 1
      ? 'La commande de Fleet est à l’arrêt, et un travail s’arrêtera aussi sans toi'
      : `La commande de Fleet est à l’arrêt, et ${inWords(stops)} travaux s’arrêteront aussi sans toi`;
  }
  if (paused) {
    if (!stops) return 'Les travaux sont à l’arrêt tant que Fleet est en pause';
    return stops === 1
      ? 'Les travaux sont à l’arrêt tant que Fleet est en pause, et un travail t’attend'
      : `Les travaux sont à l’arrêt tant que Fleet est en pause, et ${inWords(stops)} travaux t’attendent`;
  }
  if (!stops) return `Rien ne s’arrêtera cette nuit sans toi${whole ? '' : ' dans ce relevé'}`;
  if (stops === 1) return 'Un travail s’arrêtera cette nuit sans toi';
  return capital(`${inWords(stops)} travaux s’arrêteront cette nuit sans toi`);
}

/** The act offered beside a halting work on « Ce soir », decided strictly from order state. */
export function eveningAct(
  work: Pick<Mine, 'gesture' | 'order'>,
  retryable: boolean,
  orders?: OrdersById,
): { kind: 'retry' | 'open'; label: string } {
  if (retryable) return { kind: 'retry', label: 'Relancer' };
  if (isObjection(work, indexOrders(orders))) return { kind: 'open', label: 'Trancher' };
  if (work.gesture === 'answer') return { kind: 'open', label: 'Répondre' };
  return { kind: 'open', label: 'Débloquer' };
}

const sameLocalDay = (ms: number, ref: Date) => {
  const d = new Date(ms);
  return d.getFullYear() === ref.getFullYear() && d.getMonth() === ref.getMonth() && d.getDate() === ref.getDate();
};

/** Orders closed on the local calendar day of `now`, plus whether older pages may hold more from today. */
export function doneToday<T extends Pick<OrderRow, 'closedAt'>>(
  closed: readonly T[],
  now: string,
  hasMore: boolean,
): { rows: T[]; more: boolean } {
  const ref = new Date(now);
  if (!Number.isFinite(ref.getTime())) return { rows: [], more: false };
  const rows = closed.filter((row) => row.closedAt !== null && sameLocalDay(row.closedAt, ref));
  const last = closed.at(-1);
  const more = hasMore && (closed.length === 0 || (last?.closedAt != null && sameLocalDay(last.closedAt, ref)));
  return { rows, more };
}

/** Unique project names across the daemon's project list and loaded closed orders. */
export function finishedProjects(closed: readonly Pick<OrderRow, 'project'>[], knownProjects: readonly string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const name of [...knownProjects, ...closed.map((row) => row.project)]) {
    if (!name || seen.has(name)) continue;
    seen.add(name);
    out.push(name);
  }
  return out;
}

/** Headline of « Travaux finis »: exact when all pages are loaded, « Au moins » when older pages remain. */
export function finishedTitle(count: number, hasMore: boolean, project: string | null, loaded = true): string {
  const where = project ? ` dans ${project}` : '';
  if (count === 0) {
    if (!loaded) return 'Travaux finis indisponibles';
    return hasMore ? `Aucun travail fini chargé${where}` : `Aucun travail fini${where}`;
  }
  if (hasMore) return `Au moins ${count} ${count > 1 ? 'travaux finis' : 'travail fini'}${where}`;
  const noun = count === 1 ? 'Un travail fini' : capital(`${inWords(count)} travaux finis`);
  return `${noun}${where}`;
}

export interface DayGroup<T> {
  key: string;
  label: string;
  rows: T[];
}

/** Closed orders grouped by local calendar day, preserving newest-first order. */
export function byDay<T extends Pick<OrderRow, 'closedAt'>>(closed: readonly T[], now: string): DayGroup<T>[] {
  const groups = new Map<string, DayGroup<T>>();
  for (const row of closed) {
    let key = 'unknown';
    let label = 'Date inconnue';
    if (row.closedAt !== null) {
      const d = new Date(row.closedAt);
      if (Number.isFinite(d.getTime())) {
        key = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
        label = capital(dayLabel(d.toISOString(), now));
      }
    }
    const existing = groups.get(key);
    if (existing) existing.rows.push(row);
    else groups.set(key, { key, label, rows: [row] });
  }
  return [...groups.values()];
}
