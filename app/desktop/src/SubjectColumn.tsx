import { useMemo, useState } from 'react';
import type { Beside } from '#components/request';
import { observedAgents, revalidateAgentRef, type AgentExactRef, type ObservedRoster } from './agents';
import { AgentPane } from './AgentDetail';
import { agentDraft, targetOf } from './AgentDialogue';
import { follow, turn, type Asking, type AtRest, type Known } from './beside';
import type { AnswerKeys } from './Decision';
import type { Scope, Space } from './desktop';
import { useMedia } from './media';

/** A page of the second column. Its key keeps its place, its focus and its field. */
interface Page {
  key: string;
  /** Its agent. None while the decision that names it is being read, or when this reading has no such thread. */
  ref?: AgentExactRef;
  /** The reading it was opened from held no such agent. */
  invalid?: boolean;
  /** The request whose words it took. None on a page with the last words of its agent, which keeps them. */
  shown?: string | null;
}

/** The page that the owner opened, or writes in. */
interface Opened extends Page {
  ref: AgentExactRef;
  /** The space it was opened from. Closing it goes back there, unless the owner has moved since. */
  from?: Space;
  /** Its field is alive. */
  writing: boolean;
}

const keyOf = (page: AtRest | null) => page?.key ?? `rest:${page?.page}`;

/**
 * The second column: the subject that the app chooses, or the one that the owner opened over it. On one page
 * only what the owner opened shows. One field is live at a time, the one for the Chief or the one here.
 */
export function useSubject(
  scope: Scope,
  roster: ObservedRoster,
  connection: string | null,
  request: Asking | null,
  answered: Known['answered'],
  moved: Known['moved'],
  visit: number,
) {
  const columns = useMedia('(min-width: 75rem)');
  const [drawn, draw] = useState(columns);
  if (columns && !drawn) draw(true);
  const [opened, show] = useState<Opened>();
  const [arrival, arrive] = useState<{ key: string }>();

  const { board, disabled: offline, target } = scope;
  /** The one that asks can be asleep: a pause of Fleet does that. Only the lists hide it. */
  const agents = useMemo(
    () => observedAgents(board, { offline, target, connection, sleeping: true }).items.flatMap(({ exactRef }) => exactRef ?? []),
    [board, offline, target, connection],
  );
  /** One that moved can be asleep too: a failure whose agent is stopped comes first. */
  const reachable = moved?.filter((id) => agents.some(({ memberId }) => memberId === id)) ?? [];
  const every = [...roster.items.flatMap(({ exactRef }) => exactRef?.memberId ?? []), ...reachable];
  const [chosen, choose] = useState<AtRest | null>(null);
  const next = follow(chosen, visit, { request, answered, moved, every });
  const agent = agents.find(({ memberId }) => memberId === next?.thread);
  /** What the owner opened over the subject at rest, and does not write in. */
  const over = columns && !opened?.writing ? opened : undefined;
  /** The app would show the last words of the same agent now: the page is at rest, in its place. */
  const settles = over && !over.from && next?.shown === null && JSON.stringify(agent) === JSON.stringify(over.ref);
  const now = settles ? { ...next, key: over.key, shown: over.shown ?? null } : next;
  /** Who has just got the answer. The page of one leaves with its question, once another agent has the place. */
  const got = now !== chosen && answered?.some(({ id }) => id === chosen?.request) ? answered.map(({ thread }) => thread) : [];
  if (settles || (over && got.includes(over.ref.memberId) && !got.includes(now?.thread ?? null))) show(undefined);
  if (now !== chosen) choose(now);

  /** The last one read stays when its agent leaves the reading, and guards the at-rest page against session jumps. */
  const [last, keep] = useState<AgentExactRef>();
  const lastValidated =
    last && last.memberId === now?.thread
      ? revalidateAgentRef(board, last, { offline, target, connection })?.exactRef ?? null
      : undefined;
  const nextLast =
    last && last.memberId === now?.thread
      ? lastValidated ?? last
      : agent;
  if (nextLast && JSON.stringify(nextLast) !== JSON.stringify(last)) keep(nextLast);
  const ref = (last?.memberId === now?.thread ? (lastValidated ?? last) : undefined) ?? agent;
  const rest: Page | undefined =
    now && (ref || now.shown !== null) ? { key: keyOf(now), ref, shown: now.shown } : undefined;

  /** The owner writes in the page at rest: there is nothing to close. */
  const atRest = columns && !!opened && !opened.from && opened.key === rest?.key;
  /** Once drawn, the subject at rest stays under what covers it, with its place. */
  const pages = [opened, drawn && rest?.key !== opened?.key ? rest : undefined]
    .filter((page) => !!page)
    .map((page) => {
      const { ref, invalid, shown } = page;
      const asks = !!request && shown != null &&
        (shown === request.id || (!!request.thread && ref?.memberId === request.thread));
      return {
        ...page,
        item: ref && !invalid ? revalidateAgentRef(board, ref, { offline, target, connection }) : null,
        hidden: opened ? page !== opened : !columns,
        asks,
        request: asks && request.text !== undefined ? request : null,
      };
    });
  /** It fell asleep or woke: from here on, only the session that it has now is the exact one. */
  const held = opened && pages[0].item?.exactRef;
  if (held && (held.session !== opened.ref.session || held.sleeping !== opened.ref.sleeping)) {
    show((was) => was && { ...was, ref: held });
  }
  const writes = columns && !!opened?.writing && !!opened.ref.privateRoot && !!board.desktop.agentDialogue;
  const alive = writes && !roster.stale && !!pages[0].item;

  function bring() {
    const page = turn(now, visit, request);
    choose(page);
    show(undefined);
    return keyOf(page);
  }
  const read = () => arrive({ key: bring() });
  const beside: Beside = !columns ? undefined : pages[0]?.asks && !alive ? true : read;

  return {
    columns,
    pages,
    arrival,
    beside,
    /** The page of what the first column asks takes the place of what was open. */
    bring,
    /** Nothing says yet which subject comes first. */
    reading: !now,
    opened: !!opened,
    /** The owner can close it. */
    closable: !!opened && !atRest,
    /** The owner left words for the agent that shows. Its field can be at rest. */
    drafted() {
      const to = columns ? targetOf(scope, pages[0]?.ref) : null;
      return !!to && !!agentDraft(scope, to);
    },
    /** The owner writes to it: the field for the Chief is at rest. */
    writes,
    /** Its field is alive: nothing stops it. */
    alive,
    open(ref: AgentExactRef, invalid: boolean, from?: Space) {
      const back = from ?? opened?.from;
      const same = (other?: AgentExactRef) => ref.memberId === other?.memberId && ref.generation === other.generation;
      /** Opening is reading: the field that is alive stays so. */
      if (opened?.writing && same(opened.ref)) {
        show({ ...opened, ref, invalid, from: back });
        return arrive({ key: opened.key });
      }
      const at = (other?: AgentExactRef) => columns && !back && same(other);
      if (at(agents.find(({ memberId }) => memberId === request?.thread))) return read();
      const page = at(rest?.ref) ? rest : undefined;
      const key = page?.key ?? JSON.stringify([ref.memberId, ref.generation]);
      show(page ? undefined : { key, ref, invalid, from: back, writing: !columns });
      arrive({ key });
    },
    /** Brings its field alive. */
    write() {
      show((was) => (was ? { ...was, writing: true } : rest?.ref && { ...rest, ref: rest.ref, writing: true }));
    },
    /** The field for the Chief comes alive. */
    listen() {
      show((was) => (was && !atRest ? { ...was, writing: false } : undefined));
    },
    /** What is open no longer leads back to where it was opened. */
    stay() {
      show((was) => (was?.from ? { ...was, from: undefined } : was));
    },
    close() {
      show(undefined);
      return opened?.from;
    },
  };
}

export function SubjectColumn({
  subject: { columns, pages, arrival, reading, closable, alive, write },
  scope,
  roster,
  keys,
  shown,
  onSent,
  close,
  openList,
}: {
  subject: ReturnType<typeof useSubject>;
  scope: Scope;
  roster: ObservedRoster;
  keys: AnswerKeys;
  /** Fleet shows. */
  shown: boolean;
  /** An agent has a message of the owner. */
  onSent: () => void;
  close: () => void;
  openList: () => void;
}) {
  if (!pages.length && columns)
    return (
      <aside aria-label="Discussion" className="flex h-full flex-col">
        <div data-part="head" className="gutter">
          <h2>Discussion</h2>
        </div>
        <p className="mx-(--inset) my-6 text-base">
          {reading ? 'Chargement…' : roster.items.length ? 'Aucun fil de mission dans ce relevé.' : roster.emptyNotice}
        </p>
      </aside>
    );
  return pages.map(({ key, ref, item, request, asks, hidden }) => (
    <AgentPane
      key={key}
      scope={scope}
      roster={roster}
      exactRef={ref}
      item={item}
      request={request}
      asks={asks}
      keys={keys}
      one={!columns}
      shown={shown}
      hidden={hidden}
      alive={alive && !hidden}
      arrival={arrival?.key === key ? arrival : undefined}
      write={write}
      onSent={onSent}
      close={closable && !hidden ? close : undefined}
      leave={close}
      openList={openList}
    />
  ));
}
