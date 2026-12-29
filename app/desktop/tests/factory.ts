import type { FullOrder, OrderAPI, OrderPage, OrderPhase, OrderRow, Piece, Tally } from '../src/factory';

type Request = OrderAPI['orders'][0];

const minute = 60_000;
const none: Tally = { ms: {}, plans: 0, versions: 0, logic: 0, threat: 0, failed: 0, high: 0, wakes: 0, stalls: 0, retries: 0 };
const names = [
  'plan.ready', 'checks.local', 'checks.required', 'review.logic', 'review.spec', 'review.threat',
  'review.attack_tests', 'plan.archived', 'base.current',
];
/** The whole recipe, given but for `others`. */
export const evidence = (others: Record<string, Omit<Piece, 'name'>> = {}): Piece[] =>
  names.map((name) => ({ name, ...(others[name] ?? { state: 'given' }) }));

/** An order that entered each phase twenty minutes after the one before. */
export function order(id: string, phase: OrderPhase, now: number, own: Partial<FullOrder> = {}): FullOrder {
  const line: OrderPhase[] = ['admitted', 'planning', 'building', 'checking', 'reviewing', 'ready', 'delivered'];
  const entered = line.slice(0, Math.max(line.indexOf(phase), 1) + 1);
  const closed = phase === 'delivered' || phase === 'abandoned';
  if (phase === 'abandoned') entered.push(phase);
  const first = now - entered.length * 20 * minute;
  const steps = entered.map((phase, i) => ({ phase, at: first + i * 20 * minute }));
  return {
    id, project: 'web', slug: id, title: `Ordre ${id}`, phase, who: closed ? 'nobody' : 'agent',
    action: closed ? `the order is ${phase}` : 'its agent builds the change', hold: null, stale: false, thread: 'working',
    pr: null, evidence: evidence(), createdAt: first, closedAt: closed ? steps.at(-1)!.at : null, movedAt: steps.at(-1)!.at,
    tally: {
      ...none,
      ms: Object.fromEntries(steps.filter(({ phase }) => !['delivered', 'abandoned'].includes(phase)).map(({ phase }) => [phase, 20 * minute])),
      plans: 1, versions: 1,
    },
    steps, reviews: [], missingAtMerge: null,
    facts: steps.map(({ phase, at }) => ({ kind: 'phase', by: 'daemon', at, phase })), earlier: 0,
    ...own,
  };
}

const row = ({ steps, reviews, missingAtMerge, facts, earlier, ...row }: FullOrder): OrderRow => row;

/** A synthetic daemon for `desktop-orders`. */
export function factoryPeer(now: number) {
  const peer = {
    enabled: false,
    projects: ['web'],
    orders: [] as FullOrder[],
    /** Closed orders of one page. */
    size: 25,
    failure: undefined as string | undefined,
    /** An order whose own reading fails. */
    lost: undefined as string | undefined,
    calls: [] as Request[],
    handle,
  };
  function handle(q: Request) {
    peer.calls.push(q);
    if (peer.failure) return peer.failure;
    const at = new Date(now).toISOString();
    if ('order' in q) {
      if (peer.lost === q.order) return 'timeout';
      const found = peer.orders.find(({ id }) => id === q.order);
      return found ? { version: 1, at, order: found } : 'rejected';
    }
    const closed = peer.orders.filter(({ closedAt }) => closedAt !== null);
    const from = 'before' in q ? closed.findIndex(({ id }) => id === q.before) + 1 : 0;
    const shown = closed.slice(from, from + peer.size);
    return {
      version: 1, at, projects: peer.projects,
      open: from ? [] : peer.orders.filter(({ closedAt }) => closedAt === null).map(row),
      closed: shown.map(row),
      next: from + shown.length < closed.length ? shown.at(-1)!.id : null,
    } satisfies OrderPage;
  }
  return peer;
}
