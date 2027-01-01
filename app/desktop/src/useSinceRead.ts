import { useCallback, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { Personal, Scope } from './desktop';
import { exchange } from './dialogue';
import type { ChangedFile } from './pull';
import { isCommitSha } from './readHeads';

export type SinceReadStatus = 'idle' | 'ok' | 'gone' | 'changed' | 'refused' | 'unavailable' | 'failed';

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
  /** True when the PR base moved while keeping the previous list visible until its replacement arrives. */
  baseStale: boolean;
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
  changeNonce: 0,
};

/**
 * Reads the files changed since a previously read commit (`since`) on demand via `desktop-personal`.
 * Resets on commit or `since` change; when only `detailBase` moves, keeps the previous list visible
 * until its replacement arrives; on `changed`, preserves existing files and signals the caller to
 * re-read detail so a moved base refreshes without falsely reporting a new commit.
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
    setState((was) =>
      was.status === 'idle' && !was.files.length
        ? was
        : { ...was, busy: false, baseStale: true, ...(was.status === 'changed' ? { status: was.files.length ? 'ok' : 'idle' } : {}) },
    );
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
      const nextPage =
        page ?? (current.baseStale || !current.files.length ? 1 : Math.floor(current.files.length / 20) + 1);
      if (nextPage < 1 || nextPage > 150) return;
      const started = generation.current;
      const expectedBase = nextPage === 1 ? detailBase : (current.base ?? detailBase);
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
          setState((was) => ({ ...was, busy: false, status: 'changed', changeNonce: was.changeNonce + 1 }));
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
        const files = nextPage === 1 ? result.files : [...stateRef.current.files, ...result.files];
        const total = Math.max(files.length, result.total);
        const more = result.more && files.length < 3000;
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

  const retry = useCallback(() => {
    const current = stateRef.current;
    return load(current.baseStale || !current.files.length ? 1 : Math.floor(current.files.length / 20) + 1);
  }, [load]);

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
