import { X } from 'lucide-react';
import { useRef, useState, type ReactNode } from 'react';
import { flushSync } from 'react-dom';
import { Dot } from '#components/dot';
import { Page, type Arrival } from '#components/page';
import type { Beside } from '#components/request';
import { StatusLabel } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Absent, type Gone } from './Absent';
import { exactAgent, exactSubjectKey, type AgentExactRef, type ObservedRoster } from './agents';
import { targetOf, waitsFor } from './AgentDialogue';
import { follow, turn, type Asking, type AtRest, type Known } from './beside';
import { DecidedPage } from './Decided';
import type { AnswerKeys } from './Decision';
import type { Reading, Scope } from './desktop';
import type { Decided, DecidedItem } from './dialogue';
import type { Stand } from './inHand';
import { inHand, kept } from './kept';
import { useMedia } from './media';
import { holdFocus, modalOpen } from './modal';
import { host } from './phone';
import { Subject } from './Subject';
import { SubjectList, tones } from './SubjectList';
import { everySubject, named, only, order, type Counted, type Row } from './subjects';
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
  /** Its agent. None while the decision that names it is being read, or when this reading has no such thread. */
  ref?: AgentExactRef;
  /** The reading it was opened from held no such agent. */
  invalid?: boolean;
  /** The request whose words it took. None on a page with the last words of its agent, which keeps them. */
  shown?: string | null;
}

interface Opened {
  key: string;
  /** Where it was opened from. Closing it goes back there, unless the owner has moved since. */
  from?: Stand;
  arrival?: Arrival;
}
interface OpenSubject extends Opened {
  /** Its field is alive. */
  writing?: boolean;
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
  /** A key passes over the subject that shows, even the one at rest: it is read once the owner stays there. */
  walked?: boolean;
}

/** How many subjects keep their page once they are closed, those of the works in hand apart. */
const most = 10;
/** The page of the subject at rest, whatever its key. */
const atRest = 'rest';
/** « Tous les sujets » in a third column that nothing else takes. The owner did not open it. */
const resident: OpenList = { key: 'every', list: { kind: 'every' } };

const same = (a?: AgentExactRef, b?: AgentExactRef) =>
  !!a && a.missionId === b?.missionId && a.memberId === b?.memberId && a.generation === b?.generation;
/** The same exact agent, its session and the daemon that gave it included. */
const alike = (a?: AgentExactRef, b?: AgentExactRef) => JSON.stringify(a) === JSON.stringify(b);
/** One that sleeps or finishes has no session, and may wake with a new one. */
const goesOn = (a?: AgentExactRef, b?: AgentExactRef) =>
  same(a, b) &&
  (a!.session === b!.session ||
    (!b!.session && (b!.sleeping || b!.finished)) ||
    (!a!.session && (a!.sleeping || a!.finished) && !!b!.session));
/** What has the focus as the owner acts. A dialog that closes gives it back later: the page reads it then. */
const opener = () => (modalOpen() ? undefined : holdFocus());
let count = 0;
/** The second column shows a subject even when the owner opened none. */
const second = kept('fleet:second-column');

/**
 * The pages of Fleet beside the conversation: one subject and one list at a time, over the subject that the app
 * chooses. On one page only what the owner opened shows, in the place of the conversation. On three columns a list
 * takes the third one. One field is live at a time, the one for the Chief or the one here.
 */
export function usePages(
  scope: Scope,
  connection: string | null,
  /** Every agent of the reading, the ones that sleep and the ones that have finished too. */
  all: ObservedRoster,
  request: Asking | null,
  answered: Known['answered'],
  {
    threads: moved,
    subjects: movedSubjects,
    act,
  }: {
    threads: Known['moved'];
    subjects?: readonly { id: string; thread: string }[] | null;
    /** The owner opens an agent. */
    act: () => void;
  },
  visit: number,
  waits: readonly Waiting[],
  /** Nothing else takes the third column. */
  spare: boolean,
  closed?: string,
) {
  const columns = useMedia('(min-width: 75rem)');
  const three = useMedia('(min-width: 137.5rem)');
  /** The owner hid the second column: only what they open shows there. */
  const away = !second.use() && columns;
  const { board, target } = scope;
  const groups = everySubject(board, waits, all.items);
  const every = order(groups);
  const ids = every.map(({ memberId }) => memberId);
  const memberOf = (ref: AgentExactRef) =>
    board.desktop.missions
      .find((mission) => mission.id === ref.missionId)
      ?.members.find((member) => member.id === ref.memberId && member.generation === ref.generation);
  const normalizeAsker = (id?: string | null, asker?: string | null) => {
    if (!asker || asker.includes('/')) return asker;
    const matches = every.filter((ref) => !id || ref.memberId === id);
    const bySlug = matches.flatMap((ref) => {
      const m = memberOf(ref);
      return m && m.slug === asker ? [`${m.project}/${m.slug}`] : [];
    });
    return bySlug.length === 1 ? bySlug[0] : asker;
  };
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
  const { subject, last, walked } = open;
  const list = open.list ?? (three && spare ? resident : undefined);
  const leave = (kind: Kind, walked = false) => set((open) => ({ ...open, [kind]: undefined, walked }));
  const [pages, draw] = useState<readonly Drawn[]>([]);
  /** The pages that showed, the last one at the end. */
  const [used, use] = useState<readonly string[]>([]);
  const inHands = inHand(target).use();
  const [arrived, arrive] = useState<{ key: string; arrival: Arrival }>();

  const requestExact = request?.thread ? find(request.thread, request.asker) : undefined;
  const requestWithExact = request
    ? { ...request, exact: requestExact ? exactSubjectKey(requestExact) : undefined }
    : null;
  const normalizedAnswered = answered?.map((entry) => {
    const asker = normalizeAsker(entry.thread, entry.asker);
    const resolved = find(entry.thread, asker);
    return { ...entry, asker, exact: resolved ? exactSubjectKey(resolved) : undefined };
  });
  const movedKeys =
    movedSubjects !== undefined
      ? movedSubjects &&
        movedSubjects.flatMap(({ id: missionId, thread }) => {
          const exact = every.filter((ref) => ref.missionId === missionId && ref.memberId === thread);
          return exact.length === 1 ? [exactSubjectKey(exact[0])] : [];
        })
      : moved;
  const [chosen, choose] = useState<AtRest | null>(null);
  const now = follow(chosen, visit, {
    request: requestWithExact,
    answered: normalizedAnswered,
    moved: movedKeys,
    every: ids,
    exact: every.map(exactSubjectKey),
  });
  /**
   * Who has just got the answer. The page of one leaves with its question, once another agent has the place, and
   * unless the owner writes there.
   */
  const got =
    now !== chosen && normalizedAnswered?.some(({ id }) => id === chosen?.request)
      ? normalizedAnswered.flatMap(({ thread, asker, exact }) => (exact ? find(exact) : find(thread, asker)) ?? [])
      : [];
  const read = pages.find(({ key }) => key === subject?.key);
  const findExact = (key: string) => {
    const direct = find(key);
    if (direct) return direct;
    try {
      const [missionId, memberId] = JSON.parse(key) as [string, string];
      const replaced = every.filter((ref) => ref.missionId === missionId && ref.memberId === memberId);
      if (replaced.length === 1) return replaced[0];
    } catch {}
    return undefined;
  };
  const nextAgent = now?.exact
    ? findExact(now.exact)
    : find(now?.thread, now?.asker ?? (request?.thread === now?.thread ? request?.asker : undefined));
  if (
    columns &&
    !away &&
    read?.ref &&
    got.some((ref) => same(ref, read.ref)) &&
    !got.some((ref) => same(ref, nextAgent)) &&
    !subject?.writing
  )
    leave('subject');
  if (now !== chosen) choose(now);

  /** The last one read stays when its agent leaves the reading. */
  const [stays, keep] = useState<AgentExactRef>();
  const agent = nextAgent;
  if (agent && !alike(agent, stays)) keep(agent);
  const resting =
    agent ??
    (stays &&
    ((now?.exact && exactSubjectKey(stays) === now.exact) ||
      (stays.memberId === now?.thread && !every.some((one) => one.memberId === now?.thread && !same(one, stays))))
      ? stays
      : undefined);
  /**
   * One page for one subject: the one it had. The words of a request can show before their agent is known: their
   * page stays then, unless the owner opened the other one.
   */
  const at = now && (resting || now.shown !== null) ? `rest:${now.page}` : undefined;
  /** What the owner holds stays the exact agent that it was opened for: a new one in its thread has its own page. */
  const own = at && read?.key === at && resting && !goesOn(resting, read.ref) ? at + '+' : at;
  const twin = pages.find(({ key, ref, invalid }) => key !== own && !invalid && goesOn(resting, ref))?.key;
  const ownPage = pages.find(({ key }) => key === own);
  const rest =
    twin &&
    (twin === subject?.key ||
      !ownPage ||
      ownPage.invalid ||
      (resting && ownPage.ref && !goesOn(resting, ownPage.ref)))
      ? twin
      : own;

  /** A list in the third column. */
  const aside = three && !!list;
  /** What the owner opened that takes the second column, or the only page. */
  const over: Kind | undefined =
    subject && (!list || aside || last === 'subject') ? 'subject' : list && !aside ? 'list' : undefined;
  const shows = over ? (over === 'subject' ? subject?.key : undefined) : columns && !away ? rest : undefined;

  const wanted = pages.flatMap((page): Drawn | [] => {
    const { key, ref } = page;
    const has = (now?: AgentExactRef | null, shown = page.shown) =>
      (now && !alike(now, ref)) || shown !== page.shown ? { ...page, ref: now ?? ref, shown } : page;
    const item = exact(page);
    const words = key === rest ? now?.shown : page.shown;
    /** It fell asleep or woke: from here on, only the session that it has now is the exact one. */
    if (key === subject?.key) return has(item?.exactRef, words);
    if (key === rest)
      return has(
        key === shows && ref && resting && same(ref, resting) && !goesOn(ref, resting) ? undefined : resting,
        words,
      );
    /** One that nobody reads leaves with its agent, or for the other page of its subject. */
    return item && !same(resting, ref) ? has(item.exactRef) : [];
  });
  if (rest && !wanted.some(({ key }) => key === rest)) wanted.push({ key: rest, ref: resting, shown: now?.shown });
  const recent = [...used.filter((key) => key !== shows), ...(shows ? [shows] : [])].filter((key) => wanted.some((page) => page.key === key));
  const isKept = (key: string) => {
    const thread = wanted.find((page) => page.key === key)?.ref?.memberId;
    return (!!thread && thread === closed) || inHands.some((tab) => tab.thread === thread);
  };
  const old = recent.filter((key) => key !== subject?.key && key !== rest && !isKept(key)).slice(0, -most);
  const left = wanted.filter(({ key }) => !old.includes(key));
  if (left.length !== pages.length || left.some((page, i) => page !== pages[i])) draw(left);
  if (recent.join() !== used.join()) use(recent);

  /** Without what the owner opened, the second column shows the subject at rest. */
  const bare = columns && !away && (!list || aside);
  /** The app shows this subject by itself, and nothing else is open under it: there is nothing to close. */
  const settled = bare && !!subject && subject.key === rest && !subject.from;
  /** Questions that are answered at once go from one agent to the other, and back, before their answer. */
  const linked = !!request?.decision && request.decision !== request.id;
  /** It is at rest from now on, unless the owner writes there: the next answer turns the page. */
  if (settled && !subject.writing && !linked) leave('subject');
  const top = ([last, last === 'list' ? 'subject' : 'list'] as const).find((kind) => open[kind]);

  const askedRef = request?.thread ? find(request.thread, request.asker) : undefined;
  const mine = (ref?: AgentExactRef) => !!askedRef && same(ref, askedRef);
  /** The words of what the first column asks are on this page. */
  const asks = ({ ref, shown }: Drawn) => !!request && shown != null && (shown === request.id || mine(ref));
  const shown = left.find(({ key }) => key === shows);
  const item = shown && exact(shown);
  /** Where the owner writes to it. Nowhere once it has finished: a draft that waits for it no longer keeps its page. */
  const to = item?.finished ? null : targetOf(scope, shown?.ref);
  /** The owner writes to it: the field for the Chief is at rest. */
  const writes = columns && over === 'subject' && !!subject?.writing;
  if (writes && !to) listen();

  /** The field for the Chief comes alive. */
  function listen() {
    set((open) => ({ ...open, subject: settled ? undefined : open.subject && { ...open.subject, writing: false } }));
  }
  /** Without the second column, the words of what the first one asks unfold in place. */
  const beside: Beside = columns ? (shown && asks(shown)) || (away ? undefined : ask) : undefined;

  /** Nothing covers what the first column asks. With three columns « Tous les sujets », or a part of it, stays. */
  const clear = () =>
    set(({ list }) => ({ list: three && (list?.list.kind === 'every' || list?.list.kind === 'counted') ? list : undefined, last: 'list' }));
  /** The page at rest has the words of what the first column asks. */
  const take = () => choose(turn(now, visit, request));
  /** The subject of what the first column asks takes the second one. */
  function bring() {
    take();
    clear();
  }
  function ask() {
    bring();
    arrive({ key: atRest, arrival: {} });
  }
  const pageOf = (ref: AgentExactRef) => left.find((page) => !page.invalid && same(ref, page.ref));
  function put(ref: AgentExactRef, { walked, last = 'subject', ...how }: Omit<OpenSubject, 'key'> & Partial<Pick<Open, 'walked' | 'last'>>, invalid = false) {
    const page = invalid ? undefined : pageOf(ref);
    const key = page?.key ?? (invalid ? `left:${++count}` : JSON.stringify([ref.missionId, ref.memberId, ref.generation]));
    const now = { key, ref, invalid, shown: mine(ref) ? request!.id : null };
    draw(page ? left.map((one) => (one === page ? now : one)) : [...left, now]);
    if (page?.key === rest && now.shown) take();
    set((open) => ({ ...open, subject: { ...how, key }, last, walked }));
    if (how.arrival) arrive({ key, arrival: how.arrival });
  }
  /** Nothing has to be opened to show it. */
  const showsBy = (ref: AgentExactRef) => bare && same(ref, resting);
  /** What the owner opened gives its place to the subject at rest, whose title takes the focus. */
  function settle(walked = false) {
    leave('subject', walked);
    arrive({ key: atRest, arrival: {} });
  }

  /**
   * The page of this exact agent, and the focus on its title. Opening is reading: a field that is alive stays so.
   * With a `reference` it opens to write: the focus goes to its field, over the words that are proposed. `to` had the
   * focus there when the owner left. A field at rest is another element: the one that comes alive takes its place, but
   * on a phone, where it would bring the keyboard over what they read.
   */
  function reveal(ref: AgentExactRef, invalid = false, from?: Stand, reference?: ChatReference, to?: HTMLElement) {
    act();
    const origin = from ?? subject?.from;
    const writes = !!reference || (!host && !!to?.matches('textarea') && !to.isConnected);
    const writing = writes || (!!subject?.writing && same(ref, read?.ref));
    if (!writing && !invalid && !origin && showsBy(ref)) {
      if (mine(ref)) take();
      return settle();
    }
    put(ref, { from: origin, writing, reference, arrival: { back: opener(), to, writes } }, invalid);
  }
  const { gone } = subject ?? {};
  const returned = gone && find(gone.thread);
  /** The list that its owner opened over it since stays over it. */
  if (returned) put(returned, { from: subject?.from, last });

  return {
    columns,
    three,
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
      const open = page.key === subject?.key;
      const asked = asks(page);
      return {
        ...page,
        item: exact(page),
        hidden: page.key !== shows,
        asks: asked,
        request: asked && request?.text !== undefined ? request : null,
        /** The first thing that it waits for, unless its page or the first column has it already. */
        waits:
          asked || (columns && mine(page.ref))
            ? undefined
            : waits.find(({ thread, agent }) => thread && same(page.ref, find(thread, agent))),
        arrival: arrived && (arrived.key === page.key || (arrived.key === atRest && page.key === rest)) ? arrived.arrival : undefined,
        opened: open,
        closes: open && !settled,
        hides: bare && page.key === rest && (!open || settled),
        walked: !!walked,
        writing: open && !!subject.writing,
        reference: open ? subject.reference : undefined,
      };
    }),
    list: list && {
      ...list,
      closes: !!open.list,
      hidden: over === 'subject' && !aside,
      arrival: arrived?.key === list.key ? arrived.arrival : undefined,
    },
    beside,
    /** Nothing says yet which subject comes first. */
    reading: !now,
    /** The subject beside the conversation, or in its place. */
    subject: shown?.ref ? exactSubjectKey(shown.ref) : null,
    thread: shown?.ref?.memberId ?? (over === 'subject' ? gone?.thread : undefined),
    /** The page of a work whose agent has left. */
    absent: over === 'subject' && gone ? { ...gone, arrival: arrived?.key === subject?.key ? arrived?.arrival : undefined } : undefined,
    mission: shown?.ref?.missionId,
    /** The second column holds nothing. */
    empty: columns && !away && !shown && !over,
    /** The owner hid the second column, and opened nothing there since. */
    gone: away && !over,
    /** The page that shows beside the conversation, or in its place. */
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
    /** The owner left words for the agent that shows, or corrections. Its field can be at rest. */
    drafted: () => !!to && waitsFor(scope, to),
    writes,
    clear,
    bring,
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
    /** Its page shows, and the focus stays on its name. The field where the owner writes does not leave. */
    walk(id: string) {
      const ref = find(id);
      /** A hidden column stays so, and the conversation keeps its place: only a gesture that opens brings one there. */
      if (!ref || writes || (away && !over)) return;
      /** What shows already goes on being read. */
      const comes = walked || !same(ref, shown?.ref);
      if (showsBy(ref)) leave('subject', comes);
      else put(ref, { walked: comes, back: opener() });
    },
    /** Another subject in the place of this one. Closing it leads back to what opened the first. */
    turn(id: string) {
      const ref = find(id);
      if (!ref) return;
      act();
      if (showsBy(ref)) return settle(true);
      put(ref, { from: subject?.from, arrival: { back: subject?.back ?? subject?.arrival?.back ?? opener() }, walked: true });
    },
    /** `back` when it takes the place of another list. */
    openList(what: List, from?: Stand, back = opener()) {
      const key = `list:${++count}`;
      const arrival = { back };
      set((open) => ({ ...open, list: { key, list: what, from, arrival }, last: 'list' }));
      arrive({ key, arrival });
    },
    /** Brings the field of the subject that shows alive. */
    write() {
      if (!shows || (subject?.key === shows && subject.writing)) return;
      set((open) => ({ ...open, subject: { ...(open.subject?.key === shows ? open.subject : { key: shows }), writing: true }, last: 'subject' }));
    },
    listen,
    /** What is open no longer leads back to where it was opened. */
    stay() {
      set((open) => {
        const { subject, list } = open;
        if (!subject?.from && !list?.from) return open;
        return { ...open, subject: subject && { ...subject, from: undefined }, list: list && { ...list, from: undefined } };
      });
    },
    /** Hides the second column. What the owner was writing there keeps its draft. */
    hide() {
      second.set(false);
      leave('subject');
    },
    /** The second column comes back, on the subject that the app chooses. */
    show: () => second.set(true),
    /** Closes this one, or what was opened last, and gives the focus back. Returns where it was opened from. */
    close(kind = top, then?: (from?: Stand) => void) {
      const leaves = kind && open[kind];
      if (!leaves) return;
      const back = kind === 'subject' && subject?.back ? subject.back : leaves.arrival?.back;
      back?.();
      flushSync(() => {
        leave(kind);
        if (leaves.from?.exchange) then?.(leaves.from);
      });
      const { activeElement: active } = document;
      if (active instanceof HTMLElement && active !== document.body && !active.getClientRects().length) active.blur();
      if (!leaves.from?.exchange) then?.(leaves.from);
      return leaves.from;
    },
  };
}

const names = { every: 'Tous les sujets', waits: 'Ce qui t’attend', decided: 'Tranché pour toi' } as const;

/** What the Chief reads: the exact thread, then its name. */
function reference(ref: AgentExactRef, name: string, board: Reading): ChatReference {
  const member = board.desktop.missions
    .find(({ id }) => id === ref.missionId)
    ?.members.find(({ id, generation }) => id === ref.memberId && generation === ref.generation);
  return { label: name, canonical: `thread:${encodeURI(ref.memberId)} ${member ? `${member.project}/${member.slug}` : name}` };
}

export function Pages({
  pages: { columns, three, all, groups, subjects, list, absent, subject, reading, empty, referenced, write, openList },
  scope,
  waits,
  keys,
  shown,
  open,
  close,
  hide,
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
  keys: AnswerKeys;
  /** Fleet shows. */
  shown: boolean;
  /** Opens the agent of a row. */
  open: (agent: AgentExactRef) => void;
  close: (kind: Kind) => void;
  /** Hides the second column. */
  hide: () => void;
  /** Puts a request first in the conversation, and leads there. */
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
      {subjects.map(({ key, ref, item, closes, hides, asks, waits, invalid, shown: words, ...page }) => {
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
          asks={asks}
          waits={waits}
          respond={waits ? reach(waits) : asks && !columns ? reach() : undefined}
          talk={talk && ref && item ? (words) => talk({ ...reference(ref, item.name, board), ...words }) : undefined}
          onReferenced={referenced}
          keys={keys}
          one={!columns}
          three={three}
          shown={shown && !peeking}
          close={closes ? () => close('subject') : undefined}
          hide={hides ? hide : undefined}
          write={write}
          onSent={onSent}
        />
        );
      })}
      {absent && (
        <Absent
          key={absent.id}
          gone={absent}
          scope={scope}
          one={!columns}
          shown={shown}
          hidden={false}
          arrival={absent.arrival}
          close={() => close('subject')}
          read={read}
          drop={() => drop(absent.id)}
          search={search}
        />
      )}
      {empty && (
        <aside aria-label="Discussion" className="flex min-h-0 min-w-0 flex-col">
          <div data-part="head" className="gutter">
            <h2 tabIndex={-1} className="outline-none">
              Discussion
            </h2>
            <Button
              variant="ghost"
              size="icon"
              className="-mr-2 ml-auto"
              aria-label="Masquer la colonne"
              title="Masquer la colonne"
              onClick={hide}
            >
              <X aria-hidden className="size-4" />
            </Button>
          </div>
          <p className="mx-(--inset) my-6 text-base">
            {reading ? 'Chargement…' : all.items.length ? 'Aucun fil de mission dans ce relevé.' : all.emptyNotice}
          </p>
        </aside>
      )}
      {list && (
        <Listed
          key={list.key}
          list={list.list}
          one={!columns}
          shown={shown && !(list.hidden && !!peek?.list)}
          hidden={list.hidden && !peek?.list}
          peek={list.hidden && !!peek?.list}
          pageKey={list.key}
          arrival={list.arrival}
          close={list.closes ? () => close('list') : undefined}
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
}: { list: List; children: (list: List) => ReactNode } & Pick<Parameters<typeof Page>[0], 'one' | 'shown' | 'hidden' | 'peek' | 'pageKey' | 'arrival' | 'close'>) {
  const heading = useRef<HTMLHeadingElement>(null);
  const name = list.kind === 'counted' ? list.title : names[list.kind];
  const state = list.kind === 'waits' ? 'wait' : list.kind === 'counted' ? (named(name) ?? 'rest') : undefined;
  return (
    <Page
      {...place}
      label={name}
      title={name}
      dot={state && <Dot tone={tones[state]} />}
      heading={heading}
      list
    >
      {children(list)}
    </Page>
  );
}
