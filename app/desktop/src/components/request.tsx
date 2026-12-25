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
import { Button } from '#components/ui/button';
import { cn } from '#lib/utils';
import { dated } from '../board';
import { columns, useMedia } from '../media';
import { point } from '../names';
import { questionAlone, restOf, watchdog } from '../question';
import { inWords, named, type Waiting } from '../waiting';

/**
 * With columns, the page beside holds the whole text of the request and its images: true while they show
 * there, else what brings them back.
 */
export type Beside = true | (() => void) | undefined;
export const Beside = createContext<Beside>(undefined);

/** What is read under a question: about 80 characters a line. */
export const prose = 'm-0 max-w-(--line) text-base whitespace-pre-wrap wrap-anywhere';

/**
 * A name in a sentence. The sentence is grey, the name is in ink, and its line says that it opens. No key
 * of the answers acts on it, wherever it stands.
 */
export function Door({ open, className, children, ...props }: ComponentProps<'button'> & { open?: (() => void) | null }) {
  if (!open) return <strong title={props.title} className={cn('font-medium text-foreground', className)}>{children}</strong>;
  return (
    <button
      type="button"
      data-part="door"
      onClick={open}
      className={cn(
        'inline cursor-pointer rounded-sm text-left font-medium text-foreground underline decoration-input decoration-1 underline-offset-4 wrap-anywhere hover:decoration-current',
        className,
      )}
      {...props}
    >
      {children}
    </button>
  );
}

interface LeadProps {
  /** The subject that asks, and its whole name for the tooltip. */
  name?: string;
  whole?: string;
  /** Opens it, when it can be opened from here. */
  open?: (() => void) | null;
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
export function Lead({ name, whole, open, says, asked, heading, headingId, aside }: LeadProps) {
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
            title={whole}
            className={cn('max-w-[calc(100%-1rem)] align-top whitespace-normal', !asked && 'font-semibold underline-offset-[5px]')}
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
      <div className="flex min-h-6 items-start justify-between gap-4">
        {asked ? (
          <p id={from} data-part="request-from" className="m-0 min-w-0 text-base wrap-anywhere">
            {sentence}
          </p>
        ) : (
          <h2 {...title}>{sentence}</h2>
        )}
        {aside && (
          <div className="-my-1 -mr-3 flex shrink-0 phone:-my-2.5 phone:*:min-h-11">{aside}</div>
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
  /** The end of the first line: the way to the words, and to the images, that do not show. */
  const end = (hides: boolean) => {
    const way = beside !== true && (hides || (beside && pictured)) && (
      <Button
        variant="ghost"
        aria-expanded={beside ? undefined : why}
        aria-controls={beside ? undefined : reason}
        onClick={beside ?? (() => unfold(!why))}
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
export function Go({ able, className, children, ...props }: ComponentProps<'button'> & { able: boolean }) {
  return (
    <Button
      variant={able ? 'default' : 'outline'}
      aria-disabled={!able}
      className={cn(
        'group/go min-w-28 px-6',
        able
          ? 'focus-visible:px-3 group-has-[[data-enter]:focus]/decision:px-3 phone:px-6!'
          : 'border-border text-muted-foreground hover:bg-background disabled:opacity-100 aria-disabled:opacity-100',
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
  children,
}: {
  /** Where the owner stands in linked questions. */
  step?: string;
  next?: Waiting[];
  /** Puts one of them first, when it can be from here. */
  reach?: (item: Waiting) => () => void;
  /** Today's whole queue. */
  openAll?: () => void;
  /** The one that answers comes first. It is drawn at the end of the line. */
  children?: ReactNode;
}) {
  const [listed, list] = useState(false);
  const all = useId();
  const { shown, others } = named(next);
  return (
    <div data-part="request-acts" className="mt-4 flex flex-row-reverse flex-wrap items-center gap-x-4 gap-y-2">
      <div className="flex flex-row-reverse flex-wrap gap-2 phone:w-full phone:*:min-h-11 phone:*:flex-1 phone:[&>:first-child]:basis-full">
        {children}
      </div>
      <p className="m-0 min-w-48 flex-1 text-pretty">
        {step && <span>{step}</span>}
        {step && next.length > 0 && '. '}
        {next.length > 0 && (
          <>
            Ensuite{'\u00a0'}:{' '}
            {joined([
              ...shown.map((item) => (
                <Door key={item.key} open={reach?.(item)} title={item.whole}>
                  {item.name ?? item.line}
                </Door>
              )),
              ...(others
                ? [
                    <Door key="others" open={() => list(!listed)} aria-expanded={listed} aria-controls={all}>
                      {others === 1 ? 'une autre' : inWords(others) + ' autres'}
                    </Door>,
                  ]
                : []),
            ])}
            {others ? '.' : point(shown.at(-1)!.name ?? '')}
          </>
        )}
      </p>
      {others > 0 && (
        <section id={all} hidden={!listed} aria-label="Ce qui t’attend" className="w-full">
          <ul className="m-0 list-none border-t border-border p-0">
            {next.map((item) => {
              const open = reach?.(item);
              const line = (
                <span className="min-w-0 text-pretty text-muted-foreground wrap-anywhere">
                  {item.name && (
                    <strong title={item.whole} className="mr-1 font-medium text-foreground">
                      {item.name}
                    </strong>
                  )}{' '}
                  {item.line}
                </span>
              );
              return (
                <li key={item.key} className="border-b border-border text-sm">
                  {open ? (
                    <Button variant="ghost" size="row" onClick={open}>
                      {line}
                    </Button>
                  ) : (
                    <div className="px-px py-2.25">{line}</div>
                  )}
                </li>
              );
            })}
          </ul>
          {openAll && (
            <Button variant="outline" className="mt-3" onClick={openAll}>
              Toutes les demandes
            </Button>
          )}
        </section>
      )}
    </div>
  );
}
