/**
 * The owner's whole queue, read on an explicit gesture. Its types mirror the closed
 * `desktop-attention` envelope of `docs/protocol.md`, already checked by the bridge.
 */
export type QueueKind = 'unknown' | 'question' | 'proposal';

export interface QueueRow {
  kind: QueueKind;
  /** Bound to one daemon run. It never names anything outside it. */
  reference: string;
  revision: string;
  project: string | null;
  subject: string | null;
  /** Questions answered together, or 1. */
  members: number;
  actor: 'owner';
  state: 'unknown' | 'open' | 'pending';
  reason: 'effectUnknown' | 'deadline' | 'blocked' | 'escalated' | 'approval';
  since: number | null;
  deadline: number | null;
  expires: number | null;
  route: 'decision' | 'ownerTerminal';
}

type Total = { total: number; observed: number; complete: boolean };

export interface QueuePage {
  version: 1;
  state: 'page';
  instance: string;
  epoch: string;
  /** The instant that ranks every page of one traversal. */
  at: number;
  totals: Record<QueueKind, Total>;
  observed: number;
  omitted: number;
  rows: QueueRow[];
  next: string | null;
}

export interface QueueSelection {
  version: 1;
  state: 'selected';
  instance: string;
  epoch: string;
  at: number;
  row: QueueRow;
  ids: string[];
  /** The exact `desktop-decision` revision, for the `decision` route only. */
  editor: string | null;
}

export type QueueStale = { version: 1; state: 'stale' };

export type QueueAPI = {
  attention:
    | [{ epoch: string }, QueuePage | QueueStale]
    | [{ epoch: string; instance: string; cursor: string }, QueuePage | QueueStale]
    | [
        { epoch: string; instance: string; row: Pick<QueueRow, 'kind' | 'reference' | 'revision'> },
        QueueSelection | QueueStale,
      ];
};

/** The bridge checks each page. Only the reader can check the join between them. */
export function continuesQueue(list: QueuePage, page: QueuePage) {
  if (
    page.at !== list.at || page.instance !== list.instance || page.epoch !== list.epoch ||
    !page.rows.length || page.observed !== list.rows.length + page.rows.length
  ) return false;
  const known = new Set(list.rows.map(row => row.reference));
  if (page.rows.some(row => known.has(row.reference))) return false;
  return (Object.keys(list.totals) as QueueKind[]).every(kind => {
    const previous = list.totals[kind];
    const current = page.totals[kind];
    return previous.total === current.total &&
      current.observed === previous.observed + page.rows.filter(row => row.kind === kind).length;
  });
}
