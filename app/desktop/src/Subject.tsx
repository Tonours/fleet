import { ArrowUp, ChevronRight, CornerDownLeft } from 'lucide-react';
import {
  memo,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from 'react';
import { flushSync } from 'react-dom';
import { Sent } from '#components/about';
import { bubble } from '#components/answered';
import { Dot } from '#components/dot';
import { FootLine } from '#components/foot-line';
import { Page, type Place } from '#components/page';
import { Stopped } from '#components/stopped';
import { Button, firstClick } from '#components/ui/button';
import { Kbd, underThumb } from '#components/ui/kbd';
import { cn } from '#lib/utils';
import { AgentField, atRest, halts, targetOf, useAgentDialogue, type Dialogue } from './AgentDialogue';
import { Details } from './AgentDetail';
import { inFull, standing, toldApart, type AgentExactRef, type ObservedAgent, type ObservedRoster } from './agents';
import { movement, type Asking } from './beside';
import { dated, dateLabel } from './board';
import { useCall } from './Call';
import type { AnswerKeys } from './Decision';
import type { Scope } from './desktop';
import { composing, directOnly, exchange, type AgentTarget } from './dialogue';
import { extractOriginalDraftFromBody } from './dialogueState';
import { Silent } from './Holding';
import { Markdown } from './Markdown';
import { columns, phone, useMedia } from './media';
import { shortName, wholeName } from './names';
import { OptionImages } from './OptionPreview';
import { assemble } from './pasted';
import { PullSection, seenPull } from './PullSection';
import { watchdog } from './question';
import { lastSaid, parted, worked, type Entry } from './session';
import { SendBack } from './SendBack';
import { useSingleKeys } from './singleKeys';
import { useStill } from './still';
import { tones } from './SubjectList';
import { kindOf } from './subjects';
import { named } from './useWalk';
import type { Waiting } from './waiting';
import { Leaving } from './waiting-line';
import { Withdrawn } from './Withdrawn';
import type { ChatReference } from './writing';

const gone = 'Cette activité a changé ou ne figure plus dans le dernier relevé. Aucune autre session n’a été substituée.';

interface Props extends Place {
  scope: Scope;
  /** Every agent of the reading, the ones that sleep and the ones that have finished too. */
  roster: ObservedRoster;
  /** None while the decision that names it is being read, or when this reading has no such thread. */
  agent?: AgentExactRef;
  /** Null once this exact agent is no longer in the reading. */
  item: ObservedAgent | null;
  /** The first column asks for it. */
  asks: boolean;
  /** What it asks there, whose words this page took. Null for a report about it, which the first column tells whole. */
  request: Asking | null;
  /** The first thing it waits for, when that is not what the first column asks. */
  waits?: Waiting;
  /** Puts its question first. */
  respond?: () => void;
  /** Writes to the Chief about it, or goes on there with what the owner wrote here. */
  talk?: (words?: Partial<ChatReference>) => void;
  /** What the app proposes to tell it, until its field has it. */
  reference?: ChatReference;
  onReferenced: () => void;
  keys: AnswerKeys;
  /** The owner opened it: it is read every 2 s. */
  opened: boolean;
  /** A key passes over it: it is read once the owner stays on it. */
  walked: boolean;
  /** Its field is the live one. */
  writing: boolean;
  /** A message left for it. */
  onSent: () => void;
  /** The window has three columns. */
  three: boolean;
  write: () => void;
}

/** What it asks, in its own words, and since when. */
interface Asked {
  /** The id of its decision. A linked question has one of its own, known only once the decision is read. */
  id: string;
  text: string;
  at?: string;
  /** Its answers are images, shown here. */
  question?: Asking['question'];
}

/** The words over all that came since: those of a request, else the last ones of the agent. */
interface Top extends Pick<Asked, 'id' | 'text' | 'question'> {
  at?: number;
  /** When the page took them, for a request whose time is not known: only what comes after can be a reply. */
  taken?: number;
  /** Shown as they were written, not as Markdown. */
  plain?: boolean;
}

/** Keys pass over names faster than anyone reads: what they show is read after this. */
const stay = 150;

/** A key brought the owner here, and they stayed. */
function useStays(walks: boolean) {
  const [stays, settle] = useState(false);
  if (!walks && stays) settle(false);
  useEffect(() => {
    if (!walks) return;
    const timer = setTimeout(() => settle(true), stay);
    return () => clearTimeout(timer);
  }, [walks]);
  return stays;
}

/** The words of a question, as they were written. */
const Plain = ({ text }: { text: string }) => <p className="m-0 text-base whitespace-pre-wrap text-foreground">{text.trim()}</p>;

/** What a long text starts with: three lines of a mission or of its terminal, unless `lines` gives it more. */
export function Clamped({ text, label, lines = 'max-h-15', children }: { text: string; label: string; lines?: string; children: ReactNode }) {
  const box = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [long, setLong] = useState(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || open) return;
    const measure = () => setLong(el.scrollHeight > el.clientHeight + 1);
    measure();
    /** The window can get narrower. */
    const sizes = new ResizeObserver(measure);
    sizes.observe(el);
    return () => sizes.disconnect();
  }, [text, open]);
  return (
    <>
      <div ref={box} className={cn(!open && [lines, 'overflow-hidden **:-outline-offset-2'])}>{children}</div>
      {long && (
        <Button variant="link" className="h-auto p-0" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? 'Réduire' : label}
        </Button>
      )}
    </>
  );
}

/** One thing of the exchange, with its time. All are listed anew for each letter to the agent: only what changed is drawn. */
export const Said = memo(function Said({ entry: { key, kind, body, source, time, status, wait }, now, past }: { entry: Entry; now: string; past?: boolean }) {
  if (kind === 'mine') {
    const { reference } = extractOriginalDraftFromBody(body);
    return (
      <article data-target={key} className={cn(bubble, 'text-base')}>
        <span className="sr-only">Toi</span>
        {reference && <Sent reference={reference} />}
        <p className="m-0 text-base whitespace-pre-wrap text-foreground">
          {reference ? body.slice(body.indexOf('\n\n') + 2) : body}
        </p>
        <p role="status" className="m-0 mt-1">
          <span className="mr-1">{wait ? <Leaving wait={wait} /> : status}</span> {Number.isFinite(time) && <time>{dateLabel(time, now)}</time>}
        </p>
      </article>
    );
  }
  const who = kind === 'brief' ? 'Mission' : kind === 'step' ? 'Dans son terminal' : source;
  const text =
    kind === 'step' ? <p className="m-0 whitespace-pre-wrap">{body.trim()}</p> : <Markdown body={body} />;
  return (
    <article data-target={key} className="grid min-w-0 gap-1">
      <p className="m-0 text-sm">
        {who && <span className="mr-1">{who}</span>} <time>{dateLabel(time, now)}</time>
      </p>
      {past && (kind === 'brief' || kind === 'step') ? (
        <Clamped text={body} label={kind === 'brief' ? 'Voir la consigne complète' : 'Tout voir'}>
          {text}
        </Clamped>
      ) : (
        text
      )}
    </article>
  );
}, (was, { entry, now, past }) =>
  was.now === now && was.past === past && (Object.keys(entry) as (keyof Entry)[]).every((key) => was.entry[key] === entry[key]));

/** What stands in the place of the words of an agent: nothing was read yet, there is nothing to read, or it failed. */
export function Notice({ dialogue, some, reads, live, stopped, focus }: {
  dialogue: Dialogue;
  /** Words show already. */
  some: boolean;
  reads: boolean;
  /** A live field says on its own line that the messages to its agent failed. */
  live: boolean;
  stopped?: string;
  focus: () => void;
}) {
  const { known, extended } = dialogue;
  const failed = !stopped && (dialogue.streamFailed || (dialogue.readFailed && !live));
  const words = failed
    ? dialogue.missed
      ? 'Les messages précédents n’ont pas pu être lus.'
      : 'Son dernier message n’a pas pu être lu.'
    : some || (stopped && !known)
      ? null
      : !known
        ? reads && (extended ? 'Chargement…' : directOnly)
        : !extended
          ? directOnly
          : !dialogue.matched
            ? 'Aucune conversation de terminal identifiée.'
            : dialogue.more
              ? 'Aucun message récent de l’agent.'
              : 'Aucun message de l’agent pour le moment.';
  return (
    words && (
      <p role={failed ? 'status' : undefined} className="m-0 text-sm/6">
        {words}{' '}
        {failed && (
          <Button
            variant="link"
            className="p-0"
            onClick={() => {
              focus();
              dialogue.retry();
            }}
          >
            Réessayer
          </Button>
        )}
      </p>
    )
  );
}

/** What the owner reads of an agent, its PR, and the field to it. It holds for one exact agent. */
function Exchange({
  scope,
  target,
  pull,
  name,
  moved,
  shown,
  reads,
  often,
  asked,
  brought,
  respond,
  talk,
  reference,
  onReferenced,
  stopped,
  finished,
  live,
  write,
  onSent,
  field,
  heading,
  hold,
  toTop,
  toEnd,
  atTop,
  unfolds,
  line,
  children,
}: {
  scope: Scope;
  target: AgentTarget | null;
  /** Its pull request, whose corrections leave from the field. */
  pull?: ReturnType<typeof seenPull>;
  name: string;
  moved: string;
  shown: boolean;
  reads: boolean;
  often: boolean;
  asked: Asked | null;
  /** The first column brought what it asks: its words take the place of what is read. */
  brought: boolean;
  respond?: () => void;
  talk?: Props['talk'];
  reference?: ChatReference;
  onReferenced: () => void;
  stopped?: string;
  finished: boolean;
  live: boolean;
  write: () => void;
  onSent: () => void;
  field: RefObject<HTMLTextAreaElement | null>;
  heading: RefObject<HTMLHeadingElement | null>;
  hold: () => void;
  toTop: () => void;
  toEnd: () => void;
  atTop: () => boolean;
  /** Its work shows without being asked for. */
  unfolds: boolean;
  /** Said over the field. */
  line?: ReactNode;
  /** Its PR. */
  children?: ReactNode;
}) {
  const now = scope.board.at;
  const dialogue = useAgentDialogue({
    scope, target, pull, name, moved: moved + (asked?.id ?? ''), shown, reads, often, onSent, reference, onReferenced,
  });
  const { entries, done, earlier, ready, kept, take, pending, call, waits, locked, unsaved } = dialogue;
  // Re-anchor scroll synchronously on every Exchange commit (e.g. prepending older messages)
  // rather than waiting a frame for Subject's ResizeObserver. A letter moves nothing but its field.
  const letters = useRef(dialogue.written);
  useLayoutEffect(() => {
    if (letters.current === dialogue.written) hold();
    letters.current = dialogue.written;
  });

  const last = lastSaid(entries);
  const request: Top | null = asked && {
    ...asked,
    id: 'request:' + asked.id,
    at: asked.at ? Date.parse(asked.at) : undefined,
    taken: Date.parse(now),
    plain: true,
  };
  const newest: Top | null = request ?? (last ? { id: last.key, at: last.time, text: last.body } : null);
  /**
   * A question stays there with its images once it is answered, until its agent asks again. It never takes the
   * place of last words by itself.
   */
  const [top, choose] = useState(request);
  const changed = request && (request.id !== top?.id || request.text !== top.text || request.question !== top.question);
  if (changed && (brought || !top || top.plain)) choose(request);
  else if (!top && newest) choose(newest);
  /** The same words can be asked again: they show from their first line too. */
  const words = top?.plain ? top.id + top.text : undefined;
  const read = useRef(words);
  useLayoutEffect(() => {
    if (read.current === words) return;
    read.current = words;
    if (words !== undefined) toTop();
  }, [words]);
  /** It comes back into view: its first reading says what shows whole, unless the owner reads further down. */
  const [back, comes] = useState(false);
  const [seen, see] = useState(shown);
  if (shown !== seen) {
    see(shown);
    comes(shown);
  }
  useLayoutEffect(() => {
    if (!back || done === undefined) return;
    comes(false);
    // Preserve an answered plain question (with its images) until the agent asks again.
    if (newest && newest.id !== top?.id && (!top?.plain || newest.plain) && atTop()) choose(newest);
  });

  const rest = entries.filter(({ key }) => key !== top?.id);
  const { past, since } = parted(rest, top?.at ?? top?.taken);
  const older = past.length > 0 || earlier;
  const [open, unfold] = useState(unfolds);
  const [wide, widen] = useState(unfolds);
  if (unfolds && !wide) {
    widen(true);
    unfold(true);
  }
  /** Its own words, and what the owner wrote, always show. The rest of its work does once it is unfolded. */
  const behind = ({ kind }: Entry) => kind === 'brief' || kind === 'step' || kind === 'peer';
  const under = since.filter((one) => open || !behind(one));
  const working = past.some(({ kind }) => kind !== 'mine' && kind !== 'reply');
  const times = [...past.filter(({ kind }) => kind !== 'mine').map(({ time }) => time), ...(top && !top.plain ? [top.at!] : [])];
  const until = top?.at === undefined ? '' : dated('jusqu’à', top.at, now);
  const folds = older || since.some(behind);
  const history = useId();

  /** A message on its way leads to the end, wherever the owner reads, and its answer shows there. */
  const sent = call === 'send' && pending;
  const foot = useRef<HTMLDivElement>(null);
  const calls = useCall(shown && 'page');
  const hasFoot = !!(calls || target || line || (finished && talk));
  useLayoutEffect(() => {
    const el = foot.current;
    const scroller = el?.closest<HTMLElement>('[data-part=subject]');
    if (!el || !scroller) return;
    const measure = () => scroller.style.setProperty('--subject-foot', `${el.offsetHeight}px`);
    measure();
    if (typeof ResizeObserver === 'undefined') return () => scroller.style.removeProperty('--subject-foot');
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => {
      observer.disconnect();
      scroller.style.removeProperty('--subject-foot');
    };
  }, [hasFoot]);
  useLayoutEffect(() => {
    if (sent) toEnd();
  }, [sent]);
  const act = useRef<HTMLButtonElement>(null);
  const focus = () => heading.current?.focus({ preventScroll: true });
  /** What a click brings into the field. While it cannot be clicked, what waits there. */
  const drafted = stopped === gone && !dialogue.leaves ? kept : assemble(dialogue.written, dialogue.pastes);
  return (
    <>
      <div className="text-base">
        <div className="grid max-w-(--line) gap-2 py-6">
          {folds ? (
            <button
              type="button"
              data-target="fold"
              aria-expanded={open}
              aria-controls={history}
              onClick={() => unfold(!open)}
              className="flex w-fit max-w-full cursor-pointer items-center gap-1 rounded-sm text-left text-sm/6 text-muted-foreground hover:text-foreground"
            >
              <ChevronRight aria-hidden className={cn('size-4 shrink-0', open && 'rotate-90')} />
              {working
                ? [worked(times, dialogue.more), until].filter(Boolean).join(', ')
                : older
                  ? 'Échanges précédents'
                  : `Travail ${dated('depuis', top?.at ?? since[0].time, now)}`}
            </button>
          ) : (
            top?.at !== undefined && <time className="text-sm/6">{dateLabel(top.at, now)}</time>
          )}
          {folds && open && (
            <div
              id={history}
              data-part="past"
              className="mb-1 grid min-w-0 gap-3 text-sm text-muted-foreground empty:hidden [&_.reading-copy]:text-sm [&_.reading-copy]:text-muted-foreground"
            >
              {earlier && (
                <Button variant="outline" className="w-fit" disabled={!!call || !reads} waiting={dialogue.loading && 'Lecture…'} onClick={dialogue.before}>
                  Messages précédents
                </Button>
              )}
              {dialogue.partial && <p className="m-0">Historique de travail partiel.</p>}
              {past.map((entry) => (
                <Said key={entry.key} entry={entry} now={now} past />
              ))}
            </div>
          )}
          {top && (
            <div data-target="top" className="min-w-0">
              {top.plain ? <Plain text={top.text} /> : <Markdown body={top.text} />}
            </div>
          )}
          {target ? (
            <Notice dialogue={dialogue} some={!!top || since.length > 0} reads={reads} live={live} stopped={stopped} focus={focus} />
          ) : (
            !top && stopped && <p className="m-0 text-sm/6">{stopped}</p>
          )}
        </div>
        {top?.question && <OptionImages question={top.question} />}
        <div className="grid max-w-(--line) gap-6 pb-6 empty:hidden [section+&]:pt-2">
          {under.map((entry) => (
            <div key={entry.key} className="appear min-w-0">
              <Said entry={entry} now={now} />
            </div>
          ))}
          {request && request.id !== top?.id && (
            <div data-target={request.id} className="appear grid min-w-0 gap-1">
              {request.at !== undefined && <time className="text-sm/6">{dateLabel(request.at, now)}</time>}
              <Plain text={request.text} />
            </div>
          )}
          {respond && (
            <Button variant={(ready && live) || waits.length ? 'outline' : 'default'} className="-mt-2 w-fit px-6 phone:min-h-11" onClick={respond}>
              Y répondre
              <CornerDownLeft aria-hidden className="hidden size-4 group-has-[h2:focus-visible]/page:block phone:hidden!" />
            </Button>
          )}
        </div>
      </div>
      {children}
      {pull && <Withdrawn scope={scope} pull={pull} shown={shown} />}
      {hasFoot && (
        <div ref={foot} className="foot">
          {calls}
          {live ? (
            <AgentField dialogue={dialogue} name={name} field={field} stopped={stopped} line={line} write={write} />
          ) : (
            <FootLine>
              {finished ? (
                pending ? halts(dialogue, focus) : kept && (
                  <Stopped cause="Cet agent a fini." kept>
                    {talk && (
                      <Button
                        variant="link"
                        className="border-0 p-0 text-foreground phone:min-h-11"
                        onClick={firstClick(() => {
                          const words = take();
                          if (words) talk(words);
                          else focus();
                        })}
                      >
                        Le reprendre avec le Chief
                      </Button>
                    )}
                  </Stopped>
                )
              ) : stopped ? (
                target && halts(dialogue, focus, stopped)
              ) : (
                pending && !call && <Stopped cause="Envoi à vérifier." />
              )}
              {line}
            </FootLine>
          )}
          {finished
            ? talk && <AtRest words="Demander une suite au Chief…" act={talk} hinted={!respond} />
            : !live && target && (
                <>
                  {!dialogue.foldsWord && <AtRest
                    words={drafted || atRest(waits)}
                    label={drafted ? 'Écrire à l’agent' : undefined}
                    act={write}
                    off={stopped === gone}
                    hinted={!respond}
                    sends={!waits.length}
                  />}
                  {waits.length > 0 && (
                    <SendBack dialogue={dialogue} name={name} act={act} word={write} off={!!stopped || locked || !!pending || unsaved} leave={focus} />
                  )}
                </>
              )}
        </div>
      )}
    </>
  );
}

/** The shape of a field, with its words or the draft it holds. A click brings the live one. */
export function AtRest({ words, label, act, off, hinted, sends = true }: {
  words: string;
  /** Said before a draft. */
  label?: string;
  act: () => void;
  off?: boolean;
  /** Enter on the title does the same. */
  hinted: boolean;
  /** Its own button sends it, once it is alive. */
  sends?: boolean;
}) {
  return (
    <button
      type="button"
      aria-disabled={off}
      onClick={() => !off && act()}
      className="composer-box w-full text-left text-base text-muted-foreground not-aria-disabled:hover:border-muted-foreground aria-disabled:cursor-default aria-disabled:bg-secondary"
    >
      <span className={cn('at-rest truncate', !sends && '[--under:0.6875rem]')}>
        {label && <span className="sr-only">{label} : </span>}
        {words}
      </span>
      {sends && (
        <span aria-hidden className={cn('justify-end', off && 'invisible')}>
          <Kbd className={cn('h-5 min-w-4.5 bg-transparent px-0.5 phone:hidden', hinted ? 'group-has-[h2:focus-visible]/page:bg-chip' : 'group-has-[h2:focus-visible]/page:invisible')}>
            <CornerDownLeft className="size-3.5" />
          </Kbd>
          <span className={cn('flex size-8 items-center justify-center rounded-md bg-chip', underThumb)}>
            <ArrowUp className="size-4" />
          </span>
        </span>
      )}
    </button>
  );
}

/**
 * One agent beside the conversation: the subject at rest, or the one that the owner opened. On one page it covers
 * the conversation. A hidden one is drawn again when it shows.
 */
export const Subject = memo(
  function Subject({
    scope,
    roster,
    agent,
    item,
    asks,
    request,
    waits,
    respond,
    talk,
    reference,
    onReferenced,
    keys,
    opened,
    walked,
    writing,
    three,
    write,
    onSent,
    ...place
  }: Props) {
    const { one, shown, hidden } = place;
    const { board } = scope;
    const shows = shown && !hidden;
    const digits = useSingleKeys();
    /** The answers show beside it: their digits act from here as from the headline. */
    const answers = useMedia(columns) && digits && asks;
    const small = useMedia(phone);

    /** The name that the first column gives it stays for as long as this page. */
    const [asker, keep] = useState(request);
    if (request?.name && (request.name !== asker?.name || request.whole !== asker.whole)) keep(request);
    const about = item ? inFull(item) : agent ? wholeName(agent.agentName, board) : (asker?.whole ?? asker?.name ?? 'Un agent');
    const name = asker?.name ?? (item ? toldApart(item, roster.items) : agent && shortName(agent.agentName, board)) ?? about;
    const member = board.desktop.missions
      .find(({ id }) => id === agent?.missionId)
      ?.members.find(({ id, generation }) => id === agent?.memberId && generation === agent.generation);
    const target = targetOf(scope, agent);
    const finished = !!item?.finished;
    const stopped =
      agent && !item
        ? gone
        : roster.stale
          ? `${scope.lost ?? 'Fleet en pause'} · Discussion suspendue.`
          : target
            ? undefined
            : 'Discussion indisponible pour ce fil sur cet hôte.';
    /** Through an outage or a pause one goes on writing: only the sending waits. */
    const writable = !!target && stopped !== gone && !finished;
    const live = shows && (one || writing) && writable;

    const box = useRef<HTMLDivElement>(null);
    const title = useRef<HTMLHeadingElement>(null);
    const field = useRef<HTMLTextAreaElement>(null);
    const still = useStill(box);
    const stayed = useStays(walked && shows);
    const reads = shows && (!walked || stayed) && !stopped && !!target;

    const enter = () => {
      field.current?.focus({ preventScroll: true });
      return !!field.current;
    };
    /** What stops its field takes the focus away with it: its title holds it until the field is back. */
    const lost = useRef(false);
    useLayoutEffect(() => {
      if (!live) return;
      if (lost.current && document.activeElement === title.current) enter();
      lost.current = false;
      return () =>
        queueMicrotask(() => {
          if (document.activeElement !== document.body) return;
          title.current?.focus({ preventScroll: true });
          lost.current = true;
        });
    }, [live]);
    const begin = () => {
      flushSync(write);
      enter();
    };

    const own = waits?.question && !watchdog(waits.question.text) ? waits.question : null;
    const asked = request
      ? request.text === undefined
        ? null
        : { id: request.decision ?? request.id, text: request.text, at: request.asked, question: one ? null : request.question }
      : own
        ? { id: own.id ?? waits!.key, text: own.text, at: own.createdAt }
        : null;
    const pull = member && seenPull(member, board);
    const unfolds = three && !!item && !pull;

    /** What became of the last « Ouvrir son terminal ». */
    const [told, tell] = useState('');
    if (told && !shows) tell('');
    const session = item?.exactRef?.session;
    const jump = async (session: string) => {
      tell('');
      try {
        await exchange(scope, 'jump', { session });
        tell(`Son terminal est affiché dans herdr${scope.target === 'local' ? '' : `, sur ${scope.target}`}.`);
      } catch (reason) {
        tell(reason === 'rejected' ? 'Cet agent n’a pas de terminal ouvert.' : 'Son terminal n’a pas pu être affiché.');
      }
    };
    const act = respond ?? (finished ? talk : writable ? begin : undefined);

    return (
      <Page
        {...place}
        label={`Discussion · ${name}`}
        title={name}
        whole={about}
        dot={<Dot tone={request ? 'attention' : item && member ? tones[kindOf(member, board)] : undefined} />}
        state={(!request || one) && item ? standing(item) : undefined}
        asks={answers}
        heading={title}
        enter={enter}
        onEnter={act}
        onKeyDown={(e) => {
          if (e.target instanceof HTMLTextAreaElement) {
            if (e.key !== 'Escape' || e.defaultPrevented || composing(e.nativeEvent)) return;
            e.preventDefault();
            title.current?.focus({ preventScroll: true });
          } else if (answers && /^[1-9]$/.test(e.key) && !(e.target as Element).closest(named)) keys.current?.(e);
        }}
        tools={
          item && (
            <Details
              item={item}
              roster={roster}
              at={board.at}
              about={about}
              jump={board.desktop.jump && session && !small && !roster.offline ? () => void jump(session) : undefined}
            />
          )
        }
      >
        <div
          ref={box}
          role="region"
          aria-label="Conversation de l’agent"
          tabIndex={0}
          data-part="subject"
          /** To correct its lines is to write to it: this page stays, and its field is the live one. */
          onFocus={({ target }) => writable && !live && target.closest('[data-part=remark]') && write()}
          className="column scroller min-h-0 flex-1 overscroll-contain [overflow-anchor:none]"
        >
          <div className="flex min-h-full flex-col">
            {item && !finished && !asked && (
              <Silent scope={scope} member={member} offline={roster.stale} onSent={onSent} />
            )}
            <Exchange
              key={JSON.stringify(target)}
              scope={scope}
              target={target}
              pull={pull}
              name={name}
              moved={member ? movement(member) : ''}
              shown={shows}
              reads={reads}
              often={(opened || writing) && !finished}
              asked={asked}
              brought={!!request}
              respond={respond}
              talk={talk}
              reference={reference}
              onReferenced={onReferenced}
              stopped={stopped}
              finished={finished}
              live={live}
              write={live ? write : begin}
              onSent={onSent}
              field={field}
              heading={title}
              hold={still.hold}
              toTop={still.toTop}
              toEnd={still.toEnd}
              atTop={still.atTop}
              unfolds={unfolds}
              line={told && <p role="status" className="m-0">{told}</p>}
            >
              {pull && (
                <PullSection
                  scope={scope}
                  pull={pull}
                  opens={one ? 0 : three ? Infinity : 1}
                  active={shows && (!walked || stayed)}
                  corrects={writable && !!board.desktop.agentSend && !!item?.hears}
                  title={title}
                />
              )}
            </Exchange>
          </div>
        </div>
      </Page>
    );
  },
  (was, now) => was.hidden && now.hidden,
);
