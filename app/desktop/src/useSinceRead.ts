import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { Personal, Scope } from './desktop';
import { exchange } from './dialogue';
import type { ChangedFile } from './pull';
import { isCommitSha } from './readHeads';

export type SinceReadStatus = 'idle' | 'ok' | 'gone' | 'changed' | 'refused' | 'unavailable' | 'failed';

const MAX_PAGES = 150;
const MAX_AUTO_WHOLE_EXTRA_PAGES = 4;

export interface SinceReadState {
  status: SinceReadStatus;
  busy: boolean;
  files: ChangedFile[];
  total: number;
  more: boolean;
  rewritten: boolean;
  truncated: boolean;
  at: string;
  base?: string;
  /** True when the PR base moved while keeping the previous list visible until all its pages have been replaced. */
  baseStale: boolean;
  /** Pages staged for a moved base before swapping the visible list atomically. */
  stagedFiles: ChangedFile[];
  stagedBase?: string;
  reloadPages: number;
  /** Incremented each time `desktop-personal` answers `changed` so the sheet can re-read detail. */
  changeNonce: number;
}

const emptyFiles: ChangedFile[] = [];

const initialState: SinceReadState = {
  status: 'idle',
  busy: false,
  files: emptyFiles,
  total: 0,
  more: false,
  rewritten: false,
  truncated: false,
  at: '',
  baseStale: false,
  stagedFiles: emptyFiles,
  reloadPages: 0,
  changeNonce: 0,
};

/**
 * Reads the files changed since a previously read commit (`since`) on demand via `desktop-personal`.
 * Resets on commit or `since` change; when only `detailBase` moves, keeps the previous list visible
 * and re-reads all previously loaded pages before swapping atomically (leaving `gone` untouched);
 * on `changed`, preserves existing files and signals the caller to re-read detail without looping.
 */
export function useSinceRead(
  scope: Scope,
  pr: Pick<Personal, 'repo' | 'number' | 'head'>,
  since?: string,
  detailBase?: string,
  paused = false,
) {
  const stale =
    paused || scope.disabled || scope.board.sources.some((s) => s.name.toLowerCase() === 'github' && s.stale);
  const normalizedHead = pr.head?.toLowerCase();
  const valid =
    !!pr.head &&
    isCommitSha(normalizedHead) &&
    !!since &&
    isCommitSha(since) &&
    normalizedHead !== since &&
    !!scope.board.desktop.sinceRead;

  const [state, setState] = useState<SinceReadState>(initialState);
  const stateRef = useRef(state);
  stateRef.current = state;
  const generation = useRef(0);
  const busyRef = useRef(false);
  const keyRef = useRef({ head: pr.head, since });
  const baseRef = useRef(detailBase);

  useLayoutEffect(() => {
    const moved = keyRef.current.head !== pr.head || keyRef.current.since !== since;
    if (moved) {
      keyRef.current = { head: pr.head, since };
      baseRef.current = detailBase;
      generation.current++;
      busyRef.current = false;
      setState(initialState);
      return;
    }
    const baseMoved = !!baseRef.current && !!detailBase && baseRef.current !== detailBase;
    if (detailBase) baseRef.current = detailBase;
    if (!baseMoved) return;
    generation.current++;
    busyRef.current = false;
    setState((was) => {
      if (was.status === 'gone' || (was.status === 'idle' && !was.files.length)) {
        return was.busy ? { ...was, busy: false } : was;
      }
      if (!was.files.length) {
        return {
          ...initialState,
          changeNonce: was.changeNonce,
        };
      }
      return {
        ...was,
        busy: false,
        status: 'ok',
        baseStale: true,
        stagedFiles: emptyFiles,
        stagedBase: undefined,
        reloadPages: Math.max(1, Math.ceil(was.files.length / 20)),
      };
    });
  }, [pr.head, since, detailBase]);

  useLayoutEffect(() => {
    if (!paused) return;
    generation.current++;
    busyRef.current = false;
    setState((was) => (was.busy ? { ...was, busy: false } : was));
  }, [paused]);

  const load = useCallback(
    async (page?: number) => {
      if (busyRef.current || !valid || stale || !pr.head || !since) return;
      const current = stateRef.current;
      const reloading = current.baseStale && current.files.length > 0;
      const nextPage =
        page ??
        (reloading
          ? Math.floor(current.stagedFiles.length / 20) + 1
          : !current.files.length
            ? 1
            : Math.floor(current.files.length / 20) + 1);
      if (nextPage < 1 || nextPage > MAX_PAGES) return;
      const started = generation.current;
      const expectedBase = reloading
        ? nextPage === 1
          ? detailBase
          : (current.stagedBase ?? detailBase)
        : nextPage === 1
          ? detailBase
          : (current.base ?? detailBase);
      busyRef.current = true;
      setState((was) => ({ ...was, busy: true }));
      try {
        const result = await exchange(scope, 'personal', {
          repo: pr.repo,
          number: pr.number,
          head: pr.head,
          epoch: scope.board.desktop.feed.cursor.epoch,
          ...(expectedBase ? { base: expectedBase } : {}),
          since,
          files: nextPage,
        });
        if (started !== generation.current) return;
        if (result.state === 'gone') {
          if ((result.head && result.head !== pr.head) || (result.since && result.since !== since)) throw new Error();
          setState((was) => ({
            ...initialState,
            status: 'gone',
            at: result.at ?? '',
            base: result.base,
            changeNonce: was.changeNonce,
          }));
          return;
        }
        if (result.state === 'changed') {
          setState((was) => ({
            ...was,
            busy: false,
            status: 'changed',
            stagedFiles: emptyFiles,
            stagedBase: undefined,
            changeNonce: was.changeNonce + 1,
          }));
          return;
        }
        if (result.state === 'refused') {
          setState((was) => ({ ...initialState, status: 'refused', changeNonce: was.changeNonce }));
          return;
        }
        if (result.state === 'unavailable') {
          setState((was) => ({ ...was, busy: false, status: 'unavailable' }));
          return;
        }
        if (
          result.state !== 'ok' ||
          result.head !== pr.head ||
          result.since !== since ||
          typeof result.total !== 'number' ||
          !Number.isInteger(result.total) ||
          result.total < 0 ||
          typeof result.more !== 'boolean' ||
          !Array.isArray(result.files) ||
          (expectedBase && result.base && result.base !== expectedBase) ||
          (nextPage > 1 && result.files.length === 0)
        ) {
          throw new Error();
        }
        if (reloading) {
          const nextStaged = nextPage === 1 ? result.files : [...stateRef.current.stagedFiles, ...result.files];
          const more = result.more && nextStaged.length < MAX_PAGES * 20;
          if (nextPage < stateRef.current.reloadPages && more) {
            setState((was) => ({
              ...was,
              status: 'ok',
              busy: false,
              stagedFiles: nextStaged,
              stagedBase: result.base ?? expectedBase,
              baseStale: true,
            }));
            return;
          }
          const total = Math.max(nextStaged.length, result.total);
          setState((was) => ({
            status: 'ok',
            busy: false,
            files: nextStaged,
            total,
            more,
            rewritten: !!result.rewritten,
            truncated: !!result.truncated,
            at: result.at ?? '',
            base: result.base ?? expectedBase,
            baseStale: false,
            stagedFiles: emptyFiles,
            stagedBase: undefined,
            reloadPages: 0,
            changeNonce: was.changeNonce,
          }));
          return;
        }
        const files = nextPage === 1 ? result.files : [...stateRef.current.files, ...result.files];
        const total = Math.max(files.length, result.total);
        const more = result.more && files.length < MAX_PAGES * 20;
        setState((was) => ({
          status: 'ok',
          busy: false,
          files,
          total,
          more,
          rewritten: !!result.rewritten,
          truncated: !!result.truncated,
          at: result.at ?? '',
          base: result.base ?? expectedBase,
          baseStale: false,
          stagedFiles: emptyFiles,
          stagedBase: undefined,
          reloadPages: 0,
          changeNonce: was.changeNonce,
        }));
      } catch {
        if (started === generation.current) {
          setState((was) => ({ ...was, busy: false, status: 'failed' }));
        }
      } finally {
        if (started === generation.current) busyRef.current = false;
      }
    },
    [scope, pr.repo, pr.number, pr.head, since, detailBase, valid, stale],
  );

  const retry = useCallback(() => load(), [load]);

  const sameKey = keyRef.current.head === pr.head && keyRef.current.since === since;
  const activeState = sameKey ? state : initialState;

  return useMemo(
    () => ({
      ...activeState,
      stale,
      valid,
      load,
      retry,
    }),
    [activeState, stale, valid, load, retry],
  );
}

/**
 * Quietly reads up to four unloaded pages of the whole change (never past 3,000 files) so files shown
 * in « Depuis ta lecture » can share their whole-change mark keys without affecting `usePull.problem`
 * (and therefore « Fusionner ») or scanning every page of a large PR when a file left the change.
 */
export function useWholeLookup(
  scope: Scope,
  pr: Pick<Personal, 'repo' | 'number' | 'head'>,
  detailBase: string | undefined,
  total: number,
  shownCount: number,
  neededPaths: readonly string[],
  active: boolean,
  paused = false,
) {
  const stale =
    paused || scope.disabled || scope.board.sources.some((s) => s.name.toLowerCase() === 'github' && s.stale);
  const cappedTotal = Math.min(total, MAX_PAGES * 20);
  const totalPages = Math.min(MAX_PAGES, Math.ceil(cappedTotal / 20));
  const startPage = Math.floor(shownCount / 20) + 1;
  const maxPage = Math.min(totalPages, startPage + MAX_AUTO_WHOLE_EXTRA_PAGES - 1);

  const [pages, setPages] = useState<ReadonlyMap<number, ChangedFile[]>>(() => new Map());
  const [stopped, setStopped] = useState(false);
  const generation = useRef(0);
  const busyRef = useRef(false);
  const keyRef = useRef({ repo: pr.repo, number: pr.number, head: pr.head, base: detailBase });

  useLayoutEffect(() => {
    const prev = keyRef.current;
    if (prev.repo === pr.repo && prev.number === pr.number && prev.head === pr.head && prev.base === detailBase) return;
    keyRef.current = { repo: pr.repo, number: pr.number, head: pr.head, base: detailBase };
    generation.current++;
    busyRef.current = false;
    setPages(new Map());
    setStopped(false);
  }, [pr.repo, pr.number, pr.head, detailBase]);

  useLayoutEffect(() => {
    if (active && !paused) return;
    generation.current++;
    busyRef.current = false;
    if (!active) setStopped(false);
  }, [active, paused]);

  const sameKey =
    keyRef.current.repo === pr.repo &&
    keyRef.current.number === pr.number &&
    keyRef.current.head === pr.head &&
    keyRef.current.base === detailBase;
  const currentPages = sameKey ? pages : new Map<number, ChangedFile[]>();
  const currentStopped = sameKey ? stopped : false;

  const foundPaths = useMemo(() => {
    const set = new Set<string>();
    for (const chunk of currentPages.values()) {
      for (const file of chunk) set.add(file.path);
    }
    return set;
  }, [currentPages]);
  const missingPaths = neededPaths.some((path) => !foundPaths.has(path));

  let nextPage: number | undefined;
  if (shownCount > 0) {
    for (let p = startPage; p <= maxPage; p++) {
      if (!currentPages.has(p)) {
        nextPage = p;
        break;
      }
    }
  }

  useEffect(() => {
    const head = pr.head;
    if (!active || !missingPaths || stale || currentStopped || busyRef.current || nextPage === undefined || !head || !detailBase) return;
    const started = generation.current;
    const targetPage = nextPage;
    busyRef.current = true;
    void (async () => {
      try {
        const result = await exchange(scope, 'personal', {
          repo: pr.repo,
          number: pr.number,
          head,
          epoch: scope.board.desktop.feed.cursor.epoch,
          base: detailBase,
          files: targetPage,
        });
        if (started !== generation.current) return;
        if (
          result.state !== 'ok' ||
          result.head !== head ||
          (result.base && result.base !== detailBase) ||
          !Array.isArray(result.files)
        ) {
          setStopped(true);
          return;
        }
        const arrived = result.files;
        setPages((was) => {
          const next = new Map(was);
          next.set(targetPage, arrived);
          return next;
        });
      } catch {
        if (started === generation.current) setStopped(true);
      } finally {
        if (started === generation.current) busyRef.current = false;
      }
    })();
  }, [active, missingPaths, stale, currentStopped, nextPage, scope, pr.repo, pr.number, pr.head, detailBase]);

  const files = useMemo(() => {
    if (!currentPages.size) return emptyFiles;
    const list: ChangedFile[] = [];
    for (const chunk of currentPages.values()) list.push(...chunk);
    return list;
  }, [currentPages]);

  const scannedAll = useMemo(() => {
    if (total === 0) return false;
    if (shownCount >= cappedTotal) return true;
    if (totalPages > maxPage) return false;
    for (let p = startPage; p <= totalPages; p++) {
      if (!currentPages.has(p)) return false;
    }
    return true;
  }, [total, shownCount, cappedTotal, totalPages, maxPage, startPage, currentPages]);

  return useMemo(() => ({ files, scannedAll }), [files, scannedAll]);
}
