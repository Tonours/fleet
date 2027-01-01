import { useCallback, useLayoutEffect, useRef, useState } from 'react';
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
};

/**
 * Reads the files changed since a previously read commit (`since`) on demand via `desktop-personal`.
 * Resets on commit, `since`, or base change, ignores late replies after a reset or while paused, and
 * keeps already-loaded pages visible if a subsequent page request fails.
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
    const baseMoved = !!baseRef.current && !!detailBase && baseRef.current !== detailBase;
    if (!moved && !baseMoved) {
      if (detailBase) baseRef.current = detailBase;
      return;
    }
    keyRef.current = { head: pr.head, since };
    baseRef.current = detailBase;
    generation.current++;
    busyRef.current = false;
    setState(initialState);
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
      const nextPage = page ?? (current.files.length > 0 ? Math.floor(current.files.length / 20) + 1 : 1);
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
          setState({ ...initialState, status: 'gone', at: result.at ?? '', base: result.base });
          return;
        }
        if (result.state === 'changed') {
          setState({ ...initialState, status: 'changed' });
          return;
        }
        if (result.state === 'refused') {
          setState({ ...initialState, status: 'refused' });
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
        setState({
          status: 'ok',
          busy: false,
          files,
          total: Math.max(files.length, result.total),
          more: result.more && files.length < 3000,
          rewritten: !!result.rewritten,
          truncated: !!result.truncated,
          at: result.at ?? '',
          base: result.base ?? expectedBase,
        });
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
    return load(current.files.length > 0 ? Math.floor(current.files.length / 20) + 1 : 1);
  }, [load]);

  const sameKey = keyRef.current.head === pr.head && keyRef.current.since === since;
  const activeState = sameKey ? state : initialState;

  return {
    ...activeState,
    stale,
    valid,
    load,
    retry,
  };
}
