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
import { mac } from '#components/spaces';
import { Button, type Wait } from '#components/ui/button';
import { cn } from '#lib/utils';
import { useArrival } from '../arrival';
import { dated } from '../board';
import { span } from '../factory';
import { columns, phone, useMedia } from '../media';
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
/** Why it is asked, in the words of its agent. */
const why = 'm-0 max-w-(--line) text-sm/[1.6] whitespace-pre-wrap text-pretty wrap-anywhere text-foreground';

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
  says?: ReactNode;
  /** What is known of it besides, one after the other. */
  facts?: ReactNode;
  /** What is asked, alone. Without it the sentence itself is the heading. */
  asked?: string;
  /** Nothing waits here any more. */
  over?: boolean;
  /** Enter presses the button from the heading. */
  enters?: boolean;
  heading?: Ref<HTMLHeadingElement>;
  headingId?: string;
  /** What the first line ends with: where it stands among the others comes last. */
  stands?: ReactNode;
  /** What can be done with it, after that. */
  aside?: ReactNode;
}

/** The first lines of a request: where it comes from, then what is asked, in the largest size. */
export function Lead({ name, whole, open, subject, says, facts, asked, over, enters, heading, headingId, stands, aside }: LeadProps) {
  const from = useId();
  const title = {
    ref: heading,
    id: headingId,
    tabIndex: -1,
    'data-enter': enters ? '' : undefined,
    className:
      'm-0 mt-1.5 max-w-(--answers) min-w-0 text-2xl font-semibold tracking-[-0.02em] text-balance wrap-anywhere text-foreground first:mt-0',
  };
  const sentence = (
    <>
      {/* A button is one block: on two lines it would leave the dot alone above it. */}
      <span className="whitespace-nowrap">
        {!over && <Dot tone="attention" className={cn('mr-2 inline-block', asked ? 'align-[1px]' : 'align-[4px]')} />}
        {name && (
          <Door
            open={open}
            subject={subject}
            title={whole}
            className={cn('align-top wrap-break-word whitespace-normal', over ? 'max-w-full' : 'max-w-[calc(100%-1rem)]', !asked && 'font-semibold underline-offset-[5px]')}
          >
            {name}
          </Door>
        )}
      </span>
      {says}
    </>
  );
  const known = !!(asked || facts || stands);
  return (
    <>
      {(known || aside) && (
        <div className="flex items-start gap-x-4">
          {/* On a phone with a large text what does not fit goes under it, rather than cut its words. */}
          <p id={from} data-part="request-from" className="fact flex min-w-0 grow flex-wrap items-baseline gap-x-4">
            {asked && <span className="min-w-0 wrap-break-word">{sentence} </span>}
            {facts}
            {stands && <span data-part="request-stands">{stands}</span>}
          </p>
          {aside && (
            <div className="-my-1.75 -mr-3 flex shrink-0 phone:-my-3.25 phone:*:min-h-11">{aside}</div>
          )}
        </div>
      )}
      <h2 {...title} aria-describedby={known ? from : undefined}>
        {asked ?? sentence}
      </h2>
    </>
  );
}

/** Its project, since when it waits, and when it has to be answered. */
function Facts({ project, since, until, at }: { project?: string | null; since?: string; until?: number | null; at: string }) {
  const now = Date.parse(at);
  const age = now - Date.parse(since ?? '');
  const waits = Number.isFinite(age) && (age < 60_000 ? 'vient d’arriver' : `attend depuis ${span(age)}`);
  const due = until != null && Number.isFinite(new Date(until).getTime()) && (
    <time
      dateTime={new Date(until).toISOString()}
      className={cn('text-[length:inherit] font-medium whitespace-normal', until <= now ? 'text-warning' : 'text-foreground')}
    >
      {until <= now ? `échéance dépassée ${dated('depuis', until, at)}` : `à répondre ${dated('avant', until, at)}`}
    </time>
  );
  return (
    <>
      {project && <span className="in-data-brief:hidden">{project} </span>}
      {(waits || due) && (
        <span className={due ? undefined : 'in-data-brief:hidden'}>
          {waits}
          {waits && due && ', '}
          {due}{' '}
        </span>
      )}
    </>
  );
}

/**
 * A question of an agent: where it comes from and since when, the question as its title, then its reasons, with what
 * waiting costs beside them. With columns the reasons are read on the page beside, and a text that no question can
 * tell shows its first three lines, two in a low window or where the Chief tells what moved.
 */
export function Asked({
  text,
  project,
  since,
  until,
  at,
  pictured,
  stands,
  told,
  children,
  ...lead
}: Omit<LeadProps, 'says' | 'asked' | 'facts'> & {
  text: string;
  project?: string | null;
  /** When it was asked. */
  since?: string;
  until?: number | null;
  at: string;
  /** Its answers are two images. */
  pictured?: boolean;
  /** What comes between the title and the reasons: what has become of it. */
  told?: ReactNode;
  /** What waiting costs. */
  children?: ReactNode;
}) {
  const beside = useContext(Beside);
  const wide = useMedia(columns);
  const whole = useRef<HTMLParagraphElement>(null);
  const [cut, setCut] = useState(false);
  const short = !!beside && wide;
  useLayoutEffect(() => {
    const lines = whole.current;
    if (!lines) return;
    const measure = () => setCut(lines.scrollHeight > lines.clientHeight + 1);
    measure();
    const sizes = new ResizeObserver(measure);
    sizes.observe(lines);
    return () => sizes.disconnect();
  }, [text, short]);
  const facts = <Facts project={project} since={since} until={until} at={at} />;
  const report = watchdog(text);
  if (report)
    return (
      <>
        <Lead {...lead} says=", à vérifier" facts={facts} asked={report.title} stands={stands} />
        {told}
        <p className={cn(why, 'mt-4')}>{report.body}</p>
        {children && <div className="mt-4">{children}</div>}
        <details className="mt-2 text-sm text-muted-foreground">
          <summary className="w-fit cursor-pointer rounded-sm text-muted-foreground">Rapport technique</summary>
          <p className="m-0 mt-2 whitespace-pre-wrap wrap-anywhere">{text}</p>
        </details>
      </>
    );
  const alone = questionAlone(text);
  const rest = alone ? restOf(alone) : text.trim();
  const reads = !!rest && !(alone && beside);
  /** The way back to the words, and to the images, that the page beside holds no more. */
  const way = beside && beside !== true && (alone ? !!rest || pictured : cut || pictured) && (
    <Button variant="ghost" className="-mx-3 -my-2" onClick={beside}>
      Lire pourquoi
    </Button>
  );
  return (
    <>
      <Lead
        {...lead}
        says={alone ? undefined : lead.over ? ' n’attend plus ta décision.' : ' attend ta décision.'}
        facts={facts}
        asked={alone?.question}
        stands={(way || stands) && <>{way}{stands}</>}
      />
      {told}
      {(reads || children) && (
        <div data-part="reasons" className="mt-4 grid items-start gap-x-10 gap-y-4 @min-[52rem]/day:grid-cols-[minmax(0,1fr)_minmax(0,18rem)]">
          {reads && (
            <p
              ref={alone ? undefined : whole}
              data-part={alone ? 'request-why' : 'request-text'}
              className={cn(why, short && 'line-clamp-3 text-base in-data-brief:line-clamp-2 [@media(height<50rem)]:line-clamp-2')}
            >
              {rest}
            </p>
          )}
          {children}
        </div>
      )}
    </>
  );
}

/** What has become of a question, or of its answer, said between the question and its reasons. */
export function News({ warns, title, children }: { warns?: boolean; title: string; children: ReactNode }) {
  return (
    <section
      data-part="request-news"
      role={warns ? 'alert' : 'status'}
      className={cn(
        'mt-3 grid max-w-(--answers) gap-1 rounded-lg px-4 py-3 text-sm wrap-anywhere text-foreground',
        warns ? 'bg-(--warning-wash)' : 'bg-secondary',
      )}
    >
      <h3 className={cn('m-0 text-sm font-semibold', warns && 'text-warning')}>{title}</h3>
      <p className="m-0 text-pretty text-foreground">{children}</p>
    </section>
  );
}

/**
 * The button that answers. It keeps its place and its size: an outline until it can act, then the only
 * filled one. « ↵ » is in it while Enter would press it, in the room its sides leave. From a text, Enter does it with
 * Ctrl or Cmd: its sides have that room as long as a text is open, or a press that takes the focus away would fall beside.
 */
export function Go({
  able: ready,
  quiet,
  waiting,
  className,
  children,
  ...props
}: Omit<ComponentProps<typeof Button>, 'variant'> & { able: boolean; /** It answers nothing. */ quiet?: boolean }) {
  const able = ready || !!waiting;
  return (
    <Button
      variant={able && !quiet ? 'default' : 'outline'}
      waiting={waiting}
      aria-disabled={!able}
      className={cn(
        'group/go min-w-28 px-(--side) [--side:1.5rem]',
        able &&
          'group-has-[textarea]/decision:[--side:2rem] focus-visible:px-[calc(var(--side)-0.75rem)] group-has-[[data-enter]:focus]/decision:px-[calc(var(--side)-0.75rem)] group-has-[textarea:focus]/decision:px-2.5 phone:px-6!',
        className,
      )}
      {...props}
    >
      {children}
      {able && (
        <>
          <CornerDownLeft
            aria-hidden
            data-part="enter-key"
            className="hidden size-4 shrink-0 group-focus-visible/go:block group-has-[[data-enter]:focus]/decision:block phone:hidden!"
          />
          <kbd
            aria-hidden
            data-part="act-key"
            data-with={mac() ? '⌘' : 'Ctrl'}
            className="hidden w-9 shrink-0 items-center justify-end gap-0.75 font-sans text-xs/5 font-normal opacity-70 group-has-[textarea:focus]/decision:inline-flex before:content-[attr(data-with)] phone:hidden!"
          >
            <CornerDownLeft className="size-3" />
          </kbd>
        </>
      )}
    </Button>
  );
}

/** « A, B et C », where each part can be a name that opens. */
export const joined = (parts: ReactNode[]) =>
  parts.flatMap((part, i) => (i ? [i === parts.length - 1 ? ' et ' : ', ', part] : [part]));

/** What a request that waits for nothing any more has for button. */
export const onward = (next?: Waiting) => (next ? `Suivant\u00a0: ${next.name ?? next.line}` : 'Fermer');

/** Whether it stands over what comes before it, and not after it. */
const covers = (acts: Element) =>
  acts.getBoundingClientRect().top < (acts.previousElementSibling?.getBoundingClientRect().bottom ?? -Infinity);

/** The line of the button. What explains it is at its right, or over it on a phone, and what waits next comes under it. */
export function Acts({
  stays,
  hint,
  next = [],
  reach,
  openAll,
  wait,
  children,
}: {
  /** It stays at the foot of what scrolls: on a phone only once this is true. */
  stays?: boolean;
  /** Beside the only act, which leaves it room there: it stays where it is, however long the answer that it names. */
  hint?: ReactNode;
  next?: Waiting[];
  /** Puts one of them first, when it can be from here. */
  reach?: (item: Waiting) => () => void;
  /** « Ce qui t’attend ». */
  openAll?: () => void;
  /** What the answer that left waits for. It is said in the place of the hint. */
  wait?: Wait;
  /** The one that answers comes first. */
  children?: ReactNode;
}) {
  const { shown, others } = named(next);
  const acts = useRef<HTMLDivElement>(null);
  /** On a phone it comes over the answers once one is chosen, where a finger can be on its way to another one. */
  const coming = useArrival(acts, useMedia(phone) && !!stays, false);
  return (
    <>
      <div
        ref={acts}
        data-part="request-acts"
        data-stays={stays}
        {...coming}
        onClickCapture={(e) => covers(e.currentTarget) && coming.onClickCapture(e)}
        className="acts flex flex-wrap items-center gap-x-4 gap-y-2"
      >
        <div
          className={cn(
            'flex max-w-full flex-wrap gap-2 phone:w-full phone:max-w-full! phone:*:min-h-11 phone:*:flex-1 phone:[&>:first-child]:basis-full thin:*:basis-auto thin:[&>:first-child]:basis-auto',
            hint && 'has-[>:only-child]:max-w-[max(14.25rem,100%-15.25rem)]',
          )}
        >
          {children}
        </div>
        <WaitingLine wait={wait} className={cn(hint && '-my-3.5 basis-52')}>
          {hint}
        </WaitingLine>
      </div>
      {next.length > 0 && (
        <p data-part="request-next" className="m-0 mt-3 text-pretty">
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
        </p>
      )}
    </>
  );
}
