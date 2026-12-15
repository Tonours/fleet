import { createHash } from 'node:crypto';
import type {
  BlockageAPI,
  BlockageGap,
  BlockagePage,
  BlockageRow,
} from '../src/blockages';
import type { queuePeer } from './queue';

type Request = BlockageAPI['blockages'][0];
/** One open pane session, as the host showed it. A gap is a session nothing could settle. */
export type Session = { id: string; agent: string | null; openedAt: number | null; state: 'blocked' | 'clear' | BlockageGap };

const hash = (value: unknown) => createHash('sha256').update(JSON.stringify(value)).digest('hex');
const none = (): Record<BlockageGap, number> => ({
  foreign: 0,
  transition: 0,
  dialog: 0,
  identity: 0,
  background: 0,
  pane: 0,
  unknown: 0,
  unreadable: 0,
  timeout: 0,
  skipped: 0,
});

/** The open sessions of one agent name, one per given state, a minute apart. */
export const sessions = (agent: string | null, first: number, ...states: Session['state'][]): Session[] =>
  states.map((state, i) => ({ id: `${agent}-${i}`, agent, openedAt: first + i * 60_000, state }));

/** A synthetic daemon for `desktop-blockages`. It follows the documented envelope and runs no host. */
export function blockagePeer(now: number, daemon: ReturnType<typeof queuePeer>) {
  const peer = {
    enabled: false,
    now,
    epoch: 'demo',
    sessions: [] as Session[],
    state: 'blocked' as BlockageRow['state'],
    /** Answers the next calls without any observation. */
    absent: undefined as 'busy' | undefined,
    calls: [] as Request[],
    /** Every private method belongs to one daemon run, each with its own references. */
    get instance() {
      return hash(['blockages', daemon.instance]).slice(0, 32);
    },
    reference: (session: Session) => hash([peer.instance, session.id]),
    handle,
  };
  const cursors = new Map<string, { at: number; position: number; fingerprint: string }>();

  const rows = (): BlockageRow[] =>
    peer.sessions.flatMap((session, i) => {
      if (session.state !== 'blocked') return [];
      const alike = (list: Session[]) => list.filter((other) => other.agent === session.agent).length;
      return [
        {
          reference: peer.reference(session),
          agent: session.agent,
          rank: { ordinal: alike(peer.sessions.slice(0, i + 1)), total: alike(peer.sessions) },
          openedAt: session.openedAt,
          state: peer.state,
        },
      ];
    });
  const fingerprint = () => hash(peer.sessions);

  function page(at: number, position: number): BlockagePage {
    const all = rows();
    const shown = all.slice(position, position + 100);
    const end = position + shown.length;
    const reasons = none();
    let clear = 0;
    for (const { state } of peer.sessions)
      if (state === 'clear') clear++;
      else if (state !== 'blocked') reasons[state]++;
    const unresolved = peer.sessions.length - all.length - clear;
    const next = end < all.length && !reasons.skipped ? hash([at, end, all]) : null;
    if (next) cursors.set(next, { at, position: end, fingerprint: fingerprint() });
    return {
      version: 1,
      state: 'page',
      instance: peer.instance,
      epoch: peer.epoch,
      evaluatedAt: at,
      observedAt: peer.now,
      partial: all.length > 0 || unresolved > 0,
      counts: { open: peer.sessions.length, blocked: all.length, clear, unresolved, reasons },
      observed: end,
      omitted: all.length - end,
      rows: shown,
      next,
    };
  }

  function handle(q: Request) {
    peer.calls.push(q);
    const stale = { version: 1, state: 'stale' } as const;
    if (q.epoch !== peer.epoch || ('instance' in q && q.instance !== peer.instance)) return stale;
    const cursor = 'cursor' in q ? cursors.get(q.cursor) : undefined;
    if ('cursor' in q && !cursor) return 'rejected';
    if (cursor && peer.now >= cursor.at + 120_000) return stale;
    if (peer.absent) return { version: 1, state: peer.absent } as const;
    if (cursor && cursor.fingerprint !== fingerprint()) return stale;
    return cursor ? page(cursor.at, cursor.position) : page(peer.now, 0);
  }
  return peer;
}
