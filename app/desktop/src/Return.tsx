import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dateLabel } from './board';
import { exchange, type Return } from './dialogue';
import type { Scope, Space, Cursor } from './desktop';
import { behindModal, modalOpen } from './modal';

/** `read` keeps an acknowledged summary in place, so reading on never moves the page. */
type Preview = Return & { cursor: Cursor; read?: boolean };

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
  // `Lu` was pressed: the confirmation removes the summary, even when reading had already sent the mark.
  // It holds what had the focus then, which is not `Lu` where a click does not focus a button.
  const leaving = useRef<Element>(null);
  const here = useRef(space);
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
  useLayoutEffect(() => {
    here.current = space;
    if (space !== 'feed') setPreview((p) => (p?.read ? { ...p, summary: null, read: false } : p));
  }, [space]);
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
          setPreview((p) =>
            p?.read && !reading.summary ? { ...reading, summary: p.summary, read: true } : reading,
          );
        }
      })
      .catch((error) => {
        if (active && error !== 'refused' && space === 'feed') setProblem(true);
      });
    return () => {
      active = false;
    };
  }, [enabled, space, visit, waiting]);

  function acknowledge(leave = false) {
    const saved = positions.current.get(space);
    if (!enabled || scope.board.paused || !saved || (saved.from === saved.cursor.seq && !saved.summary))
      return;
    if (leave) leaving.current = document.activeElement ?? document.body;
    if (pending.current.has(space)) return;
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
          const active = document.activeElement ?? document.body;
          // The column takes the focus, unless it went elsewhere since `Lu` was pressed.
          const free = leaving.current && (active === leaving.current || active === document.body);
          if (here.current === 'feed' && !modalOpen() && (free || active.closest('[data-part=return]')))
            el?.focus({ preventScroll: true });
          const keep = !leaving.current && here.current === 'feed';
          flushSync(() => {
            setPreview(keep ? { ...done, summary: saved.summary, read: true } : done);
            setProblem(false);
          });
          // Give back the height of a removed summary. Near the top the page can only rise by what is left.
          if (el && anchor && y !== undefined && here.current === 'feed')
            el.scrollTop += anchor.getBoundingClientRect().top - y;
        }
      })
      .catch((error) => {
        if (!alive.current || error === 'refused') return;
        positions.current.delete(space);
        if (space === 'feed') setProblem(true);
      })
      .finally(() => {
        pending.current.delete(space);
        if (space === 'feed') leaving.current = null;
      });
  }
  const onRead = useEffectEvent(() => acknowledge());
  useEffect(() => {
    const el = main.current;
    // Reading the column acknowledges. A shortcut, a zoom or a dialog above it does not.
    function reading(e: Event) {
      const { ctrlKey, metaKey, altKey } = e as MouseEvent | KeyboardEvent | TouchEvent;
      return !behindModal(e) && !ctrlKey && !metaKey && !altKey;
    }
    function key(e: KeyboardEvent) {
      if (!reading(e) || e.isComposing) return;
      if (e.target instanceof Element && e.target.closest('input,textarea,select')) {
        if (e.target.matches('input[type=radio],input[type=checkbox]') && ['j', 'k'].includes(e.key.toLowerCase()))
          onRead();
        return;
      }
      if (['j', 'k', 'PageDown', 'PageUp', 'ArrowDown', 'ArrowUp', 'End', 'Home'].includes(e.key))
        onRead();
    }
    function click(e: Event) {
      // The scroller also covers the empty margins beside the column.
      if (!reading(e) || !(e.target instanceof Element) || e.target === el) return;
      // The project rail now occupies the old margin. Its gutters and the
      // workspace padding are still empty space, not an acknowledgement.
      if (e.target.matches('[data-part=workspace]') ||
          (e.target.closest('[data-part=projects]') && !e.target.closest('button'))) return;
      if (
        !e.target.closest(
          '[data-part=recaps],[data-part=return-error],[data-part=requests],[data-action=read]',
        )
      )
        onRead();
    }
    function scroll(e: Event) {
      if (reading(e)) onRead();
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
  }, [enabled, main]);

  const read = !!preview?.read;
  const summary =
    problem || preview?.summary ? (
      <div
        data-part={problem ? 'return-error' : 'return'}
        className="-mx-3 mb-3 flex flex-wrap items-center gap-3 rounded-lg bg-surface-subtle py-2 pr-2 pl-3"
      >
        {/* A narrow base: with large text the button goes under the words before they break up. */}
        <div className="min-w-0 flex-[1_1_7rem]">
          {preview?.summary && <p>{preview.summary}</p>}
          {problem && (
            <StatusLabel as="p" tone="warning" role="status">
              Reprise à vérifier.
            </StatusLabel>
          )}
        </div>
        {problem ? (
          <Button variant="outline" className="ml-auto" onClick={() => again((n) => n + 1)}>
            Recharger
          </Button>
        ) : (
          // Both labels hold the same cell, so the block keeps its size once read.
          <div className="ml-auto grid shrink-0 items-center justify-items-end *:[grid-area:1/1]">
            <Button
              data-action="read"
              variant="outline"
              className={read ? 'invisible' : undefined}
              disabled={!enabled || scope.board.paused}
              onClick={() => acknowledge(true)}
            >
              Lu
            </Button>
            <span aria-live="polite" className={cn('text-xs text-muted-foreground', !read && 'invisible')}>
              Marqué comme lu
            </span>
          </div>
        )}
      </div>
    ) : null;
  const archive = preview?.archive.length ? (
    <Disclosure data-part="recaps" summary="Reprises précédentes">
      {preview.archive.map((item, i) => (
        <p key={i}>
          <time>{dateLabel(item.at, scope.board.at)}</time> · {item.text}
        </p>
      ))}
    </Disclosure>
  ) : null;
  return { summary, archive };
}
