import { useRef, useState, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { Page, type Arrival } from '#components/page';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Absent, type Gone } from './Absent';
import { exactAgent, exactSubjectKey, type AgentExactRef, type ObservedRoster } from './agents';
import { targetOf, waitsFor } from './AgentDialogue';
import { DecidedPage } from './Decided';
import type { Reading, Scope } from './desktop';
import type { Decided, DecidedItem } from './dialogue';
import type { Stand } from './inHand';
import { inHand } from './kept';
import { holdFocus, modalOpen } from './modal';
import { Subject } from './Subject';
import { SubjectList } from './SubjectList';
import { everySubject, only, order, type Counted, type Row } from './subjects';
import type { Waiting } from './waiting';
import type { ChatReference } from './writing';

/** A list that the owner opens. */
export type List =
  /** « Tous les sujets ». */
  | { kind: 'every' }
  /** What a number counts, and nothing else. */
  | { kind: 'counted'; title: string; rows: readonly Counted[] }
  /** « Ce qui t’attend ». */
  | { kind: 'waits' }
  /** « Tranché pour toi ». */
  | { kind: 'decided'; decided: Decided; board: Reading };

/** A subject that has a page. Its key keeps its place, its files, its focus and its field. */
interface Drawn {
  key: string;
  ref?: AgentExactRef;
  /** The reading it was opened from held no such agent. */
  invalid?: boolean;
}

interface Opened {
  key: string;
  /** Where it was opened from. Closing it goes back there, unless the owner has moved since. */
  from?: Stand;
  arrival?: Arrival;
}
interface OpenSubject extends Opened {
  /** What the app proposes to tell it, until its field has it. */
  reference?: ChatReference;
  /** Gives the focus back to its name, which kept it while a key passed over it. */
  back?: () => void;
  /** The work of a tab whose agent has left: its page says so. */
  gone?: Gone;
}
interface OpenList extends Opened {
  list: List;
}
type Kind = 'subject' | 'list';

/** One subject and one list at a time. */
interface Open {
  subject?: OpenSubject;
  list?: OpenList;
  /** The one opened last: Escape closes it first. */
  last: Kind;
  /** A key passes over the subject that shows: it is read once the owner stays there. */
  walked?: boolean;
}

/** How many subjects keep their page once they are closed, those of the works in hand apart. */
const most = 10;

const same = (a?: AgentExactRef, b?: AgentExactRef) =>
  !!a && a.missionId === b?.missionId && a.memberId === b?.memberId && a.generation === b?.generation;
/** The same exact agent, its session and the daemon that gave it included. */
const alike = (a?: AgentExactRef, b?: AgentExactRef) => JSON.stringify(a) === JSON.stringify(b);
/** What has the focus as the owner acts. A dialog that closes gives it back later: the page reads it then. */
const opener = () => (modalOpen() ? undefined : holdFocus());
let count = 0;

const names = { every: 'Tous les sujets', waits: 'Ce qui t’attend', decided: 'Tranché pour toi' } as const;
const listName = (list: List) => (list.kind === 'counted' ? list.title : names[list.kind]);

/**
 * Full-window agent and list pages (one subject and one list at a time).
 * Closing returns to where the page was opened from.
 */
export function usePages(
  scope: Scope,
  connection: string | null,
  /** Every agent of the reading, the ones that sleep and the ones that have finished too. */
  all: ObservedRoster,
  /** The owner opens an agent. */
  act: () => void,
  waits: readonly Waiting[],
  closed?: string,
) {
  const { board, target } = scope;
  const groups = everySubject(board, waits, all.items);
  const every = order(groups);
  const memberOf = (ref: AgentExactRef) =>
    board.desktop.missions
      .find((mission) => mission.id === ref.missionId)
      ?.members.find((member) => member.id === ref.memberId && member.generation === ref.generation);
  /** Resolves an exact subject key directly, or a bare thread id only when unambiguous. */
  const find = (id?: string | null, asker?: string | null) => {
    if (!id) return undefined;
    const byKey = every.find((ref) => exactSubjectKey(ref) === id);
    if (byKey) return byKey;
    const matches = every.filter(({ memberId }) => memberId === id);
    if (matches.length === 1) return matches[0];
    if (matches.length > 1 && asker) {
      const byAsker = matches.filter((ref) => {
        const m = memberOf(ref);
        return m && (`${m.project}/${m.slug}` === asker || (!asker.includes('/') && m.slug === asker));
      });
      if (byAsker.length === 1) return byAsker[0];
    }
    return undefined;
  };
  const exact = ({ ref, invalid }: Drawn) =>
    ref && !invalid ? exactAgent(ref, all.items, board, { target, connection }) : null;

  /** One gesture can act twice: each time on what the last one left. */
  const [open, set] = useState<Open>({ last: 'list' });
  const { subject, list, last, walked } = open;
  const leave = (kind: Kind, walked = false) => set((open) => ({ ...open, [kind]: undefined, walked }));
  const [pages, draw] = useState<readonly Drawn[]>([]);
  /** The pages that showed, the last one at the end. */
  const [used, use] = useState<readonly string[]>([]);
  const inHands = inHand(target).use();
  const [arrived, arrive] = useState<{ key: string; arrival: Arrival }>();

  const over: Kind | undefined =
    subject && (!list || last === 'subject') ? 'subject' : list ? 'list' : undefined;
  const shows = over === 'subject' ? subject?.key : undefined;

  const wanted = pages.flatMap((page): Drawn | [] => {
    const { key, ref } = page;
    const item = exact(page);
    const has = (now?: AgentExactRef | null) => (now && !alike(now, ref) ? { ...page, ref: now } : page);
    if (key === subject?.key) return has(item?.exactRef);
    return item ? has(item.exactRef) : [];
  });
  const recent = [...used.filter((key) => key !== shows), ...(shows ? [shows] : [])].filter((key) => wanted.some((page) => page.key === key));
  const isKept = (key: string) => {
    const thread = wanted.find((page) => page.key === key)?.ref?.memberId;
    return (!!thread && thread === closed) || inHands.some((tab) => tab.thread === thread);
  };
  const old = recent.filter((key) => key !== subject?.key && !isKept(key)).slice(0, -most);
  const left = wanted.filter(({ key }) => !old.includes(key));
  if (left.length !== pages.length || left.some((page, i) => page !== pages[i])) draw(left);
  if (recent.join() !== used.join()) use(recent);

  const top = ([last, last === 'list' ? 'subject' : 'list'] as const).find((kind) => open[kind]);
  const shown = left.find(({ key }) => key === shows);
  const item = shown && exact(shown);
  const to = item?.finished ? null : targetOf(scope, shown?.ref);

  const pageOf = (ref: AgentExactRef) => left.find((page) => !page.invalid && same(ref, page.ref));
  function put(ref: AgentExactRef, { walked, last = 'subject', clearList, ...how }: Omit<OpenSubject, 'key'> & Partial<Pick<Open, 'walked' | 'last'>> & { clearList?: boolean }, invalid = false) {
    const page = invalid ? undefined : pageOf(ref);
    const key = page?.key ?? (invalid ? `left:${++count}` : JSON.stringify([ref.missionId, ref.memberId, ref.generation]));
    const now = { key, ref, invalid };
    draw(page ? left.map((one) => (one === page ? now : one)) : [...left, now]);
    set((open) => ({ ...open, ...(clearList && { list: undefined }), subject: { ...how, key }, last, walked }));
    if (how.arrival) arrive({ key, arrival: how.arrival });
  }

  /**
   * The page of this exact agent, and the focus on its title. With a `reference` it opens to write:
   * the focus goes to its field, over the words that are proposed.
   */
  function reveal(ref: AgentExactRef, invalid = false, from?: Stand, reference?: ChatReference, to?: HTMLElement, clearList = false) {
    act();
    const origin = from ?? (clearList ? open.list?.from : undefined) ?? subject?.from;
    const writes = !!reference;
    put(ref, { from: origin, reference, arrival: { back: opener(), to, writes }, clearList }, invalid);
  }
  const { gone } = subject ?? {};
  const returned = gone && find(gone.thread);
  /** The list that its owner opened over it since stays over it. */
  if (returned) put(returned, { from: subject?.from, last });

  return {
    all,
    groups,
    every: every.map(exactSubjectKey),
    /** Normalizes any data-subject attribute (exact key or bare thread id) to the key used in `every` and `subject`. */
    subjectId(id: string) {
      const ref = find(id);
      return ref ? exactSubjectKey(ref) : id;
    },
    /** In the order they came: a page that moved would lose its place. */
    subjects: left.map((page) => {
      const isOpen = page.key === subject?.key;
      return {
        ...page,
        item: exact(page),
        hidden: page.key !== shows,
        waits: waits.find(({ thread, agent }) => thread && same(page.ref, find(thread, agent))),
        arrival: arrived?.key === page.key ? arrived.arrival : undefined,
        walked: !!walked,
        reference: isOpen ? subject.reference : undefined,
      };
    }),
    list: list && {
      ...list,
      hidden: over === 'subject',
      arrival: arrived?.key === list.key ? arrived.arrival : undefined,
    },
    listTitle: over === 'list' && list ? listName(list.list) : undefined,
    /** The subject that shows, or null when a list shows. */
    subject: shown?.ref ? exactSubjectKey(shown.ref) : null,
    thread: shown?.ref?.memberId ?? (over === 'subject' ? gone?.thread : undefined),
    /** The page of a work whose agent has left. */
    absent: over === 'subject' && gone ? { ...gone, arrival: arrived?.key === subject?.key ? arrived?.arrival : undefined } : undefined,
    /** The page that shows. */
    page: over === 'list' ? list?.key : shows,
    /** Escape has something to close: this one first. */
    opened: !!top,
    top,
    /** How many pages it closes one after the other. */
    count: [open.subject, open.list].filter(Boolean).length,
    /** Closing one of them leads back to where it was opened. */
    leads: !!(open.subject?.from ?? open.list?.from),
    /** Where the top open page came from, for the back gesture. */
    from: top ? open[top]?.from : undefined,
    /** Key of the open subject, when one is open. */
    subjectKey: subject?.key,
    /** An open page was opened from phone « Échange ». */
    fromExchange: !!(open.subject?.from?.exchange || open.list?.from?.exchange),
    /** The owner left words for the agent that shows, or corrections. */
    drafted: () => !!to && waitsFor(scope, to),
    clear: () => set({ last: 'list' }),
    find: (id: string) => find(id),
    open: reveal,
    /** The work of a tab has no agent in this reading. Nothing takes its place, and it is there again as soon as it is back. */
    miss(gone: Gone, from: Stand) {
      const key = `gone:${gone.id}`;
      const arrival = { back: opener() };
      set((open) => ({ ...open, subject: { key, gone, from, arrival }, last: 'subject', walked: false }));
      arrive({ key, arrival });
    },
    /** Its tab closes: what stands in the place of its page goes too, even while another view shows. */
    drop: (id: string) => set((open) => (open.subject?.gone?.id === id ? { ...open, subject: undefined } : open)),
    /** The field of the subject holds the words that it was opened with. */
    referenced: () => set((open) => ({ ...open, subject: open.subject && { ...open.subject, reference: undefined } })),
    /** Another subject in the place of this one. Closing it leads back to what opened the first. */
    turn(id: string) {
      const ref = find(id);
      if (!ref) return;
      act();
      put(ref, { from: subject?.from, arrival: { back: subject?.back ?? subject?.arrival?.back ?? opener() }, walked: true });
    },
    /** `back` when it takes the place of another list. */
    openList(what: List, from?: Stand, back = opener()) {
      const key = `list:${++count}`;
      const arrival = { back };
      set((open) => ({ ...open, list: { key, list: what, from, arrival }, last: 'list' }));
      arrive({ key, arrival });
    },
    /** What is open no longer leads back to where it was opened. */
    stay() {
      set((open) => {
        const { subject, list } = open;
        if (!subject?.from && !list?.from) return open;
        return { ...open, subject: subject && { ...subject, from: undefined }, list: list && { ...list, from: undefined } };
      });
    },
    /** Closes this one, or what was opened last, and gives the focus back. Returns where it was opened from. */
    close(kind = top, then?: (from?: Stand) => void) {
      const leaves = kind && open[kind];
      if (!leaves) return;
      const back = kind === 'subject' && subject?.back ? subject.back : leaves.arrival?.back;
      const before = document.activeElement;
      back?.();
      flushSync(() => {
        leave(kind);
        then?.(leaves.from);
      });
      const { activeElement: active } = document;
      if (active instanceof HTMLElement && active !== document.body && ((back && (active === before || active.matches('h1, main'))) || !active.getClientRects().length)) active.blur();
      return leaves.from;
    },
  };
}

/** What the Chief reads: the exact thread, then its name. */
function reference(ref: AgentExactRef, name: string, board: Reading): ChatReference {
  const member = board.desktop.missions
    .find(({ id }) => id === ref.missionId)
    ?.members.find(({ id, generation }) => id === ref.memberId && generation === ref.generation);
  return { label: name, canonical: `thread:${encodeURI(ref.memberId)} ${member ? `${member.project}/${member.slug}` : name}` };
}

export function Pages({
  pages: { all, groups, subjects, list, absent, subject, referenced, openList },
  scope,
  waits,
  shown,
  open,
  close,
  reach,
  talk,
  takeBack,
  onSent,
  openQueue,
  openBlockages,
  read,
  drop,
  search,
  peek,
}: {
  pages: ReturnType<typeof usePages>;
  scope: Scope;
  waits: readonly Waiting[];
  /** The agent/list space shows. */
  shown: boolean;
  /** Opens the agent of a row. */
  open: (agent: AgentExactRef) => void;
  close: (kind: Kind) => void;
  /** Puts a request first on the day, and leads there. */
  reach: (item?: Waiting) => () => void;
  /** Writes to the Chief. None when it cannot be written to. */
  talk?: (about: ChatReference) => void;
  /** Writes to who can hear that the owner takes a decision back. None when the Chief cannot be written to. */
  takeBack?: (item: DecidedItem, origin?: Reading) => void;
  /** A message left for an agent. */
  onSent: () => void;
  /** Today's whole queue. */
  openQueue?: () => void;
  openBlockages?: () => void;
  /** Reads Fleet again, at once. */
  read: () => unknown;
  /** Closes the tab of a work. */
  drop: (id: string) => void;
  search: () => void;
  /** Page revealed passively behind a back gesture. */
  peek?: { subject?: string; list?: boolean };
}) {
  const { board } = scope;
  return (
    <>
      {subjects.map(({ key, ref, item, waits, invalid: _, ...page }) => {
        const peeking = page.hidden && peek?.subject === key;
        return (
        <Subject
          key={key}
          {...page}
          hidden={page.hidden && !peeking}
          peek={peeking}
          pageKey={key}
          scope={scope}
          roster={all}
          agent={ref}
          item={item}
          waits={waits}
          respond={waits ? reach(waits) : undefined}
          talk={talk && ref && item ? (words) => talk({ ...reference(ref, item.name, board), ...words }) : undefined}
          onReferenced={referenced}
          shown={shown && !peeking}
          close={() => close('subject')}
          onSent={onSent}
        />
        );
      })}
      {absent && (
        <Absent
          key={absent.id}
          gone={absent}
          scope={scope}
          shown={shown}
          hidden={false}
          arrival={absent.arrival}
          close={() => close('subject')}
          read={read}
          drop={() => drop(absent.id)}
          search={search}
        />
      )}
      {list && (
        <Listed
          key={list.key}
          list={list.list}
          shown={shown && !(list.hidden && !!peek?.list)}
          hidden={list.hidden && !peek?.list}
          peek={list.hidden && !!peek?.list}
          pageKey={list.key}
          arrival={list.arrival}
          close={() => close('list')}
        >
          {(kind) => {
            if (kind.kind === 'decided') return <DecidedPage decided={kind.decided} board={kind.board} takeBack={takeBack} />;
            const rows: Row[] = waits.map((one) => ({
              id: one.key,
              name: one.name ?? one.line,
              whole: one.whole,
              does: one.name ? one.line : '',
              request: one,
            }));
            return (
              <SubjectList
                groups={kind.kind === 'every' ? groups : kind.kind === 'counted' ? only(groups, kind.rows) : rows.length ? [{ rows }] : []}
                beside={subject ?? undefined}
                hidden={list.hidden}
                open={({ agent, request }) => (agent ? open(agent) : request && reach(request)())}
                notice={
                  (all.staleNotice || all.partialNotice) && (
                    <div className="grid gap-1 px-(--inset) py-3">
                      {all.staleNotice && (
                        <StatusLabel as="p" tone="warning" className="m-0">
                          {all.staleNotice}
                        </StatusLabel>
                      )}
                      {all.partialNotice && <p className="m-0">{all.partialNotice}</p>}
                    </div>
                  )
                }
                more={
                  kind.kind === 'counted' ? (
                    <Button variant="ghost" className="phone:min-h-11" onClick={() => openList({ kind: 'every' }, list.from, list.arrival?.back)}>
                      Tous les sujets
                    </Button>
                  ) : kind.kind === 'waits' && openQueue ? (
                    <Button variant="ghost" className="phone:min-h-11" onClick={openQueue}>
                      Toutes les demandes
                    </Button>
                  ) : undefined
                }
              >
                <p className="m-0 text-base">{kind.kind === 'waits' ? 'Plus rien ne t’attend.' : all.emptyNotice}</p>
                {kind.kind === 'every' && openBlockages && (
                  <Button variant="outline" onClick={openBlockages}>
                    Voir les agents bloqués
                  </Button>
                )}
              </SubjectList>
            );
          }}
        </Listed>
      )}
    </>
  );
}

function Listed({
  list,
  children,
  ...place
}: { list: List; children: (list: List) => ReactNode } & Pick<Parameters<typeof Page>[0], 'shown' | 'hidden' | 'peek' | 'pageKey' | 'arrival' | 'close'>) {
  const heading = useRef<HTMLHeadingElement>(null);
  const name = listName(list);
  return (
    <Page {...place} label={name} title={name} heading={heading} list>
      {children(list)}
    </Page>
  );
}
