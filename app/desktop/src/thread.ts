import type { FullOrder, OrderFact } from './factory';
import type { Entry } from './session';

/** One line of the thread of a work, and its hour when it is known. Its `key` stays its own whatever comes. */
export type Line = { key: string; at?: number } & (
  | { said: Entry }
  | { fact: OrderFact }
  | { version: number }
  /** What is not there: words that can still be read, a start that is lost, facts that are too old. */
  | { note: 'gap' | 'lost' | 'cut' }
);

/** What was read of a talk. */
export interface Talk {
  entries: readonly Entry[];
  /** Before this hour words are missing, and can be read. */
  gap?: number;
  /** Before this hour words can be missing for good. Infinite when none is left. */
  lost?: number;
}

/** Its end is told: that it began says nothing more. A look at the PR that changed nothing says nothing either. */
function passed({ kind, phase, axis, round }: OrderFact, after: readonly OrderFact[]): boolean {
  if (kind === 'review') return after.some((one) => one.kind === 'review_end' && one.axis === axis && one.round === round);
  if (kind !== 'phase' && kind !== 'pull') return false;
  const next = phase === 'checking' && after.find((one) => one.phase)?.phase;
  return !phase || next === 'reviewing' || next === 'ready' || next === 'delivered';
}

/** What was said and what happened, in one thread by the hour. A fact comes before the words of its own hour. */
export function threadOf({ entries, gap, lost }: Talk, work?: Pick<FullOrder, 'facts' | 'earlier' | 'tally'>): Line[] {
  const { facts, earlier, tally } = work ?? { facts: [], earlier: 0, tally: { versions: 0 } };
  /** The journal keeps its order, whatever its hours. */
  let latest = -Infinity;
  const happened = facts.flatMap((fact, i) => {
    latest = Math.max(latest, fact.at ?? latest);
    const after = facts.slice(i + 1);
    if (passed(fact, after)) return [];
    const line = { key: `fact${earlier + i}`, at: fact.at ?? undefined };
    return { place: latest, line: fact.kind === 'submit' ? { ...line, version: tally.versions - after.filter(({ kind }) => kind === 'submit').length } : { ...line, fact } };
  });
  const lines: Line[] = [...happened, ...entries.map((said) => ({ place: said.time, line: { key: said.key, at: said.time, said } }))]
    .sort((a, b) => (a.place < b.place ? -1 : a.place > b.place ? 1 : 0))
    .map(({ line }) => line);
  const put = (note: 'gap' | 'lost' | 'cut', at: number | undefined, before: (line: Line) => boolean) => {
    const i = lines.findIndex(before);
    lines.splice(i < 0 ? lines.length : i, 0, { key: note, at: Number.isFinite(at) ? at : undefined, note });
  };
  const since = (hour: number) => (line: Line) => 'said' in line && line.said.time >= hour;
  if (earlier) put('cut', undefined, (line) => 'fact' in line || 'version' in line);
  if (gap !== undefined) put('gap', undefined, since(gap));
  if (lost !== undefined) put('lost', lost, since(lost));
  return lines;
}
