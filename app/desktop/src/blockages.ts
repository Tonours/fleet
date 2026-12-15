/**
 * The pane agents the host showed as blocked, observed on an explicit gesture. Its types mirror
 * the closed `desktop-blockages` envelope of `docs/protocol.md`, already checked by the bridge.
 */
export interface BlockageRow {
  /** Bound to one daemon run. It never names anything outside it. */
  reference: string;
  agent: string | null;
  /** The rank among the open sessions of the same name: it tells two homonyms apart. */
  rank: { ordinal: number; total: number };
  /** When the session opened. Nothing here says since when it is blocked. */
  openedAt: number | null;
  /** One host gives the same word to a blocked agent and to one in error. */
  state: 'blocked' | 'blockedOrError';
}

/** Why the state of an open session is not known. */
export type BlockageGap =
  | 'foreign'
  | 'transition'
  | 'dialog'
  | 'identity'
  | 'background'
  | 'pane'
  | 'unknown'
  | 'unreadable'
  | 'timeout'
  | 'skipped';

export interface BlockageCounts {
  /** Each open session counts once: blocked, clear or unresolved. */
  open: number;
  blocked: number;
  clear: number;
  unresolved: number;
  reasons: Record<BlockageGap, number>;
}

export interface BlockagePage<Row = BlockageRow> {
  version: 1;
  state: 'page';
  instance: string;
  epoch: string;
  /** The instant of the first page of one traversal. */
  evaluatedAt: number;
  /** The instant of this very page. */
  observedAt: number;
  partial: boolean;
  counts: BlockageCounts;
  observed: number;
  omitted: number;
  rows: Row[];
  /** Null with rows left out when the observation itself was cut. */
  next: string | null;
}

/** A row keeps the date of the page that showed it. */
export type SeenBlockage = BlockageRow & { seenAt: number };

/** No reading at all: each one says why, and none of them says that nobody is blocked. */
export type BlockageAbsent = { version: 1; state: 'stale' | 'busy' };

export type BlockageAPI = {
  blockages:
    | [{ epoch: string }, BlockagePage | BlockageAbsent]
    | [{ epoch: string; instance: string; cursor: string }, BlockagePage | BlockageAbsent];
};

export const seen = (page: BlockagePage): BlockagePage<SeenBlockage> => ({
  ...page,
  rows: page.rows.map((row) => ({ ...row, seenAt: page.observedAt })),
});

/** The bridge checks each page. Only the reader can check the join between them. */
export function continuesBlockages(list: BlockagePage, page: BlockagePage) {
  const known = new Set(list.rows.map((row) => row.reference));
  const same = (['open', 'blocked', 'clear', 'unresolved'] as const).every(
    (key) => page.counts[key] === list.counts[key],
  );
  const reasons = Object.keys(list.counts.reasons) as BlockageGap[];
  return (
    page.evaluatedAt === list.evaluatedAt &&
    page.observedAt >= list.observedAt &&
    page.rows[0]?.state === list.rows[0]?.state &&
    page.instance === list.instance &&
    page.epoch === list.epoch &&
    same &&
    reasons.every((gap) => page.counts.reasons[gap] === list.counts.reasons[gap]) &&
    page.rows.length > 0 &&
    page.observed === list.rows.length + page.rows.length &&
    !page.rows.some((row) => known.has(row.reference))
  );
}
