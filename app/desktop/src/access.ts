/**
 * The repositories Claude Code has not trusted yet, checked on an explicit gesture. Its types
 * mirror the closed `desktop-access` envelope of `docs/protocol.md`, already checked by the bridge.
 */
export interface AccessRow {
  /** Bound to one daemon run. It never names anything outside it. */
  reference: string;
  project: string | null;
  /** The rank in the project's configured list: it tells two homonyms apart. */
  repository: { ordinal: number; total: number };
  actor: 'owner';
  state: 'notTrusted';
  route: 'ownerTerminal';
}

export interface AccessPage {
  version: 1;
  state: 'page';
  instance: string;
  epoch: string;
  /** The instant of the first page of one traversal. */
  at: number;
  /** `unresolved` when the Claude configuration could not be read as one. */
  source: 'read' | 'unresolved';
  /** What could not be verified is counted apart. It never reads as trusted. */
  counts: { checked: number; notTrusted: number; unresolved: number };
  observed: number;
  omitted: number;
  rows: AccessRow[];
  next: string | null;
}

export interface AccessSelection {
  version: 1;
  state: 'selected';
  instance: string;
  epoch: string;
  at: number;
  row: AccessRow;
}

/** No reading at all: each one says why, and none of them says that all is well. */
export type AccessAbsent = { version: 1; state: 'stale' | 'busy' | 'timedOut' };

export type AccessAPI = {
  access:
    | [{ epoch: string }, AccessPage | AccessAbsent]
    | [{ epoch: string; instance: string; cursor: string }, AccessPage | AccessAbsent]
    | [{ epoch: string; instance: string; row: Pick<AccessRow, 'reference'> }, AccessSelection | AccessAbsent];
};

/** The bridge checks each page. Only the reader can check the join between them. */
export function continuesAccess(list: AccessPage, page: AccessPage) {
  const known = new Set(list.rows.map((row) => row.reference));
  return (
    page.at === list.at &&
    page.instance === list.instance &&
    page.epoch === list.epoch &&
    page.source === list.source &&
    page.counts.checked === list.counts.checked &&
    page.counts.notTrusted === list.counts.notTrusted &&
    page.counts.unresolved === list.counts.unresolved &&
    page.rows.length > 0 &&
    page.observed === list.rows.length + page.rows.length &&
    !page.rows.some((row) => known.has(row.reference))
  );
}
