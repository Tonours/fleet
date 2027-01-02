import { localKeys, localStore } from './localKeys';
import { useEffect, useEffectEvent, useId, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { ArrowUp } from 'lucide-react';
import { About, useItsEnd } from '#components/about';
import { FootLine } from '#components/foot-line';
import { Stopped, type Stop } from '#components/stopped';
import { Button, firstClick, type Wait } from '#components/ui/button';
import { MessageKeys, underThumb } from '#components/ui/kbd';
import { Field } from '#components/ui/textarea';
import type { AgentExactRef } from './agents';
import { dateLabel, inSentence, unsent } from './board';
import { useCompletion } from './Completion';
import { agentFinished, handed, isPoint, leftToSend, letterBack, told, unsentOf, type Corrections } from './correction';
import { correctionsOf } from './corrections';
import { livePictureFor, pointMoved } from './result';
import { hears, memberPull, type Scope } from './desktop';
import {
  cachePrefix, exchange, launches, memory, operationId, submitsMessage,
  type AgentMessage, type AgentLine, type AgentTarget,
} from './dialogue';
import { draftAt } from './draft';
import { useLarger } from './Larger';
import { folded, useMedia } from './media';
import { assemble, joinPastes, pastedLimit, readAhead, splitAhead, type Paste, type RichDraft } from './pasted';
import { PastedRow, usePasted } from './PastedText';
import { away, onReturn, onToField } from './phone';
import type { Pull } from './proofs';
import { inPlace } from './Remark';
import { renewed } from './renewed';
import { SendBack } from './SendBack';
import type { Entry } from './session';
import { until, whyNot } from './waiting-line';
import {
  budgetOf, delivered, fullField, inField, keepWriting, letter, pastesOf, propose, putAway, readWriting, sending as onItsWay, surplus,
  toSend, typed, uncovered, type ChatReference, type Writing,
} from './writing';

function saved(key: string) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

const threadKey = (scope: Scope, target: AgentTarget) => cachePrefix(scope) + 'agent:' + JSON.stringify(target);

/** The agent of this key. */
function targetAt(scope: Scope, key: string): AgentTarget | undefined {
  const prefix = cachePrefix(scope) + 'agent:';
  if (!key.startsWith(prefix)) return;
  try {
    const { thread, generation, root } = JSON.parse(key.slice(prefix.length)) as Record<string, unknown>;
    if (typeof thread === 'string' && typeof generation === 'string' && typeof root === 'string') return { thread, generation, root };
  } catch {
    return;
  }
}

/** Where the owner writes to this agent, if this host lets them. */
export const targetOf = ({ board }: Scope, ref?: Pick<AgentExactRef, 'memberId' | 'generation' | 'privateRoot' | 'remote'> | null): AgentTarget | null =>
  ref?.privateRoot && !ref.remote && board.desktop.agentDialogue
    ? { thread: ref.memberId, generation: ref.generation, root: ref.privateRoot }
    : null;

/** What waits in the field of an agent, on this device. */
function waiting(key: string): Writing {
  try {
    return memory.get(key) ?? readWriting(key);
  } catch {
    return { own: '', proposals: [] };
  }
}

/** Keeps it there, or until the app closes when this device refuses. */
function keep(key: string, next: Writing) {
  try {
    keepWriting(key, next);
    if (next.own || next.pastes?.length || next.proposals.length > 0) localStore.setItem(key + ':rev', operationId());
    else localStore.removeItem(key + ':rev');
    memory.delete(key);
    return true;
  } catch {
    memory.set(key, next);
    return false;
  }
}

/** The words that would show in it, or that wait under a proposal without a word. */
export const agentDraft = (scope: Scope, target: AgentTarget) => fullField(uncovered(waiting(threadKey(scope, target))));

/** Whether the owner left something for it: words, or corrections on the lines of its pull request. */
export function waitsFor(scope: Scope, target: AgentTarget) {
  if (agentDraft(scope, target)) return true;
  const { missions } = scope.board.desktop;
  const member = missions.flatMap(({ members }) => members).find(({ id, generation }) => id === target.thread && generation === target.generation);
  const pull = member && memberPull(member);
  return !!pull && leftToSend(correctionsOf(scope, pull).kept.get()) > 0;
}

/** Until its receipt, the message on its way stays on disk. Only what follows it belongs to the field. */
export function hasAgentDraft(scope: Scope, target: AgentTarget) {
  const key = threadKey(scope, target);
  const ahead = readAhead(draftAt<string>(key + ':next:draft').get(), draftAt<RichDraft>(key + ':next:rich:draft').get());
  if (ahead.words.trim() || ahead.pastes.some((paste) => paste.text.trim())) return true;
  const writing = waiting(key);
  return !(pendingOperation(key + ':pending') && letterOf(writing)) && !!fullField(uncovered(writing)).trim();
}

/** The same for a thread that this reading does not have: what waits for each agent that worked in it. */
export function draftsOf(scope: Scope, thread: string) {
  const own = `${cachePrefix(scope)}agent:{"thread":${JSON.stringify(thread)},`;
  const keys = new Set([...memory.keys(), ...localKeys()].flatMap((key) => (key.startsWith(own) ? key.replace(/(:about|:next:rich|:next|:pasted)?:draft$/, '') : [])));
  return [...keys]
    .flatMap((key) => {
      const ahead = readAhead(draftAt<string>(key + ':next:draft').get(), draftAt<RichDraft>(key + ':next:rich:draft').get());
      return [fullField(uncovered(waiting(key))), assemble(ahead.words, ahead.pastes)];
    })
    .filter((words) => words.trim());
}

/** A commit can move a correction without changing the words that failed to leave. */
const contents = (state: Corrections, writing: Writing) =>
  JSON.stringify([unsentOf(state).map(({ id }) => [id, state.words[id]]), toSend(writing)]);

/** What the send button sends. Null when it is too long. */
const letterOf = (writing: Writing) => letter(writing.proposals.at(-1), fullField(writing));

/** A receipt that Fleet does not have, when the call itself is not there to say more. */
const unheard = 'unheard';

// A retry shares its operation with the first send. Mark it locally so a
// delayed refusal of that first send cannot erase an outstanding retry.
function pendingOperation(key: string) {
  return saved(key)?.replace(/^retry:/, '') ?? null;
}

export function matches(target: AgentTarget, m: AgentMessage) {
  return m.mission === target.root && m.thread === target.thread && m.generation === target.generation;
}

// Replies update a request in place, without moving it into the newest page.
// On a live read, cover the oldest pending request the reader has loaded.
// A manual "Messages précédents" click still reads just one page.
async function directHistory(
  scope: Scope, target: AgentTarget, loaded: AgentMessage[], older: boolean, active: () => boolean,
) {
  const epoch = scope.board.desktop.feed.cursor.epoch;
  const oldest = older ? undefined : loaded.find(m => m.answered == null)?.seq;
  let before = older ? loaded[0]?.seq : undefined;
  const messages: AgentMessage[] = [];
  while (active()) {
    const page = await exchange(scope, 'agent-history', { epoch, target, before });
    if (!active()) return null;
    if (page.messages.some(m => !matches(target, m) || (before != null && m.seq >= before))) {
      throw new Error('Invalid agent history');
    }
    messages.push(...page.messages);
    const first = page.messages[0]?.seq;
    if (!page.more || oldest == null || first <= oldest) {
      return { messages, more: page.more, live: page.live };
    }
    if (!first) throw new Error('Missing history cursor');
    before = first;
  }
  return null;
}

/**
 * What the owner reads of an agent, and writes to it. It holds for one exact agent: another one has its own.
 * Its session is read once when its page shows, and again when it moved.
 */
export function useAgentDialogue({ scope, target, pull, seenHead, staleVersion, name, moved, shown, reads, often, onSent, reference, onReferenced }: {
  scope: Scope;
  /** None when this host gives no way to it. */
  target: AgentTarget | null;
  /** Its pull request, with the commit that is read. What the owner corrects on its lines leaves with their next words. */
  pull?: (Pull & { known?: { head: string } }) | null;
  /** The exact commit currently shown on the sheet, when known apart from `pull.known`. */
  seenHead?: string;
  /** A newer version arrived on the sheet while reading this one: never send for an unseen version. */
  staleVersion?: boolean;
  name: string;
  /** Changes when the snapshot says that the agent moved. */
  moved: string;
  shown: boolean;
  /** Its page shows, and nothing stops the reading. */
  reads: boolean;
  /** The owner opened it, or writes there: it is read every 2 s. */
  often: boolean;
  /** Fleet has the message that the owner sent. A receipt found later is not told. */
  onSent: () => void;
  /** What the app proposes to tell it, until its field has it. */
  reference?: ChatReference;
  onReferenced: () => void;
}) {
  const { board, disabled } = scope;
  const epoch = board.desktop.feed.cursor.epoch;
  const key = target ? threadKey(scope, target) : '';
  const receipt = key + ':pending';
  const sending = useRef(false);
  const [call, wait] = useState<'send' | 'check'>();
  const [waited, tell] = useState<Wait>();
  const desk = correctionsOf(scope, pull);
  /** The corrections that have not left. */
  const waits = desk.useWaiting();
  const leaving = desk.kept.useOf((state) => state.leaving);
  const flight = desk.flight.use();
  /** They are on their way to this agent. Until it is known whether it has them, what goes with them stays as it was. */
  const returns = leaving?.to === key ? leaving : undefined;
  const head = seenHead || pull?.known?.head || waits.at(-1)?.head || '';
  const busy = !!call || !!flight;
  const [error, warn] = useState('');
  const [messages, show] = useState<AgentMessage[]>([]);
  const [readFailed, failRead] = useState(false);
  const [live, setLive] = useState<boolean>();
  useLayoutEffect(() => {
    if (shown && pull) desk.closed.set(live === false);
  }, [shown, desk, live]);
  const [more, setMore] = useState(false);
  const [stream, setStream] = useState<AgentLine[]>([]);
  const [earlier, setEarlier] = useState(false);
  const [partial, setPartial] = useState(false);
  const [matched, setMatched] = useState(false);
  const [streamFailed, setStreamFailed] = useState(false);
  const [older, setOlder] = useState(false);
  /** The messages before are what could not be read. */
  const [missed, miss] = useState(false);
  const [loading, setLoading] = useState(false);
  const [writing, change] = useState(() => waiting(key));
  const small = useMedia(folded);
  const adds = desk.adds.use();
  useLayoutEffect(() => {
    if (!waits.length && adds) desk.adds.set(false);
  }, [desk, waits, adds]);
  const about = writing.proposals.at(-1);
  const text = inField(writing);
  const draftPastes = pastesOf(writing);
  const [pending, remember] = useState(() => (target ? pendingOperation(receipt) : null));
  /** What was sent stays in the discussion until its receipt, and the field goes on with what comes next. */
  const [sendingText, setSendingText] = useState(() => (pending && letterOf(writing)) || '');
  /** What the owner writes while a message leaves. Plain strings stay in `:next:draft`; drafts with chips go whole in `:next:rich:draft`. */
  const next = draftAt<string>(key + ':next:draft');
  const nextRich = draftAt<RichDraft>(key + ':next:rich:draft');
  const { words: ahead, pastes: aheadPastes } = readAhead(next.use(), nextRich.use());
  const hasAhead = !!ahead || aheadPastes.length > 0;
  const leaves = !!pending && !!sendingText;
  const { words: written, pastes: activePastes } = leaves
    ? { words: ahead, pastes: aheadPastes }
    : pending
      ? { words: text, pastes: draftPastes }
      : joinPastes(text, draftPastes, ahead, aheadPastes);
  /** What goes over the word. It is told apart only near the limit of a message: before that, no letter of a correction changes this. */
  const over = desk.kept.useOf((state) => {
    const items = unsentOf(state);
    const short = pull && items.length ? told(items, state.words, pull.number, head, false) : '';
    return short && surplus(about, fullField(writing), short).says ? short : '';
  });
  const fullWritten = assemble(written, activePastes);
  const fullLimit = leaves ? surplus(undefined, fullWritten) : surplus(about, fullWritten, over);
  const { limit, over: overPastes } = pastedLimit(
    written,
    activePastes,
    fullLimit,
    leaves ? budgetOf(undefined) : budgetOf(about, over),
  );
  const ready = leaves || (!!toSend(writing).trim() && !limit.past);
  const [missing, markMissing] = useState(false);
  const [unsaved, markUnsaved] = useState(() => memory.has(key));
  const refused = desk.kept.useOf(() => desk.kept.refused());
  const [seen, see] = useState(shown);
  /** Another page can have written there since, or another window of this device, or sent. */
  function catchUp() {
    if (!target || busy) return;
    const kept = waiting(key), sent = pendingOperation(receipt);
    change(kept);
    remember(sent);
    if (sent !== pending) setSendingText((sent && letterOf(kept)) || '');
  }
  if (shown !== seen) {
    see(shown);
    if (shown) catchUp();
  }
  /** A page that is kept behind another one comes back with its effects alone. */
  const left = useRef(false);
  const back = useEffectEvent(catchUp);
  useLayoutEffect(() => {
    if (left.current) back();
    return () => void (left.current = true);
  }, []);
  /** Another window updated this agent's draft: read the draft only, never the other window's pending receipt. */
  const syncDraft = useEffectEvent(() => {
    if (!target || busy) return;
    change(waiting(key));
  });
  useEffect(() => {
    if (!target) return;
    const onStorage = (e: StorageEvent) => {
      if (
        e.key === null ||
        e.key === key + ':draft' ||
        e.key === key + ':about:draft' ||
        e.key === key + ':pasted:draft'
      )
        syncDraft();
    };
    window.addEventListener('storage', onStorage);
    return () => window.removeEventListener('storage', onStorage);
  }, [key, target]);
  const mission = target && board.desktop.missions.find((m) =>
    m.members.some((a) => a.id === target.thread && a.generation === target.generation),
  );
  const worker = mission?.members.find((a) => a.id === target?.thread);
  /** Before the first reading the daemon alone knows whether the work goes on: it takes the message, or refuses it. */
  const locked =
    !target ||
    !board.desktop.agentSend ||
    disabled ||
    board.paused ||
    busy ||
    !!returns ||
    (live === undefined ? readFailed : !live) ||
    !worker ||
    !hears(worker);
  const extended = !!board.desktop.agentStream;

  /** A read is tied to one immutable contact. Board refreshes must not starve a slow SSH read. */
  const read = useEffectEvent(async (old: boolean, active: () => boolean) => {
    if (!target) return false;
    const history = old && !more ? null : directHistory(scope, target, messages, old, active);
    const extra = !extended || (old && !earlier) ? null : exchange(scope, 'agent-stream', {
      epoch, target, before: old ? stream[0]?.id : undefined,
    });
    const [direct, work] = await Promise.allSettled([history, extra]);
    if (!active()) return false;
    if (direct.status === 'rejected') {
      failRead(true);
      setLive(undefined);
    } else if (direct.value) {
      const page = direct.value;
      const awaited = pending ?? returns?.operation;
      const accepted = awaited && page.messages.find(m => m.operation === awaited);
      if (accepted) settle(accepted);
      /**
       * A page that was away can miss more than one reading. Restart at the newest
       * contiguous page so the older cursor cannot skip the gap.
       */
      const restart = !old && !page.messages.some(m => messages.some(prev => prev.seq === m.seq));
      show(previous => {
        const rows = new Map((restart ? [] : previous).map(m => [m.seq, m]));
        for (const message of page.messages) rows.set(message.seq, message);
        return renewed(previous, [...rows.values()].sort((a,b) => a.seq - b.seq), (m) => m.seq);
      });
      if (old || restart || !page.more) setMore(page.more);
      setLive(page.live);
      failRead(false);
    }
    if (work.status === 'rejected') {
      setStreamFailed(true);
    } else if (work.value) {
      const page = work.value;
      if (old || !missed) setStreamFailed(false);
      setMatched(page.matched);
      setPartial(page.partial);
      const restart = !old && !page.lines.some(line => stream.some(prev => prev.id === line.id));
      if (old || restart || !page.more) setEarlier(page.more);
      setStream(previous => {
        const rows = new Map((restart ? [] : previous).map(line => [line.id, line]));
        for (const line of page.lines) rows.set(line.id, line);
        return renewed(previous, [...rows.values()].sort((a,b) => a.at - b.at || a.id.localeCompare(b.id)), (line) => line.id);
      });
    }
    return direct.status === 'fulfilled' && work.status === 'fulfilled';
  });

  /** What it was read for last. Out of view it is forgotten: what comes back is read again. */
  const [done, finish] = useState<string>();
  if (!reads && done !== undefined) finish(undefined);
  const [attempt, again] = useState(0);
  useEffect(() => onReturn(() => again((n) => n + 1)), []);
  const due = reads && !disabled && !busy && (often || older || done !== moved);
  useEffect(() => {
    if (!due) return;
    let active = true;
    let timer: number | undefined;
    async function refresh() {
      if (older) setLoading(true);
      let whole = false;
      try {
        whole = await read(older, () => active);
      } catch {
        if (active) failRead(true);
      }
      if (!active) return;
      if (whole && !older) finish(moved);
      if (older) {
        miss(!whole);
        setLoading(false);
        setOlder(false);
      } else if (often && !away()) timer = window.setTimeout(refresh, 2000);
    }
    void refresh();
    return () => {
      active = false;
      window.clearTimeout(timer);
      setLoading(false);
    };
  }, [due, older, often, moved, extended, attempt]);

  function forget(operation: string) {
    if (pendingOperation(receipt) === operation) localStore.removeItem(receipt);
    remember(null);
    setSendingText('');
    markMissing(false);
  }

  function write(next: Writing) {
    change(next);
    markUnsaved(!keep(key, next));
  }
  useLayoutEffect(() => {
    /** Another view of this agent can be sending even while this one is at rest. */
    if (!hasAhead || busy || pending || pendingOperation(receipt)) return;
    /** Gone first: a device that is full has the room for them once. */
    next.set(null);
    nextRich.set(null);
    const kept = waiting(key);
    const combined = joinPastes(inField(kept), pastesOf(kept), ahead, aheadPastes);
    write(typed(kept, combined.words, combined.pastes));
  }, [ahead, aheadPastes.length, busy, pending, shown]);
  /** A message to verify is sent again as it was: a reference waits for its receipt. What is typed ahead goes under it. */
  useLayoutEffect(() => {
    if (!reference || !target || pending || hasAhead || returns) return;
    write(propose(waiting(key), reference, []));
    onReferenced();
  }, [reference, pending, hasAhead, returns]);
  function settle({ operation, message }: AgentMessage) {
    const back = desk.kept.get().leaving;
    if (back?.operation === operation)
      return inPlace(() => {
        desk.kept.change((state) => {
          if (state.leaving?.operation !== operation) return state;
          const left = delivered(waiting(back.to), message, back.told);
          if (back.to === key) write(left);
          else keep(back.to, left);
          return handed(state);
        });
      });
    const kept = waiting(key);
    if (pendingOperation(receipt) === operation) write(delivered(kept, message));
    else change(kept);
    forget(operation);
    warn('');
  }
  async function send(check: boolean) {
    if (
      !target ||
      !board.desktop.agentSend ||
      sending.current ||
      disabled ||
      (check ? !pending : locked || !ready || (!!pending && !missing))
    )
      return;
    /** Sent again, it is the message that the discussion shows, whatever was written since. */
    const body = check ? undefined : leaves ? sendingText : letterOf(writing);
    if (body === null) return;
    const operation = pending ?? operationId();
    if (!check) {
      try {
        const kept = readWriting(key);
        if ((!leaves && letterOf(kept) !== body) || pendingOperation(receipt) !== pending) {
          warn('Ce brouillon a changé sur ce poste. Rouvre le fil avant de poursuivre.');
          return;
        }
        localStore.setItem(receipt, pending ? 'retry:' + operation : operation);
        if (about) write(onItsWay(writing, { reference: about.canonical }, kept));
      } catch {
        warn('Reçu impossible à conserver. Rien envoyé.');
        return;
      }
      remember(operation);
    }
    sending.current = true;
    if (!check) setSendingText(body ?? fullField(writing));
    wait(check ? 'check' : 'send');
    markMissing(false);
    warn('');
    try {
      const receipt = () => exchange(scope, 'agent-message', { target, epoch, operation });
      const { message } = await (check
        ? receipt()
        : until(exchange(scope, 'agent-message', { target, epoch, operation, message: body }), {
            told: tell,
            receipt: async () => {
              const found = await receipt();
              return found.message ? found : undefined;
            },
          }));
      if (!message) {
        markMissing(true);
        return;
      }
      if (!matches(target, message) || message.operation !== operation || (!check && message.message !== body)) throw new Error();
      settle(message);
      if (!check) onSent();
      show((items) => [...items.filter((m) => m.seq !== message.seq), message].sort((a, b) => a.seq - b.seq));
    } catch (reason) {
      const kept = unsent(reason);
      if ((kept || reason === 'rejected') && !check && !pending && saved(receipt) === operation) {
        warn(kept ?? 'Envoi refusé. Vérifie le destinataire.');
        try {
          forget(operation);
        } catch {
          warn('Envoi refusé. Reçu local indisponible.');
        }
        change(waiting(key));
      } else if (kept) {
        warn(kept);
        change(waiting(key));
      } else if (reason === 'rejected' && !check) {
        warn('Nouvel essai refusé. Vérifie le reçu du premier envoi.');
        change(waiting(key));
      } else if (check) warn('Confirmation indisponible.');
    } finally {
      sending.current = false;
      wait(undefined);
    }
  }

  function release(operation: string) {
    desk.kept.change((state) => state.leaving?.operation === operation ? { items: state.items, words: state.words } : state);
  }
  /** The corrections that leave on `call`, or whose receipt Fleet may have. They go to the agent that they left for. */
  async function follow(call: Promise<{ message: AgentMessage | null }>, says: string, body?: string) {
    const back = desk.kept.get().leaving;
    const to = back && targetAt(scope, back.to);
    if (!to || !pull) return;
    const { operation, ids } = back;
    const read = ({ message }: { message: AgentMessage | null }) => {
      if (message && (!matches(to, message) || message.operation !== operation)) throw new Error('Invalid receipt');
      return message ?? undefined;
    };
    desk.failed.set(undefined);
    desk.flight.set({ says });
    try {
      const message = await until(
        call.then((reply) => {
          const message = read(reply);
          if (!message) throw unheard;
          return message;
        }),
        {
          told: (wait) => wait && desk.flight.set({ says, wait }),
          receipt: () => exchange(scope, 'agent-message', { target: to, epoch, operation }).then(read),
          certain: (error) => error === 'rejected' || unsent(error) !== undefined,
        },
      );
      settle(message);
      if (body) onSent();
      if (back.to === key) show((items) => [...items.filter((m) => m.seq !== message.seq), message].sort((a, b) => a.seq - b.seq));
    } catch (error) {
      release(operation);
      const what = (state: Corrections) => letterBack(state, waiting(back.to), pull.number, back.head)?.body;
      const now = desk.kept.get();
      desk.failed.set({
        operation,
        to: back.to,
        body: body ?? what({ ...now, items: now.items.filter(({ id }) => ids.includes(id)) }),
        still: contents(now, waiting(key)),
        why: unsent(error) ?? `Pas parti : ${error === unheard ? 'Fleet ne l’a pas reçu' : inSentence(whyNot(error))}. ${ids.length > 1 ? 'Tes corrections restent' : 'Ta correction reste'} ici.`,
      });
    } finally {
      desk.flight.set(undefined);
    }
  }
  /** One message takes every correction that waits, with the word of the owner under them. */
  function sendBack() {
    if (!target || !pull || locked || pending || desk.flight.get()) return;
    const kept = waiting(key);
    if (letterOf(kept) !== letterOf(writing)) return warn('Ce brouillon a changé sur ce poste. Rouvre le fil avant de poursuivre.');
    warn('');
    const seen = desk.kept.get();
    const pictures = desk.pictures.get();
    const pendingItems = unsentOf(seen);
    if (staleVersion && pendingItems.some(isPoint)) return;
    if (pendingItems.some((one) => isPoint(one) && pointMoved(one, head, livePictureFor(one, head, pictures)))) return;
    const letter = letterBack(seen, kept, pull.number, head);
    if (!letter?.ids.length) return;
    const { body, told, ids } = letter;
    const last = desk.failed.get();
    const operation = last?.body === body && last.to === key ? last.operation : operationId();
    /** Never replace another window's receipt, or send on its behalf what it just changed. */
    const leaving = { operation, to: key, ids, words: Object.fromEntries(ids.map((id) => [id, seen.words[id] ?? ''])), told, head };
    desk.kept.change((state) => state.leaving || state !== seen ? state : { ...state, leaving });
    if (desk.kept.get().leaving !== leaving) return;
    if (desk.kept.refused()) {
      release(operation);
      return warn('Reçu impossible à conserver. Rien envoyé.');
    }
    return follow(exchange(scope, 'agent-message', { target, epoch, operation, message: body }), 'Envoi…', body);
  }
  /** The app has started again before its reply came: Fleet is asked what it has, and nothing leaves again. */
  const lost = !!leaving && !flight && !disabled && !!board.desktop.agentDialogue && (target ? reads : shown && !board.paused);
  useEffect(() => {
    if (!lost) return;
    let active = true;
    void desk.exclusive(() => {
      if (!active) return;
      /** Another window can still have been sending when we opened this page. */
      desk.kept.change((state) => state);
      if (desk.kept.get().leaving?.operation !== leaving.operation) return;
      /** It names no agent: nobody can say what became of it. */
      if (!targetAt(scope, leaving.to)) return release(leaving.operation);
      return follow(Promise.reject(unheard), 'Lecture du reçu…');
    });
    return () => { active = false; };
  }, [desk, lost, leaving?.operation]);
  /** Fleet answers again: it can say what it has. */
  useEffect(() => {
    const wait = desk.flight.get()?.wait;
    if (!disabled && wait?.doubt) wait.check?.();
  }, [disabled]);

  /** Claude takes a message while it works. */
  const later = worker?.pane?.state === 'working' && worker.pane.harness !== 'claude';
  const queued = later ? 'En file · l’agent finit d’abord son travail' : 'En file';
  const entries: Entry[] = messages.flatMap((m): Entry[] => [
    {
      key: 'request' + m.operation,
      time: m.sent,
      kind: 'mine',
      body: m.message,
      status: m.answered != null ? 'Répondu' : m.received != null ? 'Remis à l’agent' : queued,
      until: m.answered ?? (m.received == null ? Infinity : undefined),
    },
    ...(m.reply != null && m.answered != null
      ? [{ key: 'reply' + m.seq, time: m.answered, kind: 'reply', body: m.reply } as const]
      : []),
  ]);
  if (leaves)
    entries.push({ key: 'request' + pending, time: Infinity, kind: 'mine', body: sendingText, status: call === 'send' ? 'Envoi…' : 'À vérifier', wait: waited });
  const kinds = { task: 'brief', terminal: 'step', agent: 'said', outgoing: 'peer', incoming: 'peer' } as const;
  for (const { id, at, source, peer, text } of extended ? stream : []) {
    const other = peer || 'Autre agent';
    if (source === 'agent' && !text.trim()) continue;
    entries.push({
      key: id,
      time: at,
      kind: kinds[source],
      body: text,
      source: source === 'outgoing' ? `${name} → ${other}` : source === 'incoming' ? `${other} → ${name}` : undefined,
    });
  }
  entries.sort((a, b) => a.time - b.time);

  return {
    entries,
    /** A first reading came back. */
    known: live !== undefined || readFailed || streamFailed,
    /** Its last reading, to tell the first one that came since its page shows. */
    done,
    extended,
    streamFailed,
    partial,
    matched,
    /** There is more before what is read. */
    earlier: more || (extended && earlier),
    /** Before the first of these hours words are missing that can be read, and before the other one words that are lost. */
    gap: more || (extended && earlier) ? Math.max((more && messages[0]?.sent) || -Infinity, (extended && earlier && stream[0]?.at) || -Infinity) : undefined,
    lost: extended && partial && !earlier ? (stream.find(({ source }) => source !== 'task')?.at ?? Infinity) : undefined,
    /** The work itself goes further back. */
    more: extended && earlier,
    loading,
    before: () => setOlder(true),
    missed,
    /** Reads once more what failed, though what came before it was read. */
    retry() {
      setStreamFailed(false);
      failRead(false);
      if (missed) setOlder(true);
      else finish(undefined);
      again((n) => n + 1);
    },
    key,
    text,
    full: fullField(writing),
    /** The owner has something to send. */
    limit,
    overPastes,
    ready,
    /** What waits here, even under a text that they emptied. */
    kept: fullField(uncovered(writing)).trim(),
    edit(value: string, pastes?: readonly Paste[]) {
      if (leaves) {
        const cur = readAhead(next.get(), nextRich.get());
        const { plain, rich } = splitAhead(value, pastes ?? cur.pastes);
        nextRich.set(rich);
        next.set(plain);
        return;
      }
      write(typed(writing, value, pastes));
      warn('');
    },
    /** A message on its way is in the discussion. It comes back here when it could not leave. */
    written,
    pastes: activePastes,
    proposals: leaves ? [] : writing.proposals,
    leaves,
    putAway() {
      write(putAway(writing));
      warn('');
    },
    /**
     * What waits on this device, to go on with the Chief once this agent reads nothing more. It stays until the Chief's
     * field has it, and for good when the owner went on with it meanwhile. None when it has left since this page showed.
     */
    take(): Partial<ChatReference> | undefined {
      const now = waiting(key);
      const rev = saved(key + ':rev');
      change(now);
      const left = uncovered(now);
      const words = inField(left);
      const leftPastes = pastesOf(left);
      if (!assemble(words, leftPastes).trim()) return;
      const top = left.proposals.at(-1);
      return {
        ...(top && { label: top.label, canonical: top.canonical, text: top.proposed, unfinished: top.unfinished }),
        wrote: toSend(left) || (top && words !== top.proposed ? words : undefined) ? words : undefined,
        ...(leftPastes.length ? { pastes: leftPastes } : {}),
        note: agentFinished,
        taken() {
          const kept = uncovered(waiting(key));
          if (
            saved(key + ':rev') !== rev ||
            (memory.has(key) && memory.get(key) !== now) ||
            kept.proposals.at(-1)?.canonical !== top?.canonical ||
            inField(kept) !== words ||
            JSON.stringify(pastesOf(kept)) !== JSON.stringify(leftPastes)
          )
            return;
          write(putAway(kept));
        },
      };
    },
    send,
    forget,
    warn,
    call,
    pending,
    missing,
    error,
    unsaved: unsaved || next.refused() || nextRich.refused() || refused,
    desk,
    small,
    foldsWord: small && !!waits.length && !adds && !text && !draftPastes.length && !about && !hasAhead,
    pull,
    head,
    waits,
    returns: !!returns,
    sendBack: () => desk.exclusive(sendBack),
    /** The owner has a word to add to them. */
    said: !!toSend(writing).trim(),
    contents: (state: Corrections) => contents(state, writing),
    /** What would leave with these corrections. */
    letterBack: (state: Corrections) => (pull ? letterBack(state, writing, pull.number, head) : null),
    /** It ends its turn before it reads what comes. */
    later,
    shown,
    readFailed,
    locked,
    /** The work has ended, or nothing can be written to it. */
    closed: live === false || !worker,
    offered: !!board.desktop.agentSend,
    scope,
    harness: worker?.pane?.harness,
  };
}
export type Dialogue = ReturnType<typeof useAgentDialogue>;

/**
 * What stops the owner first, for the line over the field of an agent. `focus` holds the focus: the line that has
 * these buttons can go. Nothing leaves while the whole discussion is `stopped`.
 */
export function halts(dialogue: Dialogue, focus: () => void, stopped?: string, hostStopped?: Stop, stale?: boolean): ReactNode {
  const { full, ready, waits, send, forget, warn, call, pending, missing, error, unsaved, readFailed, locked, closed, offered, retry } = dialogue;
  const kept = dialogue.kept || waits.length > 0;
  const unkept = unsaved ? ['Brouillon en mémoire uniquement.'] : [];
  const way = (label: string, act: () => unknown, off = false) => (
    <Button variant="link" className="border-0 p-0 text-foreground phone:min-h-11" disabled={off} onClick={firstClick(() => {
      focus();
      return act();
    })}>
      {label}
    </Button>
  );
  if (stopped) return <Stopped cause={[stopped, ...(error ? [error] : []), ...unkept].join(' ')} kept={!!kept && !unsaved} />;
  if (hostStopped) {
    return (
      <Stopped
        {...hostStopped}
        cause={[hostStopped.cause, ...(error ? [error] : []), ...unkept].join(' ')}
        kept={!!kept && !unsaved}
      />
    );
  }
  if (pending && call !== 'send') {
    const why = !missing ? '' : !full ? 'Le brouillon a été effacé.'
      : closed ? 'Le destinataire est indisponible.' : '';
    return (
      <Stopped cause={[
        error || (missing ? 'Aucun reçu pour le moment.' : 'Envoi à vérifier.'),
        ...(why ? [why, 'Un envoi en cours peut encore arriver.'] : []),
        ...unkept,
      ].join(' ')}>
        <div className="flex flex-wrap gap-x-4">
          {way('Vérifier le reçu', () => send(true), !!call)}
          {missing && full && way('Réessayer le même envoi', () => send(false), locked || !ready)}
          {why && way('Quitter la vérification', () => {
            try {
              forget(pending);
            } catch {
              warn('Reçu local indisponible.');
            }
          })}
        </div>
      </Stopped>
    );
  }
  if (error) return <Stopped cause={error} />;
  if (unsaved) return <Stopped cause={unkept[0]} />;
  if (readFailed && !stale) {
    return (
      <Stopped cause="Lecture du fil privé impossible." kept={!!kept}>
        {way('Actualiser le fil', retry)}
      </Stopped>
    );
  }
  if (closed) return <Stopped cause="Travail terminé ou indisponible · Lecture seule." kept={!!kept} />;
  return !offered && <Stopped cause="Envoi indisponible · Lecture seule." kept={!!kept} />;
}

/** What the field of an agent says while it is empty: with corrections it is their word. */
export const atRest = (waits: Dialogue['waits']) =>
  !waits.length ? 'Écrire à l’agent…' : waits.length > 1 ? 'Un mot avec tes corrections…' : 'Un mot avec ta correction…';

/** The live field of an agent, and what stops the owner above it. */
export function AgentField({ dialogue, name, field, stopped, hostStopped, stale, line, held, staleVersion, onReadLatest, write }: {
  dialogue: Dialogue;
  name: string;
  field: RefObject<HTMLTextAreaElement | null>;
  /** Why nothing leaves for now. One goes on writing. */
  stopped?: string;
  /** The host is offline or paused: shown once above the field with timestamp and retry. */
  hostStopped?: Stop;
  /** The host is offline or paused. */
  stale?: boolean;
  /** Said after what stops the owner. */
  line?: ReactNode;
  /** The corrections hold a merge that is ready. */
  held?: boolean;
  staleVersion?: boolean;
  onReadLatest?: () => void;
  /** The owner writes here from now on. */
  write: () => void;
}) {
  const { limit, overPastes, ready, written, pastes, proposals, putAway, edit, send, pending, unsaved, locked, closed, offered, leaves, waits, returns } = dialogue;
  const still = (!!pending && !leaves) || returns || closed || !offered;
  const off = locked || !!pending || !ready || unsaved;
  /** From the first box that opens, one act sends the corrections and what is written here. */
  const back = waits.length > 0;
  const act = useRef<HTMLButtonElement>(null);
  const completion = useCompletion({ scope: dialogue.scope, field, text: written, write: edit, harness: dialogue.harness, disabled: still });
  const fullWritten = assemble(written, pastes);
  const pasted = usePasted({
    field,
    words: written,
    pastes,
    change: ({ words: nextWords, pastes: nextPastes }) => edit(nextWords, nextPastes),
    readOnly: still,
    scope: `${dialogue.key}:${proposals.at(-1)?.canonical ?? ''}`,
    onFiles: (files) => {
      const image = files.some((file) => file.type.startsWith('image/'));
      dialogue.warn(
        image
          ? 'Un message à un agent ne prend pas d’image. Décris-la ici ou passe par le Chief.'
          : 'Un message à un agent ne prend pas de fichier. Colle le texte ici ou passe par le Chief.',
      );
    },
  });
  const larger = useLarger(field, written, () => {
    const last = proposals.length ? undefined : dialogue.entries.filter(({ kind }) => kind === 'said' || kind === 'reply').at(-1);
    return last && { who: name, when: dateLabel(last.time, dialogue.scope.board.at), body: last.body };
  }, leaves);
  const about = useId();
  useItsEnd(field, proposals.at(-1));
  return (
    <>
      <FootLine>
        {halts(dialogue, () => onToField(field.current), stopped, hostStopped, stale)}
        {line}
      </FootLine>
      {pasted.ui}
      <div className="composer-box relative" hidden={dialogue.foldsWord} {...larger.box}>
        {larger.top}
        <About
          id={about}
          proposals={proposals}
          disabled={!!pending || returns}
          putAway={() => {
            pasted.reset();
            putAway();
            field.current?.focus({ preventScroll: true });
          }}
        />
        <PastedRow
          pastes={pastes}
          over={overPastes}
          readOnly={still}
          onOpen={pasted.open}
          onRemove={pasted.remove}
          className="px-2.75 pt-2.75 phone:px-3.5"
        />
        {completion.list}
        <Field
          {...completion.field}
          ref={field}
          limit={limit}
          aria-label={'Message direct à ' + name}
          aria-describedby={proposals.length ? about : undefined}
          placeholder={atRest(waits)}
          className={back ? '[--under:0.6875rem]' : undefined}
          rows={1}
          value={written}
          readOnly={still}
          aria-keyshortcuts="Enter Control+Enter Meta+Enter"
          onFocus={write}
          onBlur={() => {
            pasted.onBlur();
            completion.field.onBlur();
          }}
          onPaste={pasted.onPaste}
          onInput={(e) => {
            pasted.onInput(e);
            completion.field.onInput(e);
          }}
          onKeyDown={(e) => {
            if (pasted.onKeyDown(e)) return;
            if (completion.key(e)) return;
            if (back) {
              if (!submitsMessage(e.nativeEvent) || launches(e.nativeEvent)) return;
              e.preventDefault();
              act.current?.focus({ preventScroll: true });
            } else if (submitsMessage(e.nativeEvent) && (!pending || leaves) && !unsaved) {
              e.preventDefault();
              /** Held on the title of its page, the key leads here and goes on. */
              if (!e.repeat && !pending) {
                pasted.reset();
                void send(false);
              }
            }
          }}
          onChange={(e) => pasted.onEdit(e.target.value)}
        />
        {(!back || larger.act) && (
          <div>
            {larger.act}
            {!back && (
              <>
                  <MessageKeys text={written} stays={completion.takes || (off && !!fullWritten.trim())} />
                  <Button
                    variant={ready && !pending ? 'default' : 'outline'}
                    size="icon"
                    className={underThumb}
                    aria-label={'Envoyer à ' + name}
                    title={`Envoyer à ${name} (Entrée · Maj+Entrée pour une ligne)`}
                    disabled={off}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={firstClick((e) => {
                      if (!e.detail) field.current?.focus({ preventScroll: true });
                      pasted.reset();
                      void send(false);
                    })}
                  >
                    <ArrowUp aria-hidden className="size-4" />
                  </Button>
              </>
            )}
          </div>
        )}
      </div>
      {back && (
        <SendBack
          dialogue={dialogue}
          name={name}
          act={act}
          held={held}
          staleVersion={staleVersion}
          onReadLatest={onReadLatest}
          word={() => field.current?.focus({ preventScroll: true })}
          off={!!stopped || !!stale || locked || !!pending || unsaved}
          leave={() => onToField(field.current)}
        />
      )}
    </>
  );
}
