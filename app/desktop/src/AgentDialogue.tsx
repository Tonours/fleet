import { localStore } from './localKeys';
import { grow } from './growth';
import { missionTitle } from './Titles';
import { useEffect, useEffectEvent, useId, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { ArrowUp } from 'lucide-react';
import { About, useItsEnd } from '#components/about';
import { FootLine } from '#components/foot-line';
import { Stopped } from '#components/stopped';
import { Button, firstClick } from '#components/ui/button';
import type { AgentExactRef } from './agents';
import { dateLabel, unsent } from './board';
import { useCompletion } from './Completion';
import { agentFinished } from './correction';
import { hears, type Member, type Mission, type Scope } from './desktop';
import {
  cachePrefix, exchange, memory, operationId, submitsMessage,
  type AgentMessage, type AgentLine, type AgentTarget, type AgentThread,
} from './dialogue';
import { away, onReturn } from './phone';
import type { Entry } from './session';
import {
  delivered, inField, keepWriting, letter, propose, putAway, readWriting, sending as onItsWay, toSend, typed, uncovered,
  type ChatReference, type Writing,
} from './writing';

export type AgentContact = { target: AgentTarget; name: string; mission: string };
export type WriteAgent = (mission: Mission, member: Member) => void;

function saved(key: string) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

const threadKey = (scope: Scope, target: AgentTarget) => cachePrefix(scope) + 'agent:' + JSON.stringify(target);

/** Where the owner writes to this agent, if this host lets them. */
export const targetOf = ({ board }: Scope, ref?: AgentExactRef | null): AgentTarget | null =>
  ref?.privateRoot && board.desktop.agentDialogue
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

/** The words that would show in it, or that wait under a proposal without a word. */
export const agentDraft = (scope: Scope, target: AgentTarget) => inField(uncovered(waiting(threadKey(scope, target))));

/** What the send button sends. Null when it is too long. */
const letterOf = (writing: Writing) => letter(writing.proposals.at(-1), inField(writing));

// A retry shares its operation with the first send. Mark it locally so a
// delayed refusal of that first send cannot erase an outstanding retry.
function pendingOperation(key: string) {
  return saved(key)?.replace(/^retry:/, '') ?? null;
}

function matches(target: AgentTarget, m: AgentMessage) {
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

export function AgentArchive({ scope, select }: { scope: Scope; select: (contact: AgentContact) => void }) {
  const [threads, list] = useState<AgentThread[]>();
  const [busy, wait] = useState(false);
  const [more, next] = useState(false);
  const [error, fail] = useState(false);
  async function load(before?: number) {
    if (busy || scope.disabled) return;
    wait(true);
    fail(false);
    try {
      const page = await exchange(scope, 'agent-history', {
        epoch: scope.board.desktop.feed.cursor.epoch,
        before,
      });
      if (!page.threads) throw new Error();
      list([...(before && threads ? threads : []), ...page.threads]);
      next(page.more);
    } catch {
      fail(true);
    } finally {
      wait(false);
    }
  }
  return (
    <div data-anchor>
      <Button
        variant="outline"
        aria-expanded={!!threads}
        disabled={busy || scope.disabled}
        onClick={() => (threads ? list(undefined) : void load())}
      >
        Échanges privés
      </Button>
      {error && <p role="status">Liste des échanges indisponible.</p>}
      {threads?.length === 0 && <p>Aucun échange privé.</p>}
      {threads?.map(({ seq, sent, root, thread, generation }) => {
        const mission = scope.board.desktop.missions.find((m) =>
          m.members.some((a) => a.id === thread && a.generation === generation),
        );
        const worker = mission?.members.find((a) => a.id === thread);
        const name = worker?.pane?.agent || worker?.slug || thread;
        const label = mission?.name ?? root;
        return (
          <Button
            key={seq}
            variant="ghost"
            size="row"
            onClick={() => select({ target: { root, thread, generation }, name, mission: label })}
          >
            {missionTitle(name)} · {missionTitle(label)} · {dateLabel(sent, scope.board.at)}
          </Button>
        );
      })}
      {threads && more && (
        <Button
          variant="link"
          disabled={busy || scope.disabled}
          onClick={() => void load(threads.at(-1)?.seq)}
        >
          Échanges précédents
        </Button>
      )}
    </div>
  );
}

/**
 * What the owner reads of an agent, and writes to it. It holds for one exact agent: another one has its own.
 * Its session is read once when its page shows, and again when it moved.
 */
export function useAgentDialogue({ scope, target, name, moved, shown, reads, often, onSent, reference, onReferenced }: {
  scope: Scope;
  /** None when this host gives no way to it. */
  target: AgentTarget | null;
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
  const busy = !!call;
  const [error, warn] = useState('');
  const [messages, show] = useState<AgentMessage[]>([]);
  const [readFailed, failRead] = useState(false);
  const [live, setLive] = useState<boolean>();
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
  const [sendingText, setSendingText] = useState('');
  const about = writing.proposals.at(-1);
  const text = inField(writing);
  const ready = !!toSend(writing).trim();
  const [pending, remember] = useState(() => (target ? pendingOperation(receipt) : null));
  const [missing, markMissing] = useState(false);
  const [unsaved, markUnsaved] = useState(() => memory.has(key));
  const [seen, see] = useState(shown);
  if (shown !== seen) {
    see(shown);
    /** Another window of this device can have written there since. */
    if (shown && target && !busy) {
      change(waiting(key));
      remember(pendingOperation(receipt));
    }
  }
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
      const accepted = pending && page.messages.find(m => m.operation === pending);
      if (accepted) settle(accepted);
      /**
       * A page that was away can miss more than one reading. Restart at the newest
       * contiguous page so the older cursor cannot skip the gap.
       */
      const restart = !old && !page.messages.some(m => messages.some(prev => prev.seq === m.seq));
      show(previous => {
        const rows = new Map((restart ? [] : previous).map(m => [m.seq, m]));
        for (const message of page.messages) rows.set(message.seq, message);
        return [...rows.values()].sort((a,b) => a.seq - b.seq);
      });
      if (old || restart || !page.more) setMore(page.more);
      setLive(page.live);
      failRead(false);
    }
    if (work.status === 'rejected') {
      setStreamFailed(true);
    } else if (work.value) {
      const page = work.value;
      setStreamFailed(false);
      setMatched(page.matched);
      setPartial(page.partial);
      const restart = !old && !page.lines.some(line => stream.some(prev => prev.id === line.id));
      if (old || restart || !page.more) setEarlier(page.more);
      setStream(previous => {
        const rows = new Map((restart ? [] : previous).map(line => [line.id, line]));
        for (const line of page.lines) rows.set(line.id, line);
        return [...rows.values()].sort((a,b) => a.at - b.at || a.id.localeCompare(b.id));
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
    };
  }, [due, older, often, moved, extended, attempt]);

  function forget(operation: string) {
    if (pendingOperation(receipt) === operation) localStore.removeItem(receipt);
    remember(null);
    markMissing(false);
  }

  function write(next: Writing) {
    change(next);
    try {
      keepWriting(key, next);
      if (next.own || next.proposals.length > 0) localStore.setItem(key + ':rev', operationId());
      else localStore.removeItem(key + ':rev');
      memory.delete(key);
      markUnsaved(false);
    } catch {
      memory.set(key, next);
      markUnsaved(true);
    }
  }
  /** A message to verify keeps the field: sent again, it is the same. */
  useLayoutEffect(() => {
    if (!reference || !target || pending) return;
    write(propose(waiting(key), reference, []));
    onReferenced();
  }, [reference, pending]);
  function settle({ operation, message }: AgentMessage) {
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
      loading ||
      (check ? !pending : locked || !ready || (!!pending && !missing))
    )
      return;
    const body = check ? undefined : letterOf(writing);
    if (body === null) {
      warn('Message trop long. Limite de 8 Kio.');
      return;
    }
    const operation = pending ?? operationId();
    if (!check) {
      try {
        const kept = readWriting(key);
        if (letterOf(kept) !== body || pendingOperation(receipt) !== pending) {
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
    if (!check) setSendingText(body ?? text);
    wait(check ? 'check' : 'send');
    markMissing(false);
    warn('');
    try {
      const { message } = await exchange(scope, 'agent-message', {
        target,
        epoch,
        operation,
        ...(check ? {} : { message: body }),
      });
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
      } else if (kept) warn(kept);
      else if (reason === 'rejected' && !check) {
        warn('Nouvel essai refusé. Vérifie le reçu du premier envoi.');
      } else if (check) warn('Confirmation indisponible.');
    } finally {
      sending.current = false;
      setSendingText('');
      wait(undefined);
    }
  }

  // Claude takes a message while it works.
  const queued = worker?.pane?.state === 'working' && worker.pane.harness !== 'claude'
    ? 'En file · l’agent finit d’abord son travail'
    : 'En file';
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
  if (call === 'send')
    entries.push({ key: 'request' + pending, time: Infinity, kind: 'mine', body: sendingText, status: 'Envoi…' });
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
    text,
    /** The owner has something to send. */
    ready,
    /** What waits here, even under a text that they emptied. */
    kept: inField(uncovered(writing)).trim(),
    edit(value: string) {
      write(typed(writing, value));
      warn('');
    },
    /** A message on its way is in the discussion. It comes back here when it could not leave. */
    written: call === 'send' ? '' : text,
    proposals: call === 'send' ? [] : writing.proposals,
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
      if (!words.trim()) return;
      const top = left.proposals.at(-1);
      return {
        ...(top && { label: top.label, canonical: top.canonical, text: top.proposed, unfinished: top.unfinished }),
        wrote: toSend(left) || (top && words !== top.proposed ? words : undefined),
        note: agentFinished,
        taken() {
          const kept = uncovered(waiting(key));
          if (
            saved(key + ':rev') !== rev ||
            (memory.has(key) && memory.get(key) !== now) ||
            kept.proposals.at(-1)?.canonical !== top?.canonical ||
            inField(kept) !== words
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
    unsaved,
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
 * these buttons can go.
 */
export function halts(dialogue: Dialogue, focus: () => void): ReactNode {
  const { text, ready, kept, send, forget, warn, call, pending, missing, error, unsaved, readFailed, locked, closed, offered, retry } = dialogue;
  const way = (label: string, act: () => void, off = false) => (
    <Button variant="link" className="border-0 p-0 text-foreground phone:min-h-11" disabled={off} onClick={firstClick(() => {
      focus();
      act();
    })}>
      {label}
    </Button>
  );
  if (pending && call !== 'send') {
    const why = !missing ? '' : !text ? 'Le brouillon a été effacé.'
      : closed ? 'Le destinataire est indisponible.' : '';
    return (
      <Stopped cause={[
        error || (missing ? 'Aucun reçu pour le moment.' : 'Envoi à vérifier.'),
        ...(why ? [why, 'Un envoi en cours peut encore arriver.'] : []),
      ].join(' ')}>
        <div className="flex flex-wrap gap-x-4">
          {way('Vérifier le reçu', () => void send(true), !!call)}
          {missing && text && way('Réessayer le même envoi', () => void send(false), locked || !ready)}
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
  if (unsaved) return <Stopped cause="Brouillon en mémoire uniquement." />;
  if (readFailed) {
    return (
      <Stopped cause="Lecture du fil privé impossible." kept={!!kept}>
        {way('Actualiser le fil', retry)}
      </Stopped>
    );
  }
  if (closed) return <Stopped cause="Travail terminé ou indisponible · Lecture seule." kept={!!kept} />;
  return !offered && <Stopped cause="Envoi indisponible · Lecture seule." kept={!!kept} />;
}

/** The live field of an agent, and what stops the owner above it. */
export function AgentField({ dialogue, name, field, line, write }: {
  dialogue: Dialogue;
  name: string;
  field: RefObject<HTMLTextAreaElement | null>;
  /** Said after what stops the owner. */
  line?: ReactNode;
  /** The owner writes here from now on. */
  write: () => void;
}) {
  const { ready, written, proposals, putAway, edit, send, pending, unsaved, locked, closed, offered, loading, call } = dialogue;
  const still = !!call || !!pending || closed || !offered;
  const completion = useCompletion({ scope: dialogue.scope, field, text: written, write: edit, harness: dialogue.harness, disabled: still });
  const about = useId();
  useLayoutEffect(() => {
    const el = field.current;
    // In a low window a line typed pushes the button below the fold. Bring it back.
    if (el && grow(el) && document.activeElement === el) el.parentElement!.scrollIntoView({ block: 'nearest' });
  }, [written, field]);
  useItsEnd(field, proposals.at(-1));
  return (
    <>
      <FootLine>
        {halts(dialogue, () => field.current?.focus({ preventScroll: true }))}
        {line}
      </FootLine>
      <div className="composer-box relative flex flex-wrap items-end gap-2">
        <About
          id={about}
          proposals={proposals}
          disabled={!!pending}
          putAway={() => {
            putAway();
            field.current?.focus({ preventScroll: true });
          }}
        />
        {completion.list}
        <textarea
          {...completion.field}
          spellCheck={false}
          autoCorrect="off"
          ref={field}
          aria-label={'Message direct à ' + name}
          aria-describedby={proposals.length ? about : undefined}
          placeholder="Écrire à l’agent…"
          className="min-h-8 min-w-0 flex-1 p-1 phone:min-h-11 phone:py-2.5"
          rows={1}
          value={written}
          readOnly={still}
          aria-keyshortcuts="Enter Control+Enter Meta+Enter"
          onFocus={write}
          onKeyDown={(e) => {
            if (completion.key(e)) return;
            if (submitsMessage(e.nativeEvent) && !pending && !unsaved) {
              e.preventDefault();
              /** Held on the title of its page, the key leads here and goes on. */
              if (!e.repeat) void send(false);
            }
          }}
          onChange={(e) => edit(e.target.value)}
        />
        <Button
          variant={ready && !pending ? 'default' : 'outline'}
          size="icon"
          className="phone:size-11"
          aria-label={'Envoyer à ' + name}
          title={`Envoyer à ${name} (Entrée · Maj+Entrée pour une ligne)`}
          disabled={locked || loading || !!pending || !ready || unsaved}
          onClick={firstClick(() => void send(false))}
        >
          <ArrowUp aria-hidden className="size-4" />
        </Button>
      </div>
    </>
  );
}
