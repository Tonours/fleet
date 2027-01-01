import { useMemo, useRef, useState } from 'react';
import type { Scope } from './desktop';
import { act as acted, keep, presentOf, tell, type Asked, type Held, type Spoken, type Telling } from './opening';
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
  const [kept, show] = useState<Held>();
  /** The subject at rest is chosen once, in the pass where a reading comes. Its threads are the ones of that reading. */
  const held = lists && lists !== kept?.last ? keep(kept, lists) : kept;
  if (held !== kept) show(held);
  const present = useMemo(() => held && presentOf(held, board), [held, board]);

  const here = told?.raised === raised;
  const marked = useRef<Spoken['reading']>(undefined);
  /** The last opening whose words the conversation drew. */
  const drawn = useRef(-1);
  /** The owner answered, wrote to the Chief or to an agent, or opened one: what this opening told is read. Nothing else marks. */
  function act() {
    if (!told) return;
    const through = (told.messages.at(-1)?.nth ?? told.before.at(-1)?.nth ?? -1) + 1;
    hold((now) => (now && now.reading === told.reading ? acted(now, through) : now));
    const words = told.messages.find(({ opening }) => opening);
    const seen = !told.withheld && (column || (told.whole && (!words || words.nth <= drawn.current)));
    if (!lists || !here || !seen || disabled || board.paused || marked.current === told.reading) return;
    marked.current = told.reading;
    mark(told.reading);
  }

  const ownDecided = present?.decided;
  const hasOwnDecided = !!ownDecided && (ownDecided.items.length > 0 || ownDecided.proposals > 0);
  const shown = (messages: readonly Telling[]) => (column ? messages.filter(({ opening }) => !opening) : messages);
  return {
    /** The conversation, or the third column, tells this opening: a later reading that fails takes nothing from it. */
    here: here && !!lists,
    /** What the Chief says by itself in the conversation: before this opening, then after it. */
    spoken: told && {
      before: shown(here ? told.before : [...told.before, ...told.messages]),
      since: shown(here ? told.messages : []),
      /** Identifies the unmarked opening across reloads so « Effacer l’affichage » keeps it hidden. */
      openingKey: `${told.reading.cursor.epoch}:${told.reading.from}:${told.reading.moved.through.seq}:${told.reading.moved.through.witness}`,
      through: told.reading.moved.through,
      /** The words of an opening are on the page. */
      drew: (nth: number) => void (drawn.current = Math.max(drawn.current, nth)),
    },
    /** The words of an opening are in the conversation, or are being read: the request leaves them room at once. */
    brief: !column && (told ? [...told.before, ...told.messages].some(({ opening }) => opening) : lists === undefined),
    /** The third column. Undefined while it is being read, null when this Fleet cannot tell it. */
    column: lists ? present?.column : lists,
    /** The threads of what moved, failures first. Null while they are being read, empty when they cannot be. */
    threads: lists === null ? [] : lists?.visit === visit && present ? present.threads : null,
    /** The moved subjects with mission identity, failures first. */
    subjects: lists === null ? [] : lists?.visit === visit && present ? present.subjects : null,
    /** What was decided for the owner: matches the Chief's link even after a quiet return. */
    decided: hasOwnDecided ? ownDecided : (told?.decided?.decided ?? ownDecided),
    decidedBoard: hasOwnDecided ? held?.last.board : (told?.decided?.board ?? held?.last.board),
    act,
  };
}
