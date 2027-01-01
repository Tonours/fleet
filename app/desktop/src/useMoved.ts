import { useMemo, useRef, useState } from 'react';
import type { Scope } from './desktop';
import { act as acted, keep, presentOf, tell, type Asked, type Held, type Spoken } from './opening';
import type { useReturn } from './Return';

/**
 * What moved since the last mark, as this window tells it: the words of each opening and the news after them,
 * and the one thing that marks.
 */
export function useMoved(
  { board, disabled }: Scope,
  { raised, visit }: Asked,
  { lists, mark }: Pick<ReturnType<typeof useReturn>, 'lists' | 'mark'>,
) {
  const [was, hold] = useState<Spoken>();
  const told = useMemo(() => tell(was, { raised, visit }, lists, board), [was, raised, visit, lists, board]);
  if (told !== was) hold(told);
  const [kept, show] = useState<Held>();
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
    const seen = !told.withheld && told.whole && (!words || words.nth <= drawn.current);
    if (!lists || !here || !seen || disabled || board.paused || marked.current === told.reading) return;
    marked.current = told.reading;
    mark(told.reading);
  }

  const ownDecided = present?.decided;
  const hasOwnDecided = !!ownDecided && (ownDecided.items.length > 0 || ownDecided.proposals > 0);
  return {
    /** The conversation tells this opening: a later reading that fails takes nothing from it. */
    here: here && !!lists,
    /** What the Chief says by itself in the conversation: before this opening, then after it. */
    spoken: told && {
      before: here ? told.before : [...told.before, ...told.messages],
      since: here ? told.messages : [],
      /** Identifies the unmarked opening across reloads so « Effacer l’affichage » keeps it hidden. */
      openingKey: `${told.reading.cursor.epoch}:${told.reading.from}:${told.reading.moved.through.seq}:${told.reading.moved.through.witness}`,
      through: told.reading.moved.through,
      /** The words of an opening are on the page. */
      drew: (nth: number) => void (drawn.current = Math.max(drawn.current, nth)),
    },
    /** What moved in the interval, for « À ton retour ». Undefined while reading, null when unavailable. */
    column: lists ? present?.column : lists,
    /** What was decided for the owner: matches the Chief's link even after a quiet return. */
    decided: hasOwnDecided ? ownDecided : (told?.decided?.decided ?? ownDecided),
    decidedBoard: hasOwnDecided ? held?.last.board : (told?.decided?.board ?? held?.last.board),
    act,
  };
}
