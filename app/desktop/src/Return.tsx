import { useEffect, useRef, useState, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { exchange, stamp, type Return } from './dialogue';
import type { Scope, Space, Cursor } from './desktop';
import { behindModal } from './modal';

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
          if (el?.querySelector('[data-part=return] button:focus')) el.focus({ preventScroll: true });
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
    // Reading the column acknowledges. A shortcut, a zoom or a dialog above it does not.
    function reading(e: Event) {
      const { ctrlKey, metaKey, altKey } = e as MouseEvent | KeyboardEvent | TouchEvent;
      return !behindModal(e) && !ctrlKey && !metaKey && !altKey;
    }
    function key(e: KeyboardEvent) {
      if (!reading(e) || e.isComposing) return;
      if (e.target instanceof Element && e.target.closest('input,textarea,select')) return;
      if (['j', 'k', 'PageDown', 'PageUp', 'ArrowDown', 'ArrowUp', 'End', 'Home'].includes(e.key))
        acknowledge();
    }
    function click(e: Event) {
      // The scroller also covers the empty margins beside the column.
      if (!reading(e) || !(e.target instanceof Element) || e.target === el) return;
      if (!e.target.closest('[data-part=recaps],[data-part=return-error],[data-part=requests]'))
        acknowledge();
    }
    function scroll(e: Event) {
      if (reading(e)) acknowledge();
    }
    if (!enabled) return;
    el?.addEventListener('click', click, true);
    el?.addEventListener('wheel', scroll);
    el?.addEventListener('touchmove', scroll);
    document.addEventListener('keydown', key);
    return () => {
      el?.removeEventListener('click', click, true);
      el?.removeEventListener('wheel', scroll);
      el?.removeEventListener('touchmove', scroll);
      document.removeEventListener('keydown', key);
    };
  });

  const summary = problem ? (
    <StatusLabel as="p" tone="warning" role="status" data-part="return-error">
      Reprise à vérifier.{' '}
      <Button variant="outline" onClick={() => again((n) => n + 1)}>
        Recharger
      </Button>
    </StatusLabel>
  ) : (
    preview?.summary && (
      <div data-part="return" className="welcome">
        <p>{preview.summary}</p>
        <Button variant="outline" disabled={!enabled || scope.board.paused} onClick={acknowledge}>
          Lu
        </Button>
      </div>
    )
  );
  const archive = preview?.archive.length ? (
    <Disclosure data-part="recaps" summary="Reprises précédentes">
      {preview.archive.map((item, i) => (
        <p key={i}>
          <time>{stamp(item.at)}</time> · {item.text}
        </p>
      ))}
    </Disclosure>
  ) : null;
  return { summary, archive };
}
