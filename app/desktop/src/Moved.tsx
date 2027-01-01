import { Fragment } from 'react';
import { Signed } from '#components/chief';
import { Door, prose, type Way } from '#components/request';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';
import { dateLabel } from './board';
import type { Reading } from './desktop';
import type { MovedPull } from './dialogue';
import type { Opens, Sentence, Telling } from './opening';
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

/** PRs that moved without a holding agent. Each opens its sheet when known, or GitHub otherwise. */
export function PullsDialog({
  pulls,
  openPull,
  openDay,
  close,
}: {
  pulls: readonly MovedPull[];
  openPull?: (pull: MovedPull) => (() => void) | undefined;
  openDay: () => void;
  close: () => void;
}) {
  const { at: now } = usePoll();
  const title = pulls.length === 1 ? 'PR qui a bougé' : 'PR qui ont bougé';
  return (
    <Dialog label={title} header={<h1 className="m-0 text-base font-semibold">{title}</h1>} close={close} dismissible>
      <ul className="-mx-(--inset) -mt-3 mb-0 list-none p-0 [--inset:min(1rem,5vw)]">
        {pulls.map((pull) => {
          const open = openPull?.(pull);
          return (
            <li key={pull.url} className="flex items-baseline justify-between gap-3 px-(--inset) py-2 text-base">
              {open ? (
                <Button variant="link" className="h-auto border-0 p-0 text-left text-base font-normal text-foreground" onClick={open}>
                  {pull.subject}
                </Button>
              ) : (
                <WebLink href={pull.url} text={pull.subject} />
              )}
              <span className="shrink-0 text-xs text-muted-foreground">{dateLabel(pull.at, now)}</span>
            </li>
          );
        })}
      </ul>
      <Button variant="ghost" className="mt-1 -ml-3" onClick={openDay}>
        Aujourd’hui
      </Button>
    </Dialog>
  );
}
