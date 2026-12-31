import { CornerDownLeft } from 'lucide-react';
import {
  createContext,
  useContext,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
  type Ref,
} from 'react';
import { Dot } from '#components/dot';
import { Button, type Wait } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dated } from '../board';
import { columns, useMedia } from '../media';
import { point } from '../names';
import { questionAlone, restOf, watchdog } from '../question';
import { inWords, named, type Waiting } from '../waiting';
import { WaitingLine } from '../waiting-line';

/**
 * With columns, the page beside holds the whole text of the request and its images: true while they show
 * there, else what brings them back.
 */
export type Beside = true | (() => void) | undefined;
export const Beside = createContext<Beside>(undefined);

/** What is read under a question: about 80 characters a line. */
export const prose = 'm-0 max-w-(--line) text-base whitespace-pre-wrap wrap-anywhere';

/** What a name opens, and the thread that shows beside the conversation while a key passes over it. */
export interface Way {
  open?: (() => void) | null;
  subject?: string;
}

/**
 * A name in a sentence. The sentence is grey, the name is in ink, and its line says that it opens. No key
 * of the answers acts on it, wherever it stands.
 */
export function Door({ open, subject, className, children, ...props }: ComponentProps<'button'> & Way) {
  if (!open) return <strong title={props.title} className={cn('font-medium text-foreground', className)}>{children}</strong>;
  return (
    <button
      type="button"
      data-part="door"
      data-subject={subject}
      onClick={open}
      className={cn(
        'inline cursor-pointer rounded-sm text-left font-medium text-foreground underline decoration-edge decoration-1 contrast-more:decoration-current underline-offset-4 wrap-anywhere hover:decoration-current',
        className,
      )}
      {...props}
    >
      {children}
    </button>
  );
}

interface LeadProps extends Way {
  /** The subject that asks, and its whole name for the tooltip. */
  name?: string;
  whole?: string;
  /** What the sentence says after the name. */
  says: ReactNode;
  /** What is asked, alone. Without it the sentence itself is the heading. */
  asked?: string;
  heading?: Ref<HTMLHeadingElement>;
  headingId?: string;
  /** What stands at the end of the first line. */
  aside?: ReactNode;
}

/** The first lines of a request: who it comes from, then what is asked, in the largest size. */
export function Lead({ name, whole, open, subject, says, asked, heading, headingId, aside }: LeadProps) {
  const from = useId();
  const title = {
    ref: heading,
    id: headingId,
    tabIndex: -1,
    className: 'm-0 min-w-0 text-2xl font-semibold tracking-[-0.02em] text-balance wrap-anywhere text-foreground',
  };
  const sentence = (
    <>
      {/* A button is one block: on two lines it would leave the dot alone above it. */}
      <span className="whitespace-nowrap">
        <Dot tone="attention" className={cn('mr-2 inline-block', asked ? 'align-[1px]' : 'align-[4px]')} />
        {name && (
          <Door
            open={open}
            subject={subject}
            title={whole}
            className={cn('max-w-[calc(100%-1rem)] align-top wrap-break-word whitespace-normal', !asked && 'font-semibold underline-offset-[5px]')}
          >
            {name}
          </Door>
        )}
      </span>
      {says}
    </>
  );
  return (
    <>
      {/* On a phone with a large text the end goes under the sentence, rather than cut its words. */}
      <div className="flex min-h-6 flex-wrap items-start gap-x-4">
        {asked ? (
          <p id={from} data-part="request-from" className="m-0 w-min min-w-0 grow text-base wrap-break-word">
            {sentence}
          </p>
        ) : (
          <h2 {...title} className={cn(title.className, 'w-min grow wrap-break-word')}>{sentence}</h2>
        )}
        {aside && (
          <div className="-my-1 -mr-3 ml-auto flex shrink-0 phone:-my-2.5 phone:*:min-h-11">{aside}</div>
        )}
      </div>
      {asked && (
        <h2 {...title} aria-describedby={from} className={cn(title.className, 'mt-1')}>
          {asked}
        </h2>
      )}
    </>
  );
}

function Deadline({ until, at }: { until?: number | null; at: string }) {
  if (until == null || !Number.isFinite(new Date(until).getTime())) return null;
  const passed = until <= Date.parse(at);
  return (
    <>
      ,{' '}
      <time
        dateTime={new Date(until).toISOString()}
        className={cn('text-[length:inherit] font-medium whitespace-normal', passed ? 'text-warning' : 'text-foreground')}
      >
        {passed ? 'échéance dépassée ' + dated('depuis', until, at) : dated('avant', until, at)}
      </time>
    </>
  );
}

/**
 * A question of an agent: who asks, the question alone, then what waiting costs. What surrounds the
 * question is read beside it, or unfolds in place. A text that no question can tell shows whole on one
 * page. With columns its first three lines show, two in a low window or where the Chief tells what moved.
 */
export function Asked({
  text,
  until,
  at,
  pictured,
  aside,
  children,
  ...lead
}: Omit<LeadProps, 'says' | 'asked'> & {
  text: string;
  until?: number | null;
  at: string;
  /** Its answers are two images. */
  pictured?: boolean;
  /** What waiting costs. */
  children?: ReactNode;
}) {
  const beside = useContext(Beside);
  const [unfolded, unfold] = useState(false);
  const why = unfolded && !beside;
  const reason = useId();
  const wide = useMedia(columns);
  const whole = useRef<HTMLParagraphElement>(null);
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const lines = whole.current;
    /** Unfolded, nothing is cut: the button would leave with the focus when it folds again. */
    if (!lines || why) return;
    const measure = () => setCut(lines.scrollHeight > lines.clientHeight + 1);
    measure();
    const sizes = new ResizeObserver(measure);
    sizes.observe(lines);
    return () => sizes.disconnect();
  }, [text, why]);
  const deadline = <Deadline until={until} at={at} />;
  const report = watchdog(text);
  if (report)
    return (
      <>
        <Lead {...lead} says={<>, à vérifier{deadline}{'\u00a0'}:</>} asked={report.title} aside={aside} />
        <p className={cn(prose, 'mt-2 text-foreground')}>{report.body}</p>
        {children && <div className="mt-2">{children}</div>}
        <details className="mt-2 text-sm text-muted-foreground">
          <summary className="w-fit cursor-pointer rounded-sm text-muted-foreground">Rapport technique</summary>
          <p className="m-0 mt-2 whitespace-pre-wrap wrap-anywhere">{text}</p>
        </details>
      </>
    );
  const alone = questionAlone(text);
  /**
   * The end of the first line: the way to the words, and to the images, that do not show. It keeps its place while
   * they are beside: what is asked does not move when another subject takes theirs.
   */
  const end = (hides: boolean) => {
    const way = (hides || (beside && pictured)) && (
      <Button
        variant="ghost"
        className={cn(beside === true && 'invisible')}
        aria-expanded={beside ? undefined : why}
        aria-controls={beside ? undefined : reason}
        onClick={beside === true ? undefined : (beside ?? (() => unfold(!why)))}
      >
        {why ? 'Replier' : 'Lire pourquoi'}
      </Button>
    );
    return (
      (way || aside) && (
        <>
          {way}
          {aside}
        </>
      )
    );
  };
  if (!alone)
    return (
      <>
        <Lead {...lead} says={<> attend ta décision{deadline}.</>} aside={end(wide && (why || cut))} />
        <p
          ref={whole}
          id={reason}
          data-part="request-text"
          className={cn(
            prose,
            'mt-2 text-foreground',
            !why && 'columns:line-clamp-3 columns:in-data-brief:line-clamp-2 columns:[@media(height<50rem)]:line-clamp-2',
          )}
        >
          {text.trim()}
        </p>
        {children && <div className="mt-2">{children}</div>}
      </>
    );
  const rest = restOf(alone);
  return (
    <>
      <Lead {...lead} says={<> te demande{deadline}{'\u00a0'}:</>} asked={alone.question} aside={end(!!rest)} />
      {children}
      {rest && !beside && (
        <p id={reason} hidden={!why} data-part="request-why" className={cn(prose, 'mt-2')}>
          {rest}
        </p>
      )}
    </>
  );
}

/**
 * The button that answers. It keeps its place and its size: an outline until it can act, then the only
 * filled one. « ↵ » is in it while Enter would press it, in the room its sides leave.
 */
export function Go({ able: ready, waiting, className, children, ...props }: Omit<ComponentProps<typeof Button>, 'variant'> & { able: boolean }) {
  const able = ready || !!waiting;
  return (
    <Button
      variant={able ? 'default' : 'outline'}
      waiting={waiting}
      aria-disabled={!able}
      className={cn(
        'group/go min-w-28 px-6',
        able && 'focus-visible:px-3 group-has-[[data-enter]:focus]/decision:px-3 phone:px-6!',
        className,
      )}
      {...props}
    >
      {children}
      {able && (
        <CornerDownLeft
          aria-hidden
          data-part="enter-key"
          className="hidden size-4 shrink-0 group-focus-visible/go:block group-has-[[data-enter]:focus]/decision:block phone:hidden!"
        />
      )}
    </Button>
  );
}

/** « A, B et C », where each part can be a name that opens. */
export const joined = (parts: ReactNode[]) =>
  parts.flatMap((part, i) => (i ? [i === parts.length - 1 ? ' et ' : ', ', part] : [part]));

/** The line of the button: it has its place, and what waits next is on it. */
export function Acts({
  step,
  next = [],
  reach,
  openAll,
  wait,
  children,
}: {
  /** Where the owner stands in linked questions. */
  step?: string;
  next?: Waiting[];
  /** Puts one of them first, when it can be from here. */
  reach?: (item: Waiting) => () => void;
  /** « Ce qui t’attend ». */
  openAll?: () => void;
  /** What the answer that left waits for. It is said in the place of what comes next. */
  wait?: Wait;
  /** The one that answers comes first. It is drawn at the end of the line. */
  children?: ReactNode;
}) {
  const { shown, others } = named(next);
  return (
    <div data-part="request-acts" className="acts mt-3 flex flex-row-reverse flex-wrap items-center gap-x-4 gap-y-2">
      <div className="flex flex-row-reverse flex-wrap gap-2 phone:w-full phone:*:min-h-11 phone:*:flex-1 phone:[&>:first-child]:basis-full thin:*:basis-auto thin:[&>:first-child]:basis-auto">
        {children}
      </div>
      <WaitingLine wait={wait}>
        <p className="m-0 min-w-48 flex-1 text-pretty">
          {step && <span>{step}</span>}
          {step && next.length > 0 && '. '}
          {next.length > 0 && (
            <>
              Ensuite{'\u00a0'}:{' '}
              {joined([
                ...shown.map((item) => (
                  <Door key={item.key} open={reach?.(item)} subject={item.thread} title={item.whole}>
                    {item.name ?? item.line}
                  </Door>
                )),
                ...(others
                  ? [
                      <Door key="others" open={openAll}>
                        {others === 1 ? 'une autre' : inWords(others) + ' autres'}
                      </Door>,
                    ]
                  : []),
              ])}
              {others ? '.' : point(shown.at(-1)!.name ?? '')}
            </>
          )}
        </p>
      </WaitingLine>
    </div>
  );
}
