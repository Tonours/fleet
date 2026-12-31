import type { Act, Effect, Lesson, LineAPI, ProjectLine, Workflow } from '../src/line';
import type { FullOrder, OrderAPI, OrderPage, OrderPhase, OrderRow, Piece, Study, Tally } from '../src/factory';

type Request = OrderAPI['orders'][0];

export const plain: Workflow = { threatAlways: false, keep: [], reviewers: [], wakes: null, steps: [], guidance: [], dismissed: [] };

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

/** A list has no why, as in the daemon. */
const row = ({ steps, reviews, answer, missingAtMerge, facts, earlier, learning, ...row }: FullOrder): OrderRow => ({
  ...row,
  evidence: row.evidence.map(({ name, state }) => ({ name, state })),
});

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
    /** Whether the daemon tells of a change: a call with `after` then waits for one. */
    follows: false,
    /** Whether a start takes what the owner expects. */
    expects: false,
    /** What Etabli's recipe opens. An older daemon does not say it. */
    opens: undefined as string[] | undefined,
    /** Whether the owner may act here, and what each project asks on top of the recipe. */
    acts: false,
    lines: {} as Record<string, { revision: string | null; workflow: Workflow; problem?: string }>,
    acted: [] as Act[],
    lessons: [] as Lesson[],
    effects: [] as Effect[],
    study: undefined as Study | undefined,
    learning: false,
    health: undefined as ProjectLine['health'],
    /** Why the next act or line is refused. */
    refusal: undefined as string | undefined,
    /** What was asked of the lines, and whether the daemon is from before `task`, which it then refuses. */
    asked: [] as LineAPI['line'][0][],
    older: false,
    handle,
    line,
    act,
  };
  const mark = () => JSON.stringify(peer.learning ? [peer.orders, peer.study] : peer.orders);
  async function handle(q: Request) {
    peer.calls.push(q);
    // In real time: the clock of the window can be held.
    while ('after' in q && q.after === mark()) await new Promise((done) => setTimeout(done, 20));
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
      version: 1, at, ...(peer.follows && { mark: mark() }), projects: peer.projects, ...(peer.expects && { expectations: true }), lessons: peer.lessons.length ? { [peer.projects[0]]: peer.lessons.length } : {},
      ...(!from && peer.study && { study: peer.study }),
      ...(peer.learning && { learning: true }),
      open: from ? [] : peer.orders.filter(({ closedAt }) => closedAt === null).map(row),
      closed: shown.map(row),
      next: from + shown.length < closed.length ? shown.at(-1)!.id : null,
    } satisfies OrderPage;
  }
  function line(q: LineAPI['line'][0]): ProjectLine | string {
    peer.asked.push(q);
    if (q.task !== undefined && peer.older) return 'unavailable';
    const known = (peer.lines[q.project] ??= { revision: null, workflow: plain });
    let refused = q.workflow ? (peer.refusal ?? null) : null;
    if (q.workflow && (q.revision ?? null) !== known.revision) {
      refused = `order workflow refused: the line of ${q.project} changed since it was read: read it again`;
    }
    if (q.workflow && !refused) {
      peer.lines[q.project] = { revision: `r${Number(known.revision?.slice(1) ?? 0) + 1}`, workflow: q.workflow };
    }
    const now = peer.lines[q.project];
    const keep = ['.github', 'scripts'];
    return {
      version: 1, project: q.project, file: `/config/workflows/${q.project}.json`, revision: now.revision,
      problem: now.problem ?? null, refused, workflow: now.workflow,
      health: peer.health && { ...peer.health, blocked: peer.health.blocked.filter(({ id }) => !now.workflow.dismissed.includes(id)) },
      lessons: peer.lessons.filter(({ id }) => !now.workflow.dismissed.includes(id)), effects: peer.effects, families: ['anthropic', 'openai', 'zai'],
      named: [...keep, ...now.workflow.keep].filter((name) => q.task?.includes(`${name}/`)),
      recipe: {
        evidence: names.filter((name) => name !== 'base.current').map((name) => ({
          name, when: { 'review.threat': 'threat-trigger', 'review.attack_tests': 'threat-lists-tests' }[name] ?? null,
        })),
        keep, open: peer.opens, wakes: 3,
      },
    };
  }
  function act(q: Act) {
    if (peer.failure) return peer.failure;
    peer.acted.push(q);
    if (peer.refusal) return { version: 1, order: null, refused: peer.refusal };
    if (q.act === 'learn') {
      const { id, change, revision } = q;
      const row = peer.orders.find((order) => order.id === id);
      const item = peer.study?.improvements.find((one) => one.id === id);
      const previous = change.kind === 'outcome' ? row?.learning : item?.learning;
      if (!peer.learning || previous?.revision !== revision) {
        return { version: 1, order: null, refused: 'the assessment changed, read it again before deciding' };
      }
      if (change.kind === 'outcome' && row?.learning) {
        row.learning = {
          ...row.learning, revision: revision + 1, at: now, source: 'owner', cause: change.cause,
          outcome: row.phase === 'abandoned' ? 'abandoned' : change.outcome, pr: change.pr ?? null,
          restart: change.restart ?? null, restartSource: change.restart ? 'owner' : null,
        };
      } else if (item?.learning) {
        const progress = item.learning;
        progress.revision++;
        if (change.kind === 'launch') {
          item.state = 'started';
          item.work = `fait-${id}`;
          progress.stage = 'working';
          progress.workKind = 'order';
          progress.edited = !!change.request;
          progress.reportIncluded = !!change.includeReport;
          peer.orders = [order(item.work, 'planning', now), ...peer.orders];
          return { version: 1, order: item.work, refused: null };
        } else if (change.kind === 'dismiss') {
          item.state = 'dismissed';
          progress.stage = 'dismissed';
          progress.reason = change.reason;
        } else if (change.kind === 'activate') {
          progress.stage = 'observing';
          progress.activatedAt = now;
        } else if (change.kind === 'verdict') {
          progress.stage = 'evaluated';
          progress.verdict = { value: change.verdict, finding: change.finding, orders: change.orders };
          progress.rollback = change.verdict === 'harmed';
          progress.judgedAt = now;
        }
      }
      return { version: 1, order: id, refused: null };
    }
    if (q.act === 'start') {
      const kept = peer.orders.find(({ slug, project, phase }) => slug === q.slug && project === q.project && phase !== 'abandoned');
      if (kept) return { version: 1, order: kept.id, refused: null };
      peer.orders = [order(q.slug, 'planning', now, { title: q.task.split('\n')[0], project: q.project, action: 'its agent writes the plan' }), ...peer.orders];
      return { version: 1, order: q.slug, refused: null };
    }
    if (q.act === 'study') {
      const last = { status: 'running' as const, orders: peer.study!.unread, startedAt: now, endedAt: null, reason: null, model: null, partial: null };
      peer.study = { ...peer.study!, unread: 0, last };
      return { version: 1, order: 'study-1', refused: null };
    }
    if (q.act === 'improve' || q.act === 'dismiss') {
      const started = q.act === 'improve';
      const work = started ? `fait-${q.id}` : null;
      if (work) peer.orders = [order(work, 'planning', now), ...peer.orders];
      const improvements = peer.study!.improvements.map((one) => (one.id === q.id ? { ...one, state: started ? ('started' as const) : ('dismissed' as const), work } : one));
      peer.study = { ...peer.study!, improvements };
      return { version: 1, order: work ?? q.id, refused: null };
    }
    if (q.act === 'suspend' || q.act === 'resume') {
      const suspended = q.act === 'suspend' ? q.reason : null;
      const put = suspended === null
        ? { who: 'agent' as const, action: 'its agent builds the change', acts: ['suspend'] }
        : { who: 'nobody' as const, action: `suspended, \`fleet order resume ${q.id}\` takes it up again: ${suspended}`, acts: ['resume'], hold: null };
      peer.orders = peer.orders.map((one) => (one.id === q.id ? { ...one, ...put, suspended } : one));
      return { version: 1, order: q.id, refused: null };
    }
    peer.orders = peer.orders.map((one) =>
      one.id !== q.id ? one : q.act === 'abandon' ? order(one.id, 'abandoned', now, { title: one.title }) : { ...one, hold: null, who: 'fleet', action: 'review.logic: round 1 runs' },
    );
    return { version: 1, order: q.id, refused: null };
  }
  return peer;
}
