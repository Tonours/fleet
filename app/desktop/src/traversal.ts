import { useLayoutEffect, useRef, useState } from 'react';
import { useBack } from './back';
import { failureOf, failures, unsent } from './board';

type Row = { reference: string };

export const ended = {
  lost: 'Fleet a redémarré ou la connexion a changé. La liste est effacée.',
  unread: 'Réponse de Fleet illisible. La liste est effacée.',
};

/**
 * One private list read page by page, then one exact row. Only a gesture reads: the caller
 * asks, this keeps the latest answer. Whatever breaks the traversal erases it, and nothing
 * replaces it without a new gesture.
 */
export function useTraversal<List extends { rows: Row[] }, Selection extends { row: Row }>(
  /** The daemon run and the link it was read through, or null while the link is down. */
  connection: string | null,
  first: () => void,
) {
  const [list, setList] = useState<List>();
  const [exact, setExact] = useState<Selection>();
  const [end, setEnd] = useState<string>();
  const [note, setNote] = useState<string>();
  /** When the gesture was made whose answer is awaited. */
  const [asked, wait] = useState<number>();
  const busy = asked !== undefined;
  const [seen, setSeen] = useState(connection);
  const body = useRef<HTMLDivElement>(null);
  /** The gesture whose answer is awaited. Aborted, nothing waits for it any more. */
  const request = useRef(new AbortController());
  const focus = useRef<string>(undefined);

  function erase(reason?: string) {
    setList(undefined);
    setExact(undefined);
    setNote(undefined);
    wait(undefined);
    setEnd(reason);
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
      if (kept) hold(kept);
      else erase(`${error === 'rejected' ? 'Lecture refusée par Fleet' : failures[failureOf(error)]}. La liste est effacée.`);
    }
    return undefined;
  }

  /** Keep what is shown, and say why the last gesture changed nothing. */
  function hold(reason: string) {
    setNote(reason);
    wait(undefined);
  }

  function open(page: List) {
    setList(page);
    wait(undefined);
  }

  function extend(from: List, page: List) {
    focus.current = `[data-reference="${page.rows[0].reference}"]`;
    open({ ...page, rows: [...from.rows, ...page.rows] });
  }

  function show(selection: Selection) {
    focus.current = '[data-part=exact]';
    setExact(selection);
    wait(undefined);
  }

  function back() {
    if (exact) focus.current = `[data-reference="${exact.row.reference}"]`;
    setExact(undefined);
  }
  useBack(!!exact, back);

  // Opening the window is the gesture that asks for the first page.
  useLayoutEffect(() => first(), []);
  useLayoutEffect(() => {
    if (end) focus.current = '[data-part=reload]';
  }, [end]);
  useLayoutEffect(() => {
    if (!focus.current) return;
    const target = body.current
      ?.closest('[role=dialog]')
      ?.querySelector<HTMLElement>(focus.current);
    focus.current = undefined;
    target?.focus();
  });

  return { list, exact, end, note, busy, asked, body, erase, ask, hold, open, extend, show, back };
}
