import type { Wait } from '#components/ui/button';
import {
  followed, foundAt, leftToSend, nearOf, nextNumber, placed, readCorrections, shows, withdrawn, written,
  type Correction, type Corrections,
} from './correction';
import { pullAt, type Scope } from './desktop';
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
  /** The last one that they withdrew with its words, for as long as they can take it back. */
  const gone = shared<{ one: Correction; words: string } | undefined>(undefined);
  /** Another commit is there, and waits for them to leave that box. */
  const behind = shared(false);
  /** What their act says while this window waits for the reply to their message, or for its receipt. */
  const flight = shared<{ says: string; wait?: Wait } | undefined>(undefined);
  /** Why a message did not leave, for as long as the same one (`still`) would. With the same `body` it is the same operation. */
  const failed = shared<{ operation: string; body?: string; still?: string; why: string } | undefined>(undefined);
  const lists = new Map<string, readonly Correction[]>();

  /** The same list for as long as it holds the same ones: a letter changes none of them. */
  function listed(name: string, holds: (one: Correction) => boolean) {
    const one = open.get();
    const { items } = kept.get();
    const now = (one && !items.some(({ id }) => id === one.id) ? [...items, one] : items).filter(holds);
    const last = lists.get(name);
    if (last?.length === now.length && last.every((one, i) => one === now[i])) return last;
    lists.set(name, now);
    return now;
  }
  /** Those that show on this version: of a file, or all of them. */
  const of = (head: string, file?: string) =>
    listed(`${head} ${file ?? ''}`, (own) => shows(own, head) && (file === undefined || own.file === file));
  const use = (list: () => readonly Correction[]) => {
    kept.useOf(list);
    return open.useOf(list);
  };
  return {
    kept,
    open,
    gone,
    behind,
    flight,
    failed,
    useAll: (head: string) => use(() => of(head)),
    useFile: (file: string, head: string) => use(() => of(head, file)),
    /** Those that left before this version, for what became of them. */
    useHandled: (head: string) => use(() => listed('handled ' + head, (one) => !!one.sent && !shows(one, head))),
    /** Those that have not left, and the one whose box has just opened. */
    useWaiting: () => use(() => listed('waiting', ({ sent }) => !sent)),
    useWords: (id: string) => kept.useOf(({ words }) => words[id] ?? ''),
    useLeaves: (id: string) => kept.useOf(({ leaving }) => !!leaving?.ids.includes(id)),
    /** The one that waits on this line, or a new one. */
    on(file: string, lines: readonly (Line | Same)[], index: number, head: string): Correction {
      const known = of(head, file).find((one) => !one.sent && foundAt(lines, one) === index);
      const { items } = kept.get();
      return known ?? { id: operationId(), n: nextNumber(items, head), file, line: lines[index] as Line, near: nearOf(lines, index), head };
    },
    /** They are read on this version from now on. */
    follow(found: ReturnType<typeof placed>, head: string) {
      if (followed(kept.get(), found, head) !== kept.get()) kept.change((state) => followed(state, found, head));
    },
    write: (one: Correction, words: string) => kept.change((state) => written(state, one, words)),
    withdraw(one: Correction) {
      const words = kept.get().words[one.id];
      if (open.get()?.id === one.id) open.set(undefined);
      if (kept.get().items.some(({ id }) => id === one.id)) kept.change((state) => withdrawn(state, one.id));
      if (words?.trim()) gone.set({ one, words });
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

/** The corrections of a pull request that this device keeps for its owner. Without a pull request there are none. */
export function correctionsOf(scope: Scope, pull?: Pull | null) {
  const key = cachePrefix(scope) + 'corrections:' + (pull ? identity(pull) : '') + ':draft';
  const known = desks.get(key);
  if (known) return known;
  const own = desk(key);
  desks.set(key, own);
  return own;
}

/** How many corrections of the pull request at this address its agent has not got yet. */
export const useLeftToSend = (scope: Scope, url?: string) => correctionsOf(scope, pullAt(url)).kept.useOf(leftToSend);
