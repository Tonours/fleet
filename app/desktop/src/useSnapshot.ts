import { createClock } from './pollClock';
import { anchorTranscript, rememberTranscriptTop } from './transcriptAnchor';
import type { Cursor } from './desktop';
import { useMemo, useCallback, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { drawWithFirstDecision } from './firstDecision';
import { invoke } from '@tauri-apps/api/core';
import { failureOf, type Failure, type Snapshot, type Target } from './board';

interface Reading {
  board: Snapshot | null;
  error: Failure | null;
}

const empty: Reading = { board: null, error: null };

declare global {
  interface Window {
    /** The read of this computer that `first-read.js` started before this code was loaded. */
    firstRead?: Promise<Snapshot>;
  }
}

/** The blocks of the open review. Its title and status sit above them and can change height. */
export function reviewPassages(main: HTMLElement) {
  return [
    ...main.querySelectorAll<HTMLElement>(
      '[data-part=workspace] > :not([hidden]) [data-part=review-detail] [data-anchor]',
    ),
  ].filter((el) => el.getClientRects().length > 0);
}

/** Taken even when it is of no use: an old reading must not come back later. */
function takeFirstRead() {
  const started = window.firstRead;
  delete window.firstRead;
  return started;
}

export function useSnapshot() {
  const [target, setTarget] = useState<Target>('local');
  const clock = useMemo(createClock, [target]);
  const [privateDenied, setPrivateDenied] = useState(false);
  const [generation, bump] = useState(0);
  const [reading, setReading] = useState(empty);
  const [loading, setLoading] = useState(true);
  const context = useRef<{ cursor?: Cursor; threads?: string[] }>({});
  const feed = useRef<HTMLElement>(null);
  const actions = useMemo(() => ({
    denyPrivate: () => {},
    stop: (_reason: Failure) => {},
    refresh: () => {},
  }), [target]);

  useLayoutEffect(() => {
    const main = feed.current!;
    context.current = {};
    setReading(empty);
    setPrivateDenied(false);
    setLoading(true);
    let stopped = false;
    let fingerprint: string | undefined;
    let active = true;
    let pending = false;
    let revision = 0;
    let timer: ReturnType<typeof setTimeout>;
    let delay = 5000;
    let lastFailure: 'busy' | 'connection' | null = null;
    const started = takeFirstRead();
    let drawn = false;
    let first = target === 'local' && !document.hidden ? started : undefined;

    async function read(manual = false) {
      if (pending) {
        // A return to the window can join an already running read.
        if (manual) {
          fingerprint = undefined;
          lastFailure = null;
          setLoading(true);
        }
        return;
      }
      if (!manual && (stopped || document.hidden)) return;
      if (manual) {
        stopped = false;
        lastFailure = null;
      }
      clearTimeout(timer);
      const sequence = revision;
      pending = true;
      if (manual) setLoading(true);

      let next: Snapshot | null = null;
      let error: Failure | null = null;
      try {
        const reading = first ?? invoke<Snapshot>('snapshot', { target, ...context.current });
        first = undefined;
        next = await reading;
      } catch (reason) {
        error = failureOf(reason);
      }
      if (!active || sequence !== revision) return;

      const terminal = error === 'refused' || error === 'incompatible';
      // Local dates can change at midnight or when the system timezone changes.
      const payload = next && JSON.stringify({ ...next, at: [new Date(next.at).toDateString(), Intl.DateTimeFormat().resolvedOptions().timeZone] });
      const unchanged = next && payload === fingerprint && !next.desktop?.feed.reset && !lastFailure && !manual;
      if (next && unchanged && main.scrollTop === 0) {
        clock.publish(next.at);
        pending = false;
        if (!document.hidden) timer = setTimeout(read, 5000);
        return;
      }
      fingerprint = payload ?? undefined;
      // A wrapped status or a reordered board can move the first visible
      // block. Commit between measurements so user input cannot interleave.
      const top = main.getBoundingClientRect().top;
      const columnAnchors = main.querySelectorAll(
        '[data-part=workspace] > :not([hidden]) [data-part=feed-column] > [data-anchor]',
      );
      const passages = reviewPassages(main);
      const blocks = passages.length
        ? passages
        : main.querySelectorAll(':scope > :not([data-part=workspace]), [data-part=workspace] > :not([hidden]) > [data-anchor]');
      const candidates = Array.from<Element>(columnAnchors.length ? columnAnchors : blocks);
      // A returning decision can shrink to a placeholder before its detail arrives.
      // Settle any private resize still awaiting its observer, then capture
      // the transcript before scrollTop is clamped by the new board.
      const transcript = next && !unchanged && main.scrollTop > 0
        ? main.querySelector<HTMLElement>('[data-part=workspace] > :not([hidden]) [data-part=transcript]')
        : null;
      if (transcript) anchorTranscript(transcript, main);
      const bounds = transcript?.getBoundingClientRect();
      const anchor = bounds && bounds.top <= top && bounds.bottom > top
        ? transcript
        : main.scrollTop > 0
          ? candidates.find((el) => el.getBoundingClientRect().bottom > top)
          : undefined;
      const offset = anchor?.getBoundingClientRect().top;
      if (next && main.querySelector('[data-part=empty] button:focus')) main.focus({ preventScroll: true });
      if (terminal || (next && !next.desktop)) context.current = {};
      const commit = () => {
        if (next) clock.publish(next.at);
        // The last-hour filter can remove a row even on a clock-only poll.
        if (unchanged) return;
        if (next?.desktop?.feed.reset) bump((n) => n + 1);
        setReading((previous) => ({ board: terminal ? null : (next ?? previous.board), error }));
        setLoading(false);
      };
      if (next?.desktop && !drawn) {
        drawn = true;
        const { denyPrivate, stop } = actions;
        const scope = { target, board: { ...next, desktop: next.desktop }, disabled: false, denyPrivate, stop };
        drawWithFirstDecision(scope, () => flushSync(commit));
      } else if (anchor || next) flushSync(commit);
      else commit();
      if (anchor?.isConnected && offset !== undefined) {
        main.scrollTop += anchor.getBoundingClientRect().top - offset;
      }
      // flushSync includes layout updates such as clearing a detail error.
      // The observer must compensate only changes after this final layout.
      if (transcript?.isConnected) rememberTranscriptTop(transcript, main);
      pending = false;

      if (terminal) { stopped = true; return; }
      if (error) {
        const kind = error === 'unavailable' ? 'busy' : 'connection';
        const initial = kind === 'busy' ? 1000 : 10000;
        delay = kind === lastFailure ? Math.min(delay * 2, 30000) : initial;
        lastFailure = kind;
      } else {
        delay = 5000;
        lastFailure = null;
      }
      if (!document.hidden) timer = setTimeout(read, delay);
    }

    actions.denyPrivate = () => {
      if (active) setPrivateDenied(true);
    };
    actions.stop = (reason) => {
      stopped = true;
      fingerprint = undefined;
      revision++;
      clearTimeout(timer);
      pending = false;
      context.current = {};
      setLoading(false);
      setReading({ board: null, error: reason });
    };
    actions.refresh = () => void read(true);
    function visibility() {
      clearTimeout(timer);
      if (!document.hidden) void read();
    }
    document.addEventListener('visibilitychange', visibility);
    void read();
    return () => {
      document.removeEventListener('visibilitychange', visibility);
      active = false;
      main.scrollTop = 0;
      actions.stop = actions.refresh = () => {};
      clearTimeout(timer);
    };
  }, [target, clock, actions]);

  // The manifest describes the daemon. A caller allowed to read the board
  // may still be refused private operations. Stay read-only for this connection.
  const { board, error } = reading;
  const visible = useMemo(() =>
      privateDenied && board?.desktop
        ? {
            ...board,
            desktop: {
              ...board.desktop,
              dialogue: false,
              agentDialogue: false,
              agentStream: false,
              agentSend: false,
              advice: false,
              approveAdvice: false,
              chiefFresh: false,
              decisions: false,
              planning: false,
              proofs: false,
              personalDetail: false,
              reviewRequest: false,
              attention: false,
              access: false,
              blockages: false,
            },
          }
        : board, [privateDenied, board]);
  return {
    clock,
    context,
    generation,
    stop: useCallback((reason: Failure) => actions.stop(reason), [actions]),
    board: visible,
    error,
    denyPrivate: useCallback(() => actions.denyPrivate(), [actions]),
    target,
    setTarget,
    loading,
    feed,
    retry: useCallback(() => actions.refresh(), [actions]),
  };
}
