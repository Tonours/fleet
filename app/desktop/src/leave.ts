/**
 * Pure models for « À ton retour », « Ce soir », and « Travaux finis ».
 * Every number and label comes strictly from what the daemon gives in the board, orders, and return readings.
 */
import type { Decided } from './dialogue';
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

const isMerge = ({ gesture, act }: Pick<Mine, 'gesture' | 'act'>) => gesture === 'merge' && act !== 'Lire et trancher';
const isObjection = ({ gesture, act }: Pick<Mine, 'gesture' | 'act'>) => gesture === 'merge' && act === 'Lire et trancher';
const isAgreement = ({ gesture, leads }: Pick<Mine, 'gesture' | 'leads'>) =>
  gesture === 'answer' && leads.to === 'request' && !!leads.item.check;
const isQuestion = (work: Pick<Mine, 'gesture' | 'leads'>) => work.gesture === 'answer' && !isAgreement(work);

/**
 * Headline of « À ton retour »: counts the exact waiting rows shown, naming how many are ready to merge when some are.
 * Falls back to `titleOf` when there is an outage, nothing waits, or none is ready to merge.
 */
export function returnTitle(day: Pick<Day, 'waits' | 'outage'>, whole = true): string {
  const { waits, outage } = day;
  if (outage || !waits.length) return titleOf(day, whole);
  const merges = waits.filter(isMerge).length;
  if (!merges) return titleOf(day, whole);
  const n = waits.length;
  if (merges === n) return capital(`${worksOf(n)} ${n > 1 ? 'sont prêts' : 'est prêt'} à fusionner`);
  return capital(`${worksOf(n)} ${n > 1 ? 't’attendent' : 't’attend'}, dont ${inWords(merges)} à fusionner`);
}

const phrase = (n: number, one: string, many: string) => (n === 1 ? one : `${inWords(n)} ${many}`);

/** Summarizes what a project's waiting rows actually ask, without inventing causes. */
function summarizeProject(works: readonly Kept<Mine>[]): string {
  const active = works.filter(({ left }) => !left);
  const list = active.length ? active : works;
  const counts = [
    [list.filter(isQuestion).length, 'une question', 'questions'],
    [list.filter(isAgreement).length, 'un accord', 'accords'],
    [list.filter(isMerge).length, 'un prêt à fusionner', 'prêts à fusionner'],
    [list.filter(isObjection).length, 'une objection à trancher', 'objections à trancher'],
    [list.filter(({ gesture }) => gesture === 'free').length, 'un travail bloqué', 'travaux bloqués'],
    [list.filter(({ gesture }) => gesture === 'read').length, 'une relecture', 'relectures'],
  ] as const;
  const parts = counts.filter(([n]) => n > 0).map(([n, one, many]) => phrase(n, one, many));
  return parts.length ? capital(parts.join(', ')) : '';
}

/** Waiting works grouped by project, preserving first-seen urgency order from `dayOf`. */
export function byProject(waits: readonly Kept<Mine>[]): ProjectGroup[] {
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
    summary: summarizeProject(works),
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
