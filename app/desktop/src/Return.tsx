import { useEffect, useRef, useState, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { exchange, stamp, type Return } from './dialogue';
import type { Scope, Space, Cursor } from './desktop';

type Preview = Return & { cursor: Cursor };

// Freeze each return at the snapshot that prompted it. Background refresh never marks a read.
export function useReturn(
  scope: Scope & { retry: () => void },
  space: Space,
  main: RefObject<HTMLElement | null>,
) {
  const [preview, setPreview] = useState<Preview>();
  const [problem, setProblem] = useState(false);
  const [returning, setReturning] = useState<Scope['board']['desktop']>();
  const waiting = returning === scope.board.desktop;
  const [visit, again] = useState(0);
  const positions = useRef(new Map<Space, Preview>());
  const pending = useRef(new Set<Space>());
  const alive = useRef(false);
  const current = useRef(scope);
  current.current = scope;
  const enabled = scope.board.desktop.dialogue && !scope.disabled;
  useEffect(() => {
    alive.current = true;
    function enter() {
      if (!document.hidden && current.current.board.desktop.dialogue) {
        setReturning(current.current.board.desktop);
        current.current.retry();
      }
    }
    window.addEventListener('focus', enter);
    document.addEventListener('visibilitychange', enter);
    return () => {
      alive.current = false;
      window.removeEventListener('focus', enter);
      document.removeEventListener('visibilitychange', enter);
    };
  }, []);
  useEffect(() => {
    if (!enabled) {
      if (!current.current.board.desktop.dialogue) {
        positions.current.clear();
        setPreview(undefined);
      }
      return;
    }
    if (waiting) return;
    const { cursor } = current.current.board.desktop.feed;
    const saved = positions.current.get(space);
    if (space === 'feed' && saved?.summary) return;
    let active = true;
    exchange(current.current, 'read', { cursor, space, mark: false })
      .then((result) => {
        if (!active) return;
        if (pending.current.has(space)) return;
        const reading = { ...result, cursor };
        positions.current.set(space, reading);
        if (space === 'feed') {
          setProblem(false);
          setPreview(reading);
        }
      })
      .catch((error) => {
        if (active && error !== 'refused' && space === 'feed') setProblem(true);
      });
    return () => {
      active = false;
    };
  }, [enabled, space, visit, waiting]);

  function acknowledge() {
    const saved = positions.current.get(space);
    if (
      !enabled ||
      scope.board.paused ||
      !saved ||
      (saved.from === saved.cursor.seq && !saved.summary) ||
      pending.current.has(space)
    )
      return;
    pending.current.add(space);
    exchange(scope, 'read', { cursor: saved.cursor, space, mark: true, from: saved.from })
      .then((result) => {
        if (!alive.current) return;
        const done = { ...saved, from: saved.cursor.seq, summary: null, archive: result.archive };
        positions.current.set(space, done);
        if (space === 'feed') {
          const el = main.current;
          const anchor = el?.querySelector<HTMLElement>('[aria-label="Fil"]:not([hidden]) > [data-anchor]');
          const y = anchor?.getBoundingClientRect().top;
          if (el?.querySelector('.welcome button:focus')) el.focus({ preventScroll: true });
          flushSync(() => {
            setPreview(done);
            setProblem(false);
          });
          if (el && anchor && y !== undefined && el.scrollTop > 0)
            el.scrollTop += anchor.getBoundingClientRect().top - y;
        }
      })
      .catch((error) => {
        if (!alive.current || error === 'refused') return;
        positions.current.delete(space);
        if (space === 'feed') setProblem(true);
      })
      .finally(() => pending.current.delete(space));
  }
  useEffect(() => {
    const el = main.current;
    function key(e: KeyboardEvent) {
      if (e.target instanceof HTMLElement && e.target.closest('input,textarea,select,dialog')) return;
      if (['j', 'k', 'PageDown', 'PageUp', 'ArrowDown', 'ArrowUp', 'End', 'Home'].includes(e.key))
        acknowledge();
    }
    function click(e: Event) {
      if (e.target instanceof HTMLElement && !e.target.closest('.recaps,dialog,.return-error')) acknowledge();
    }
    if (!enabled) return;
    el?.addEventListener('click', click, true);
    el?.addEventListener('wheel', acknowledge);
    el?.addEventListener('touchmove', acknowledge);
    document.addEventListener('keydown', key);
    return () => {
      el?.removeEventListener('click', click, true);
      el?.removeEventListener('wheel', acknowledge);
      el?.removeEventListener('touchmove', acknowledge);
      document.removeEventListener('keydown', key);
    };
  });

  const summary = problem ? (
    <p role="status" className="return-error">
      Reprise à vérifier. <button onClick={() => again((n) => n + 1)}>Recharger</button>
    </p>
  ) : (
    preview?.summary && (
      <div data-part="return" className="welcome">
        <p>{preview.summary}</p>
        <button disabled={!enabled || scope.board.paused} onClick={acknowledge}>
          Lu
        </button>
      </div>
    )
  );
  const archive = preview?.archive.length ? (
    <details data-part="recaps" className="recaps">
      <summary>Reprises précédentes</summary>
      {preview.archive.map((item, i) => (
        <p key={i}>
          <time>{stamp(item.at)}</time> · {item.text}
        </p>
      ))}
    </details>
  ) : null;
  return { summary, archive };
}
