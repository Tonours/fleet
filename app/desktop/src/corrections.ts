import { foundAt, nearOf, nextNumber, readCorrections, withdrawn, written, type Correction, type Corrections } from './correction';
import type { Scope } from './desktop';
import { cachePrefix, operationId } from './dialogue';
import { saved, shared } from './kept';
import type { Pull } from './proofs';
import type { Line, Same } from './pull';
import { identity } from './requests';

/** What the owner writes on the lines of a pull request, for all that shows it. */
function desk(key: string) {
  const kept = saved<Corrections>(key, readCorrections, (state) => (state.items.length || state.leaving ? JSON.stringify(state) : null));
  /** The one whose box they are in. This device keeps it from its first letter. */
  const open = shared<Correction | undefined>(undefined);
  /** The ones of each file, the same list for as long as it holds the same ones. */
  const lists = new Map<string | undefined, readonly Correction[]>();

  /** Those that wait, and those that left on this commit: of a file, or all of them. */
  const of = (head: string, file?: string) => {
    const one = open.get();
    const { items } = kept.get();
    const now = (one && !items.some(({ id }) => id === one.id) ? [...items, one] : items).filter(
      (own) => (!own.sent || own.sent === head) && (file === undefined || own.file === file),
    );
    const last = lists.get(file);
    if (last?.length === now.length && last.every((one, i) => one === now[i])) return last;
    lists.set(file, now);
    return now;
  };
  const useOf = (head: string, file?: string) => {
    kept.useOf(() => of(head, file));
    return open.useOf(() => of(head, file));
  };
  return {
    kept,
    open,
    /** A letter changes none of them. */
    useAll: (head: string) => useOf(head),
    useFile: (file: string, head: string) => useOf(head, file),
    useWords: (id: string) => kept.useOf(({ words }) => words[id] ?? ''),
    /** The one that waits on this line, or a new one. */
    on(file: string, lines: readonly (Line | Same)[], index: number, head: string): Correction {
      const known = of(head, file).find((one) => !one.sent && foundAt(lines, one) === index);
      const { items } = kept.get();
      return known ?? { id: operationId(), n: nextNumber(items, head), file, line: lines[index] as Line, near: nearOf(lines, index), head };
    },
    write: (one: Correction, words: string) => kept.change((state) => written(state, one, words)),
    withdraw(one: Correction) {
      if (open.get()?.id === one.id) open.set(undefined);
      if (kept.get().items.some(({ id }) => id === one.id)) kept.change((state) => withdrawn(state, one.id));
    },
    /** They are in its box no more: without a word, it goes. */
    leave(one: Correction) {
      if (!kept.get().words[one.id]?.trim()) this.withdraw(one);
      else if (open.get()?.id === one.id) open.set(undefined);
    },
  };
}
export type Desk = ReturnType<typeof desk>;

const desks = new Map<string, Desk>();

/** The corrections of a pull request that this device keeps for its owner. */
export function correctionsOf(scope: Scope, pull: Pull) {
  const key = cachePrefix(scope) + 'corrections:' + identity(pull) + ':draft';
  const known = desks.get(key);
  if (known) return known;
  const own = desk(key);
  desks.set(key, own);
  return own;
}
