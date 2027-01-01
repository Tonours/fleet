import { saved } from './kept.ts';

/** Strict 40-character lowercase hexadecimal Git commit SHA. */
export const isCommitSha = (value: unknown): value is string =>
  typeof value === 'string' && /^[0-9a-f]{40}$/.test(value);

/** Maximum number of pull requests whose last read head is kept on this device. */
export const MAX_READ_HEADS = 500;

/** Parses stored PR -> head SHA pairs in recency order, dropping malformed entries. */
export function parseReadHeads(text: string | null, limit = MAX_READ_HEADS): ReadonlyMap<string, string> {
  if (!text) return new Map();
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return new Map();
  }
  if (!Array.isArray(parsed)) return new Map();
  const map = new Map<string, string>();
  for (const entry of parsed) {
    if (!Array.isArray(entry) || entry.length !== 2) continue;
    const [id, sha] = entry;
    if (typeof id !== 'string' || !id || !isCommitSha(sha)) continue;
    map.delete(id);
    map.set(id, sha);
  }
  return map.size > limit ? new Map([...map].slice(-limit)) : map;
}

/** Formats PR -> head SHA pairs for local storage, or null when empty. */
export function formatReadHeads(heads: ReadonlyMap<string, string>): string | null {
  return heads.size ? JSON.stringify([...heads]) : null;
}

/** Creates a bounded store of last read head SHAs per pull request, kept through `saved` of `kept.ts`. */
export function createReadHeadsStore(name = 'fleet:read-heads', limit = MAX_READ_HEADS) {
  const store = saved<ReadonlyMap<string, string>>(
    name,
    (text) => parseReadHeads(text, limit),
    formatReadHeads,
  );
  /** Updates recorded in this window that this device has not persisted yet, bounded in recency order. */
  const unkept = new Map<string, string>();

  function record(id: string, head: string) {
    const normalized = head.toLowerCase();
    if (!id || !isCommitSha(normalized)) return;
    unkept.delete(id);
    unkept.set(id, normalized);
    while (unkept.size > limit) {
      const oldest = unkept.keys().next().value;
      if (oldest === undefined) break;
      unkept.delete(oldest);
    }
    store.change((stored) => {
      const next = new Map(stored);
      for (const [key, value] of unkept) {
        next.delete(key);
        next.set(key, value);
      }
      return new Map([...next].slice(-limit));
    });
    if (!store.refused()) unkept.clear();
  }

  return {
    get: store.get,
    use: store.use,
    useHead: (id: string) => store.useOf((heads) => heads.get(id)),
    headOf: (id: string) => store.get().get(id),
    record,
    refused: store.refused,
  };
}

const defaultStore = createReadHeadsStore();

/** All kept last-read commit SHAs per pull request on this device, oldest first. */
export const readHeads = defaultStore.get;
/** Last commit SHA on which the owner read this pull request on this device. */
export const readHead = defaultStore.headOf;
/** Subscribes to the last read commit SHA of one pull request. */
export const useReadHead = defaultStore.useHead;
/** Records the commit SHA on which the owner marked a file read or read the change to its end. */
export const recordReadHead = defaultStore.record;
/** Whether this device refused to persist the latest read-head update. */
export const readHeadsRefused = defaultStore.refused;
