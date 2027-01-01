import { ArrowDown, ChevronDown, CornerDownLeft, MessageSquare, X } from 'lucide-react';
import { createRef, useCallback, useEffectEvent, useId, useLayoutEffect, useMemo, useRef, type ReactElement, type ReactNode, type Ref, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { FootLine } from '#components/foot-line';
import { StatusLabel, StatusMark } from '#components/status-label';
import { Stopped } from '#components/stopped';
import { Button, firstClick, useFalls } from '#components/ui/button';
import { cn } from '#lib/utils';
import { AgentField, halts, targetOf, useAgentDialogue } from './AgentDialogue';
import { movement } from './beside';
import { dated } from './board';
import { useCall } from './Call';
import { isFinished, type Member, type Scope } from './desktop';
import { composing, type AgentTarget } from './dialogue';
import { asks, briefly, cautionOf, flowOf, leftOf, optionalOf, provedOf, type Files, type Left, type Place, type State } from './flow';
import { isStarting, lower, pieceName, remarksOf, sinceOf, span, type FullOrder, type OrderRow } from './factory';
import type { OrderActs } from './FactoryLine';
import { blocks } from './holds';
import { contradicted, everyOtherGiven, objectionModeOf } from './settle';
import { Markdown } from './Markdown';
import { inView } from './inView';
import { beside, useMedia } from './media';
import { behindModal } from './modal';
import { moving } from './motion';
import { useNewer } from './newer';
import { Live, PullButton, Sigil, Since, type Look } from './OrderFlow';
import { Thread } from './OrderThread';
import { host } from './phone';
import { taken } from './PullFiles';
import type { Pull } from './proofs';
import { watchLevels } from './Remark';
import { Ring } from './Ring';
import { singleKeys, useSingleKeys } from './singleKeys';
import { useStill } from './still';
import { AtRest, Clamped, Notice, Said } from './Subject';
import { threadOf } from './thread';
import { WaitingLine } from './waiting-line';
import type { ChatReference } from './writing';

/** What had the focus is gone from the page, or hidden in it. */
export const adrift = () => document.activeElement === document.body || !document.activeElement?.getClientRects().length;

/** Where a message to it goes, when it has a thread of its own. */
export const addressOf = (scope: Scope, member?: Member) =>
  targetOf(scope, member?.generation ? { memberId: member.id, generation: member.generation, privateRoot: member.privateRoot ?? null } : null);

/** The agent of an order, `by` its name, in a few words: what it does now, or what it waits for. It can go on with something else once it `gave` all. */
function doing(order: OrderRow, { act, mark, word, cause }: State, by: string, member?: Member): Pick<State, 'mark' | 'word'> & { gave?: 'rests' | 'goes on' } {
  const { phase, who, tally: { ms } } = order;
  if (isStarting(order)) return { mark, word: `Fleet lance ${by === 'Son agent' ? 'son agent' : by}` };
  if (act === 'Trancher' || order.setAside) return { mark: 'warning', word: 'Attend ta décision' };
  if (phase === 'delivered' || act === 'Fusionner') {
    if (member?.pane?.state === 'working') return { mark: 'running', word: 'Travaille encore', gave: 'goes on' };
    const work = (['planning', 'building', 'checking', 'reviewing'] as const).reduce((sum, step) => sum + (ms[step] ?? 0), 0);
    return { mark: 'success', word: work ? `A fini, ${span(work)} en tout` : 'A fini', gave: 'rests' };
  }
  if (act === 'Répondre') return { mark, word: 'Attend ta réponse' };
  if (who === 'github') return { mark, word: 'Attend les contrôles' };
  return { mark, word: cause?.head ?? word };
}

interface LoneMargin {
  mark: Look;
  word: string;
  /** Quiet words beside `by` in the head, e.g. « n’est dessus » beside « Personne ». */
  sub?: string;
  /** Accessible name of the right column when no order agent holds it. */
  label?: string;
  /** Extra notes shown in the right column when no agent thread is open. */
  notes?: ReactNode;
}

interface Props {
  scope: Scope;
  /** Says whose talk it is, once the talk has the whole page of a phone. */
  title: string;
  order?: OrderRow;
  /** What happened in it, once that is read. */
  full?: FullOrder;
  state?: State;
  /** State of a lone work without an order. */
  lone?: LoneMargin;
  /** Its agent, when Fleet sees it. */
  member?: Member;
  /** Its pull request, whose corrections leave from the field. */
  pull?: Pull | null;
  /** The exact commit currently shown on the sheet. */
  seenHead?: string;
  /** A newer version arrived on the sheet: corrections never leave for an unseen version. */
  staleVersion?: boolean;
  onReadLatest?: () => void;
  /** They hold a merge that is ready. */
  held: boolean;
  by: string;
  skew: number;
  offline: boolean;
  shown: boolean;
  /** Its whole talk is open, in the place of its last words. */
  whole: boolean;
  talk: (whole: boolean) => void;
  /** Goes on with the Chief, with what the owner had written here. */
  chief?: (words?: Partial<ChatReference>) => void;
  /** Fleet has the message that the owner sent. */
  onSent: () => void;
  /** The page is small: its foot has one line, and its act or its field. */
  folds: boolean;
  /** Its foot has an act. */
  acts: boolean;
  /** It waits for its reply, or says why it did not leave. */
  told: boolean;
  field: RefObject<HTMLTextAreaElement | null>;
  /** What stays at its top and at its bottom, for who measures them. */
  head: Ref<HTMLElement>;
  foot: Ref<HTMLDivElement>;
  /** Where what is said of a line stands, level with it. */
  levels: Ref<HTMLDivElement>;
  /** Where what became of the corrections of a version before is told, under its words. */
  handled: Ref<HTMLDivElement>;
  /** What holds the page that a phone gives to its talk, as something `comes` at its end. */
  hold: (comes?: string, keep?: string) => void;
  /** Where its talk goes on: at its end, on that page, or at a message that is under what is read. */
  toEnd: (asks?: string) => void;
  lead: (row: string) => void;
  /** Shared reading place of the talk across phone rotations between sheet and margin scrollers. */
  talkAt: RefObject<{ end: boolean; row?: string; top?: number }>;
  /** Optional draft handed into the agent's message field without sending it. */
  reference?: ChatReference;
  onReferenced?: () => void;
  /** The objection card shown beside the agent's words when one is contested. */
  objection?: ReactNode;
  /** What is left to its owner. */
  children: ReactNode;
}

/** At the right of a work: who works on it, what they say, and what is left to its owner. */
export function Margin({ scope, title, order, full, state, lone, member, pull, seenHead, staleVersion, onReadLatest, held, by, skew, offline, shown, whole, talk, chief, onSent, folds, acts, told, field, head, foot, levels, handled, hold, toEnd, lead, talkAt, reference, onReferenced, objection, children }: Props) {
  const target = addressOf(scope, member);
  const identity = JSON.stringify(target);
  const notes = useMemo(() => createRef<HTMLDivElement>(), [identity]);
  const levelBox = useRef<HTMLDivElement>(null);
  const setLevelBox = useCallback(
    (el: HTMLDivElement | null) => {
      levelBox.current = el;
      if (typeof levels === 'function') levels(el);
      else if (levels) levels.current = el;
    },
    [levels],
  );
  const still = useStill(notes);
  const sided = useMedia(beside);
  const layout = useRef({ whole, sided });
  layout.current = { whole, sided };
  useLayoutEffect(() => {
    const el = notes.current;
    if (!el) return;
    const track = () => {
      if (layout.current.whole && layout.current.sided && matchMedia(beside).matches) talkAt.current = still.where();
    };
    for (const moves of ['scroll', 'click']) el.addEventListener(moves, track, { passive: true });
    return () => {
      for (const moves of ['scroll', 'click']) el.removeEventListener(moves, track);
    };
  }, [notes]);
  useLayoutEffect(() => (levelBox.current ? watchLevels(levelBox.current) : undefined), []);
  const open = order ? order.closedAt === null : true;
  const late = open && offline;
  /** There is something to read of it: what was said, or what happened. */
  const opens = !!target || !!full?.facts.length || whole;
  const letters = useSingleKeys();
  const key = useEffectEvent((e: KeyboardEvent) => {
    if (!shown || !opens || e.key.toLowerCase() !== 't' || e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented) return;
    if (!singleKeys() || composing(e) || behindModal(e) || !(e.target instanceof Element) || taken(e.target)) return;
    e.preventDefault();
    if (e.repeat) return;
    flushSync(() => talk(!whole));
    if (adrift()) notes.current!.focus({ preventScroll: true });
  });
  useLayoutEffect(() => {
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, []);
  const offlineWord = `${scope.lost ?? 'Hors connexion'}, état ${dated('de', scope.board.at, scope.board.at)}`;
  const status: { mark: Look; word: string; gave?: 'rests' | 'goes on' } = order && state
    ? late
      ? { mark: 'muted', word: offlineWord }
      : doing(order, state, by, member)
    : late
      ? { mark: 'muted', word: offlineWord }
      : { mark: lone?.mark ?? 'resting', word: lone?.word ?? '' };
  const { mark, word, gave } = status;
  return (
    <aside aria-label={lone?.label ?? 'Son agent'} className="order-margin">
      <header ref={head} className="order-who">
        <div>
          {whole && <b data-part="whose">{title}</b>}
          <b data-part="who">{by}</b>
          {lone?.sub && <span className="text-muted-foreground">{lone.sub}</span>}
          {opens && (
            <Button
              variant="ghost"
              className="px-2 py-1 text-[0.78125rem]/4.5 font-normal"
              aria-keyshortcuts={letters ? 'T' : undefined}
              title={whole ? undefined : `Tout l’échange${letters ? ' (T)' : ''}`}
              onClick={() => talk(!whole)}
            >
              {whole ? <X aria-hidden className="size-4" /> : <MessageSquare aria-hidden className="size-4" />}
              {whole ? 'Fermer' : 'Échange'}
              {whole && <span className="sr-only"> l’échange</span>}
            </Button>
          )}
        </div>
        {word && (
          <p>
            <Sigil tone={mark} />
            <span>{order && order.suspended != null && open && !late ? `Suspendu : ${order.suspended}` : word}</span>
            {/* The page itself says since when it is held. */}
            {order && state && open && !late && gave !== 'goes on' && !(state.cause && blocks(state.cause)) && <Since at={sinceOf(order)} skew={skew} ago={!!gave} />}
          </p>
        )}
        {order && open && !late && (order.who === 'agent' || gave === 'goes on') && <Live member={member} skew={skew} />}
      </header>
      <div ref={setLevelBox} data-part="levels" />
      <Talk
        key={identity}
        scope={scope}
        target={target}
        member={member}
        pull={pull}
        seenHead={seenHead}
        staleVersion={staleVersion}
        onReadLatest={onReadLatest}
        held={held}
        full={full}
        name={by}
        late={late}
        shown={shown}
        whole={whole}
        talk={talk}
        chief={chief}
        extraNotes={lone?.notes}
        onSent={onSent}
        folds={folds}
        acts={acts}
        told={told}
        notes={notes}
        hold={(comes, keep) => {
          still.hold(comes, keep);
          hold(comes, keep);
        }}
        toEnd={(asks) => {
          talkAt.current = { end: true };
          still.toEnd(asks);
          toEnd(asks);
        }}
        toAt={(row, top) => still.at(row, top)}
        lead={(row) => {
          still.lead(row);
          lead(row);
        }}
        talkAt={talkAt}
        reference={reference}
        onReferenced={onReferenced}
        field={field}
        foot={foot}
        handled={handled}
        objection={objection}
      >
        {children}
      </Talk>
    </aside>
  );
}

/** The words of an agent and the field to it. It holds for one exact agent. A letter draws nothing else again. */
function Talk({ scope, target, member, pull, seenHead, staleVersion, onReadLatest, held, full, name, late, shown, whole, talk, chief, extraNotes, onSent, folds, acts, told, notes, hold, toEnd, toAt, lead, talkAt, reference, onReferenced, field, foot, handled, objection, children }: {
  scope: Scope;
  target: AgentTarget | null;
  name: string;
  /** Its words are those of an earlier hour. */
  late: boolean;
  notes: RefObject<HTMLDivElement | null>;
  extraNotes?: ReactNode;
  toAt: (row?: string, top?: number) => void;
} & Pick<Props, 'member' | 'pull' | 'seenHead' | 'staleVersion' | 'onReadLatest' | 'held' | 'full' | 'shown' | 'whole' | 'talk' | 'chief' | 'onSent' | 'folds' | 'acts' | 'told' | 'hold' | 'toEnd' | 'lead' | 'talkAt' | 'reference' | 'onReferenced' | 'field' | 'foot' | 'handled' | 'objection' | 'children'>) {
  const now = scope.board.at;
  const finished = !member || isFinished(member);
  const stopped = scope.disabled || scope.board.paused ? `${scope.lost ?? 'Fleet en pause'} · Discussion suspendue.` : undefined;
  const reads = shown && !stopped && !!target;
  const live = shown && !!target && !finished;
  const dialogue = useAgentDialogue({
    scope, target, pull, seenHead, staleVersion, name, moved: member ? movement(member) : '', shown, reads, often: !finished, onSent, reference, onReferenced: onReferenced ?? (() => {}),
  });
  const { entries, kept, take, pending, call, written, ready, waits } = dialogue;
  const lines = whole ? threadOf(dialogue, full) : [];
  const focus = () => notes.current?.focus({ preventScroll: true });
  const letters = useRef(written);
  /** Messages and facts arrive independently. The first reading of either is history. */
  const drawn = useRef<{ keys: ReadonlySet<string>; messages: boolean; facts: boolean; loading: boolean }>(undefined);
  const below = useRef<string>(undefined);
  useLayoutEffect(() => {
    const was = drawn.current;
    drawn.current = whole ? {
      keys: new Set(lines.map(({ key }) => key)),
      messages: dialogue.done !== undefined || !!was?.messages,
      facts: !!full,
      loading: dialogue.loading,
    } : undefined;
    const came = was ? lines.filter((line) => {
      if ('note' in line || was.keys.has(line.key)) return false;
      if (!('said' in line)) return was.facts;
      return was.messages && !was.loading && !dialogue.loading;
    }) : [];
    /** What the owner sends leads to the end by itself. */
    const comes = came.find((line) => !('said' in line && line.said.kind === 'mine'))?.key;
    const gap = lines.findIndex((line) => 'note' in line && line.note === 'gap');
    const next = gap < 0 ? undefined : lines[gap + 1]?.key;
    if (comes !== undefined || letters.current === written) hold(comes, next !== below.current ? below.current : undefined);
    below.current = next;
    letters.current = written;
    const timed = came.length > 0 && moving();
    if (!timed) return;
    for (const { key } of came) {
      const row = notes.current!.querySelector<HTMLElement>(`[data-target="${CSS.escape(key)}"]`);
      /** What holds the view reads the place of the row itself. */
      if (row && inView(row)) for (const one of row.children) one.animate([{ opacity: 0, translate: '0 8px' }, {}], timed('settle', 'out'));
    }
  });
  /** A message that leaves shows in the talk, with what becomes of it. */
  const sent = call === 'send' && pending;
  useLayoutEffect(() => {
    if (!sent) return;
    talk(true);
    toEnd('request' + sent);
  }, [sent]);
  const sided = useMedia(beside);
  const opened = useRef({ whole: false, sided });
  useLayoutEffect(() => {
    const was = opened.current;
    opened.current = { whole, sided };
    if (was.whole === whole) {
      if (whole && sided && !was.sided) {
        if (talkAt.current.end) toEnd();
        else toAt(talkAt.current.row, talkAt.current.top);
      }
      return;
    }
    if (whole) toEnd(sent ? 'request' + sent : undefined);
    if (whole && adrift()) focus();
    const timed = moving();
    if (timed) notes.current!.animate([{ opacity: 0.3, translate: '0 8px' }, {}], timed('settle', 'out'));
  }, [whole, sided]);
  /** What came under what is read, once the page stands where it goes. */
  const newer = useNewer(notes, entries, whole);
  const falls = useFalls(!!newer);
  const pill = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const timed = newer && moving();
    if (timed) pill.current?.animate([{ translate: '0 8px' }, {}], timed('settle', 'out'));
  }, [!newer]);

  /** What stops the field takes the focus away with it. */
  useLayoutEffect(() => {
    if (live) return () => queueMicrotask(() => document.activeElement === document.body && focus());
  }, [live]);

  const last = entries.filter(({ kind }) => kind === 'said' || kind === 'reply').at(-1);
  const since = entries.filter(({ kind, time, until }) => kind === 'mine' && (until ?? time) > (last?.time ?? -Infinity));
  /** The act that sends the corrections goes with the field. */
  const back = live && waits.length > 0;
  const calls = useCall(shown && 'sheet');
  /** A small foot has room for one of them. */
  const hides = whole ? !told && 'act' : back ? !told && 'act' : acts && !written && !dialogue.pastes.length && !pending && 'field';
  return (
    <>
      <div
        ref={notes}
        role="region"
        aria-label={whole ? `Échange avec ${name}` : `Ce que dit ${name}`}
        tabIndex={whole ? 0 : -1}
        data-whole={whole || undefined}
        className="order-notes"
      >
        <div>
          {!whole && late && <p data-part="dated">Ce que tu lis date {dated('de', now, now)}. Son agent continue peut-être.</p>}
          {whole ? (
            lines.length > 0 && (
              <Thread
                lines={lines}
                name={name}
                now={now}
                before={
                  <Button variant="outline" className="w-fit" disabled={!!call || !reads} waiting={dialogue.loading && 'Lecture…'} onClick={dialogue.before}>
                    Messages précédents
                  </Button>
                }
              />
            )
          ) : (
            last && (
                <Clamped text={last.body} label="Tout lire" lines="under:max-h-40">
                  <Markdown body={last.body} />
                </Clamped>
              )
          )}
          {!whole && since.map((entry) => <Said key={entry.key} entry={entry} now={now} />)}
          {!whole && <div ref={handled} className="empty:hidden" />}
          {!whole && objection}
          {!whole && extraNotes}
          {target ? (
            <Notice dialogue={dialogue} some={whole ? entries.length > 0 : !!last || since.length > 0} reads={reads} live={live} stopped={stopped} focus={focus} />
          ) : (
            member && !finished && <p className="m-0">{stopped ?? 'Discussion indisponible pour ce fil sur cet hôte.'}</p>
          )}
        </div>
      </div>
      <div
        ref={foot}
        className="foot order-foot"
        data-hides={(folds && hides) || undefined}
        data-ready={((ready || back) && !pending) || undefined}
      >
        {calls}
        {whole && (
          <div ref={pill} role="status" className="absolute inset-x-0 bottom-[calc(100%+0.625rem)] flex justify-center empty:hidden" onClickCapture={(e) => falls(e) && e.stopPropagation()}>
            {newer && (
              <button
                type="button"
                data-part="follow-latest"
                className="flex h-8 cursor-pointer items-center gap-1.5 rounded-full bg-popover pr-3 pl-2.5 text-[0.78125rem]/4.5 font-medium text-foreground shadow-overlay hover:bg-surface-strong phone:pr-4 phone:pl-3"
                onClick={() => {
                  lead(newer.first);
                  if (live && !host) field.current?.focus({ preventScroll: true });
                  else focus();
                }}
              >
                <ArrowDown aria-hidden className="size-4" />
                {newer.count > 1 ? `${newer.count} nouveaux messages` : 'Un nouveau message'}
              </button>
            )}
          </div>
        )}
        {live ? (
          <AgentField dialogue={dialogue} name={name} field={field} stopped={stopped} held={held} staleVersion={staleVersion} onReadLatest={onReadLatest} write={() => folds && acts && !back && talk(true)} />
        ) : (
          target && finished && (pending || kept || chief) && (
            <>
              <FootLine>
                {pending
                  ? halts(dialogue, focus)
                  : kept && (
                      <Stopped cause="Cet agent a fini." kept>
                        {chief && (
                          <Button
                            variant="link"
                            className="border-0 p-0 text-foreground phone:min-h-11"
                            onClick={firstClick(() => {
                              const words = take();
                              if (words) chief(words);
                              else focus();
                            })}
                          >
                            Le reprendre avec le Chief
                          </Button>
                        )}
                      </Stopped>
                    )}
              </FootLine>
              {chief && <AtRest words="Demander une suite au Chief…" act={() => chief()} hinted={false} />}
            </>
          )
        )}
        {!(back && held && !told) && children}
      </div>
    </>
  );
}

/** Where its owner goes from an order that is merged. */
export interface Onward {
  /** To the next work that waits for them, when one does. The tab of the merged one closes behind them. */
  next?: { key: string; name: string; open: () => void };
  /** Closes its tab. */
  drop: () => void;
}

/** The one act that is left to the owner of an order, when this window can do it or leads to it. Its `key` names it. */
export function actOf({ order: { pr, phase }, order, state: { act }, acts: { frees, waits, about, done }, recalled, answer, question, blocked, objection, next }: {
  order: OrderRow;
  state: State;
  acts: OrderActs;
  /** It shows as it was read last: only its pull request says whether it was merged since. */
  recalled: boolean;
  /** Leads to the question that its agent asks. */
  answer?: () => void;
  /** Leads to an inline question that is out of view on this sheet. */
  question?: () => void;
  /** Leads to what holds every order. */
  blocked?: () => void;
  /** Leads to the objection card, or notes that a correction was already sent. */
  objection?: { seen: boolean; go: () => void; fixSent?: boolean };
  next?: Onward['next'];
}): ReactElement | undefined {
  if (waits) {
    if (act === 'Trancher' && objection && about === 'retry')
      return done ? (
        <Button key="verify-wait" variant="outline" disabled>
          Attend l’autre relecture
        </Button>
      ) : (
        <Button key="objection" variant={objection.seen ? 'outline' : 'default'} onClick={objection.go}>
          Aller à l’objection
        </Button>
      );
    return frees;
  }
  if (phase === 'delivered')
    return next && (
      <Button key={`next:${next.key}`} variant="outline" data-part="next" title={next.name} className="group" onClick={next.open}>
        <span className="truncate">{`Suivant\u00a0: ${next.name}`}</span>
        <CornerDownLeft aria-hidden className="hidden size-4 shrink-0 group-focus-visible:block phone:hidden!" />
      </Button>
    );
  if (blocked)
    return (
      <Button key="cause" variant="default" onClick={blocked}>
        Voir ce qui bloque
      </Button>
    );
  if (question)
    return (
      <Button key="question" variant="default" onClick={question}>
        Aller à la question
      </Button>
    );
  if (act === 'Répondre')
    return asks(order) && answer ? (
      <Button key="answer" variant="default" onClick={answer}>
        Répondre
      </Button>
    ) : undefined;
  if (act === 'Trancher' && objection)
    return objection.fixSent ? (
      <Button key="fix-sent" variant="outline" disabled>
        Attend la correction
      </Button>
    ) : (
      <Button key="objection" variant={objection.seen ? 'outline' : 'default'} onClick={objection.go}>
        Aller à l’objection
      </Button>
    );
  if (act === 'Fusionner') return pr ? <PullButton key={recalled ? 'pull' : 'merge'} pr={pr} merge={!recalled} variant={recalled ? 'outline' : 'default'} /> : undefined;
  return frees;
}

/** An act can leave with the focus: the way on from a merge takes it, or what says where its order is, or the talk that covers it. */
const leaves = (el: HTMLElement | null) => () => {
  if (!el?.contains(document.activeElement)) return;
  const [act, notes] = [el.closest<HTMLElement>('[data-part=act]')!, el.closest('aside')!.querySelector<HTMLElement>('.order-notes')];
  queueMicrotask(() => {
    for (const one of [act.querySelector<HTMLElement>('[data-part=next]'), act, notes]) if (document.activeElement === document.body) one?.focus({ preventScroll: true });
  });
};

/**
 * Once it is merged, its title and what stands over it go down to their new place, for the act that comes stands where
 * the one before it was. What was merged while its owner was elsewhere is found so.
 */
function useLands(merged: boolean) {
  const own = useRef<HTMLElement>(null);
  const was = useRef(merged);
  const places = useRef(new Map<Element, number>());
  useLayoutEffect(() => () => void (was.current = true), []);
  useLayoutEffect(() => {
    const before = places.current;
    const timed = merged && !was.current && moving();
    was.current = merged;
    places.current = new Map();
    /** On a page that is not drawn there is no place to come from. */
    const foot = own.current?.getClientRects().length && own.current.parentElement;
    if (!foot) return;
    const end = foot.getBoundingClientRect().bottom;
    for (const one of [...foot.children]) {
      const el = one === own.current ? one.querySelector('h2') : one;
      if (!el) continue;
      const over = end - el.getBoundingClientRect().top;
      places.current.set(el, over);
      if (timed && before.has(el)) el.animate([{ translate: `0 ${over - before.get(el)!}px` }, {}], timed('pass', 'out'));
    }
  });
  return own;
}

/** The part of the page that each thing leads to. */
const parts: Record<string, string> = {
  result: 'Résultat',
  building: 'Changement',
  checking: 'Contrôles',
  reviewing: 'Relecture',
  description: 'Description',
  demo: 'Démo',
};
/** What a merge or a PR goes without, each of them to the part that tells it. */
function Names<T extends string>({ all, go }: { all: readonly { says: string; to: T; tone?: 'attention' | 'warning' }[]; go: (to: T) => void }) {
  return all.map(({ says, to, tone }) => (
    <Button
      key={says}
      variant="link"
      data-tone={tone}
      aria-label={`${says}, dans ${parts[to] ?? to}`}
      className={cn('justify-self-start border-0 p-0 text-left text-[0.78125rem]/4.5 text-pretty decoration-(--under) phone:min-h-11', tone ? 'text-foreground' : 'font-normal text-(--say)')}
      onClick={() => go(to)}
    >
      <span>{says}</span>
    </Button>
  ));
}

/**
 * What is left to the owner of an order: what it stands on, what nothing proves of it, and its `button`. Where the page is
 * small, one line says what is not plain, and opens on the rest.
 */
export function Act({ order, state: { act, now, then, word, mark }, acts, files, missing, late, at, button, drop, offline, folds, open, unfold, go, write, inCard }: {
  order: OrderRow;
  state: State;
  acts: OrderActs;
  files: Files;
  /** What its merge did not wait for, by name. */
  missing: string[];
  /** The hour of the reading that it comes from, when it is not the last one. */
  late?: string;
  at: string;
  button?: ReactElement;
  /** Closes the tab of a merged one. */
  drop: () => void;
  offline: boolean;
  folds: boolean;
  open: boolean;
  unfold: (open: boolean) => void;
  /** Leads to a part of the page. */
  go: (to: Place) => void;
  /** Opens the talk, to write in it. */
  write?: () => void;
  /** The objection card is visible, so a retry wait or refusal is announced there once. */
  inCard?: boolean;
}) {
  const id = useId();
  const closed = order.closedAt !== null;
  const merged = order.phase === 'delivered';
  const own = useLands(merged);
  const ownWait = inCard && acts.about === 'retry' ? undefined : acts.wait;
  const ownProblem = inCard && acts.about === 'retry' ? undefined : acts.problem;
  const named = !!(act || button) || closed;
  /** What comes next is not known without a connection. */
  if (offline && !named && !ownProblem) return null;
  const brief = named && folds && !open;
  const merges = act === 'Fusionner';
  const dismissed = !!order.setAside;
  const settles = act === 'Trancher';
  const off = settles && contradicted(order);
  const settleTitle = off ? 'Contraire à ta demande' : everyOtherGiven(order) ? `Prêt, sauf ${lower(word)}` : word;
  const dates = late && (merges || settles) && `, d’après l’état ${dated('de', late, at)}`;
  const title = dates ? (merges && !dismissed ? 'Prêt' : settles ? settleTitle : word) + dates : settles ? settleTitle : word;
  const left = leftOf(order, files);
  const first = left.filter(({ tone }) => tone);
  const checkingContested = objectionModeOf(order) === 'checking';
  const words = (merges && !dismissed) || settles ? undefined : brief && act !== 'Débloquer' ? undefined : merged ? then : (named || !offline) && [now, then].filter(Boolean).join(' ');
  const settleLeft = off ? left.filter(({ says }) => !says.startsWith('Contredit par la relecture')) : left;
  const settleShort = settleLeft.length ? `${settleTitle}. ${briefly(settleLeft)}` : settleTitle;
  /** Folded, what nothing proves stands in the place of the title: the tab under it says the state. */
  const short = brief && (merged ? word : merges && !dates ? briefly(left) : settles && !dates && settleShort);
  /** Under a title that says something else. */
  const told = dates ? left : [];
  const optional = closed ? optionalOf(order) : undefined;
  /** What its act waits for takes their place, unless the owner asks for them. */
  const shows = !!ownProblem || (folds && open);
  const points = (
    <div id={id} data-part="points" data-brief={brief || undefined}>
      {words && <p>{words}</p>}
      {checkingContested && !offline && <p>La fusion attend les contrôles et ta décision.</p>}
      {brief ? told.length > 0 && <p>{briefly(left)}</p> : <Names all={first} go={go} />}
      {!brief && (merges || settles) && provedOf(order, files).map((says) => <p key={says}>{says}</p>)}
      {!brief && <Names all={left.filter(({ tone }) => !tone)} go={go} />}
      {missing.length > 0 && (
        <StatusLabel as="p" tone="warning">
          Fusionné alors qu’il manquait encore ceci : {missing.map((name) => lower(pieceName(name))).join(', ')}.
        </StatusLabel>
      )}
      {optional && (
        <StatusLabel as="p" tone={optional.tone}>
          {optional.words}.
        </StatusLabel>
      )}
    </div>
  );
  return (
    <ActBox
      own={own}
      ariaLabel={named ? title : 'La suite'}
      id={id}
      heading={
        named
          ? folds
            ? <><StatusMark tone={dates ? 'muted' : mark} /><span>{title}</span></>
            : <><Ring at={flowOf(order).at} tone={dates ? 'muted' : mark} says seen />{title}</>
          : undefined
      }
      short={short || undefined}
      shortPrefix={!merged && !settles ? `${word}. ` : undefined}
      button={button}
      folds={folds}
      open={open}
      unfold={unfold}
      write={!merged ? write : undefined}
      writeLabel="Écrire à son agent, et lire tout l’échange"
      guardDouble={merges || settles}
      fallKey={button?.key ?? (merged ? 'merged' : undefined)}
    >
      {shows && points}
      <WaitingLine wait={ownWait} problem={ownProblem}>{!shows && points}</WaitingLine>
      {merged && (
        <Button variant="ghost" data-part="drop" className="max-w-none text-nowrap px-2 py-1 text-[0.78125rem]/4.5 font-normal phone:min-h-11" onClick={drop}>
          Fermer l’onglet
        </Button>
      )}
    </ActBox>
  );
}

/** Shared foot chrome for `Act` (orders) and `LoneAct` (lone PRs). */
function ActBox({
  own,
  ariaLabel,
  id,
  heading,
  short,
  shortPrefix,
  button,
  folds,
  open,
  unfold,
  write,
  writeLabel,
  guardDouble,
  fallKey,
  children,
}: {
  own?: RefObject<HTMLElement | null>;
  ariaLabel: string;
  id: string;
  heading?: ReactNode;
  short?: string;
  shortPrefix?: string;
  button?: ReactElement;
  folds: boolean;
  open: boolean;
  unfold: (open: boolean) => void;
  write?: () => void;
  writeLabel: string;
  guardDouble?: boolean;
  fallKey: unknown;
  children: ReactNode;
}) {
  const pen = useRef<HTMLButtonElement>(null);
  const falls = useFalls(fallKey);
  return (
    <section
      ref={own}
      data-part="act"
      data-step="ready"
      tabIndex={-1}
      aria-label={ariaLabel}
      onClickCapture={(e) => !pen.current?.contains(e.target as Node) && falls(e) && e.stopPropagation()}
    >
      {heading && (
        <h2>
          {folds ? (
            <button type="button" aria-expanded={open} aria-controls={id} onClick={() => unfold(!open)}>
              {short ? (
                <span data-part="short">
                  {shortPrefix && <span className="sr-only">{shortPrefix}</span>}
                  {short}
                </span>
              ) : (
                heading
              )}
              <ChevronDown aria-hidden className={cn('ml-auto size-4', open && 'rotate-180')} />
            </button>
          ) : (
            heading
          )}
        </h2>
      )}
      {children}
      {button && (
        <div
          key={button.key}
          ref={leaves}
          data-part="does"
          data-folds={folds || undefined}
          data-pen={(folds && !!write) || undefined}
          onClickCapture={(e) => guardDouble && e.detail > 1 && !pen.current?.contains(e.target as Node) && e.stopPropagation()}
          onKeyDownCapture={(e) => {
            if (guardDouble && e.repeat && /^(Enter| )$/.test(e.key) && !pen.current?.contains(e.target as Node)) {
              e.preventDefault();
              e.stopPropagation();
            }
          }}
        >
          {folds && write && (
            <Button ref={pen} variant="outline" size="icon" aria-label={writeLabel} onClick={write}>
              <MessageSquare aria-hidden className="size-4" />
            </Button>
          )}
          {button}
        </div>
      )}
    </section>
  );
}

/** Foot section of a lone PR sheet, reusing `ActBox` and `Names`. */
export function LoneAct({
  title,
  mark,
  proved,
  left,
  extra,
  actions,
  button,
  guardDouble,
  folds,
  open,
  unfold,
  go,
  write,
}: {
  title: string;
  mark: State['mark'];
  proved: string[];
  left: readonly { says: string; brief: string; to: string; tone?: 'attention' | 'warning' }[];
  extra?: ReactNode;
  actions?: ReactNode;
  button?: ReactElement;
  guardDouble?: boolean;
  folds: boolean;
  open: boolean;
  unfold: (open: boolean) => void;
  go: (to: string) => void;
  write?: () => void;
}) {
  const id = useId();
  const brief = folds && !open;
  const first = left.filter(({ tone }) => tone);
  const rest = left.filter(({ tone }) => !tone);
  return (
    <ActBox
      ariaLabel={title}
      id={id}
      heading={<><StatusMark tone={mark} /><span>{title}</span></>}
      button={button}
      folds={folds}
      open={open}
      unfold={unfold}
      write={write}
      writeLabel="Écrire au sujet de cette PR"
      guardDouble={guardDouble}
      fallKey={button?.key ?? title}
    >
      <div id={id} data-part="points" data-brief={brief || undefined}>
        {brief ? left.length > 0 && <p>{left.map((item) => item.brief).join(', ')}</p> : <Names all={first} go={go} />}
        {!brief && proved.map((says) => <p key={says}>{says}</p>)}
        {!brief && <Names all={rest} go={go} />}
        {!brief && extra}
      </div>
      {actions && <div className={cn(brief && 'phone:hidden [@media(width<60rem)_and_(height<30rem)]:hidden')}>{actions}</div>}
    </ActBox>
  );
}
