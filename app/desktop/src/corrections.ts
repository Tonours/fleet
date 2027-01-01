import type { Wait } from '#components/ui/button';
import {
  followed, foundAt, isPoint, leftToSend, nearOf, nextNumber, placed, readCorrections, shows, withdrawn, written,
  type Correction, type Corrections, type LineCorrection, type Point, type PointCorrection,
} from './correction';
import { pullAt, type Scope } from './desktop';
import { cachePrefix, operationId } from './dialogue';
import { saved, shared } from './kept';
import { localKeys } from './localKeys';
import type { Pull } from './proofs';
import type { Line, Same } from './pull';
import { identity } from './requests';
import { reanchorPoint, type LivePicture, type LivePictures } from './result';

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
  /** Why a message did not leave, for as long as the same one (`still`) would. To the same agent, with the same `body`, it is the same operation. */
  const failed = shared<{ operation: string; to: string; body?: string; still?: string; why: string } | undefined>(undefined);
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
    listed(`${head} ${file ?? ''}`, (own) => shows(own, head) && (file === undefined || (!isPoint(own) && own.file === file)));
  const pointsOf = (head: string) =>
    listed(`points ${head}`, (own): own is PointCorrection => isPoint(own) && shows(own, head)) as readonly PointCorrection[];
  const use = (list: () => readonly Correction[]) => {
    kept.useOf(list);
    return open.useOf(list);
  };
  return {
    kept,
    /** Serialise sends and receipt checks for this PR across windows. Closing a window releases its lock. */
    exclusive(act: () => void | Promise<void>) {
      return navigator.locks ? navigator.locks.request(key, act) : act();
    },
    open,
    gone,
    adds: shared(false),
    closed: shared(false),
    behind,
    flight,
    failed,
    useAll: (head: string) => use(() => of(head)),
    useFile: (file: string, head: string) => use(() => of(head, file)) as readonly LineCorrection[],
    usePoints: (head: string) => use(() => pointsOf(head)) as readonly PointCorrection[],
    /** Those that left before this version, for what became of them. */
    useHandled: (head: string) => use(() => listed('handled ' + head, (one) => !!one.sent && !shows(one, head))),
    /** Those that have not left, and the one whose box has just opened. */
    useWaiting: () => use(() => listed('waiting', ({ sent }) => !sent)),
    useWords: (id: string) => kept.useOf(({ words }) => words[id] ?? ''),
    useLeaves: (id: string) => kept.useOf(({ leaving }) => !!leaving?.ids.includes(id)),
    /** The one that waits on this line, or a new one. */
    on(file: string, lines: readonly (Line | Same)[], index: number, head: string): LineCorrection {
      const known = (of(head, file) as readonly LineCorrection[]).find((one) => !one.sent && foundAt(lines, one) === index);
      const { items } = kept.get();
      return known ?? { id: operationId(), n: nextNumber(items, head), file, line: lines[index] as Line, near: nearOf(lines, index), head };
    },
    /** A new correction on a point of a picture, numbered with those of the lines. */
    onPoint(point: Point, head: string): PointCorrection {
      const { items } = kept.get();
      return { id: operationId(), n: nextNumber(items, head), point, head };
    },
    /** Confirms a point correction on the seen commit and live picture; refused while leaving or sent. */
    reanchor(one: PointCorrection, to: LivePicture) {
      let next: PointCorrection | undefined;
      kept.change((state) => {
        const after = reanchorPoint(state, one.id, to);
        if (after !== state) next = after.items.find((item): item is PointCorrection => item.id === one.id && isPoint(item));
        return after;
      });
      if (next && open.get()?.id === one.id) open.set(next);
    },
    /** Verified live after-pictures for the commit displayed on the sheet. */
    pictures: shared<LivePictures | undefined>(undefined),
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

/** One index per source and daemon. A letter that leaves the count alone never redraws the day. */
function index(prefix: string) {
  const desks = new Map<string, Desk>();
  const counts = shared<ReadonlyMap<string, number>>(new Map());
  function at(id: string) {
    const known = desks.get(id);
    if (known) return known;
    const own = desk(prefix + id + ':draft');
    desks.set(id, own);
    const count = () => {
      const key = 'personal:' + id;
      const n = leftToSend(own.kept.get());
      if ((counts.get().get(key) ?? 0) === n) return;
      const next = new Map(counts.get());
      if (n) next.set(key, n);
      else next.delete(key);
      counts.set(next);
    };
    count();
    own.kept.watch(count);
    return own;
  }
  for (const key of localKeys()) if (key.startsWith(prefix) && key.endsWith(':draft')) at(key.slice(prefix.length, -6));
  return { at, counts, desks };
}

const indexes = new Map<string, ReturnType<typeof index>>();
function of(scope: Scope) {
  const prefix = cachePrefix(scope) + 'corrections:';
  const known = indexes.get(prefix);
  if (known) return known;
  const own = index(prefix);
  indexes.set(prefix, own);
  return own;
}

/** The corrections of a pull request that this device keeps for its owner. Without a pull request there are none. */
export const correctionsOf = (scope: Scope, pull?: Pull | null) => of(scope).at(pull ? identity(pull) : '');

export const useCorrectionCounts = (scope: Scope) => of(scope).counts.use();

/** When this instance loses its drafts, keep what has left and what still waits for a receipt. */
export function clearCorrections(scope: Scope) {
  for (const desk of of(scope).desks.values()) {
    desk.gone.set(undefined);
    desk.open.set(undefined);
    desk.failed.set(undefined);
    const state = desk.kept.get();
    const stays = state.items.filter(({ id, sent }) => sent || state.leaving?.ids.includes(id));
    desk.kept.set({ ...state, items: stays, words: Object.fromEntries(stays.map(({ id }) => [id, state.words[id]])) });
  }
}

/** How many corrections of the pull request at this address its agent has not got yet. */
export const useLeftToSend = (scope: Scope, url?: string) => correctionsOf(scope, pullAt(url)).kept.useOf(leftToSend);
