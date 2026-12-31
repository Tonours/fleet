import { useLayoutEffect, useRef, useState } from 'react';
import { covered, useBack } from './back';
import { failureOf, failures, unsent } from './board';

type Row = { reference: string };

const erased = ' La liste est effacée.';

export const ended = {
  lost: 'Fleet a redémarré ou la connexion a changé.' + erased,
  unread: 'Réponse de Fleet illisible.' + erased,
};

/** Nothing is erased where nothing had been read. */
const told = (reason: string | undefined, had: boolean) => (had ? reason : reason?.replace(erased, ''));

/**
 * One private list read page by page, then one exact row. Only a gesture reads: the caller
 * asks, this keeps the latest answer. Whatever breaks the traversal erases it, and nothing
 * replaces it without a new gesture.
 */
export function useTraversal<List extends { rows: Row[] }, Selection extends { row: Row }>(
  /** The daemon run and the link it was read through, or null while the link is down. */
  connection: string | null,
  first: () => void,
  /** On a page, whether a gesture led there. One that comes back by itself reads nothing: its owner does. */
  page?: { asks: boolean },
) {
  const asks = page?.asks ?? true;
  const [list, setList] = useState<List>();
  const [exact, setExact] = useState<Selection>();
  const [end, setEnd] = useState(asks ? undefined : told(ended.lost, false));
  const [note, setNote] = useState<string>();
  /** When the gesture was made whose answer is awaited. */
  const [asked, wait] = useState<number>();
  const busy = asked !== undefined;
  const [seen, setSeen] = useState(connection);
  const body = useRef<HTMLDivElement>(null);
  /** The gesture whose answer is awaited. Aborted, nothing waits for it any more. */
  const request = useRef(new AbortController());
  const focus = useRef<string>(undefined);
  /** Where a row was on the screen when its detail took the place of the list. */
  const stood = useRef<number>(undefined);
  const rowOf = (reference: string) => `[data-reference="${reference}"]`;

  function erase(reason?: string) {
    setList(undefined);
    setExact(undefined);
    setNote(undefined);
    wait(undefined);
    setEnd(told(reason, !!list));
  }
  // Erased in the same render: no frame shows the rows of another daemon run.
  if (seen !== connection) {
    setSeen(connection);
    erase(ended.lost);
  }
  // A read belongs to the run and the window that asked for it.
  useLayoutEffect(() => () => request.current.abort(), [connection]);

  /** The answer to the latest gesture, or nothing once another one or an erasure took over. */
  async function ask<T>(read: (signal: AbortSignal) => Promise<T>): Promise<T | undefined> {
    request.current.abort();
    const { signal } = (request.current = new AbortController());
    const dropped = new Promise<undefined>((done) => signal.addEventListener('abort', () => done(undefined)));
    wait(Date.now());
    setNote(undefined);
    try {
      const reply = await Promise.race([read(signal), dropped]);
      if (!signal.aborted) return reply;
    } catch (error) {
      if (signal.aborted) return undefined;
      const kept = unsent(error);
      if (kept && list) hold(kept);
      else erase(kept ?? `${error === 'rejected' ? 'Lecture refusée par Fleet' : failures[failureOf(error)]}.${erased}`);
    }
    return undefined;
  }

  /** Keep what is shown, and say why the last gesture changed nothing. */
  function hold(reason: string) {
    setNote(reason);
    wait(undefined);
  }

  function open(page: List) {
    stood.current = undefined;
    setList(page);
    wait(undefined);
    setEnd(undefined);
  }

  function extend(from: List, page: List) {
    focus.current = rowOf(page.rows[0].reference);
    open({ ...page, rows: [...from.rows, ...page.rows] });
  }

  function show(selection: Selection) {
    if (page && covered()) return wait(undefined);
    focus.current = '[data-part=exact]';
    stood.current = body.current?.querySelector(rowOf(selection.row.reference))?.getBoundingClientRect().top;
    setExact(selection);
    wait(undefined);
  }

  function back() {
    if (exact) focus.current = rowOf(exact.row.reference);
    setExact(undefined);
  }
  useBack(!!exact, back);

  // Opening the window is the gesture that asks for the first page.
  useLayoutEffect(() => {
    if (asks) first();
  }, []);
  useLayoutEffect(() => {
    if (end && !page) focus.current = '[data-part=reload]';
  }, [end]);
  useLayoutEffect(() => {
    if (!focus.current) return;
    const root = body.current?.closest<HTMLElement>('[role=dialog], section');
    const target = root?.querySelector<HTMLElement>(focus.current);
    focus.current = undefined;
    const at = document.activeElement;
    /** On a page its owner can be somewhere else by then. */
    if (page && root && !at?.contains(root) && !root.contains(at)) {
      stood.current = undefined;
      return;
    }
    target?.focus();
    const scroller = root?.closest('.scroller');
    if (exact || stood.current === undefined || !target || !scroller) return;
    scroller.scrollTop += target.getBoundingClientRect().top - stood.current;
    stood.current = undefined;
  });

  /** It ended with the link or the daemon it was read through: nothing went wrong with the reading itself. */
  const lost = !!end && ended.lost.startsWith(end);

  return { list, exact, end, lost, note, busy, asked, body, erase, ask, hold, open, extend, show, back };
}
