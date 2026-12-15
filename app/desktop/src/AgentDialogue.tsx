import { usePoll } from './pollClock';
import { localStore } from './localKeys';
import { Reply } from './Markdown';
import { missionDisplay, missionTitle } from './Titles';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowUp,
  ArrowUpRight,
  ChevronDown,
  ChevronRight,
  CircleCheck,
  Clock3,
  CodeXml,
  PanelLeft,
  UsersRound,
} from 'lucide-react';
import { Button, firstClick } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { waitingFor, kinds } from './activity';
import { dateLabel } from './board';
import { label, type Member, type Mission, type Scope } from './desktop';
import {
  cachePrefix,
  exchange,
  operationId,
  type AgentMessage,
  type AgentEvent,
  type AgentTarget,
  type AgentThread,
} from './dialogue';

export type AgentContact = { target: AgentTarget; name: string; mission: string };
export type WriteAgent = (mission: Mission, member: Member) => void;

export type AgentPosition = { top: number; oldest?: number; event?: number };

function saved(key: string) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

// A retry shares its operation with the first send. Mark it locally so a
// delayed refusal of that first send cannot erase an outstanding retry.
function pendingOperation(key: string) {
  return saved(key)?.replace(/^retry:/, '') ?? null;
}

type Props = {
  scope: Scope;
  contact: AgentContact;
  active: boolean;
  offsets: Map<string, AgentPosition>;
  agents: { top: number; collapsed: boolean };
  back: () => void;
  writeAgent: WriteAgent;
  openPr?: (pr: { repo: string; number: number }) => void;
};

function matches(target: AgentTarget, m: AgentMessage) {
  return m.mission === target.root && m.thread === target.thread && m.generation === target.generation;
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

export function AgentDialogue({ scope, contact, active, offsets, agents, back, writeAgent, openPr }: Props) {
  const { board, disabled } = scope;
  const { target, name } = contact;
  const epoch = board.desktop.feed.cursor.epoch;
  const key = cachePrefix(scope) + 'agent:' + JSON.stringify(target);
  const draft = key + ':draft';
  const receipt = key + ':pending';
  const list = useRef<HTMLDivElement>(null);
  const rail = useRef<HTMLElement>(null);
  const [collapsed, collapse] = useState(agents.collapsed);
  const [showResolved, setShowResolved] = useState(false);
  useLayoutEffect(() => {
    if (active && !collapsed && rail.current) rail.current.scrollTop = agents.top;
  }, [agents, active, collapsed]);
  const input = useRef<HTMLTextAreaElement>(null);
  const sending = useRef(false);
  const [busy, wait] = useState(false);
  const [error, warn] = useState('');
  const [reload, retry] = useState(0);
  const [messages, show] = useState<AgentMessage[]>([]);
  const [readFailed, failRead] = useState(false);
  const [live, setLive] = useState<boolean>();
  const [more, setMore] = useState(false);
  const [events, setEvents] = useState<AgentEvent[]>([]);
  const [earlier, setEarlier] = useState(false);
  const [eventBefore, olderEvents] = useState<number>();
  const [before, older] = useState<number>();
  const [text, change] = useState(() => saved(draft) ?? '');
  const [pending, remember] = useState(() => pendingOperation(receipt));
  const [missing, markMissing] = useState(false);
  const [unsaved, markUnsaved] = useState(false);
  const mission = board.desktop.missions.find((m) =>
    m.members.some((a) => a.id === target.thread && a.generation === target.generation),
  );
  const worker = mission?.members.find((a) => a.id === target.thread);
  const locked =
    !board.desktop.agentSend ||
    disabled ||
    board.paused ||
    busy ||
    !live ||
    !worker ||
    !['working', 'blocked', 'sleeping'].includes(worker.state);
  const restore = useRef(true);
  const marker = useRef<{ node: HTMLElement; top: number } | null>(null);
  useEffect(() => {
    if (active) input.current?.focus({ preventScroll: true });
  }, [active]);
  useLayoutEffect(() => {
    const node = list.current;
    if (!node || !active || live === undefined) return;
    if (restore.current) {
      node.scrollTop = offsets.get(key)?.top ?? node.scrollHeight;
      restore.current = false;
    } else if (marker.current?.node.isConnected) {
      node.scrollTop += marker.current.node.getBoundingClientRect().top - marker.current.top;
    }
    marker.current = null;
  }, [active, live, key, offsets, messages]);

  // Snapshot ticks must not cancel a slow multi-page read over SSH.
  const reading = useRef(false);
  const poll = usePoll();
  const snapshot = useRef(poll);
  useEffect(() => {
    if (snapshot.current === poll) return;
    snapshot.current = poll;
    if (!reading.current && active && !disabled && !busy) retry((n) => n + 1);
  }, [poll]);
  useEffect(() => {
    if (!active || disabled || busy) return;
    reading.current = true;
    let cancelled = false;
    async function read() {
      const items = new Map(messages.map((m) => [m.seq, m]));
      // An older request may be answered after newer messages. Refresh the
      // visible range down to the oldest unanswered request on each poll.
      const oldest = !messages.length
        ? offsets.get(key)?.oldest
        : (messages.find((m) => m.answered == null)?.seq ?? messages.at(-1)?.seq);
      const journal = new Map(events.map((e) => [e.seq, e]));
      const oldestEvent = events[0]?.seq ?? offsets.get(key)?.event;
      let eventCursor = eventBefore;
      let previous = earlier;
      let cursor = before;
      let remaining = more;
      let available = false;
      for (;;) {
        const page = await exchange(scope, 'agent-history', {
          epoch,
          target,
          before: cursor,
          eventBefore: eventCursor,
        });
        if (cancelled) return;
        available = page.live;
        for (const row of page.messages) {
          if (!matches(target, row)) throw new Error();
          items.set(row.seq, row);
        }
        if (!cursor && page.events) {
          for (const e of page.events) journal.set(e.seq, e);
          const firstEvent = page.events[0]?.seq;
          if (!events.length || !firstEvent || firstEvent <= events[0].seq) previous = !!page.earlier;
          if (!eventBefore && page.earlier && firstEvent && oldestEvent && firstEvent > oldestEvent) {
            if (eventCursor && firstEvent >= eventCursor) throw new Error();
            eventCursor = firstEvent;
            continue;
          }
          eventCursor = undefined;
        }
        const first = page.messages[0]?.seq;
        if (!messages.length || !first || first <= messages[0].seq) remaining = page.more;
        if (before || !page.more || !first || !oldest || first <= oldest) break;
        if (cursor && first >= cursor) throw new Error();
        cursor = first;
      }
      if (pending) {
        const accepted = Array.from(items.values()).find((row) => row.operation === pending);
        if (accepted) settle(accepted);
      }
      const node = list.current;
      if (node) {
        const top = node.getBoundingClientRect().top;
        const row = Array.from(node.querySelectorAll('article')).find(
          (a) => a.getBoundingClientRect().bottom > top,
        );
        if (row) marker.current = { node: row, top: row.getBoundingClientRect().top };
      }
      show(Array.from(items.values()).sort((a, b) => a.seq - b.seq));
      setEvents(Array.from(journal.values()).sort((a, b) => a.seq - b.seq));
      setEarlier(previous);
      if (eventBefore && !before) olderEvents(undefined);
      setMore(remaining);
      setLive(available);
      failRead(false);
      if (before) older(undefined);
    }
    void read()
      .catch(() => {
        if (!cancelled) {
          failRead(true);
          setLive(undefined);
        }
      })
      .finally(() => {
        if (!cancelled) reading.current = false;
      });
    return () => {
      reading.current = false;
      cancelled = true;
    };
  }, [active, disabled, busy, reload, before, eventBefore]);

  function rememberPosition() {
    if (!active || restore.current || !list.current) return;
    offsets.set(key, {
      top: list.current.scrollTop,
      oldest: messages[0]?.seq,
      event: events[0]?.seq,
    });
  }
  function forget(operation: string) {
    if (pendingOperation(receipt) === operation) localStore.removeItem(receipt);
    remember(null);
    markMissing(false);
  }

  function edit(value: string) {
    change(value);
    try {
      if (value) localStore.setItem(draft, value);
      else localStore.removeItem(draft);
      markUnsaved(false);
    } catch {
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
    wait(true);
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
      if (!matches(target, message) || message.operation !== operation) throw new Error();
      settle(message);
      show((items) => [...items.filter((m) => m.seq !== message.seq), message].sort((a, b) => a.seq - b.seq));
      offsets.delete(key);
      restore.current = true;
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
      } else warn('Confirmation indisponible. Vérifie le reçu.');
    } finally {
      sending.current = false;
      wait(false);
    }
  }
  const lines = messages.flatMap((m) => {
    const row = {
      key: 'request' + m.seq,
      time: m.sent,
      source: 'Toi',
      body: m.message,
      status:
        '#' + m.seq + ' · ' + (m.answered != null ? 'Répondu' : m.received != null ? 'Reçu' : 'En file'),
    };
    return m.reply != null && m.answered != null
      ? [
          row,
          {
            key: 'reply' + m.seq,
            time: m.answered,
            source: name,
            body: m.reply,
            reply: true,
            status: 'Réponse au message #' + m.seq,
          },
        ]
      : [row];
  });
  for (const entry of events) {
    const other = mission?.members.find((m) => m.id === entry.subject);
    const dependency = entry.kind === 'dependency';
    lines.push({
      key: 'journal' + entry.seq,
      time: Date.parse(entry.at),
      body: dependency
        ? (other?.pane?.agent || (other ? missionTitle(other.slug) : entry.subject)) + ' · ' + entry.text
        : entry.text,
      source: 'Activité',
      status: kinds[entry.kind] || 'Activité',
    });
  }
  lines.sort((a, b) => a.time - b.time);
  const isResolvedOnly = (m: Mission) =>
    m.members.length > 0 &&
    m.members.every((a) => a.state === 'resolved') &&
    !m.members.some((a) => a.id === target.thread && a.generation === target.generation);
  const railMissions = board.desktop.missions.filter((m) => m.members.some((a) => a.generation && m.root));
  const liveRail = railMissions.filter((m) => !isResolvedOnly(m));
  const resolvedRail = railMissions.filter(isResolvedOnly);
  const foldRail = railMissions.length > 6 && liveRail.length > 0 && resolvedRail.length > 0;
  const shownRail = foldRail && !showResolved ? liveRail : railMissions;
  const missionInfo = mission ? missionDisplay(mission, board) : undefined;
  const stageLabel = worker
    ? label(worker.state === 'resolved' ? 'resolved' : worker.work?.phase ?? worker.stage)
    : undefined;
  return (
    <div
      data-part="agent-dialogue"
      data-interactive="true"
      className={
        'decision-desk min-[64rem]:grid ' +
        (collapsed
          ? 'min-[64rem]:grid-cols-[minmax(0,1fr)_clamp(270px,21vw,380px)]'
          : 'min-[64rem]:grid-cols-[clamp(292px,23vw,420px)_minmax(0,1fr)_clamp(270px,21vw,380px)]')
      }
    >
      <aside
        aria-label="Agents de la flotte"
        ref={rail}
        hidden={collapsed}
        onScroll={(e) => {
          if (active && !collapsed) agents.top = e.currentTarget.scrollTop;
        }}
        className="max-h-[30dvh] overflow-y-auto border-border bg-surface-subtle px-3.5 pb-5 min-[64rem]:sticky min-[64rem]:top-0 min-[64rem]:h-[calc(100dvh-6.625rem)] min-[64rem]:max-h-[calc(100dvh-6.625rem)] min-[64rem]:border-r overscroll-contain"
      >
        <div className="flex h-14 items-center justify-between gap-2 px-2">
          <h1 className="m-0 text-[1.0625rem] font-semibold tracking-[-0.02em] text-foreground">Flotte</h1>
          <Button variant="ghost" className="h-8 gap-1.5 px-2 text-xs text-muted-foreground" onClick={back}>
            <ArrowLeft className="size-3.5" />
            Toute la flotte
          </Button>
        </div>
        {shownRail.map((m) => {
          const info = missionDisplay(m, board);
          return (
            <div key={m.id} className="mb-4">
              <h2 className="m-0 mt-3 mb-1.5 px-3 text-xs font-medium text-muted-foreground">
                {info.project && info.project.toLowerCase() !== info.title.toLowerCase()
                  ? `${info.project} · ${info.title}`
                  : info.title}
              </h2>
              {m.members
                .filter((a) => a.generation && m.root)
                .map((a) => {
                  const agentStage = label(a.state === 'resolved' ? 'resolved' : a.work?.phase ?? a.stage);
                  return (
                    <Button
                      key={a.id}
                      variant="ghost"
                      size="row"
                      className="mb-0.5 block w-full rounded-lg px-3 py-2.5 text-left hover:bg-secondary hover:shadow-none aria-current:bg-surface-strong"
                      aria-current={
                        a.id === target.thread && a.generation === target.generation ? 'true' : undefined
                      }
                      onClick={() => writeAgent(m, a)}
                    >
                      <span className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
                        <span className="truncate font-medium text-foreground">
                          {a.pane?.agent || missionTitle(a.slug)}
                        </span>
                        <span aria-hidden className="shrink-0">{agentStage}</span>
                      </span>
                      {(a.work?.correction || a.work?.nextStep || a.note) && (
                        <strong className="mt-0.5 block line-clamp-2 text-[0.8125rem]/5 font-medium text-foreground">
                          {a.work?.correction || a.work?.nextStep || a.note}
                        </strong>
                      )}
                    </Button>
                  );
                })}
            </div>
          );
        })}
        {foldRail && (
          <Button
            variant="ghost"
            className="mt-1 w-full justify-between px-3 text-xs text-muted-foreground"
            aria-expanded={showResolved}
            onClick={() => setShowResolved(!showResolved)}
          >
            <span>{showResolved ? 'Masquer les terminées' : `Missions terminées (${resolvedRail.length})`}</span>
            <ChevronDown className={showResolved ? 'size-3.5 rotate-180' : 'size-3.5'} />
          </Button>
        )}
      </aside>
      <section
        aria-label={'Fil privé de ' + name}
        className="flex min-w-0 flex-col px-[clamp(1.25rem,3vw,4rem)] pb-5 min-[64rem]:h-[calc(100dvh-6.625rem)]"
      >
        <div className="mx-auto flex w-full max-w-[54rem] min-h-0 flex-1 flex-col">
          <div className="flex h-14 shrink-0 items-center justify-between gap-3 text-xs text-muted-foreground">
            <div className="flex min-w-0 items-center gap-2">
              <Button
                variant="ghost"
                size="icon"
                className="-ml-2"
                aria-expanded={!collapsed}
                aria-label={collapsed ? 'Afficher les agents' : 'Masquer les agents'}
                onClick={() => {
                  agents.collapsed = !collapsed;
                  collapse(!collapsed);
                }}
              >
                <PanelLeft className="size-4" />
              </Button>
              <span className="truncate">{worker?.project || missionTitle(contact.mission)}</span>
              <ChevronRight aria-hidden className="size-3.5 shrink-0" />
              <span className="truncate font-medium text-foreground">
                {missionTitle(name)}
                {stageLabel ? ' · ' + stageLabel : ''}
              </span>
            </div>
            <time className="shrink-0">Relevé à {dateLabel(board.at, board.at)}</time>
          </div>
          <div className="pt-2 pb-4">
            <h2 className="m-0 text-[clamp(1.625rem,2vw,2.25rem)] leading-tight font-semibold tracking-[-0.03em] text-foreground">
              {missionTitle(name)}
            </h2>
            {worker?.note && <p className="mt-2 mb-0 max-w-[65ch] text-[0.9375rem]/6 text-muted-foreground">{worker.note}</p>}
          </div>
          <div
            ref={list}
            onScroll={rememberPosition}
            className="min-h-36 flex-1 overflow-y-auto border-t border-border pt-3 pb-4 max-[64rem]:max-h-[50dvh]"
            tabIndex={0}
          >
            {more && (
              <Button variant="outline" className="mb-3" onClick={() => older(messages[0]?.seq)}>
                Messages précédents
              </Button>
            )}
            {earlier && (
              <Button variant="outline" className="mb-3 ml-2" onClick={() => olderEvents(events[0]?.seq)}>
                Activité précédente
              </Button>
            )}
            {lines.map((row) => {
              if (row.source === 'Toi') {
                return (
                  <article key={row.key} className="my-4">
                    <div className="relative ml-auto w-fit max-w-[85%] rounded-[14px_14px_3px_14px] bg-secondary px-4 py-3">
                      <span className="sr-only">Toi</span>
                      <p className="m-0 text-[0.9375rem]/[1.6] whitespace-pre-wrap break-words text-foreground">
                        {row.body}
                      </p>
                      <div className="mt-1 flex items-center justify-end gap-1.5 text-xs text-muted-foreground">
                        <span>{row.status}</span>
                        <span>·</span>
                        <time>{dateLabel(row.time, board.at)}</time>
                      </div>
                    </div>
                  </article>
                );
              }
              if (row.source === 'Activité') {
                return (
                  <article
                    key={row.key}
                    className="flex items-baseline gap-2.5 py-2 text-[0.875rem]/5 text-muted-foreground"
                  >
                    <CircleCheck aria-hidden className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
                    <span className="min-w-0 flex-1 break-words">
                      <span className="sr-only">{row.source} · {row.status} · </span>
                      <span>{row.body}</span>
                    </span>
                    <time className="shrink-0 text-xs">{dateLabel(row.time, board.at)}</time>
                  </article>
                );
              }
              return (
                <article key={row.key} className="my-5">
                  <div className="mb-1.5 flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
                    <CodeXml aria-hidden className="size-4 text-muted-foreground" />
                    <strong className="font-semibold text-foreground">{row.source}</strong>
                    <time className="text-xs">{dateLabel(row.time, board.at)}</time>
                  </div>
                  {'reply' in row ? (
                    <Reply body={row.body} />
                  ) : (
                    <p className="m-0 text-[0.9375rem]/[1.65] whitespace-pre-wrap break-words text-foreground">
                      {row.body}
                    </p>
                  )}
                </article>
              );
            })}
            {!lines.length && live !== undefined && <p>Aucun échange avec cet agent.</p>}
          </div>
          {messages.some((m) => m.answered != null) && (
            <p className="text-xs text-muted-foreground">
              Une réponse ne garantit pas que le résultat a été vérifié.
            </p>
          )}
          {error && <p role="status">{error}</p>}
          {readFailed && (
            <p role="status">
              Lecture du fil privé impossible.{' '}
              <Button variant="link" onClick={() => retry((n) => n + 1)}>
                Actualiser le fil
              </Button>
            </p>
          )}
          {(live === false || !mission) && <p>Travail terminé ou indisponible · Lecture seule.</p>}
          {board.paused && <p>Fleet en pause.</p>}
          {unsaved && <p role="status">Brouillon en mémoire uniquement.</p>}
          {pending && <p>{missing ? 'Aucun reçu pour le moment.' : 'Envoi à vérifier.'}</p>}
          <div className="mt-3 rounded-[14px] border border-input bg-background px-4 pt-3 pb-2.5 shadow-[0_1px_3px_rgb(var(--shadow-color)/0.06)] has-[textarea:focus-visible]:outline-2 has-[textarea:focus-visible]:outline-offset-2 has-[textarea:focus-visible]:outline-ring">
            <textarea
              ref={input}
              aria-label={'Message direct à ' + name}
              placeholder={'Question ou consigne pour ' + name + '…'}
              className="block max-h-[30vh] min-h-12 w-full resize-y border-0 bg-transparent p-0 text-[0.9375rem]/6 text-foreground outline-none placeholder:text-muted-foreground placeholder:opacity-100"
              rows={2}
              value={text}
              readOnly={!!pending || live === false || !mission || !board.desktop.agentSend}
              aria-keyshortcuts="Enter Control+Enter Meta+Enter"
              onKeyDown={(e) => {
                if (
                  e.key === 'Enter' &&
                  !e.shiftKey &&
                  !e.altKey &&
                  !e.nativeEvent.isComposing &&
                  !pending &&
                  !unsaved
                ) {
                  e.preventDefault();
                  void send(false);
                }
              }}
              onChange={(e) => edit(e.target.value)}
            />
            <div className="mt-2 flex flex-wrap items-center justify-end gap-2 pt-1">
              {!board.desktop.agentSend ? (
                <p className="m-0 mr-auto text-xs">Envoi indisponible · Lecture seule.</p>
              ) : pending ? (
                <div className="flex w-full flex-wrap items-center gap-2">
                  <Button variant="default" disabled={busy || disabled} onClick={firstClick(() => void send(true))}>
                    Vérifier le reçu
                  </Button>
                  {missing && (!text || live === false || !worker) && (
                    <>
                      <p className="m-0 text-xs">
                        {!text ? 'Le brouillon a été effacé.' : 'Le destinataire est indisponible.'} Un envoi en
                        cours peut encore arriver.
                      </p>
                      <Button
                        variant="ghost"
                        onClick={() => {
                          try {
                            forget(pending);
                          } catch {
                            warn('Reçu local indisponible.');
                          }
                        }}
                      >
                        Quitter la vérification
                      </Button>
                    </>
                  )}
                  {missing && text && (
                    <Button
                      variant="ghost"
                      disabled={locked || !text.trim()}
                      onClick={firstClick(() => void send(false))}
                    >
                      Réessayer le même envoi
                    </Button>
                  )}
                </div>
              ) : (
                <>
                  <span className="mr-auto text-xs text-muted-foreground">
                    {missionInfo?.project ?? missionTitle(contact.mission)} · {missionTitle(name)} · Maj+Entrée pour une ligne
                  </span>
                  <Kbd aria-hidden>Entrée</Kbd>
                  <Button
                    variant="default"
                    className="h-8 gap-1.5 rounded-[9px] px-3 text-xs font-medium"
                    disabled={locked || !text.trim() || unsaved}
                    onClick={firstClick(() => void send(false))}
                  >
                    <ArrowUp aria-hidden className="size-3.5" />
                    Envoyer à {name}
                  </Button>
                </>
              )}
            </div>
          </div>
        </div>
      </section>
      <aside
        aria-label="Mission de l’agent"
        className="border-border px-[clamp(1.25rem,1.8vw,2.25rem)] pb-8 min-[64rem]:sticky min-[64rem]:top-0 min-[64rem]:h-[calc(100dvh-6.625rem)] min-[64rem]:overflow-y-auto min-[64rem]:border-l overscroll-contain"
      >
        <div className="flex h-14 items-center gap-2 text-xs text-muted-foreground">
          <UsersRound aria-hidden className="size-4" />
          <span>Mission</span>
        </div>
        <h2 className="m-0 mt-2 text-lg font-semibold tracking-tight text-foreground">
          {missionInfo?.title ?? missionTitle(mission?.name ?? contact.mission)}
        </h2>
        {(missionInfo?.project || worker?.project) && (
          <p className="mt-1 text-sm text-muted-foreground">{missionInfo?.project ?? worker?.project}</p>
        )}
        {missionInfo?.pr && openPr && (
          <Button
            variant="ghost"
            className="mt-2 -ml-2 h-8 px-2 text-xs font-medium text-foreground"
            onClick={() => openPr(missionInfo.pr!)}
          >
            Voir la PR #{missionInfo.pr.number}
            <ArrowUpRight aria-hidden className="size-3.5" />
          </Button>
        )}
        {stageLabel && (
          <div className="mt-5 border-t border-border pt-4">
            <h3 className="text-sm font-semibold text-foreground">Étape</h3>
            <p className="mt-1 text-sm text-muted-foreground">{stageLabel}</p>
          </div>
        )}
        {worker?.work?.dependencies.map((dep) => (
          <div key={dep.kind + dep.target} className="mt-5 border-t border-border pt-4">
            <h3 className="text-sm font-semibold text-foreground">{mission && waitingFor(mission, dep)}</h3>
            <p className="mt-1 text-sm text-muted-foreground">{dep.reason}</p>
            <p className="mt-1 flex items-center gap-1 text-xs text-muted-foreground">
              <Clock3 className="size-3.5" />
              Depuis {dateLabel(dep.since, board.at)}
            </p>
          </div>
        ))}
        {worker?.work?.nextStep && (
          <div className="mt-5 border-t border-border pt-4">
            <h3 className="text-sm font-semibold text-foreground">Prochaine étape</h3>
            <p className="mt-1 text-sm text-muted-foreground">{worker.work.nextStep}</p>
          </div>
        )}
        {worker?.success && (
          <div className="mt-5 border-t border-border pt-4">
            <h3 className="text-sm font-semibold text-foreground">Dernier succès</h3>
            <p className="mt-1 text-sm text-muted-foreground">{worker.success.label}</p>
            <p className="mt-0.5 text-xs text-muted-foreground">
              {worker.success.completed == null ? 'Observé · ' : ''}
              {dateLabel(worker.success.completed ?? worker.success.observed, board.at)}
            </p>
          </div>
        )}
        {mission && mission.members.length > 1 && (
          <div className="mt-5 border-t border-border pt-4">
            <h3 className="text-sm font-semibold text-foreground">Même mission</h3>
            <div className="mt-1.5 flex flex-col items-start gap-1">
              {mission.members
                .filter((m) => m.id !== target.thread && m.generation)
                .map((m) => (
                  <Button
                    key={m.id}
                    variant="ghost"
                    className="-ml-2 h-8 px-2 text-sm font-medium text-foreground"
                    onClick={() => writeAgent(mission, m)}
                  >
                    {m.pane?.agent || missionTitle(m.slug)}
                    <ArrowUpRight aria-hidden className="size-3.5" />
                  </Button>
                ))}
            </div>
          </div>
        )}
      </aside>
    </div>
  );
}
