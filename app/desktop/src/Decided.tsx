import { useLayoutEffect, useRef, useState } from 'react';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';
import { dateLabel } from './board';
import type { Reading } from './desktop';
import type { Decided, DecidedItem } from './dialogue';
import { knows, point, shortName, wholeName } from './names';
import { usePoll } from './pollClock';
import { inWords, some } from './waiting';

const step = 5;
const words = 'm-0 text-base whitespace-pre-wrap text-foreground';

const authors: Record<DecidedItem['by'], string> = {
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
        `J’ai trié ${some(decided.proposals, 'proposition')} pour toi.`
      )}
    </p>
  );
}

/** « Export csv, hier, 21:40. » By the name of its thread, else by the one that the daemon kept. */
export function AskedBy({ item, board, when }: { item: DecidedItem; board: Reading; when: (at: string) => string }) {
  const { thread, asker, at } = item;
  const who = knows(thread, board) ? thread : asker;
  const said = when(at);
  return (
    <>
      {who ? <span title={wholeName(who, board)}>{shortName(who, board)}</span> : 'On demandait'},{' '}
      <time dateTime={at}>{said}</time>
      {point(said)}
    </>
  );
}

/** What « Tranché pour toi » holds, five answers at a time. Its title and its frame belong to its place. */
function DecidedPage({ decided, board, when }: { decided: Decided; board: Reading; when: (at: string) => string }) {
  const { items } = decided;
  const [shown, show] = useState(step);
  const rest = items.length - shown;
  /** The first of the new ones: the keyboard goes on from it, as the button leaves with the last ones. */
  const next = useRef<HTMLLIElement>(null);
  useLayoutEffect(() => {
    if (shown > step) next.current?.focus({ preventScroll: true });
  }, [shown]);
  return (
    <div data-part="decided-page">
      <ul className="m-0 list-none p-0">
        {items.slice(0, shown).map((item, i) => (
          <li
            key={item.id}
            ref={i === shown - step ? next : undefined}
            tabIndex={-1}
            className="py-3 outline-none first:pt-0"
          >
            <p className={cn(words, 'font-medium')}>{item.question}</p>
            <p className={words}>{item.answer}</p>
            {item.why && <p className={words}>{item.why}</p>}
            <p className="m-0 mt-1 text-sm">
              <AskedBy item={item} board={board} when={when} />
              {authors[item.by]}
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
        <p className="m-0 mt-3 text-base">J’ai aussi trié {some(decided.proposals, 'proposition')}.</p>
      )}
    </div>
  );
}

/**
 * The page over the window. It keeps what it was opened with, and `board`, the reading that names the agents: a later
 * one changes nothing in it.
 */
export function DecidedDialog({ decided, board, close }: { decided: Decided; board: Reading; close: () => void }) {
  const { at: now } = usePoll();
  return (
    <Dialog
      label="Tranché pour toi"
      header={<h1 className="m-0 text-base font-semibold">Tranché pour toi</h1>}
      close={close}
      dismissible
    >
      <DecidedPage decided={decided} board={board} when={(at) => dateLabel(at, now)} />
    </Dialog>
  );
}
