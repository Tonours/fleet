import { localStore } from './localKeys';
import { grow } from './growth';
import { Reply } from './Markdown';
import { TurnSteps } from './TurnSteps';
import { missionTitle } from './Titles';
import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ArrowUp } from 'lucide-react';
import { bubble } from '#components/answered';
import { FootLine } from '#components/foot-line';
import { Stopped } from '#components/stopped';
import { Button, firstClick } from '#components/ui/button';
import { cn } from '#lib/utils';
import type { AgentExactRef } from './agents';
import { lastWords, type Words } from './beside';
import { dateLabel } from './board';
import type { Member, Mission, Scope } from './desktop';
import {
  cachePrefix, directOnly, exchange, memory, operationId, submitsMessage,
  type AgentMessage, type AgentLine, type AgentTarget, type AgentThread, type LiveStep,
} from './dialogue';

export type AgentContact = { target: AgentTarget; name: string; mission: string };
export type WriteAgent = (mission: Mission, member: Member) => void;

// The brief and the owner's messages are instructions, shown as right bubbles.
// Terminal lines are tool noise, folded into steps like the Chief chat.
type Entry = {
  key: string; time: number; source: string; body: string; status: string;
  kind: 'mine' | 'brief' | 'reply' | 'terminal';
};

function group(lines: Entry[]) {
  const rows: (Entry | Entry[])[] = [];
  for (const line of lines) {
    const last = rows.at(-1);
    if (line.kind !== 'terminal') rows.push(line);
    else if (Array.isArray(last)) last.push(line);
    else rows.push([line]);
  }
  return rows;
}

// A long brief opens on its first lines. Reading it whole pauses the live
// follow, so the expanded text does not slide away under the reader.
function Brief({ body, expand }: { body: string; expand: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [long, setLong] = useState(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (el && !open) setLong(el.scrollHeight > el.clientHeight + 1);
  }, [body, open]);
  return (
    <>
      <div ref={box} className={cn(!open && 'max-h-18 overflow-hidden')}>
        <Reply body={body} />
      </div>
      {long && (
        <Button variant="link" className="h-auto p-0 text-xs" aria-expanded={open} onClick={() => {
          if (!open) expand();
          setOpen(!open);
        }}>
          {open ? 'Réduire' : 'Voir la consigne complète'}
        </Button>
      )}
    </>
  );
}

function step(line: Entry): LiveStep {
  const [title = '', ...rest] = line.body.trim().split('\n');
  const detail = rest.join('\n').trim();
  return { id: line.key, kind: 'tool', status: 'done', title, detail: detail || null };
}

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
export function agentDraft(scope: Scope, target: AgentTarget) {
  const draft = threadKey(scope, target) + ':draft';
  return memory.get(draft) ?? saved(draft) ?? '';
}

/** Whether a message to an agent still waits for its receipt, on this device. */
export const agentUnsure = (scope: Scope, target: AgentTarget) => !!saved(threadKey(scope, target) + ':pending');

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

export function AgentDialogue({ scope, contact, shown, summary, calling, onSent }: {
  scope: Scope; contact: AgentContact; summary?: (latest: Words | null) => ReactNode;
  /** Fleet shows. Another space hides it with its place, and its session is not read then. */
  shown: boolean;
  /** Told when Fleet is asked about a message, then when it answered, even if the discussion has closed since. */
  calling?: (busy: boolean) => void;
  /** Fleet has the message that the owner sent. A receipt found later is not told. */
  onSent?: () => void;
}) {
  const { board, disabled } = scope;
  const { target, name } = contact;
  const epoch = board.desktop.feed.cursor.epoch;
  const key = threadKey(scope, target);
  const draft = key + ':draft';
  const receipt = key + ':pending';
  const list = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const sending = useRef(false);
  const [call, wait] = useState<'send' | 'check'>();
  const busy = !!call;
  const [error, warn] = useState('');
  const [reload, retry] = useState(0);
  const [messages, show] = useState<AgentMessage[]>([]);
  const [readFailed, failRead] = useState(false);
  const [live, setLive] = useState<boolean>();
  const [more, setMore] = useState(false);
  const [stream, setStream] = useState<AgentLine[]>([]);
  const [earlier, setEarlier] = useState(false);
  const [partial, setPartial] = useState(false);
  const [matched, setMatched] = useState(false);
  const [streamFailed, setStreamFailed] = useState(false);
  const [paused, pause] = useState(false);
  const [older, setOlder] = useState(false);
  const [loading, setLoading] = useState(false);
  const [text, change] = useState(() => agentDraft(scope, target));
  const [sendingText, setSendingText] = useState('');
  /** A message on its way is in the discussion. It comes back here when it could not leave. */
  const written = call === 'send' ? '' : text;
  useLayoutEffect(() => {
    const el = input.current;
    // In a low window a line typed pushes the button below the fold. Bring it back.
    if (el && grow(el) && document.activeElement === el) el.parentElement!.scrollIntoView({ block: 'nearest' });
  }, [written]);
  const [pending, remember] = useState(() => pendingOperation(receipt));
  const [missing, markMissing] = useState(false);
  const [unsaved, markUnsaved] = useState(() => memory.has(draft));
  const mission = board.desktop.missions.find((m) =>
    m.members.some((a) => a.id === target.thread && a.generation === target.generation),
  );
  const worker = mission?.members.find((a) => a.id === target.thread);
  /** Before the first reading the daemon alone knows whether the work goes on: it takes the message, or refuses it. */
  const locked =
    !board.desktop.agentSend ||
    disabled ||
    board.paused ||
    busy ||
    (live === undefined ? readFailed : !live) ||
    !worker ||
    !['working', 'blocked', 'sleeping'].includes(worker.state);
  const extended = !!board.desktop.agentStream;
  const marker = useRef<{ node: HTMLElement; top: number } | null>(null);
  const lastBottom = useRef(0);
  useLayoutEffect(() => {
    const el = list.current;
    if (!el) return;
    if (paused) {
      const row = marker.current;
      if (row?.node.isConnected) el.scrollTop += row.node.getBoundingClientRect().top - row.top;
      marker.current = null;
      return;
    }
    const follow = () => {
      lastBottom.current = el.scrollHeight - el.clientHeight;
      el.scrollTop = lastBottom.current;
    };
    follow();
    const observer = new ResizeObserver(follow);
    observer.observe(el);
    if (el.firstElementChild) observer.observe(el.firstElementChild);
    return () => observer.disconnect();
  }, [stream, messages, paused, earlier, more]);

  // A read is tied to one immutable contact. Board refreshes must not starve
  // a slow SSH read. Pause freezes the view, including late arrivals.
  const read = useEffectEvent(async (old: boolean, active: () => boolean) => {
    const history = old && !more ? null : directHistory(scope, target, messages, old, active);
    const extra = !extended || (old && !earlier) ? null : exchange(scope, 'agent-stream', {
      epoch, target, before: old ? stream[0]?.id : undefined,
    });
    const [direct, work] = await Promise.allSettled([history, extra]);
    if (!active()) return;
    if (old && list.current) {
      const top = list.current.getBoundingClientRect().top;
      const row = Array.from(list.current.querySelectorAll('article')).find(a => a.getBoundingClientRect().bottom > top);
      if (row) marker.current = { node: row, top: row.getBoundingClientRect().top };
    }
    if (direct.status === 'rejected') {
      failRead(true);
      setLive(undefined);
    } else if (direct.value) {
      const page = direct.value;
      const accepted = pending && page.messages.find(m => m.operation === pending);
      if (accepted) settle(accepted);
      // A paused reader can miss more than a page. Restart at the newest
      // contiguous page so the older cursor cannot skip the gap.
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
  });

  useEffect(() => {
    if (!shown || disabled || busy || (paused && !older)) return;
    let active = true;
    let timer: number | undefined;
    async function refresh() {
      if (older) setLoading(true);
      try {
        await read(older, () => active);
      } catch {
        if (active) failRead(true);
      } finally {
        if (active && older) {
          setLoading(false);
          setOlder(false);
        } else if (active) timer = window.setTimeout(refresh, 2000);
      }
    }
    void refresh();
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [shown, disabled, busy, paused, older, reload, extended]);

  function forget(operation: string) {
    if (pendingOperation(receipt) === operation) localStore.removeItem(receipt);
    remember(null);
    markMissing(false);
  }

  function edit(value: string) {
    change(value);
    warn('');
    try {
      if (value) localStore.setItem(draft, value);
      else localStore.removeItem(draft);
      memory.delete(draft);
      markUnsaved(false);
    } catch {
      memory.set(draft, value);
      markUnsaved(true);
    }
  }
  function settle(message: AgentMessage) {
    const operation = message.operation;
    if (pendingOperation(receipt) === operation && message.message === text && saved(draft) === text) edit('');
    else change(saved(draft) ?? '');
    forget(operation);
    warn('');
  }
  async function send(check: boolean) {
    if (
      !board.desktop.agentSend ||
      sending.current ||
      disabled ||
      loading ||
      (check ? !pending : locked || !text.trim() || (!!pending && !missing))
    )
      return;
    if (!check && new TextEncoder().encode(text).length > 8192) {
      warn('Message trop long. Limite de 8 Kio.');
      return;
    }
    const operation = pending ?? operationId();
    if (!check) {
      try {
        if (saved(draft) !== text || pendingOperation(receipt) !== pending) {
          warn('Ce brouillon a changé sur ce poste. Rouvre le fil avant de poursuivre.');
          return;
        }
        localStore.setItem(receipt, pending ? 'retry:' + operation : operation);
      } catch {
        warn('Reçu impossible à conserver. Rien envoyé.');
        return;
      }
      remember(operation);
    }
    sending.current = true;
    if (!check) setSendingText(text);
    wait(check ? 'check' : 'send');
    calling?.(true);
    if (!check) pause(false);
    markMissing(false);
    warn('');
    try {
      const { message } = await exchange(scope, 'agent-message', {
        target,
        epoch,
        operation,
        ...(check ? {} : { message: text }),
      });
      if (!message) {
        markMissing(true);
        return;
      }
      if (!matches(target, message) || message.operation !== operation || (!check && message.message !== text)) throw new Error();
      settle(message);
      if (!check) onSent?.();
      show((items) => [...items.filter((m) => m.seq !== message.seq), message].sort((a, b) => a.seq - b.seq));
      pause(false);
    } catch (reason) {
      if (reason === 'rejected' && !check && !pending && saved(receipt) === operation) {
        warn('Envoi refusé. Vérifie le destinataire.');
        try {
          forget(operation);
        } catch {
          warn('Envoi refusé. Reçu local indisponible.');
        }
      } else if (reason === 'rejected' && !check) {
        warn('Nouvel essai refusé. Vérifie le reçu du premier envoi.');
      } else if (check) warn('Confirmation indisponible.');
    } finally {
      sending.current = false;
      setSendingText('');
      wait(undefined);
      calling?.(false);
    }
  }
  // Claude takes a message while it works.
  const queued = worker?.pane?.state === 'working' && worker.pane.harness !== 'claude'
    ? 'En file · l’agent finit d’abord son travail'
    : 'En file';
  const work = extended ? stream : [];
  const lines: Entry[] = messages.flatMap((m): Entry[] => {
    const place = m.answered != null ? 'Répondu' : m.received != null ? 'Remis à l’agent' : queued;
    const row: Entry = {
      key: 'request' + m.operation,
      time: m.sent,
      source: 'Toi',
      kind: 'mine',
      body: m.message,
      status: `#${m.seq} · ${place} · ${dateLabel(m.sent, board.at)}`,
    };
    return m.reply != null && m.answered != null
      ? [
          row,
          {
            key: 'reply' + m.seq,
            time: m.answered,
            source: name,
            body: m.reply,
            kind: 'reply',
            status: 'Réponse au message #' + m.seq,
          },
        ]
      : [row];
  });
  if (call === 'send') {
    lines.push({ key: 'request' + pending, time: Infinity, source: 'Toi', kind: 'mine', body: sendingText, status: 'Envoi…' });
  }
  for (const entry of work) {
    const other = entry.peer || 'Autre agent';
    const sources = {
      task: 'Mission', terminal: 'Terminal', agent: name,
      outgoing: name + ' → ' + other, incoming: other + ' → ' + name,
    };
    lines.push({ key: entry.id, time: entry.at, body: entry.text, source: sources[entry.source],
      kind: entry.source === 'task' ? 'brief' : entry.source === 'terminal' ? 'terminal' : 'reply',
      status: entry.source === 'task' ? `Mission · ${dateLabel(entry.at, board.at)}` : '' });
  }
  lines.sort((a,b) => a.time - b.time);
  const rows = group(lines);

  /** Leaves the focus in the field: the line that holds this button can go. */
  const way = (label: string, act: () => void, off = false) => (
    <Button variant="link" className="border-0 p-0 text-foreground phone:min-h-11" disabled={off} onClick={firstClick(() => {
      input.current?.focus({ preventScroll: true });
      act();
    })}>
      {label}
    </Button>
  );
  /** What stops the owner first. */
  function stop() {
    if (pending && call !== 'send') {
      const lost = !missing ? '' : !text ? 'Le brouillon a été effacé.'
        : live === false || !worker ? 'Le destinataire est indisponible.' : '';
      return (
        <Stopped cause={[
          error || (missing ? 'Aucun reçu pour le moment.' : 'Envoi à vérifier.'),
          ...(lost ? [lost, 'Un envoi en cours peut encore arriver.'] : []),
        ].join(' ')}>
          <div className="flex flex-wrap gap-x-4">
            {way('Vérifier le reçu', () => void send(true), busy || disabled)}
            {missing && text && way('Réessayer le même envoi', () => void send(false), locked || !text.trim())}
            {lost && way('Quitter la vérification', () => {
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
        <Stopped cause="Lecture du fil privé impossible." kept={!!text}>
          {way('Actualiser le fil', () => {
            pause(false);
            retry((n) => n + 1);
          })}
        </Stopped>
      );
    }
    if (live === false || !mission) {
      return <Stopped cause="Travail terminé ou indisponible · Lecture seule." kept={!!text} />;
    }
    return !board.desktop.agentSend && <Stopped cause="Envoi indisponible · Lecture seule." kept={!!text} />;
  }
  return (
    <section className="flex h-full min-w-0 flex-col gap-2" data-part="agent-dialogue" data-interactive="true">
      {summary?.(lastWords(work))}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="m-0 text-base/6 font-semibold">Discussion avec {name}</h3>
        <Button variant="ghost" disabled={loading} onClick={() => pause(!paused)}>
          {paused ? 'Reprendre' : 'Pause'}
        </Button>
      </div>
      {(!extended || streamFailed || partial || (live !== undefined && !matched)) && (
        <p className="m-0 text-sm/5 text-muted-foreground">
          {!extended ? directOnly
            : streamFailed ? 'Historique de travail indisponible. Nouvelle lecture automatique.'
            : partial ? 'Historique de travail partiel.' : 'Aucune conversation de terminal identifiée.'}
        </p>
      )}
      <div ref={list} role="region" aria-label="Conversation de l’agent" tabIndex={0}
        className="scroller min-h-40 flex-1 overscroll-contain border-y pr-2 focus-visible:border-foreground focus-visible:-outline-offset-2"
        onScroll={e => {
          const el = e.currentTarget;
          const bottom = el.scrollHeight - el.clientHeight;
          if (!paused && bottom === lastBottom.current && bottom - el.scrollTop > 24) pause(true);
        }}>
        <div>
          {(more || (extended && earlier)) && (
            <Button variant="outline" className="mt-2" disabled={loading || busy} onClick={() => {
              pause(true);
              setOlder(true);
            }}>Messages précédents</Button>
          )}
          {rows.map(row => Array.isArray(row) ? (
            <article key={row[0].key} className="my-4">
              <span className="sr-only">Terminal</span>
              <TurnSteps active={false} steps={row.map(step)} />
            </article>
          ) : row.kind === 'mine' || row.kind === 'brief' ? (
            <article key={row.key} className={cn(bubble, 'my-4 [&_.reading-copy]:mt-0 [&_.reading-copy>:first-child]:mt-0')}>
              <span className="sr-only">{row.source}</span>
              {row.kind === 'brief' ? <Brief body={row.body} expand={() => pause(true)} />
                : <p className="m-0 text-base whitespace-pre-wrap text-foreground">{row.body}</p>}
              <p role={row.kind === 'mine' ? 'status' : undefined} className="m-0 mt-1 text-sm/5 text-muted-foreground">
                {row.status}
              </p>
            </article>
          ) : (
            <article key={row.key} className="my-4">
              <div className="mb-2.5 flex flex-wrap items-baseline gap-2 text-sm text-foreground">
                <strong className="font-semibold">{row.source}</strong>
                <time className="text-xs tabular-nums text-muted-foreground">{dateLabel(row.time, board.at)}</time>
                {row.status && <span className="text-xs text-muted-foreground">{row.status}</span>}
              </div>
              <Reply body={row.body} />
            </article>
          ))}
          {!lines.length && !readFailed && <p className="text-sm/5">
            {live === undefined ? 'Chargement de la discussion…' : 'Aucun échange avec cet agent.'}
          </p>}
        </div>
      </div>
      <div>
        <FootLine>
          {stop() || (
            <p role="status" className="m-0 min-h-5">
              {paused ? 'Lecture en pause' : live ? 'En direct · toutes les 2 s' : ''}
            </p>
          )}
        </FootLine>
        <div className="composer-box flex items-end gap-2">
          <textarea
            spellCheck={false}
            autoCorrect="off"
            ref={input}
            aria-label={'Message direct à ' + name}
            placeholder="Écrire à l’agent…"
            className="min-h-8 min-w-0 flex-1 p-1 phone:min-h-11 phone:py-2.5"
            rows={1}
            value={written}
            readOnly={busy || !!pending || live === false || !mission || !board.desktop.agentSend}
            aria-keyshortcuts="Enter Control+Enter Meta+Enter"
            onKeyDown={(e) => {
              if (submitsMessage(e.nativeEvent) && !pending && !unsaved) {
                e.preventDefault();
                // Held on the title of its column, the key leads here and goes on.
                if (!e.repeat) void send(false);
              }
            }}
            onChange={(e) => edit(e.target.value)}
          />
          <Button
            variant={text.trim() && !pending ? 'default' : 'outline'}
            size="icon"
            className="phone:size-11"
            aria-label={'Envoyer à ' + name}
            title={`Envoyer à ${name} (Entrée · Maj+Entrée pour une ligne)`}
            disabled={locked || loading || !!pending || !text.trim() || unsaved}
            onClick={firstClick(() => void send(false))}
          >
            <ArrowUp aria-hidden className="size-4" />
          </Button>
        </div>
      </div>
    </section>
  );
}
