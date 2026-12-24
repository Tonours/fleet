import { useMemo, useRef, useState } from 'react';
import type { Scope } from './desktop';
import { keep, presentOf, tell, type Asked, type Held, type Spoken, type Telling } from './opening';
import type { useReturn } from './Return';

/**
 * What moved since the last mark, as this window tells it: the words of each opening and the news after them,
 * the third column, and the one thing that marks.
 */
export function useMoved(
  { board, disabled }: Scope,
  { raised, visit }: Asked,
  { lists, mark }: Pick<ReturnType<typeof useReturn>, 'lists' | 'mark'>,
  /** The third column shows. It tells the opening, whole. */
  column: boolean,
) {
  const [was, hold] = useState<Spoken>();
  const told = useMemo(() => tell(was, { raised, visit }, lists, board), [was, raised, visit, lists, board]);
  if (told !== was) hold(told);
  const [held, show] = useState<Held>();
  if (lists && lists !== held?.last) show(keep(held, lists));
  const present = useMemo(() => held && presentOf(held, board), [held, board]);

  const marked = useRef<Spoken['reading']>(undefined);
  /** The owner answered, wrote to the Chief or opened an agent: what this opening told is read. Nothing else marks. */
  function act() {
    if (!told) return;
    hold((now) => now && { ...now, acted: now.messages.length });
    if (told.raised !== raised || disabled || board.paused || !(told.whole || column)) return;
    if (marked.current === told.reading) return;
    marked.current = told.reading;
    mark(told.reading);
  }

  const here = told?.raised === raised;
  const shown = (messages: readonly Telling[]) => (column ? messages.filter(({ opening }) => !opening) : messages);
  return {
    /** What the Chief says by itself in the conversation: before this opening, then after it. */
    spoken: told && {
      before: shown(here ? told.before : [...told.before, ...told.messages]),
      since: shown(here ? told.messages : []),
    },
    /** The words of an opening are in the conversation, or are being read: the request leaves them room at once. */
    brief: !column && (told ? [...told.before, ...told.messages].some(({ opening }) => opening) : lists === undefined),
    /** The third column. Undefined while it is being read, null when this Fleet cannot tell it. */
    column: lists ? present?.column : lists,
    /** The threads of what moved, failures first. Null while they are being read, empty when they cannot be. */
    threads: lists === null ? [] : lists?.visit === visit && present ? present.threads : null,
    act,
  };
}
