import { useId, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { Door } from '#components/request';
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dateLabel } from './board';
import type { Reading } from './desktop';
import type { Decided, DecidedItem } from './dialogue';
import { distinctNames, point, twinsOf, whoIs, wholeName } from './names';
import { usePoll } from './pollClock';
import { useStill } from './still';
import { inWords, some, sorted } from './waiting';

const step = 5;
const words = 'm-0 text-base whitespace-pre-wrap text-foreground';

export const authors: Record<DecidedItem['by'], string> = {
  chief: '',
  coordinator: ' Son coordinateur a répondu.',
  specialist: ' Un spécialiste a répondu.',
};

/** « J’ai tranché deux questions pour toi. » The number opens what it counts. */
export function DecidedLine({ decided, open }: { decided: Decided; open: () => void }) {
  const { items } = decided;
  if (!items.length && !decided.proposals) return null;
  return (
    <p data-part="decided" className="m-0 pl-6 text-sm">
      {items.length ? (
        <>
          J’ai tranché{' '}
          <Button id="decided" variant="link" className="inline p-0 text-foreground" onClick={open}>
            {some(items.length, 'question')}
          </Button>{' '}
          pour toi.
        </>
      ) : (
        `J’ai trié ${sorted(decided)} pour toi.`
      )}
    </p>
  );
}

/**
 * « Export csv, hier, 21:40. Revenir dessus » By the name of its thread, else by the one that the daemon kept. When no
 * agent asked, nobody would hear that the owner takes it back.
 */
export function AskedBy({ item, question, board, when, takeBack, children }: {
  item: DecidedItem;
  /** The id of its question on the page. */
  question: string;
  board: Reading;
  when: (at: string) => string;
  /** Without it, the decision is only told. */
  takeBack?: (item: DecidedItem, origin?: Reading) => void;
  /** Said after its date. */
  children?: ReactNode;
}) {
  const { thread, asker, at } = item;
  const who = whoIs(thread, asker, board);
  const said = when(at);
  return (
    <>
      {who ? <span title={wholeName(who, board)}>{distinctNames(twinsOf(who, board), board)(who)}</span> : thread ? 'Un agent' : 'On demandait'},{' '}
      <time dateTime={at}>{said}</time>
      {point(said)}
      {children}
      {takeBack && (who || thread) && (
        <>
          {' '}
          <Door open={() => takeBack(item, board)} aria-describedby={question}>
            Revenir dessus
          </Door>
        </>
      )}
    </>
  );
}

/**
 * What « Tranché pour toi » holds, five answers at a time. Its title and its frame belong to its place. It keeps
 * what it was opened with, and `board`, the reading that names the agents: a later one changes nothing in it.
 */
export function DecidedPage({ decided, board, takeBack }: {
  decided: Decided;
  board: Reading;
  takeBack?: (item: DecidedItem, origin?: Reading) => void;
}) {
  const { at: now } = usePoll();
  const { items } = decided;
  const box = useRef<HTMLDivElement>(null);
  const page = useId();
  useStill(box);
  const [shown, show] = useState(step);
  const rest = items.length - shown;
  /** The first of the new ones: the keyboard goes on from it, as the button leaves with the last ones. */
  const next = useRef<HTMLLIElement>(null);
  useLayoutEffect(() => {
    if (shown > step) next.current?.focus({ preventScroll: true });
  }, [shown]);
  return (
    <div ref={box} data-part="decided-page" className="column scroller min-h-0 flex-1 overscroll-contain py-6 [overflow-anchor:none]">
      <div className="max-w-(--line)">
        <ul className="m-0 list-none p-0">
          {items.slice(0, shown).map((item, i) => (
            <li
              key={item.id}
              data-target={item.id}
              ref={i === shown - step ? next : undefined}
              tabIndex={-1}
              className="py-3 outline-none first:pt-0"
            >
              <p id={page + encodeURIComponent(item.id)} className={cn(words, 'font-medium')}>
                {item.question}
              </p>
              <p className={words}>{item.answer}</p>
              {item.why && <p className={words}>{item.why}</p>}
              <p className="m-0 mt-1 text-sm">
                <AskedBy item={item} question={page + encodeURIComponent(item.id)} board={board} when={(at) => dateLabel(at, now)} takeBack={takeBack}>
                  {authors[item.by]}
                </AskedBy>
              </p>
            </li>
          ))}
        </ul>
        {rest > 0 && (
          <Button variant="ghost" className="-ml-3" onClick={() => show(shown + step)}>
            {rest === 1 ? 'Voir l’autre' : rest > step ? 'Voir les cinq suivantes' : `Voir les ${inWords(rest)} autres`}
          </Button>
        )}
        {decided.proposals > 0 && (
          <p className="m-0 mt-3 text-base">J’ai aussi trié {sorted(decided)}.</p>
        )}
      </div>
    </div>
  );
}
