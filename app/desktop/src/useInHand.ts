import { useLayoutEffect, useMemo, useRef, useState } from 'react';
import { calling, fresh, hushed, open, restore, same, told, type Called, type Calls, type Closed, type Late, type Tab } from './inHand';
import { inHand } from './kept';
import type { Hand } from './Tabs';
import { worksIn, type Day, type Work } from './works';

/** The works in hand of a source, and what each one says at this reading. */
export function useInHand(
  target: string,
  day: Day,
  {
    today,
    tab: read,
    shows,
    visible,
    orders,
    ...known
  }: {
    /** Its owner looks at the day, which shows them all. */
    today: boolean;
    /** The tab of what they read, even under a list. */
    tab?: string;
    /** Whether its page is the one that shows. */
    shows: (tab: Tab) => boolean;
    /** Works that the owner reads without opening a tab. */
    visible?: readonly string[];
    /** The orders that they launched, and the one that its page could not read. */
    launched: ReadonlySet<string>;
    unknown?: string;
    /** The pull requests that Fleet follows for review, and whether each one is read. */
    followed: ReadonlyMap<string, boolean>;
    /** GitHub review requests could not be read in this snapshot. */
    requestsUnavailable?: boolean;
    /** GitHub review requests were truncated in this snapshot (`requestsMore > 0`). */
    requestsPartial?: boolean;
    /** They are not read yet, or could not be. */
    orders?: 'reading' | 'failed';
    /** The hour of the last reading, once nothing is read any more, and the one of the orders. */
    late?: Late;
    stale?: Late;
    /** Whether they wrote to this agent and sent nothing. */
    drafted: (thread: string, work?: Work) => boolean;
  },
) {
  const store = inHand(target);
  const tabs = store.use();
  const works = useMemo(() => worksIn(day), [day]);
  useLayoutEffect(() => {
    const now = fresh(store.get(), works, !!orders, read);
    if (now !== store.get()) store.set(now);
  }, [store, works, orders, read]);

  const remembered = useRef(new Map<string, string>());
  const on = tabs.find(shows);
  const says = tabs.map((tab) => ({ tab, ...told(tab, day, { orders, ...known, remembered: remembered.current, shown: on?.id }) }));
  for (const one of says) {
    if (one.work || (!known.requestsUnavailable && !known.requestsPartial)) remembered.current.set(one.tab.id, one.word);
  }
  const [was, call] = useState<Calls>();
  const seen = says.find(({ tab }) => tab === on)?.work?.key;
  const now = orders === 'reading' ? was : calling(was, day.waits, (key) => today || key === seen || !!visible?.includes(key));
  if (now !== was) call(now);
  const calls = now?.calls ?? new Map<string, number>();

  return {
    tabs,
    works,
    /** The one whose page shows. */
    on,
    hands: says.map(({ tab: { id, name }, work, ...one }): Hand => ({ ...one, id, name, calls: !!work && calls.has(work.key) })),
    /** A work without a tab began to wait: the day tells it. */
    calls: [...calls.keys()].some((key) => !says.some(({ work }) => work?.key === key)),
    /** The works that began to wait elsewhere, the first one first. */
    calling: [...calls].flatMap(([key, turn]) => day.waits.filter((work) => work.key === key).map((work): Called => ({ ...work, turn }))),
    /** Its owner has opened it, or puts it off. */
    hush: (key: string) => call((now) => now && hushed(now, key)),
    find: (id?: string) => (id === undefined ? undefined : store.get().find((tab) => tab.id === id)),
    /** Takes a work in hand, or another page of one that is there. Returns its tab. */
    take(work: Omit<Tab, 'id'>) {
      const now = open(store.get(), work);
      store.set(now.tabs);
      return now.id;
    },
    turn(id: string, page: Tab['page']) {
      store.set(store.get().map((tab) => (tab.id === id && tab.page !== page ? { ...tab, page } : tab)));
    },
    /** Returns what puts it back where it was. */
    close(id: string): Closed | undefined {
      const at = store.get().findIndex((tab) => tab.id === id);
      const tab = store.get()[at];
      if (!tab) return;
      if (tab.order) store.closed.add(tab.order);
      store.set(store.get().filter((one) => one !== tab));
      return { tab, at };
    },
    /** With what this reading says of it: another one can come much later. */
    restore(closed: Closed) {
      store.set(fresh(restore(store.get(), closed), works, !!orders, read));
      return same(store.get(), closed.tab)!.id;
    },
    /** Whether its owner has this order in hand, or closed its tab. */
    met: (order: string) => same(store.get(), { order }) ? 'open' : store.closed.has(order) ? 'closed' : undefined,
  };
}
