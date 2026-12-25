import { ArrowUp, CornerDownLeft, X } from 'lucide-react';
import { useEffect, useEffectEvent, useId, useLayoutEffect, useRef, useState, type ReactNode, type Ref } from 'react';
import { FootLine } from '#components/foot-line';
import { Stopped } from '#components/stopped';
import { Button } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { cn } from '#lib/utils';
import { lastWords, under, type Asking, type Words } from './beside';
import { dateLabel } from './board';
import type { Scope } from './desktop';
import { cachePrefix, exchange, type AgentTarget } from './dialogue';
import { Markdown } from './Markdown';
import { OptionImages } from './OptionPreview';

interface Props {
  scope: Scope;
  /** Whose session is read. Null when this host does not give it. */
  target: AgentTarget | null;
  /** Its session is read again when this changes. */
  moved: string;
  /** Not when another page has its place. Its place is kept, and nothing is read. */
  shown: boolean;
  name: string;
  /** The name that the list of subjects gives it, with its project. */
  about: string;
  /** The dot of its state, the same as in the list of subjects. */
  dot: ReactNode;
  state?: string;
  /** The first column asks for it. A report about it has no words to read here. */
  asks: boolean;
  request: Asking | null;
  details?: ReactNode;
  /** Only for a subject that the owner opened. */
  close?: () => void;
  /** Why nothing is read nor written now. */
  stopped?: string;
  draft?: string;
  /** Goes to its field, which comes alive. */
  write: () => void;
  /** Its discussion, in the place of its words while its field is alive. */
  live?: ReactNode;
  headingRef?: Ref<HTMLHeadingElement>;
  /** Its pull request, under its words. */
  children?: ReactNode;
}

/**
 * Reads the session when its page shows, then each time that the subject moved. One that is opened is read every
 * 2 s. Nothing read for one agent shows for another.
 */
function useWords(scope: Scope, target: AgentTarget | null, reads: boolean, moved: string, opened: boolean) {
  const { board } = scope;
  const [said, keep] = useState<readonly Words[]>();
  const [read, done] = useState<string>();
  /** The session goes further back. */
  const [more, leave] = useState(false);
  const [failed, fail] = useState(false);
  const [attempt, again] = useState(0);
  const agent = target && cachePrefix(scope) + JSON.stringify(target);
  const [known, meet] = useState(agent);
  if (agent !== known) {
    meet(agent);
    keep(undefined);
    done(undefined);
    fail(false);
  }
  const load = useEffectEvent(async (agent: AgentTarget) => {
    const { epoch } = board.desktop.feed.cursor;
    const [work, direct] = await Promise.all([
      board.desktop.agentStream ? exchange(scope, 'agent-stream', { epoch, target: agent }) : null,
      exchange(scope, 'agent-history', { epoch, target: agent }),
    ]);
    if (direct.messages.some((m) => m.thread !== agent.thread || m.generation !== agent.generation || m.mission !== agent.root))
      throw new Error('Invalid agent history');
    return { last: lastWords(work?.lines ?? [], direct.messages), more: !!work?.more || direct.more };
  });
  if (!reads && read !== undefined) done(undefined);
  const due = reads && (opened || read !== moved);
  useEffect(() => {
    if (!due || !target) return;
    let current = true;
    let timer: number | undefined;
    const next = () => {
      if (opened) timer = window.setTimeout(() => again((n) => n + 1), 2000);
    };
    load(target).then(
      ({ last, more }) => {
        if (!current) return;
        keep((was) => under(was ?? [], last));
        leave(more);
        done(moved);
        fail(false);
        next();
      },
      () => {
        if (!current) return;
        fail(true);
        next();
      },
    );
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [due, agent, moved, opened, attempt]);
  const retry = () => {
    fail(false);
    again((n) => n + 1);
  };
  return { said, more, failed, retry };
}

export function Subject({
  scope, target, moved, shown, name, about, dot, state, asks, request, details, close, stopped, draft, write, live, headingRef, children,
}: Props) {
  const heading = useId();
  /** Once it is answered, its words and its images stay over what comes, until its agent asks again. */
  const [told, remember] = useState(request);
  const changed = request?.id !== told?.id || request?.text !== told?.text || request?.question !== told?.question;
  if (asks && changed) remember(request);
  const column = useRef<HTMLDivElement>(null);
  /** The same words can be asked again: they show from their first line too. */
  const lead = [told?.decision, told?.text].join(' ');
  const read = useRef(lead);
  useLayoutEffect(() => {
    /** Out of view it cannot be scrolled: the words of a new request wait to show from their first line. */
    if (!shown || live || read.current === lead) return;
    read.current = lead;
    column.current!.scrollTop = 0;
  });
  const reads = shown && !live && !request && !stopped && !!target;
  const { said, more, failed, retry } = useWords(scope, target, reads, moved + (told?.id ?? ''), !!close);
  /** Under a question without its time nothing is newer: the words of before would pass for the reply. */
  const since = told ? Date.parse(told.asked ?? '') : 0;
  const newer = request ? [] : (said ?? []).filter(({ at }) => at > since);

  const notice = request
    ? null
    : !target
      ? stopped
      : failed && !stopped
        ? 'Son dernier message n’a pas pu être lu.'
        : told || newer.length || (stopped && !said)
          ? null
          : !said
            ? 'Chargement…'
            : !scope.board.desktop.agentStream
              ? 'Seuls les messages directs sont disponibles sur cet hôte.'
              : more
                ? 'Aucun message récent de l’agent.'
                : 'Aucun message de l’agent pour le moment.';

  return (
    <div data-part="subject" className="group/subject flex h-full min-h-0 min-w-0 flex-col [container-type:size]">
      <div data-part="head" className="gutter">
        {dot}
        <div className="flex min-w-0 flex-1 items-center gap-x-3 max-[75rem]:flex-wrap">
          <h2
            ref={headingRef}
            id={heading}
            tabIndex={-1}
            title={about}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || stopped || !target) return;
              e.preventDefault();
              write();
            }}
            className="min-w-0 shrink-[99999] truncate font-semibold outline-none max-[75rem]:whitespace-normal!"
          >
            {name}
          </h2>
          {state && !request && (
            <p title={state} className="m-0 max-w-3/5 truncate max-[75rem]:max-w-full max-[75rem]:whitespace-normal">
              {state}
            </p>
          )}
        </div>
        <div className={cn('flex shrink-0 items-center', close ? '-mr-2' : '-mr-3')}>
          {details}
          {close && (
            <Button variant="ghost" size="icon" className="phone:size-11" aria-label={'Fermer ' + name} title="Fermer (Échap)" onClick={close}>
              <X aria-hidden className="size-4" />
            </Button>
          )}
        </div>
      </div>
      {live}
      <div ref={column} hidden={!!live} className="column scroller min-h-0 flex-1 scroll-pb-20 overscroll-contain">
        <div className="flex min-h-full flex-col">
          {told?.text && (
            <Said at={told.asked} now={scope.board.at} text={told.text} plain className="max-w-(--line) py-6 text-base" />
          )}
          {told?.question && <OptionImages question={told.question} />}
          {(newer.length > 0 || notice) && (
            // A text right above it has the room between the two.
            <div className="grid max-w-(--line) gap-6 py-6 text-base [div+&]:pt-0">
              {newer.map((words) => (
                <Said key={words.at} {...words} now={scope.board.at} className="appear" />
              ))}
              {notice && (
                <p role={failed ? 'status' : undefined} className="m-0 text-sm/6">
                  {notice}{' '}
                  {failed && !stopped && (
                    <Button
                      variant="link"
                      className="p-0"
                      onClick={() => {
                        document.getElementById(heading)?.focus();
                        retry();
                      }}
                    >
                      Réessayer
                    </Button>
                  )}
                </p>
              )}
            </div>
          )}
          {children}
          {target && (
            <div className="foot">
              <FootLine>{stopped && <Stopped cause={stopped} kept={!!draft} />}</FootLine>
              <button
                type="button"
                aria-disabled={!!stopped}
                onClick={() => !stopped && write()}
                className="composer-box flex w-full cursor-text items-center gap-2 p-1.75 text-left text-base text-muted-foreground not-aria-disabled:hover:border-muted-foreground aria-disabled:cursor-default"
              >
                <span className="min-w-0 flex-1 truncate p-1">
                  {draft && <span className="sr-only">Écrire à l’agent : </span>}
                  {draft || 'Écrire à l’agent…'}
                </span>
                <Kbd aria-hidden className="hidden h-5 group-has-[h2:focus-visible]/subject:inline-flex">
                  <CornerDownLeft className="size-3.5" />
                </Kbd>
                <span aria-hidden className="flex size-8 shrink-0 items-center justify-center rounded-sm border">
                  <ArrowUp className="size-4" />
                </span>
              </button>
            </div>
          )}
        </div>
      </div>
    </div>
  );
}

/** Words and when they were said. Those of a request are shown as they came, those of a session are Markdown. */
function Said({ at, now, text, plain, className }: {
  at?: string | number;
  now: string;
  text: string;
  plain?: boolean;
  className?: string;
}) {
  return (
    <div className={cn('grid min-w-0 gap-2', className)}>
      {!!at && <time className="text-sm/6">{dateLabel(at, now)}</time>}
      {plain ? <p className="m-0 text-base whitespace-pre-wrap text-foreground">{text.trim()}</p> : <Markdown body={text} />}
    </div>
  );
}
