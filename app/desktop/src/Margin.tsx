import { ArrowDown, ChevronDown, MessageSquare, X } from 'lucide-react';
import { createRef, useEffectEvent, useId, useLayoutEffect, useMemo, useRef, type ReactElement, type ReactNode, type Ref, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { FootLine } from '#components/foot-line';
import { StatusLabel, StatusMark } from '#components/status-label';
import { Stopped } from '#components/stopped';
import { Button, firstClick, useFalls } from '#components/ui/button';
import { cn } from '#lib/utils';
import { AgentField, halts, targetOf, useAgentDialogue } from './AgentDialogue';
import { movement } from './beside';
import { dated } from './board';
import { isFinished, type Member, type Scope } from './desktop';
import { composing, type AgentTarget } from './dialogue';
import { asks, cautionOf, flowOf, optionalOf, remarksLeft, weakness, type State } from './flow';
import { pieceName, remarksOf, sinceOf, span, type FullOrder, type OrderRow } from './factory';
import type { OrderActs } from './FactoryLine';
import { Markdown } from './Markdown';
import { inView } from './inView';
import { beside, useMedia } from './media';
import { behindModal } from './modal';
import { moving } from './motion';
import { useNewer } from './newer';
import { Live, PullButton, Sigil, Since } from './OrderFlow';
import { Thread } from './OrderThread';
import { host } from './phone';
import { taken } from './PullFiles';
import { Ring } from './Ring';
import { singleKeys, useSingleKeys } from './singleKeys';
import { useStill } from './still';
import { AtRest, Clamped, Notice, Said } from './Subject';
import { threadOf } from './thread';
import { WaitingLine } from './waiting-line';
import type { ChatReference } from './writing';

/** What had the focus is gone from the page, or hidden in it. */
export const adrift = () => document.activeElement === document.body || !document.activeElement?.getClientRects().length;

/** Its agent, in a few words: what it does now, or what it waits for. It can go on with something else once it `gave` all. */
function doing({ phase, who, tally: { ms } }: OrderRow, { act, mark, word }: State, member?: Member): Pick<State, 'mark' | 'word'> & { gave?: 'rests' | 'goes on' } {
  if (phase === 'delivered' || act === 'Fusionner') {
    if (member?.pane?.state === 'working') return { mark: 'running', word: 'Travaille encore', gave: 'goes on' };
    const work = (['planning', 'building', 'checking', 'reviewing'] as const).reduce((sum, step) => sum + (ms[step] ?? 0), 0);
    return { mark: 'success', word: work ? `A fini, ${span(work)} en tout` : 'A fini', gave: 'rests' };
  }
  if (act === 'Répondre') return { mark, word: 'Attend ta réponse' };
  if (act === 'Trancher') return { mark: 'warning', word: 'Attend ta décision' };
  if (who === 'github') return { mark, word: 'Attend les contrôles' };
  return { mark, word };
}

interface Props {
  scope: Scope;
  /** Says whose talk it is, once the talk has the whole page of a phone. */
  title: string;
  order: OrderRow;
  /** What happened in it, once that is read. */
  full?: FullOrder;
  state: State;
  /** Its agent, when Fleet sees it. */
  member?: Member;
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
  /** What holds the page that a phone gives to its talk, as something `comes` at its end. */
  hold: (comes?: string, keep?: string) => void;
  /** Where its talk goes on: at its end, on that page, or at a message that is under what is read. */
  toEnd: (asks?: string) => void;
  lead: (row: string) => void;
  /** What is left to its owner. */
  children: ReactNode;
}

/** At the right of an order: who works on it, what they say, and what is left to its owner. */
export function Margin({ scope, title, order, full, state, member, by, skew, offline, shown, whole, talk, chief, onSent, folds, acts, told, field, head, foot, hold, toEnd, lead, children }: Props) {
  const target = targetOf(scope, member?.generation ? { memberId: member.id, generation: member.generation, privateRoot: member.privateRoot ?? null } : null);
  const identity = JSON.stringify(target);
  const notes = useMemo(() => createRef<HTMLDivElement>(), [identity]);
  const still = useStill(notes);
  const open = order.closedAt === null;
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
  const { mark, word, gave } = late ? { mark: 'muted' as const, word: `${scope.lost ?? 'Hors connexion'}, état ${dated('de', scope.board.at, scope.board.at)}` } : doing(order, state, member);
  return (
    <aside aria-label="Son agent" className="order-margin">
      <header ref={head} className="order-who">
        <div>
          {whole && <b data-part="whose">{title}</b>}
          <b data-part="who">{by}</b>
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
        <p>
          <Sigil tone={mark} />
          <span>{word}</span>
          {open && !late && gave !== 'goes on' && <Since at={sinceOf(order)} skew={skew} ago={!!gave} />}
        </p>
        {open && !late && (order.who === 'agent' || gave === 'goes on') && <Live member={member} skew={skew} />}
      </header>
      <Talk
        key={identity}
        scope={scope}
        target={target}
        member={member}
        full={full}
        name={by}
        late={late}
        shown={shown}
        whole={whole}
        talk={talk}
        chief={chief}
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
          still.toEnd(asks);
          toEnd(asks);
        }}
        lead={(row) => {
          still.lead(row);
          lead(row);
        }}
        field={field}
        foot={foot}
      >
        {children}
      </Talk>
    </aside>
  );
}

/** The words of an agent and the field to it. It holds for one exact agent. A letter draws nothing else again. */
function Talk({ scope, target, member, full, name, late, shown, whole, talk, chief, onSent, folds, acts, told, notes, hold, toEnd, lead, field, foot, children }: {
  scope: Scope;
  target: AgentTarget | null;
  name: string;
  /** Its words are those of an earlier hour. */
  late: boolean;
  notes: RefObject<HTMLDivElement | null>;
} & Pick<Props, 'member' | 'full' | 'shown' | 'whole' | 'talk' | 'chief' | 'onSent' | 'folds' | 'acts' | 'told' | 'hold' | 'toEnd' | 'lead' | 'field' | 'foot' | 'children'>) {
  const now = scope.board.at;
  const finished = !member || isFinished(member);
  const stopped = scope.disabled || scope.board.paused ? `${scope.lost ?? 'Fleet en pause'} · Discussion suspendue.` : undefined;
  const reads = shown && !stopped && !!target;
  const live = shown && !!target && !finished;
  const dialogue = useAgentDialogue({
    scope, target, name, moved: member ? movement(member) : '', shown, reads, often: !finished, onSent, onReferenced() {},
  });
  const { entries, kept, take, pending, call, written, ready } = dialogue;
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
      if (whole && sided && !was.sided) toEnd();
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
  /** A small foot has room for one of them. */
  const hides = whole ? !told && 'act' : acts && !written && !pending && 'field';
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
        data-ready={(ready && !pending) || undefined}
      >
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
          <AgentField dialogue={dialogue} name={name} field={field} stopped={stopped} write={() => folds && acts && talk(true)} />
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
        {children}
      </div>
    </>
  );
}

/** The one act that is left to the owner of an order, when this window can do it or leads to it. Its `key` names it. */
export function actOf({ order: { pr }, order, state: { act }, acts: { frees, waits }, recalled, answer, blocked }: {
  order: OrderRow;
  state: State;
  acts: OrderActs;
  /** It shows as it was read last: only its pull request says whether it was merged since. */
  recalled: boolean;
  /** Leads to the question that its agent asks. */
  answer?: () => void;
  /** Leads to what holds every order. */
  blocked?: () => void;
}): ReactElement | undefined {
  if (waits) return frees;
  if (blocked)
    return (
      <Button key="cause" variant="default" onClick={blocked}>
        Voir ce qui bloque
      </Button>
    );
  if (act === 'Répondre')
    return asks(order) && answer ? (
      <Button key="answer" variant="default" onClick={answer}>
        Répondre
      </Button>
    ) : undefined;
  if (act === 'Fusionner') return pr ? <PullButton key="merge" pr={pr} merge={!recalled} variant={recalled ? 'outline' : 'default'} /> : undefined;
  return frees ?? (act === 'Débloquer' && pr ? <PullButton key="pull" pr={pr} merge={false} /> : undefined);
}

/** An act can leave with the focus: what says where its order is takes it, or the talk that covers it. */
const leaves = (el: HTMLElement | null) => () => {
  if (!el?.contains(document.activeElement)) return;
  const all = [el.closest('[data-part=act]'), el.closest('aside')!.querySelector('.order-notes')] as HTMLElement[];
  queueMicrotask(() => {
    for (const one of all) if (document.activeElement === document.body) one.focus({ preventScroll: true });
  });
};

/**
 * What is left to the owner of an order: what it stands on, and its `button`. Where the page is small, one line says it
 * and opens. Folded, it still says what is not plain.
 */
export function Act({ order, state: { act, now, then, word, mark }, acts, missing, button, offline, folds, open, unfold, read, write }: {
  order: OrderRow;
  state: State;
  acts: OrderActs;
  /** What its merge did not wait for. */
  missing?: FullOrder['missingAtMerge'];
  button?: ReactElement;
  offline: boolean;
  folds: boolean;
  open: boolean;
  unfold: (open: boolean) => void;
  /** Leads to what its reviews left to read. */
  read: () => void;
  /** Opens the talk, to write in it. */
  write?: () => void;
}) {
  const id = useId();
  const falls = useFalls(button?.key);
  const closed = order.closedAt !== null;
  const named = !!(act || button) || closed;
  /** What comes next is not known without a connection. */
  if (offline && !named && !acts.problem) return null;
  const brief = named && folds && !open;
  const decides = act === 'Fusionner' || act === 'Trancher';
  const words = brief && act !== 'Débloquer' ? act === 'Trancher' && now : (named || !offline) && `${now} ${then}`;
  const weak = brief && decides && weakness(order.pr?.weakened ?? []);
  const optional = decides || closed ? optionalOf(order) : undefined;
  const caution = decides ? cautionOf(order) : undefined;
  const left = remarksLeft(order);
  /** What its act waits for takes their place, unless the owner asks for them. */
  const shows = !!acts.problem || (folds && open);
  const points = (
    <div id={id} data-part="points" data-brief={brief || undefined}>
      {words && <p>{words}</p>}
      {!!missing?.length && (
        <StatusLabel as="p" tone="warning">
          Fusionné alors qu’il manquait encore ceci : {missing.map(pieceName).join(', ').toLowerCase()}.
        </StatusLabel>
      )}
      {weak && (
        <StatusLabel as="p" tone="warning">
          {weak}.
        </StatusLabel>
      )}
      {optional && (
        <StatusLabel as="p" tone={optional.tone}>
          {optional.words}.
        </StatusLabel>
      )}
      {caution && (
        <StatusLabel as="p" tone="warning">
          {caution}
        </StatusLabel>
      )}
      {!brief && left && (
        <Button variant="link" className="justify-self-start p-0 text-left text-[0.78125rem]/4.5 font-normal text-(--say)" onClick={read}>
          {left}
        </Button>
      )}
      {!brief && acts.says && <p>{acts.says}</p>}
    </div>
  );
  return (
    <section data-part="act" data-step="ready" tabIndex={-1} aria-label={named ? word : 'La suite'}>
      {named && (
        <h2>
          {folds ? (
            <button type="button" aria-expanded={open} aria-controls={id} onClick={() => unfold(!open)}>
              <StatusMark tone={mark} />
              <span>
                <span>{word}</span> {brief && left && <span className="fact">{remarksOf(order.remarks!)} à lire</span>}
              </span>
              <ChevronDown aria-hidden className={cn('ml-auto size-4', open && 'rotate-180')} />
            </button>
          ) : (
            <>
              <Ring at={flowOf(order).at} tone={mark} />
              {word}
            </>
          )}
        </h2>
      )}
      {shows && points}
      <WaitingLine wait={acts.wait} problem={acts.problem}>{!shows && points}</WaitingLine>
      {brief && acts.says && <div className="sr-only">{acts.says}</div>}
      {button && (
        <div key={button.key} ref={leaves} data-part="does" data-folds={folds || undefined} data-writes={(folds && !!write) || undefined} onClickCapture={(e) => falls(e) && e.stopPropagation()}>
          {folds && write && (
            <Button variant="outline" size="icon" aria-label="Écrire à son agent, et lire tout l’échange" onClick={write}>
              <MessageSquare aria-hidden className="size-4" />
            </Button>
          )}
          {button}
        </div>
      )}
    </section>
  );
}
