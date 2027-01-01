import { createClock } from './pollClock';
import { holdTracking, trackingPlace } from './ReviewTracking';
import type { Cursor } from './desktop';
import { clearing, leads } from './inView';
import { useMemo, useCallback, useLayoutEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { drawWithFirstDecision } from './firstDecision';
import { invoke } from '@tauri-apps/api/core';
import { failureOf, type Failure, type Snapshot, type Target } from './board';
import { onReturn } from './phone';
import { presses } from './presses';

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
  const [old, setOld] = useState(false);
  const context = useRef<{ cursor?: Cursor; threads?: string[] }>({});
  const feed = useRef<HTMLElement>(null);
  const actions = useMemo(() => ({
    denyPrivate: () => {},
    stop: (_reason: Failure) => {},
    refresh: async () => {},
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
    let readAt = Date.now();
    let slow: ReturnType<typeof setTimeout>;
    const asked = presses();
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
      if (next) readAt = Date.now();
      clearTimeout(slow);
      setOld(false);

      const terminal = error === 'refused' || error === 'incompatible' || error === 'invalidated';
      // Local dates can change at midnight or when the system timezone changes.
      const payload = next && JSON.stringify({ ...next, at: [new Date(next.at).toDateString(), Intl.DateTimeFormat().resolvedOptions().timeZone] });
      const unchanged = next && payload === fingerprint && !next.desktop?.feed.reset && !lastFailure && !asked.some;
      if (next && unchanged && main.scrollTop === 0) {
        clock.publish(next.at);
        pending = false;
        if (!document.hidden) timer = setTimeout(read, 5000);
        return;
      }
      fingerprint = payload ?? undefined;
      // A wrapped status or a reordered board can move the first visible
      // block. Commit between measurements so user input cannot interleave.
      const top = clearing(main).top;
      const columnAnchors = main.querySelectorAll(
        '[data-part=workspace] > :not([hidden]) [data-part=feed-column] > [data-anchor], ' +
          '[data-part=workspace] > :not([hidden]) [data-part=reviews-desk]:not([hidden]) button[data-pull]',
      );
      const candidates = columnAnchors.length
        ? Array.from(columnAnchors)
        : Array.from(
            main.querySelectorAll(
              '[data-part=board] > *, [data-part=workspace] > :not([hidden]) > [data-anchor]',
            ),
          );
      const anchor = main.scrollTop > 0
        ? candidates.find((el) => el.getBoundingClientRect().bottom > top)
        : undefined;
      const offset = anchor?.getBoundingClientRect().top;
      const dayPane = document.querySelector<HTMLElement>('#day-pane [data-part=day]');
      const dayView = dayPane ? clearing(dayPane) : undefined;
      const dayHeld = !!dayPane?.hasAttribute('data-hand');
      const dayTargets = dayPane && dayPane.scrollTop > 0
        ? Array.from(
            dayPane.querySelectorAll<HTMLElement>(
              dayHeld
                ? '[data-part=works] button.work, [data-part=requests] [data-pull]'
                : '[data-part=top] .choice-row, [data-part=top] textarea, [data-part=top] input, [data-part=works] button.work, [data-part=requests] [data-pull]',
            ),
          )
        : [];
      const dayBlocks = dayPane && dayPane.scrollTop > 0
        ? Array.from(
            dayPane.querySelectorAll<HTMLElement>(
              dayHeld
                ? '[data-part=works] button.work, [data-part=requests] [data-pull]'
                : '[data-part=top], [data-part=works] button.work, [data-part=requests] [data-pull]',
            ),
          )
        : [];
      const inDayView = (el: HTMLElement) => {
        if (!dayView) return false;
        const r = el.getBoundingClientRect();
        return r.bottom > dayView.top && r.top < dayView.bottom && (!el.matches('textarea') || leads(el, dayView.bottom));
      };
      const dayAnchor =
        [...dayTargets].reverse().find((el) => el.matches(':hover')) ??
        dayTargets.find((el) => el.matches(':focus, :focus-within') && inDayView(el)) ??
        dayBlocks.find((el) => !!dayView && el.getBoundingClientRect().bottom > dayView.top);
      const dayOffset = dayAnchor?.getBoundingClientRect().top;
      const tracking = trackingPlace(main);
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
        const scope = { target, board: { ...next, desktop: next.desktop }, disabled: false, lost: null, denyPrivate, stop };
        drawWithFirstDecision(scope, () => flushSync(commit));
      } else if (anchor || dayAnchor || next) flushSync(commit);
      else commit();
      if (tracking !== undefined) holdTracking(main, tracking);
      else if (anchor?.isConnected && offset !== undefined) {
        main.scrollTop += anchor.getBoundingClientRect().top - offset;
      }
      if (dayPane && dayAnchor?.isConnected && dayOffset !== undefined) {
        dayPane.scrollTop += dayAnchor.getBoundingClientRect().top - dayOffset;
      }
      pending = false;
      asked.end();

      if (terminal) { stopped = true; return; }
      if (error) {
        const kind = error === 'unavailable' || error === 'locked' ? 'busy' : 'connection';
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
      asked.end();
    };
    actions.refresh = () => {
      const over = asked.wait();
      void read(true);
      return over;
    };
    function visibility() {
      clearTimeout(timer);
      if (!document.hidden) void read();
    }
    const awake = onReturn(() => {
      revision++;
      pending = false;
      clearTimeout(slow);
      if (Date.now() - readAt > 60000) slow = setTimeout(() => setOld(true), 300);
      void read();
    });
    document.addEventListener('visibilitychange', visibility);
    void read();
    return () => {
      awake?.();
      document.removeEventListener('visibilitychange', visibility);
      active = false;
      main.scrollTop = 0;
      actions.stop = () => {};
      actions.refresh = async () => {};
      asked.end();
      clearTimeout(timer);
      clearTimeout(slow);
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
              agentChange: false,
              agentSend: false,
              advice: false,
              approveAdvice: false,
              chiefFresh: false,
              chiefStop: false,
              skills: false,
              decisions: false,
              planning: false,
              proofs: false,
              personalDetail: false,
              checkLog: false,
              reviewRequest: false,
              attention: false,
              access: false,
              blockages: false,
              orders: false,
              lines: false,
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
    /** Another source starts with nothing of the last one. */
    setTarget: useCallback((to: Target) => {
      if (to !== target) setReading(empty);
      setTarget(to);
    }, [target]),
    loading,
    /** Read before the phone slept: the next reading is late. */
    old,
    feed,
    retry: useCallback(() => actions.refresh(), [actions]),
  };
}
