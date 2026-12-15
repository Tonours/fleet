import { createHash } from 'node:crypto';
import type { AccessAPI, AccessPage, AccessRow, AccessSelection } from '../src/access';
import type { queuePeer } from './queue';

type Request = AccessAPI['access'][0];
/** One project with one configured repository. `trusted` is null when nothing could verify it. */
export type AccessItem = { project: string | null; ordinal: number; total: number; trusted: boolean | null };

const hash = (value: unknown) => createHash('sha256').update(JSON.stringify(value)).digest('hex');

/** A project with one repository per given state, in its configured order. */
export const repositories = (project: string | null, ...states: (boolean | null)[]): AccessItem[] =>
  states.map((trusted, i) => ({ project, ordinal: i + 1, total: states.length, trusted }));

/** A synthetic daemon for `desktop-access`. It follows the documented envelope and reads no file. */
export function accessPeer(now: number, daemon: ReturnType<typeof queuePeer>) {
  const peer = {
    enabled: false,
    now,
    epoch: 'demo',
    items: [] as AccessItem[],
    source: 'read' as AccessPage['source'],
    /** Answers the next calls without any reading. */
    absent: undefined as 'busy' | 'timedOut' | undefined,
    calls: [] as Request[],
    /** Both methods belong to one daemon run, each with its own references. */
    get instance() {
      return hash(['access', daemon.instance]).slice(0, 32);
    },
    reference: (item: AccessItem) => hash([peer.instance, item.project, item.ordinal, item.total]),
    handle,
  };
  const cursors = new Map<string, { at: number; position: number; fingerprint: string }>();

  const rows = (): AccessRow[] =>
    peer.items
      .filter((item) => item.trusted === false)
      .map((item) => ({
        reference: peer.reference(item),
        project: item.project,
        repository: { ordinal: item.ordinal, total: item.total },
        actor: 'owner',
        state: 'notTrusted',
        route: 'ownerTerminal',
      }));
  const fingerprint = () => hash([peer.source, peer.items]);

  function page(at: number, position: number): AccessPage {
    const all = rows();
    const shown = all.slice(position, position + 100);
    const end = position + shown.length;
    const next = end < all.length ? hash([at, end, all]) : null;
    if (next) cursors.set(next, { at, position: end, fingerprint: fingerprint() });
    const unresolved = peer.items.filter((item) => item.trusted === null).length;
    return {
      version: 1,
      state: 'page',
      instance: peer.instance,
      epoch: peer.epoch,
      at,
      source: peer.source,
      counts: { checked: peer.items.length - unresolved, notTrusted: all.length, unresolved },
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
    if (cursor) return page(cursor.at, cursor.position);
    if (!('row' in q)) return page(peer.now, 0);
    const row = rows().find((r) => r.reference === q.row.reference);
    const { instance, epoch } = peer;
    return row
      ? ({ version: 1, state: 'selected', instance, epoch, at: peer.now, row } satisfies AccessSelection)
      : stale;
  }
  return peer;
}
