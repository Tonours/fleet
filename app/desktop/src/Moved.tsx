import { Fragment, useCallback, useId, useRef, useState } from 'react';
import { Signed } from '#components/chief';
import { Dot } from '#components/dot';
import { Door, prose, type Way } from '#components/request';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';
import type { ObservedRoster } from './agents';
import { dated, dateLabel } from './board';
import { AskedBy } from './Decided';
import type { Reading } from './desktop';
import type { DecidedItem, MovedPull } from './dialogue';
import { hold, type Column, type Line, type Opens, type Sentence, type Telling } from './opening';
import { usePoll } from './pollClock';
import { WebLink } from './WebLink';

/** What a name or a number opens. Null when its agent can no longer open. */
export type Reach = (opens: Opens, origin?: Reading) => Way | null;

interface Shown {
  /** The time of the reading, which the dates are said from. */
  now: string;
  reach: Reach;
}

/** The sentence is grey. A name or a number in it is in ink, over a line when it opens. */
function Phrase({ sentence, reach }: { sentence: Sentence; reach: Reach }) {
  return sentence.map((part, i) =>
    typeof part === 'string' ? (
      part
    ) : (
      <Door key={i} {...reach(part.opens)} title={part.opens.to === 'subject' ? part.opens.subject.whole : undefined}>
        {part.text}
      </Door>
    ),
  );
}

/** What the Chief tells by itself, signed like its other messages. News that join a message later say when. */
export function MovedMessage({ messages, now, reach }: Shown & { messages: readonly Telling[] }) {
  const [{ at }] = messages;
  const signed = dateLabel(at, now);
  return (
    <>
      <Signed at={at} now={now} />
      {messages.map((message) => {
        const time = dateLabel(message.at, now);
        return message.paragraphs.map((sentences, i) => (
          <p key={message.nth + '.' + i} className={cn(prose, 'text-pretty not-first-of-type:mt-3')}>
            {sentences.map((sentence, j) => (
              <Fragment key={j}>
                {j > 0 && ' '}
                <Phrase sentence={sentence} reach={reach} />
              </Fragment>
            ))}
            {time !== signed && i === message.paragraphs.length - 1 && (
              <time dateTime={message.at} className="ml-2 text-sm">
                {time}
              </time>
            )}
          </p>
        ));
      })}
    </>
  );
}

const row =
  'grid w-full grid-cols-[0.5rem_minmax(0,1fr)_auto] items-baseline gap-x-3 px-(--inset) py-3 text-left text-sm wrap-anywhere text-muted-foreground';
const tones = { failed: 'destructive', silent: 'warning', done: 'success', closed: 'muted', going: 'muted' } as const;

function Row({ line, now, reach, current, leaves }: Shown & { line: Line; current?: string; leaves?: (el: HTMLElement | null) => void }) {
  const { kind, title, whole, at, fact, opens } = line;
  const way = opens && reach(opens);
  const words = (
    <>
      <Dot tone={kind ? tones[kind] : 'muted'} className="self-center" />
      <span className={cn((kind || fact) && 'text-base font-medium text-foreground')}>{title}</span>
      {at && <time dateTime={at}>{dateLabel(at, now)}</time>}
      {fact && <span className="col-span-2 col-start-2">{fact}</span>}
    </>
  );
  if (!way?.open)
    return (
      <div title={whole} className={row}>
        {words}
      </div>
    );
  return (
    <button
      ref={leaves}
      type="button"
      data-item
      data-subject={way.subject}
      title={whole}
      aria-current={opens?.to === 'subject' && opens.subject.id === current ? true : undefined}
      onClick={way.open}
      className={cn(row, 'cursor-pointer -outline-offset-2 hover:bg-accent aria-[current]:bg-accent motion-safe:transition-[background-color]')}
    >
      {words}
    </button>
  );
}

/**
 * The third column of Fleet: what moved since the last mark, one line each, then what was decided for the
 * owner. It is the present. Nothing in it moves under the pointer.
 */
export function MovedColumn({
  column,
  late,
  board,
  roster,
  current,
  reach,
  takeBack,
  openList,
}: Pick<Shown, 'reach'> & {
  /** Undefined while it is being read. */
  column: Column | undefined;
  /** When it was read, once a later reading failed. */
  late?: string;
  board: Reading;
  roster: ObservedRoster;
  /** The subject that shows in the second column. */
  current?: string;
  /** Writes to who can hear that the owner takes a decision back. */
  takeBack: (item: DecidedItem, origin?: Reading) => void;
  openList: () => void;
}) {
  const [hovered, hover] = useState(false);
  /**
   * The element that the pointer goes to tells where it is. React takes an enter and a leave from the element
   * that it was on, and a browser sends nothing from that one once it is gone.
   */
  const watch = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    const over = ({ target }: Event) => hover(el.contains(target as Node));
    document.addEventListener('pointerover', over);
    return () => document.removeEventListener('pointerover', over);
  }, []);
  /** The last column that came whole, with the reading that held its decisions. */
  const [held, keep] = useState(() => ({ column, board }));
  const asked = useId();
  const title = useRef<HTMLHeadingElement>(null);
  /** A line can leave with the focus. */
  const leaves = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    return () => {
      if (document.activeElement !== el) return;
      queueMicrotask(() => {
        if (document.activeElement === document.body) title.current?.focus({ preventScroll: true });
      });
    };
  }, []);
  const view = hovered && held.column && column ? hold(held.column, column) : column;
  if (view === column && (held.column !== column || held.board !== board)) keep({ column, board });
  const decidedBoard = view === column ? board : held.board;
  const lines = view?.lines ?? [];
  const decided = view?.decided;
  return (
    <aside data-part="moved" aria-label="Ce qui a bougé" className="flex h-full min-w-0 flex-col wrap-anywhere">
      <div data-part="head" className="gutter">
        <h2 ref={title} tabIndex={-1} className="min-w-0 truncate outline-none">
          {column?.since ?? 'Ce qui a bougé'}
        </h2>
        {late && (
          <StatusLabel tone="warning" className="shrink-0 text-sm">
            {dated('jusqu’à', late, board.at)}
          </StatusLabel>
        )}
        <Button variant="ghost" className="-mr-3 ml-auto shrink-0" onClick={openList}>
          Tous les sujets
        </Button>
      </div>
      <div
        ref={watch}
        className="scroller min-h-0 flex-1 overscroll-contain py-3 [overflow-anchor:none]"
        /** Out of the window it goes to no element. */
        onPointerLeave={() => hover(false)}
      >
        {roster.stale && (
          <StatusLabel as="p" tone="warning" className="mx-(--inset) my-3 text-sm">
            {`Dernier relevé · ${roster.timeLabel} (${roster.offline ? 'hors ligne' : 'en pause'})`}
          </StatusLabel>
        )}
        {lines.length > 0 && (
          <ul className="m-0 list-none p-0">
            {lines.map((line) => (
              <li key={line.key}>
                <Row line={line} now={board.at} reach={reach} current={current} leaves={leaves} />
              </li>
            ))}
          </ul>
        )}
        {decided && (
          <section aria-labelledby={asked} className="mt-3 border-t border-border pt-4 first:mt-0 first:border-0 first:pt-3">
            <h3 id={asked} className="m-0 px-(--inset) pb-1 text-sm font-medium text-muted-foreground">
              <Phrase sentence={decided.title} reach={(opens) => reach(opens, decidedBoard)} />
            </h3>
            <ul className="m-0 list-none p-0">
              {decided.shown.map((item) => (
                <li key={item.id} className="px-(--inset) py-3">
                  <p id={asked + encodeURIComponent(item.id)} className="m-0 line-clamp-3 text-base font-medium text-foreground">
                    {item.question}
                  </p>
                  <p className="m-0 line-clamp-3 text-base text-foreground">{item.answer}</p>
                  <p className="m-0 mt-1 text-sm">
                    <AskedBy
                      item={item}
                      question={asked + encodeURIComponent(item.id)}
                      board={decidedBoard}
                      when={(at) => dateLabel(at, board.at)}
                      /** Two of many keep to the words this column can hold: their page has the button. */
                      takeBack={decided.more ? undefined : takeBack}
                    />
                  </p>
                </li>
              ))}
            </ul>
            {decided.more && (
              <Button
                variant="ghost"
                className="mx-[calc(var(--inset)-0.75rem)] mt-1"
                onClick={reach(decided.more.opens, decidedBoard)?.open ?? undefined}
              >
                {decided.more.text}
              </Button>
            )}
          </section>
        )}
        {!lines.length && !decided && (
          <p className="mx-(--inset) my-3 text-base">{column ? 'Rien d’autre à te dire.' : 'Chargement…'}</p>
        )}
      </div>
    </aside>
  );
}
/** PRs that moved without a holding agent when one or more have already left Mes PR. */
export function PullsDialog({
  pulls,
  openPersonal,
  close,
}: {
  pulls: readonly MovedPull[];
  openPersonal: () => void;
  close: () => void;
}) {
  const { at: now } = usePoll();
  const title = pulls.length === 1 ? 'PR qui a bougé' : 'PR qui ont bougé';
  return (
    <Dialog label={title} header={<h1 className="m-0 text-base font-semibold">{title}</h1>} close={close} dismissible>
      <ul className="-mx-(--inset) -mt-3 mb-0 list-none p-0 [--inset:min(1rem,5vw)]">
        {pulls.map((pull) => (
          <li key={pull.url} className="flex items-baseline justify-between gap-3 px-(--inset) py-2 text-base">
            <WebLink href={pull.url} text={pull.subject} />
            <span className="shrink-0 text-xs text-muted-foreground">{dateLabel(pull.at, now)}</span>
          </li>
        ))}
      </ul>
      <Button variant="ghost" className="mt-1 -ml-3" onClick={openPersonal}>
        Mes PR
      </Button>
    </Dialog>
  );
}
