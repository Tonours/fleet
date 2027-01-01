import { useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { failureOf, failures } from './board';
import type { Scope } from './desktop';
import { cachePrefix, exchange } from './dialogue';
import type { FullOrder, OrderPage, OrderRow } from './factory';
import { away, onReturn } from './phone';

/** How soon a reading that failed is tried again, and how often a daemon that cannot tell of a change is asked. */
const again = 20_000;
/** Between two readings that the daemon answers when something changed, so that a busy factory is not a loop. */
const breath = 250;

export const why = (error: unknown) => failures[failureOf(error)] ?? 'Lecture impossible';

/** Two lists of closed orders, the newer reading of each one kept. */
const joined = (first: readonly OrderRow[], then: readonly OrderRow[]) => [...first, ...then.filter(({ id }) => !first.some((row) => row.id === id))];

const pages = new Map<string, OrderPage>();
/** What was read last of the orders, whatever shows them: another object at each reading. */
export const lastRead = (scope: Scope) => pages.get(cachePrefix(scope));

/**
 * The orders, read all the time that the daemon has some: the bar counts them from any space. The daemon alone moves
 * an order. What was last read stays when a reading fails.
 */
export function useOrders(scope: Scope, connection: string | null) {
  const [page, setPage] = useState<OrderPage>();
  /** Every closed order read so far, the latest first, and where the older ones go on. */
  const [past, setPast] = useState<{ rows: OrderRow[]; next: string | null }>({ rows: [], next: null });
  /** Older ones, each read on its own. */
  const [apart, setApart] = useState<readonly OrderRow[]>([]);
  /** Every closed order that is known by now. */
  const closed = useMemo(() => joined(past.rows, apart), [past.rows, apart]);
  const [failure, setFailure] = useState<string>();
  const [moreFailure, setMoreFailure] = useState<string>();
  /** Counts what the owner did here, which is read at once. */
  const [acted, setActed] = useState(0);
  const [busy, setBusy] = useState(false);
  /** Guards `more()` synchronously against double-clicks and stale replies after a daemon restart or unmount. */
  const loadingMore = useRef(false);
  const connEpoch = useRef(0);
  /** The hour of the daemon, against the one of this window. Without orders, the last reading tells it. */
  const [skew, setSkew] = useState(0);
  const { at } = scope.board;
  useEffect(() => {
    if (!page || !connection) setSkew(Date.parse(at) - Date.now());
  }, [at]);

  useEffect(() => onReturn(() => setActed((n) => n + 1)), []);
  useEffect(() => {
    connEpoch.current += 1;
    loadingMore.current = false;
    setBusy(false);
    setMoreFailure(undefined);
    return () => {
      connEpoch.current += 1;
      loadingMore.current = false;
    };
  }, [connection]);
  // One reading at a time: a late answer never covers a newer one.
  useEffect(() => {
    if (!connection) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    /** The page that the window has. The daemon answers the next call as soon as it changes. */
    let after: string | undefined;
    const read = async () => {
      let wait = again;
      try {
        const reply = (await exchange(scope, 'orders', after ? { after } : {})) as OrderPage;
        if (!live) return;
        after = reply.mark;
        if (after) wait = breath;
        pages.set(cachePrefix(scope), reply);
        setPage(reply);
        setSkew(Date.parse(reply.at) - Date.now());
        setPast(({ rows, next }) => {
          // Without a next cursor, this page holds every closed order: never keep a stale cursor or removed tail.
          if (!reply.next) return { rows: reply.closed, next: null };
          // A page that meets none of the known ones left some out: start again from it.
          const meets = reply.closed.some(({ id }) => rows.some((row) => row.id === id));
          return meets && rows.length ? { rows: joined(reply.closed, rows), next } : { rows: reply.closed, next: reply.next };
        });
        setFailure(undefined);
      } catch (error) {
        after = undefined;
        if (live) setFailure(why(error));
      }
      if (live && !away()) timer = setTimeout(() => void read(), wait);
    };
    void read();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [connection, acted]);

  async function more() {
    const before = past.next;
    if (loadingMore.current || !before || !connection) return;
    const run = connEpoch.current;
    loadingMore.current = true;
    setBusy(true);
    setMoreFailure(undefined);
    try {
      const reply = (await exchange(scope, 'orders', { before })) as OrderPage;
      if (connEpoch.current !== run) return;
      setPast((known) => (known.next === before ? { rows: joined(known.rows, reply.closed), next: reply.next } : known));
    } catch (error) {
      if (connEpoch.current !== run) return;
      setMoreFailure(why(error));
    } finally {
      if (connEpoch.current === run) {
        loadingMore.current = false;
        setBusy(false);
      }
    }
  }
  return { page, past, closed, meet: (order: OrderRow) => setApart((all) => joined([order], all)), more, busy, moreFailure, skew, acted, act: () => setActed((n) => n + 1), failure: scope.lost ?? failure };
}
export type Orders = ReturnType<typeof useOrders>;

interface Read {
  order: FullOrder;
  at: string;
}
/** How many orders stay as they were read last, besides the ones that their owner has in hand. */
const most = 12;

/**
 * One order in full, read again each time that it moves, whatever the list does meanwhile. One that its owner comes back
 * to shows at once as it was, on the line that they left. It is `sure` once it was read since they came, and since the
 * list last had it.
 */
export function useOrder(scope: Scope, connection: string | null, id: string | undefined, listed: boolean, moved: unknown, held: readonly string[]) {
  const [known, keep] = useState<ReadonlyMap<string, Read>>(new Map());
  const [lost, setLost] = useState<string>();
  const [sure, trust] = useState(false);
  useLayoutEffect(() => trust(false), [connection, id, listed]);
  const asked = useRef(id);
  const inHand = useEffectEvent(() => held);
  useEffect(() => {
    if (asked.current !== id) setLost(undefined);
    asked.current = id;
    if (!connection || !id) return;
    let live = true;
    let timer: ReturnType<typeof setTimeout>;
    const read = async () => {
      try {
        const reply = await exchange(scope, 'orders', { order: id });
        if (!live || !('order' in reply)) return;
        const own = inHand();
        keep((all) => {
          const read: [string, Read][] = [...[...all].filter(([one]) => one !== id), [id, reply]];
          const others = read.filter(([one]) => !own.includes(one)).slice(-most);
          return new Map(read.filter((one) => own.includes(one[0]) || others.includes(one)));
        });
        setLost(undefined);
        trust(true);
      } catch (error) {
        if (live) setLost(why(error));
      }
      if (live && !away()) timer = setTimeout(() => void read(), again);
    };
    void read();
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [connection, id, moved]);
  return { read: id ? known.get(id) : undefined, lost, sure: sure && !lost };
}

const listeners = new Set<() => void>();
let timer: ReturnType<typeof setInterval> | undefined;
let second = 0;
function subscribe(listener: () => void) {
  listeners.add(listener);
  second = Date.now();
  timer ??= setInterval(() => {
    second = Date.now();
    for (const tell of listeners) tell();
  }, 1000);
  return () => {
    listeners.delete(listener);
    if (listeners.size) return;
    clearInterval(timer);
    timer = undefined;
  };
}
/** The hour, to the second, for what counts how long something goes on. One timer does for all of them. */
export const useSecond = () => useSyncExternalStore(subscribe, () => (second ||= Date.now()));
