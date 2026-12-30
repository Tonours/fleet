import { createHash } from 'node:crypto';
import type { Proposal, ProposalAPI } from '../src/proposals';
import type { QueueAPI, QueueKind, QueuePage, QueueRow } from '../src/queue';

type Request = QueueAPI['attention'][0];
export type QueueItem = Omit<QueueRow, 'reference' | 'revision' | 'members' | 'actor'> & {
  ids: string[];
  version: number;
};

const hash = (value: unknown) => createHash('sha256').update(JSON.stringify(value)).digest('hex');
const state = { unknown: 'unknown', question: 'open', proposal: 'pending' } as const;
const reason = { unknown: 'effectUnknown', question: 'escalated', proposal: 'approval' } as const;

/** `count` entries with the same labels: only their reference tells them apart. */
export function entries(kind: QueueKind, count: number, now: number, prefix: string): QueueItem[] {
  return Array.from({ length: count }, (_, i) => ({
    kind,
    ids: [prefix + i],
    version: 0,
    project: 'portail',
    subject: 'exporter',
    state: state[kind],
    reason: reason[kind],
    since: now - (count - i) * 60_000,
    deadline: null,
    expires: kind === 'proposal' ? now + 3_600_000 + i : null,
    route: kind === 'question' ? 'decision' : 'ownerTerminal',
  }));
}

/** A synthetic daemon for `desktop-attention`. It follows the documented envelope. */
export function queuePeer(now: number) {
  const peer = {
    enabled: false,
    now,
    epoch: 'demo',
    daemon: { pid: 4242, startedAt: '2026-12-15T08:00:00.000Z' },
    instance: 'a'.repeat(32),
    items: [] as QueueItem[],
    calls: [] as Request[],
    /** The proposals that can be read and decided. Without them the daemon only lists. */
    proposals: undefined as Record<string, Proposal> | undefined,
    /** What the daemon says after it wrote a configuration. */
    applied: 'restarting',
    verdicts: [] as ProposalAPI['proposal'][0][],
    /** A new process on the same database. `known` also shows it on the board. */
    restart({ known = true } = {}) {
      peer.instance = hash(peer.instance).slice(0, 32);
      if (known) peer.daemon = { pid: 4242, startedAt: new Date(peer.now + 1).toISOString() };
    },
    reference: (item: QueueItem) => hash([peer.instance, item.kind, item.ids]),
    handle,
    decide,
  };
  const cursors = new Map<string, { at: number; position: number; fingerprint: string }>();

  function rows(): (QueueRow & { ids: string[] })[] {
    return peer.items.map(({ version, ids, ...item }) => ({
      ...item,
      ids,
      reference: hash([peer.instance, item.kind, ids]),
      revision: hash([peer.instance, ids, version]),
      members: item.kind === 'question' ? ids.length : 1,
      actor: 'owner',
    }));
  }
  const bare = ({ ids: _, ...row }: ReturnType<typeof rows>[number]): QueueRow => row;

  function page(at: number, position: number): QueuePage {
    const all = rows();
    const shown = all.slice(position, position + 100);
    const end = position + shown.length;
    const count = (kind: QueueKind) => {
      const total = all.filter((r) => r.kind === kind).length;
      const observed = all.slice(0, end).filter((r) => r.kind === kind).length;
      return { total, observed, complete: total === observed };
    };
    const next = end < all.length ? hash([at, end, all]) : null;
    if (next) cursors.set(next, { at, position: end, fingerprint: hash(all) });
    return {
      version: 1,
      state: 'page',
      instance: peer.instance,
      epoch: peer.epoch,
      at,
      totals: { unknown: count('unknown'), question: count('question'), proposal: count('proposal') },
      observed: end,
      omitted: all.length - end,
      rows: shown.map(bare),
      next,
    };
  }

  /** `item`, `approve` and `reject` of the daemon: a verdict counts once, while the proposal waits. */
  function decide(q: ProposalAPI['proposal'][0]): Proposal | string {
    peer.verdicts.push(q);
    const found = peer.proposals?.[q.id];
    if (!found) return 'rejected';
    if (q.act === 'read') return { ...found };
    if (found.status !== 'pending') return 'unavailable';
    found.status = q.act === 'reject' ? 'rejected' : found.tool.startsWith('fleet.') ? 'done' : 'approved';
    peer.items = peer.items.filter((item) => !item.ids.includes(q.id));
    const applies = q.act === 'approve' && ['fleet.config', 'fleet.project'].includes(found.tool);
    return { ...found, ...(applies && { restart: peer.applied }) };
  }

  function handle(q: Request) {
    peer.calls.push(q);
    const stale = { version: 1, state: 'stale' } as const;
    if (q.epoch !== peer.epoch) return stale;
    if (!('instance' in q)) return page(peer.now, 0);
    if (q.instance !== peer.instance) return stale;
    if ('cursor' in q) {
      const cursor = cursors.get(q.cursor);
      if (!cursor) return 'rejected';
      if (peer.now >= cursor.at + 120_000 || cursor.fingerprint !== hash(rows())) return stale;
      return page(cursor.at, cursor.position);
    }
    const found = rows().find((r) => r.reference === q.row.reference && r.revision === q.row.revision);
    if (!found) return stale;
    return {
      version: 1,
      state: 'selected',
      instance: peer.instance,
      epoch: peer.epoch,
      at: peer.now,
      row: bare(found),
      ids: found.ids.length > 1 && found.route === 'decision' ? ['group'] : found.ids,
      editor:
        found.route === 'decision' ? 'rev-' + (found.ids.length > 1 ? 'group' : found.ids[0]) : null,
    } as const;
  }
  return peer;
}
