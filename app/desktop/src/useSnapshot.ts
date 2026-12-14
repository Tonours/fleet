import type { Cursor } from './desktop';
import { useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { invoke } from '@tauri-apps/api/core';
import { failureOf, type Failure, type Snapshot, type Target } from './board';

interface Reading {
  board: Snapshot | null;
  error: Failure | null;
}

const empty: Reading = { board: null, error: null };

export function useSnapshot() {
  const [target, setTarget] = useState<Target>('local');
  const [privateDenied, setPrivateDenied] = useState(false);
  const [generation, bump] = useState(0);
  const [reading, setReading] = useState(empty);
  const [loading, setLoading] = useState(true);
  const context = useRef<{ cursor?: Cursor; threads?: string[] }>({});
  const feed = useRef<HTMLElement>(null);
  const denyPrivate = useRef<() => void>(() => {});
  const stop = useRef<(reason: Failure) => void>(() => {});
  const refresh = useRef<() => void>(() => {});

  useLayoutEffect(() => {
    const main = feed.current!;
    context.current = {};
    main.scrollTop = 0;
    setReading(empty);
    setPrivateDenied(false);
    let active = true;
    let pending = false;
    let revision = 0;
    let timer: ReturnType<typeof setTimeout>;
    let delay = 5000;
    let lastFailure: 'busy' | 'connection' | null = null;

    async function read(manual = false) {
      if (pending) return;
      if (manual) lastFailure = null;
      clearTimeout(timer);
      const sequence = revision;
      pending = true;
      setLoading(true);

      let next: Snapshot | null = null;
      let error: Failure | null = null;
      try {
        next = await invoke<Snapshot>('snapshot', { target, ...context.current });
      } catch (reason) {
        error = failureOf(reason);
      }
      if (!active || sequence !== revision) return;

      const terminal = error === 'refused' || error === 'incompatible';
      // A wrapped status or a reordered board can move the first visible
      // block. Commit between measurements so user input cannot interleave.
      const top = main.getBoundingClientRect().top;
      const columnAnchors = main.querySelectorAll(
        '[data-part=workspace] > :not([hidden]) [data-part=feed-column] > [data-anchor]',
      );
      const candidates = columnAnchors.length
        ? Array.from(columnAnchors)
        : Array.from(
            main.querySelectorAll(
              ':scope > :not([data-part=workspace]), [data-part=workspace] > :not([hidden]) > [data-anchor]',
            ),
          );
      const anchor =
        main.scrollTop > 0
          ? candidates.find((el) => el.getBoundingClientRect().bottom > top)
          : undefined;
      const offset = anchor?.getBoundingClientRect().top;
      if (next && main.querySelector('[data-part=empty] button:focus')) main.focus({ preventScroll: true });
      if (terminal || (next && !next.desktop)) context.current = {};
      flushSync(() => {
        if (next?.desktop?.feed.reset) bump((n) => n + 1);
        setReading((previous) => ({ board: terminal ? null : (next ?? previous.board), error }));
        setLoading(false);
      });
      if (anchor?.isConnected && offset !== undefined) {
        main.scrollTop += anchor.getBoundingClientRect().top - offset;
      }
      pending = false;

      if (terminal) return;
      if (error) {
        const kind = error === 'unavailable' ? 'busy' : 'connection';
        const initial = kind === 'busy' ? 1000 : 10000;
        delay = kind === lastFailure ? Math.min(delay * 2, 30000) : initial;
        lastFailure = kind;
      } else {
        delay = 5000;
        lastFailure = null;
      }
      timer = setTimeout(read, delay);
    }

    denyPrivate.current = () => {
      if (active) setPrivateDenied(true);
    };
    stop.current = (reason) => {
      revision++;
      clearTimeout(timer);
      pending = false;
      context.current = {};
      setLoading(false);
      setReading({ board: null, error: reason });
    };
    refresh.current = () => void read(true);
    void read();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [target]);

  // The manifest describes the daemon. A caller allowed to read the board
  // may still be refused private operations. Stay read-only for this connection.
  const { board, error } = reading;
  return {
    context,
    generation,
    stop: stop.current,
    board:
      privateDenied && board?.desktop
        ? {
            ...board,
            desktop: {
              ...board.desktop,
              dialogue: false,
              agentDialogue: false,
              agentSend: false,
              advice: false,
              approveAdvice: false,
              decisions: false,
              planning: false,
              proofs: false,
              personalDetail: false,
              reviewRequest: false,
            },
          }
        : board,
    error,
    denyPrivate: denyPrivate.current,
    target,
    setTarget,
    loading,
    feed,
    retry: () => refresh.current(),
  };
}
