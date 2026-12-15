import { usePoll } from './pollClock';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { Disclosure } from '#components/disclosure';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dateLabel } from './board';
import type { Cursor, Desktop, Scope, Space } from './desktop';
import { exchange, type Return, type WireSpace } from './dialogue';

type Saved = Return & { cursor: Cursor; read?: boolean };

const wireSpace = (space: Space): WireSpace => (space === 'chief' ? 'feed' : space);

/**
 * Collapsed return recap for the Fleet home view (ADR-0047):
 * - Wire-compatible with older daemons (`space: 'feed'`),
 * - Explicit-click-only `Lu` acknowledgement (typing or scrolling in the Chief
 *   chat never silently dismisses an unread recap).
 */
export function useReturn(scope: Scope, space: Space) {
  const poll = usePoll(space === 'chief');
  const [visit, setVisit] = useState(0);
  const [retries, again] = useState(0);
  const [returning, setReturning] = useState<Desktop>();
  const [preview, setPreview] = useState<Saved>();
  const [problem, setProblem] = useState(false);
  const positions = useRef(new Map<WireSpace, Saved>());
  const pending = useRef(new Set<WireSpace>());
  const alive = useRef(true);
  const here = useRef<WireSpace>(wireSpace(space));
  const current = useRef({ ...scope, retry: () => {} });
  current.current = { ...scope, retry: () => again((n) => n + 1) };
  const mapped = wireSpace(space);
  const waiting = returning === scope.board.desktop;
  const enabled = scope.board.desktop.dialogue && !scope.disabled;

  useEffect(() => {
    alive.current = true;
    function enter() {
      if (document.visibilityState === 'visible') {
        setVisit((v) => v + 1);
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
    here.current = mapped;
    if (mapped !== 'feed') setPreview((p) => (p?.read ? { ...p, summary: null, read: false } : p));
  }, [mapped]);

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
    const saved = positions.current.get(mapped);
    if (mapped === 'feed' && saved?.summary) return;
    let active = true;
    exchange(current.current, 'read', { cursor, space: mapped, mark: false })
      .then((result) => {
        if (!active || pending.current.has(mapped)) return;
        const reading = { ...result, cursor };
        positions.current.set(mapped, reading);
        if (mapped === 'feed') {
          setProblem(false);
          setPreview((p) =>
            p?.read && !reading.summary ? { ...reading, summary: p.summary, read: true } : reading,
          );
        }
      })
      .catch((error) => {
        if (active && error !== 'refused' && mapped === 'feed') setProblem(true);
      });
    return () => {
      active = false;
    };
  }, [enabled, mapped, visit, waiting, retries]);

  function acknowledge() {
    const saved = positions.current.get(mapped);
    if (!enabled || scope.board.paused || !saved || (saved.from === saved.cursor.seq && !saved.summary))
      return;
    if (pending.current.has(mapped)) return;
    pending.current.add(mapped);
    exchange(scope, 'read', { cursor: saved.cursor, space: mapped, mark: true, from: saved.from })
      .then((result) => {
        if (!alive.current) return;
        const done = { ...saved, from: saved.cursor.seq, summary: null, archive: result.archive };
        positions.current.set(mapped, done);
        if (mapped === 'feed') {
          setPreview({ ...done, summary: saved.summary, read: true });
          setProblem(false);
        }
      })
      .catch((error) => {
        if (!alive.current || error === 'refused') return;
        positions.current.delete(mapped);
        if (mapped === 'feed') setProblem(true);
      })
      .finally(() => {
        pending.current.delete(mapped);
      });
  }

  const read = !!preview?.read;
  const archive = preview?.archive ?? [];
  const hasContent = problem || !!preview?.summary || archive.length > 0;
  const recap = hasContent ? (
    <div
      data-part={problem ? 'return-error' : preview?.summary ? 'return' : 'recaps-bar'}
      className="mb-3 rounded-xl px-2.5 py-1.5 hover:bg-surface-subtle short:mb-1 short:py-0.5"
    >
      <div className="flex flex-wrap items-center gap-2">
        <div className="min-w-0 flex-1">
          <Disclosure
            className="border-0 py-0"
            summary={
              problem
                ? 'Depuis ton retour · Reprise à vérifier'
                : preview?.summary
                  ? `Depuis ton retour · ${preview.summary.replace(/^Depuis ta dernière lecture,\s*/i, '')}`
                  : `Reprises précédentes (${archive.length})`
            }
          >
            <div className="space-y-1.5 pt-2 text-[0.8125rem]/5 text-muted-foreground">
              {preview?.summary && <p className="m-0 text-foreground">{preview.summary}</p>}
              {problem && (
                <StatusLabel as="p" tone="warning" role="status">
                  Reprise à vérifier.
                </StatusLabel>
              )}
              {archive.length > 0 && (
                <div data-part="recaps" className="space-y-1 border-t border-border pt-2">
                  <p className="m-0 text-xs font-medium text-muted-foreground">Reprises précédentes</p>
                  {archive.map((item, i) => (
                    <p key={i} className="m-0 text-xs/5">
                      <time>{dateLabel(item.at, poll.at)}</time> · {item.text}
                    </p>
                  ))}
                </div>
              )}
            </div>
          </Disclosure>
        </div>
        {problem ? (
          <Button variant="ghost" className="h-7 px-2.5 text-xs" onClick={() => again((n) => n + 1)}>
            Recharger
          </Button>
        ) : preview?.summary ? (
          <div className="grid shrink-0 items-center justify-items-end *:[grid-area:1/1]">
            <Button
              data-action="read"
              variant="ghost"
              className={cn('h-7 px-2.5 text-xs', read && 'invisible')}
              disabled={!enabled || scope.board.paused}
              onClick={acknowledge}
            >
              Lu
            </Button>
            <span aria-live="polite" className={cn('text-xs text-muted-foreground', !read && 'invisible')}>
              Marqué comme lu
            </span>
          </div>
        ) : null}
      </div>
    </div>
  ) : null;

  return { summary: recap, archive: null };
}
