import { PollClock } from './pollClock';
import {
  Activity,
  Fragment,
  memo,
  startTransition,
  useCallback,
  useContext,
  useDeferredValue,
  useEffect,
  useEffectEvent,
  useId,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
  type ReactNode,
  type Ref,
  type RefObject,
} from 'react';
import { X } from 'lucide-react';
import { createPortal, flushSync } from 'react-dom';
import { Opening } from '#components/chief';
import { Notice } from '#components/notice';
import { LostDecision } from '#components/lost-decision';
import { Acts, Asked, prose } from '#components/request';
import { forgetChosen, type Tool } from '#components/tool-menu';
import { Find, mac } from '#components/spaces';
import { StatusLabel } from '#components/status-label';
import { Run, Stopped, type Stop } from '#components/stopped';
import { Check } from '#components/verifications';
import { Button } from '#components/ui/button';
import { isPopping, uncover, useBack, type BackGesture } from './back';
import { dated, healthOf, hostOf, machines, present, questionKey, verificationRecourse, type Failure, type SourceFreshness } from './board';
import { Missing } from './Absent';
import { hasAgentDraft, targetOf } from './AgentDialogue';
import { pageIn, same, spaceOf, targetIn, type Closed, type Late, type Page, type Stand, type Tab as Taken } from './inHand';
import { type Cursor, type HistoryPage, type Member, type Reading, type Scope, type SheetSpace, type Space, isSheet, pullAt, pullKey, spaceAt, spaces, spacesOf } from './desktop';
import { composing, type DecidedItem, type MovedPull } from './dialogue';
import { isDesktopMessageAvailable } from './dialogueState';
import { Decision, type AnswerKeys } from './Decision';
import { Help } from './Help';
import { placeOfKey, singleKeys, useSingleKeys } from './singleKeys';
import { comeBack, leave, takes, type Left } from './spot';
import { holdTracking, trackingPlace } from './ReviewTracking';
import type { Question } from './board';
import {
  type Detail,
  type Draft,
  type Prompt,
  type Receipt,
  hasDecisionDraft,
  draftOf,
  pendingId,
  predecessors,
} from './decisions';
import { broughtBack, clearing, inView, isRead } from './inView';
import { threadOf, type Asking } from './beside';
import { beside, phone, useMedia } from './media';
import { behindModal, focusTitle, modalOpen } from './modal';
import { capital, pullHeading, shortName, wholeName } from './names';
import { useKeyboard } from './keyboard';
import { host } from './phone';
import { headline, type Opens } from './opening';
import { createPlace, type Place, type Unseen } from './place';
import { Palette, type Goal, type Loaded, type ProjectEntry } from './Palette';
import { Access } from './AccessSection';
import { exactSubjectKey, observedAgents, revalidateAgentRef, threadLinks, type ObservedAgent } from './agents';
import { ThreadLinks, type ThreadLink } from './Markdown';
import { Blockages } from './BlockagesSection';
import type { WorkActs } from './FactoryLine';
import { Requests } from './ExistingRequests';
import { OutagePage } from './FactoryOutage';
import { NewWork, seedNewWork, useLaunch } from './NewWork';
import { Drafts } from './OrderDraft';
import { OrderSheets, type Aim } from './OrderSheets';
import { Project } from './Project';
import { dueReviews, improvingOf, isOrder, line, ordersOf, ranked, type OrderRow } from './factory';
import { useWithAside } from './Objection';
import { useOrders } from './useOrders';
import { Queue } from './QueueDialog';
import { ResultDialog } from './ResultDialog';
import type { Pull } from './proofs';
import { identity } from './requests';
import { takeBack } from './correction';
import { Calling, CallRow, useCall, useVoice, type Seat } from './Call';
import { useCorrectionCounts } from './corrections';
import { Conversation, providerLabel } from './Conversation';
import { Back } from './ReturnPage';
import { ChiefPage } from './ChiefPage';
import { Evening } from './Evening';
import { Finished } from './Finished';
import type { ChiefAttentionState, ChiefOps } from './Tracking';
import { Snapshot, Stage, Today } from './Day';
import { Machine } from './Machine';
import { Tabs, ThumbTabs } from './Tabs';
import { useInHand } from './useInHand';
import { arrive, riseFrom } from './motion';
import { cancelLeaving, consumeBackScroll, consumeLeft, type BarSwipeSpec } from './leaving';
import { PullsDialog } from './Moved';
import { QueuedMessages, useChiefQueue } from './ChiefQueue';
import { useReturn } from './Return';
import { FollowedReviews, Reviews, useReviewArchive } from './Reviews';
import { followedReviews, reviewPartial, reviewRequestsCapped } from './reviewState';
import { Pages, usePages, type List } from './Pages';
import { watchdog } from './Titles';
import { Undo, useUndo } from './undo';
import { useAnswers } from './useAnswers';
import { useMoved } from './useMoved';
import { named, useWalk } from './useWalk';
import { useVisit } from './visits';
import { about, agentOf, countOf, firstAsked, handed, waitingList, type Waiting } from './waiting';
import { Personal } from './Work';
import { dayOf, inTerminal, sheetQuestionsOf, type Mine, type Work } from './works';
import type { ChatReference } from './writing';

/**
 * Keeps native disclosure state and scroll anchors mounted while hidden. A hidden
 * space is redrawn after the visible one when the owner moves, so that it only has
 * to appear when it is asked for. A change of `from` is drawn at once.
 */
function Tab({ active, from, immediateHide, children }: { active: boolean; from: object; immediateHide?: boolean; children: React.ReactNode }) {
  const later = useDeferredValue(children);
  const drawn = useDeferredValue(from);
  const stillShown = useDeferredValue(active);
  return active || (immediateHide && stillShown) || from !== drawn || !later ? children : later;
}

type BackTarget =
  | { kind: 'space'; space: Space; tab?: string; order?: string; exchange?: boolean }
  | { kind: 'side'; subject?: string; list?: boolean };

interface SnapshotStore {
  get: () => boolean;
  set: (next: boolean) => void;
  subscribe: (fn: () => void) => () => void;
}

function createSnapshotStore(): SnapshotStore {
  let value = false;
  const listeners = new Set<() => void>();
  return {
    get: () => value,
    set(next) {
      if (value === next) return;
      value = next;
      for (const fn of listeners) fn();
    },
    subscribe(fn) {
      listeners.add(fn);
      return () => void listeners.delete(fn);
    },
  };
}

/** Subscribes `Today`'s decision slot to the passive snapshot flag without re-rendering `Workspace`. */
function SnapshotWhen({ store, of: holder }: { store: SnapshotStore; of: HTMLElement }) {
  const show = useSyncExternalStore(store.subscribe, store.get);
  return show ? <Snapshot of={holder} /> : null;
}

type DialogState = 'help' | 'search' | { kind: 'pulls'; pulls: readonly MovedPull[] } | 'queue';

/** What the owner asked of the page of the machine or the Chief: one of its sections, from the queue or not. */
interface Wanted {
  part?: 'access' | 'blockages' | 'alerts';
  queue?: boolean;
}

interface Props extends Scope {
  drafts: Map<string, Draft>;
  main: RefObject<HTMLElement | null>;
  context: RefObject<{ cursor?: Cursor; threads?: string[] }>;
  retry: () => void;
  /** The day of the reader. A board that outlives it is drawn again: its dates are then written whole. */
  day: string;
  /** The scroller is announced under the name of the space it shows. */
  announce: (space: string) => void;
  /** The owner asked for the page of the machine, or was on it when another workspace took the place of theirs. */
  onMachine: RefObject<false | 'asked' | 'shown'>;
  error: Failure | null;
  freshness: SourceFreshness;
  /** Reads again for the owner, and says it. */
  refresh: () => unknown;
  /** Hand the tools of the board to the menu of the bar: every subject, the page of the machine, then the others. */
  offer: (tools: Tool[]) => void;
  /** Where that menu stands under a finger, in the head of the day. */
  tools: Ref<HTMLElement>;
  /** What the menu holds without the board: the search finds it too. */
  entries: Tool[];
  /** What stops the owner from writing here, said above the field. */
  stopped?: Stop;
}

/** A decision that keeps the place whatever the reading says: the owner asked for it, or its send met another one. */
type Held =
  | { id: string; text: string; kind: 'conflict' }
  | { id: string; text: string; kind: 'requested'; detail: Detail };

interface Position {
  top: number;
  focus?: HTMLElement;
  anchor?: HTMLElement;
  offset?: number;
  tracking?: number;
  /** For a work in hand, which comes back on its lines even when what had the focus was scrolled away. */
  left?: Left;
  /** The pull request that it is a place of: its work can take another one since. */
  target?: string;
}

/** A view has a place for itself, and one for each work in hand or project page that it shows. */
const placeOf = (space: Space, tab?: string, project?: string) =>
  space === 'project' ? `project/${project ?? ''}` : tab ? `${space}/${tab}` : space;

/** What scrolls sideways keeps the arrows that move it. */
const slides = (el: HTMLElement) => !!el.closest('pre') || (el.scrollWidth > el.clientWidth && /auto|scroll/.test(getComputedStyle(el).overflowX));

const READABLE_BLOCK_SELECTOR = 'h1, h2, h3, h4, p, li, pre, blockquote, [data-part=web-link]';

function scrollerOf(main: HTMLElement) {
  return main.querySelector<HTMLElement>('[data-part=workspace] > section:not([hidden]) > [data-part=sheet]:not([hidden])') ?? main;
}

function remember(main: HTMLElement, focus?: HTMLElement): Position {
  const scroller = scrollerOf(main);
  const edge = scroller.getBoundingClientRect().top;
  const { top, bottom } = clearing(scroller);
  const bounds = focus?.getBoundingClientRect();
  // The inspector is sticky on wide screens. Its button cannot identify the
  // passage being read when the same inspector moves below the discussion.
  if (focus?.matches('[data-part=pr-discussion], [data-part=pr-result]')) {
    const comments = focus.closest('[data-pull]')?.querySelectorAll<HTMLElement>('[data-part=pr-comment]');
    for (const comment of comments ?? []) {
      const rect = comment.getBoundingClientRect();
      if (rect.bottom <= top || rect.top >= bottom) continue;
      // One long comment can fill the viewport. Keep a real text block in
      // that comment instead of falling through to the next visible row.
      const anchor = rect.top >= top && rect.bottom <= bottom
        ? comment
        : [...comment.querySelectorAll<HTMLElement>(READABLE_BLOCK_SELECTOR)].find(block => {
            const box = block.getBoundingClientRect();
            return box.height > 0 && box.top >= top + 4 && box.bottom <= bottom - 4;
          });
      if (anchor) return { top: scroller.scrollTop, focus, anchor, offset: anchor.getBoundingClientRect().top - edge };
    }
  }
  const candidates = scroller.querySelectorAll<HTMLElement>(
    scroller === main ? '[data-part=workspace] > :not([hidden]) [data-anchor]' : '[data-anchor]',
  );
  const focused = bounds && bounds.bottom > top && bounds.top < bottom;
  const tracking = trackingPlace(scroller);
  // The focus is often on the row of the list, which stays in sight on its own.
  if (tracking !== undefined && !(focused && focus?.closest('[data-part=review-tracking]'))) {
    return { top: scroller.scrollTop, focus, tracking };
  }
  const anchor = focused
    ? focus
    : [...candidates].find((el) => el.getBoundingClientRect().bottom > top);
  return { top: scroller.scrollTop, focus, anchor, offset: anchor && anchor.getBoundingClientRect().top - edge };
}

function restore(main: HTMLElement, position?: Position) {
  const scroller = scrollerOf(main);
  scroller.scrollTop = position?.top ?? 0;
  if (position?.tracking !== undefined) holdTracking(scroller, position.tracking);
  if (position?.anchor?.isConnected && position.offset !== undefined && position.top > 0) {
    scroller.scrollTop +=
      position.anchor.getBoundingClientRect().top - scroller.getBoundingClientRect().top - position.offset;
  }
  let element = position?.focus;
  const comment = position?.anchor;
  if (element?.matches('[data-part=pr-discussion], [data-part=pr-result]')) {
    element = element.closest('[data-pull]')?.querySelector<HTMLElement>('[data-part=changed-comment]') ?? element;
  }
  if (comment?.isConnected && comment.closest('[data-part=pr-comment]')) {
    const text = comment.getBoundingClientRect();
    const button = takes(element) ? element.getBoundingClientRect() : null;
    if (!button || !comment.matches('[data-part=pr-comment]') ||
        Math.max(button.bottom, text.bottom) - Math.min(button.top, text.top) > scroller.clientHeight - 8) {
      if (comment.tabIndex < 0) comment.tabIndex = -1;
      element = comment;
    }
  }
  const target = takes(element)
    ? element
    : main.querySelector<HTMLElement>('section:not([hidden])[data-pull-space] [data-part=missing-pull]') ?? main;
  target.focus({ preventScroll: true });
  if (target !== main && (!position?.left || target.matches('[data-part=changed-comment], [data-part=missing-pull]'))) {
    const rect = target.getBoundingClientRect();
    const viewport = clearing(scroller);
    if (rect.top < viewport.top + 4 || rect.bottom > viewport.bottom - 4) {
      target.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
  }
}

/** The page of a work in a view, which can draw another one in its place meanwhile. The one of an agent keeps its lines by itself. */
const pageOf = (space: Space) =>
  [...document.querySelectorAll<HTMLElement>(
    space === 'order'
      ? '#order-pane .order-one'
      : space === 'personal' || space === 'reviews'
        ? `[data-part=workspace] > section:not([hidden])[data-pull-space="${space}"] [data-part=sheet]:not([hidden]) .order-one`
        : `[data-part=workspace] > section:not([hidden])[aria-label="${spaces[space]}"]`,
  )].find((page) => page.getClientRects().length);

/** What stands beside a work in its view and shows something else there: the list, its filter, the head, the way back to them. The row of the work itself is a part of it. */
const isBeside = (el: Element) =>
  !el.matches('[data-item][aria-current=true]') &&
  !!(el.closest('#order-pane') ? !el.closest('.order-one') || el.matches('[data-part=up]') : el.closest('[data-list]') || el.matches('[type=search]'));

function badge(proposals: number, decisions = 0) {
  const count = proposals + decisions;
  const label = [
    proposals && `${proposals} proposition${proposals > 1 ? 's' : ''}`,
    decisions && `${decisions} décision${decisions > 1 ? 's' : ''}`,
  ].filter(Boolean).join(' et ');
  return { count, label };
}

export const Workspace = memo(function Workspace(props: Props) {
  const { board, main, retry, announce, offer, tools: slot, entries, stopped } = props;
  const clock = useContext(PollClock);
  const d = board.desktop;
  const outbox = useChiefQueue(props);
  const [space, setSpace] = useState<Space>(() => (props.onMachine.current ? 'machine' : 'day'));
  const [askedFor] = useState(() => props.onMachine.current === 'asked');
  /** The work in hand that it shows. None when its owner is there for the view itself. */
  const [tab, setTab] = useState<string>();
  const day = space === 'day';
  // A space first appears as it was last drawn, then takes its new role. One that
  // is asked for something in it, like a pull request, takes both at once.
  const drawn = useDeferredValue(space);
  const [direct, setDirect] = useState(true);
  const settled = direct ? space : drawn;
  const [moves, setMoves] = useState(0);
  const movesRef = useRef(moves);
  movesRef.current = moves;
  const unsettled = moves !== useDeferredValue(moves);
  const settling = useRef(false);
  const [finished, finish] = useState(0);
  const from = useMemo(() => ({ props, finished }), [props, finished]);
  const settle = useCallback(() => {
    if (!settling.current) return;
    flushSync(() => {
      setDirect(true);
      finish((n) => n + 1);
    });
  }, []);
  // What the owner does applies to the space as it is now, not as it was last drawn.
  useLayoutEffect(() => {
    const inputs = ['keydown', 'pointerdown', 'click'];
    const act = (event: Event) => {
      // The browser ticks an option before its click is heard. Drawing now would
      // untick it, and React would see no choice.
      const ticked = event.type === 'click' && event.target instanceof HTMLInputElement
        && (event.target.type === 'radio' || event.target.type === 'checkbox');
      if (!ticked) settle();
    };
    for (const input of inputs) window.addEventListener(input, act, true);
    return () => {
      for (const input of inputs) window.removeEventListener(input, act, true);
    };
  }, [settle]);
  // The other spaces wait for the first paint of this one.
  const [complete, setComplete] = useState(false);
  useEffect(() => {
    let later: ReturnType<typeof setTimeout>;
    const frame = requestAnimationFrame(() => {
      later = setTimeout(() => startTransition(() => setComplete(true)));
    });
    return () => {
      cancelAnimationFrame(frame);
      clearTimeout(later);
    };
  }, []);
  const [committed, setCommitted] = useState<string[]>([]);
  const [held, hold] = useState<Held>();
  const [chatRef, setChatRef] = useState<ChatReference | null>(null);
  const [revealComposer, setRevealComposer] = useState(false);
  const [exchange, setExchange] = useState(false);
  const exchangeOpener = useRef<HTMLElement | 'button' | null>(null);
  const [conversationAvailable, setConversationAvailable] = useState<boolean>();
  const [conversationDraft, setConversationDraft] = useState(false);
  const [chiefAttention, setChiefAttention] = useState<ChiefAttentionState>({ data: undefined, error: false, busy: false, sending: false });
  const reportAttention = useCallback(
    (next: ChiefAttentionState) =>
      setChiefAttention((was) =>
        was.error === next.error &&
        was.busy === next.busy &&
        was.sending === next.sending &&
        was.notice === next.notice &&
        was.data?.quiet === next.data?.quiet &&
        was.data?.watches === next.data?.watches &&
        was.data?.reviews === next.data?.reviews
          ? was
          : next,
      ),
    [],
  );
  const chiefOps = useRef<ChiefOps | null>(null);
  const [place] = useState(createPlace);
  /** The opening comes after all that was said by then. */
  const [raised, raise] = useState({ answers: 0 });
  const { given, add, learn, back } = useAnswers(props);
  // A space not redrawn yet still holds the actions of an earlier drawing.
  const shown = useRef(space);
  const shownTab = useRef(tab);
  const dayTitle = useRef<HTMLHeadingElement>(null);
  const chiefTitle = useRef<HTMLHeadingElement>(null);
  const exchangeRef = useRef(false);
  /** The title of the page where the owner answers: the day, or Fleet from anywhere else. The page of a machine has its own. */
  const [title] = useState(() => ({
    get current() {
      return (isSheet(shown.current) && !exchangeRef.current ? dayTitle : chiefTitle).current;
    },
  }));
  /** Holds what the owner is asked, for the page that shows it. */
  const [holder] = useState(() => document.createElement('div'));
  const keys: AnswerKeys = useRef(null);
  /** A digit pressed on an agent's page, for its question once the day shows it. Any other press gives it up. */
  const pendingDigit = useRef<{ id: string; key: string } | null>(null);
  const askedId = useId();
  const decisionDraft = d.decisions && hasDecisionDraft(props, props.drafts);
  // What waits in the queue is said on the same line, by its number: it is no draft.
  const drafted = conversationDraft || !!decisionDraft;
  const halted = stopped && <Stopped {...stopped} kept={drafted} />;

  // `review` opens the request panel at once, without waiting for GitHub.
  const [result, openResult] = useState<Pull & { review?: boolean }>();
  const resultPosition = useRef<Position | undefined>(undefined);
  const inspect = d.proofs ? (pr: Pull) => {
    const active = document.activeElement;
    const opener = active instanceof HTMLElement && active.matches('[data-part=pr-result]')
      ? active
      : main.current?.querySelector<HTMLElement>('[data-part=sheet]:not([hidden]) [data-part=pr-result]') ?? null;
    if (main.current && opener) {
      const position = remember(main.current, opener);
      if (position.anchor?.closest('[data-part=pr-comment]')) resultPosition.current = position;
    }
    openResult(pr);
  } : undefined;
  useLayoutEffect(() => {
    if (result || !resultPosition.current) return;
    const pos = resultPosition.current;
    resultPosition.current = undefined;
    if (main.current && (pos.focus?.isConnected || (!!pos.anchor?.getClientRects().length && pos.top > 0))) restore(main.current, pos);
  }, [result, main]);
  const consult = d.reviewRequest ? (pr: Pull) => openResult({ ...pr, review: true }) : undefined;
  const readable = d.proofs || d.reviewRequest;
  useLayoutEffect(() => {
    if (!readable) openResult(undefined);
  }, [readable]);

  const pending = d.decisions ? pendingId(props) : undefined;
  const [dialog, setDialog] = useState<DialogState>();
  const paneSlot = document.getElementById('side-pane');
  const orderSlot = document.getElementById('order-pane');
  const daySlot = document.getElementById('day-pane');
  const dayPage = (of: Space = shown.current) =>
    daySlot?.querySelector<HTMLElement>(
      of === 'machine'
        ? '[data-part=machine]'
        : of === 'settled'
          ? '[data-part=chief-page]'
          : of === 'day'
            ? '[data-part=day]'
            : of === 'project'
              ? '[data-part=project][data-active]'
              : of === 'new'
                ? '[data-part=new-work-page]'
                : of === 'outage'
                  ? '[data-part=outage]'
                  : of === 'order'
                    ? '[data-part=starting-order]'
                    : '[data-sheet-page]',
    );
  const [daySnapshot] = useState(createSnapshotStore);
  const seenSheets = useRef(new Set<Space>());
  if (isSheet(space)) seenSheets.current.add(space);
  const entire = !!d.attention;
  useLayoutEffect(() => {
    // Offered again later, the queue waits for a new gesture.
    if (!entire) setDialog((open) => (open === 'queue' ? undefined : open));
  }, [entire]);
  const checks = !!d.access;
  const blockages = !!d.blockages;
  const orders = !!d.orders;
  const all = spacesOf();
  /** Asked for again, a list is read again, even from its own page. */
  const [wanted, want] = useState<Wanted & { times: number }>({ times: 0 });
  const turn = useRef<Promise<void>>(undefined);
  const openBlockages = blockages && !props.disabled ? () => toMachine({ part: 'blockages' }) : undefined;
  // Another source or journal replaces this whole workspace, dialogs included.
  const connection = props.disabled ? null : JSON.stringify(board.daemon ?? null);
  const daemonKey = board.daemon ? JSON.stringify(board.daemon) : null;
  const rawFactory = useOrders(props, orders ? connection : null);
  const factory = useWithAside(props, rawFactory);
  /** The order that a link of a reply led to. */
  const [led, setLed] = useState<Aim>();
  /** The last one that was read after it had just started: until then the page beside the Chief stays. */
  const [begun, sheets] = useState<Aim>();
  /** The ones that its owner launched: no reading has the last ones yet. */
  const [launched, launch] = useState<ReadonlySet<string>>(new Set());
  /** The open project page name (or empty string for study-only mode when no project exists). */
  const [projectName, setProjectName] = useState<string>();
  const shownProject = useRef(projectName);
  const [visitedProjects, setVisitedProjects] = useState<readonly string[]>([]);
  /** Incremented each time Nouveau travail is asked for so its sentence scrolls into view and focuses. */
  const [newAim, setNewAim] = useState(0);
  const roomy = useMedia('(min-width: 75rem)');
  const thumb = useMedia(phone);
  const calm = useMedia('(prefers-reduced-motion: reduce)');
  /** Keep warm sheets only where the Android predictive back gesture exists (never on desktop of any width). */
  const keepSheets = !!host && !roomy && !calm;
  /** The window is wide enough to place the Chief beside a sheet (sideways phone and up). */
  const canSide = useMedia(beside);
  const tall = useMedia('(min-height: 30rem)');
  /** An agent that asks can be asleep: a pause of Fleet does that. One that is read can have finished. */
  const roster = useMemo(() => observedAgents(board, {
    offline: props.disabled, target: props.target, connection: daemonKey, sleeping: true, finished: true,
  }), [board, props.disabled, props.target, daemonKey, props.day]);
  const [reviewJump, setReviewJump] = useState<{ target?: string; seq: number }>();
  const [personalJump, setPersonalJump] = useState<{ pull: string; seq: number }>();
  const [notice, setNotice] = useState(d.feed.reset);
  /** By view, and by work in hand. */
  const positions = useRef<Record<string, Position | undefined>>({});
  /** The groups of the day, and the works of the machine, that the owner unfolded. */
  const unfolded = useRef<readonly string[]>([]);
  const [finishedProject, setFinishedProject] = useState<string | null>(null);
  const move = useRef(false);
  const landed = useRef<{ focus: Element | null; top: number; mainTop: number }>(null);
  const [picked, pick] = useState<Waiting>();
  /** The request that the owner opened: it goes before all. */
  const [brought, bring] = useState<string>();
  /** The one that the day shows: an outage that comes does not take its place. */
  const [stood, stand] = useState<string>();
  const loaded = useRef<Loaded[]>([]);
  /** What had the focus last in a page: neither the bar nor a dialog takes it from there. */
  const touched = useRef<HTMLElement>(null);
  /** The same in the work that shows: what one presses or filters beside it is no part of it. */
  const within = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    const touch = ({ target }: FocusEvent) => {
      if (!(target instanceof HTMLElement && target.closest('main, #side-pane, #order-pane, #day-pane')) || target.closest('[data-part=call]')) return;
      touched.current = target;
      if (!isBeside(target)) within.current = target;
    };
    document.addEventListener('focusin', touch);
    return () => document.removeEventListener('focusin', touch);
  }, []);
  const [goal, aim] = useState<Goal>();
  const [blockedBySend, setBlockedBySend] = useState<string>();
  const [absent, setAbsent] = useState<string>();
  // A general conversation reached through the palette checks no pending message by itself.
  const [deferred, defer] = useState(false);
  const nav = document.getElementById('spaces');
  const noticeSlot = document.getElementById('notices');

  const presented = useMemo(() => present(board, { committed }), [board, committed]);
  const { questionEntries, verifications, omitted } = presented;
  const letters = useSingleKeys();
  const blocked = board.needsYou.blocked.items.length + omitted.counts.blocked;
  const trust = board.needsYou.trust.items.length + omitted.counts.trust;
  const health = healthOf(board, props.error);
  const tools = useMemo<Tool[]>(
    () => [
      { label: 'Tous les sujets', open: () => acts.current.openList({ kind: 'every' }) },
      { label: machines[props.target], detail: health, open: () => acts.current.toMachine() },
      ...(host ? [] : [{ label: 'Raccourcis', open: () => setDialog('help'), shortcut: letters ? '?' : '' }]),
    ],
    [props.target, health, letters],
  );
  useLayoutEffect(() => {
    offer(tools);
    return () => offer([]);
  }, [offer, tools]);
  /** The search holds them all, then what no menu holds: the queue, and the lists of the machine. */
  const offered: Tool[] = [
    { ...tools[0], open: () => acts.current.openList({ kind: 'every' }, true) },
    ...(entire ? [{ label: 'Toutes les demandes', open: () => setDialog('queue'), disabled: props.disabled }] : []),
    { ...tools[1], detail: spaces.machine, open: () => acts.current.toMachine({}, true) },
    ...entries,
    ...(blockages ? [{ label: 'Agents bloqués', detail: machines[props.target], open: () => acts.current.toMachine({ part: 'blockages' }, true), disabled: props.disabled }] : []),
    ...(checks ? [{ label: 'Accès par dépôt', detail: machines[props.target], open: () => acts.current.toMachine({ part: 'access' }, true), disabled: props.disabled }] : []),
    ...(d.dialogue ? [{ label: 'Ce qu’il fait pour toi', detail: 'Le Chief', open: () => acts.current.toChiefPage(true) }] : []),
    { label: spaces.back, detail: spaces.day, open: () => acts.current.toBack(true) },
    { label: spaces.evening, detail: spaces.day, open: () => acts.current.toEvening(true) },
    { label: spaces.finished, detail: spaces.day, open: () => acts.current.toFinished(true) },
    ...tools.slice(2),
  ];

  // Keep the exact question being read. Another group sharing a member can
  // have different choices, and an omission does not prove a resolution.
  const kept = d.decisions ? (pending ?? held?.id) : undefined;
  /** Remember the last read metadata of waiting questions so `unread` keeps its asker and members while a send or receipt is in flight. */
  const [seenQuestions, setSeenQuestions] = useState<ReadonlyMap<string, Question>>(() => new Map());
  const nextSeen = useMemo(() => {
    let changed = false;
    const map = new Map(seenQuestions);
    for (const { question: q } of questionEntries) {
      if (q.id && map.get(q.id) !== q) {
        map.set(q.id, q);
        changed = true;
      }
    }
    for (const id of map.keys()) {
      if (id !== kept && !questionEntries.some((entry) => entry.question.id === id)) {
        map.delete(id);
        changed = true;
      }
    }
    return changed ? map : seenQuestions;
  }, [questionEntries, kept, seenQuestions]);
  if (nextSeen !== seenQuestions) setSeenQuestions(nextSeen);
  const keptQuestion = kept ? nextSeen.get(kept) : undefined;
  const keptDraft = !keptQuestion && kept ? draftOf(props, kept, props.drafts) : undefined;
  const keptPrompt = keptDraft?.detail.questions[0];
  /** A decision that keeps the place is counted, even once it has left the reading. */
  const unread = useMemo(() => kept !== undefined && !questionEntries.some((entry) => entry.question.id === kept) && {
    key: `id:${kept}`,
    question: keptQuestion
      ? { ...keptQuestion, actionable: true }
      : {
          id: kept,
          asker: keptPrompt?.asker ?? '',
          project: keptPrompt?.project ?? null,
          text: held?.text ?? keptDraft?.detail.title ?? keptPrompt?.text ?? 'Envoi en attente',
          actionable: true,
          ...(keptDraft && keptDraft.detail.questions.length > 1 && { members: keptDraft.detail.questions.map(({ id }) => id) }),
        },
  }, [kept, held?.text, questionEntries, keptQuestion, keptDraft, keptPrompt]);
  const waits = useMemo(
    () => waitingList({ questionEntries: unread ? [unread, ...questionEntries] : questionEntries, verifications }, board),
    [unread, questionEntries, verifications, board],
  );
  const openOrders = orders ? factory.page?.open : undefined;
  /** The orders are on their way. Without them the day would count too few works. */
  const reading = orders && !factory.page && !factory.failure;
  const closedOrders = factory.closed;
  const improving = useMemo(() => improvingOf(factory.page, board), [factory.page, board]);
  const corrections = useCorrectionCounts(props);
  const works = useMemo(
    () => dayOf({ corrections, board, agents: roster.items, waits, orders: openOrders ?? [], past: closedOrders, improving }),
    [corrections, board, roster, waits, openOrders, closedOrders, improving],
  );
  const known = picked && waits.find(({ key }) => key === picked.key);
  const lost = picked?.question?.id && d.decisions && picked.question.actionable &&
    !known?.question?.actionable && !kept && !committed.includes(picked.question.id)
    ? picked.question : undefined;
  const first = lost ? undefined : kept ? waits.find((one) => one.question?.id === kept) : (known ?? firstAsked(waits));
  const next = waits.filter((one) => one !== (lost ? known : first));
  const top = lost ? picked?.key : first?.key;
  /** What the owner opened, or has an answer on its way to, goes before the outage. */
  const chosen = !!kept || (!!top && top === brought);
  /** The page shows what is asked. The day has nothing to press until it is read. */
  const stands = !day || (!reading && (!works.outage || chosen || (!!top && top === stood)));
  /** Whether it is drawn: the day holds back one that comes under a hand, which its owner never had before them. */
  const [staged, stage] = useState(false);
  const there = day && stands && staged ? top : undefined;
  if (stood !== there) stand(there);
  /** The day and the outage page tell it in their content. A list that could not be read again says nothing of now. */
  const outage = !factory.failure && space !== 'outage' && stands ? works.outage : undefined;
  /** The works that the command has held since it last began to fail. */
  const heldByOutage = useRef<{ lasts: boolean; ids: readonly string[] }>({ lasts: false, ids: [] });
  useLayoutEffect(() => {
    const { lasts, ids } = heldByOutage.current;
    const held = works.outage?.held.map(({ id }) => id);
    heldByOutage.current = { lasts: !!held, ids: held ? [...new Set([...(lasts ? ids : []), ...held])] : ids };
  }, [works.outage]);
  const asks = first?.question;
  /** One that keeps the place stays an answer to give or to verify, even if its thread has ended meanwhile. */
  const deciding = asks?.id && d.decisions && (asks.actionable || asks.id === kept) ? { id: asks.id, text: asks.text } : undefined;
  const [asking, setAsking] = useState<{ decision: string; question?: Prompt | null; name?: string }>();
  const told = lost ?? asks;
  /** Undefined while its decision is being read, null when it cannot be. */
  const read = told?.id && asking?.decision === told.id ? asking.question : undefined;
  const question = read ?? null;
  const agent = question ? agentOf(question) : undefined;
  const requestId = question?.id ?? told?.id ?? first?.key;
  /** A decision kept outside the reading has a label and nobody's name: its words come once it is read. */
  const words = question?.text ?? (told?.asker ? told.text : undefined);
  /** What the first column asks. It changes with the question, never with the news. Null when nothing waits. */
  const fullAsker = (label?: string | null, project?: string | null) =>
    !label ? undefined : label.includes('/') ? label : project ? `${project}/${label}` : label;
  const reportThread = watchdog(question ? question.text : (told?.text ?? ''))?.thread;
  const knownReportThread =
    reportThread && d.missions.some(({ members }) => members.some((m) => m.id === reportThread))
      ? reportThread
      : undefined;
  const request: Asking | null = requestId === undefined ? null : {
    id: requestId,
    decision: told?.id,
    thread:
      read === undefined && deciding && !props.disabled
        ? undefined
        : (read?.thread ??
            knownReportThread ??
            threadOf(
              question ? (question.asker ?? (question.id === told?.id ? told?.asker : undefined)) : told?.asker,
              d.missions,
            )),
    asker:
      (question
        ? fullAsker(question.asker, question.project) ??
          (question.id === told?.id ? fullAsker(told?.asker, told?.project) : undefined) ??
          fullAsker(agent, question.project ?? (question.id === told?.id ? told?.project : undefined))
        : fullAsker(told?.asker, told?.project) ?? (lost ? picked : first)?.agent) ?? null,
    name: question ? asking?.name : (lost ? picked : first)?.name,
    whole: question ? agent && wholeName(agent, board) : (lost ? picked : first)?.whole,
    text: words === undefined || watchdog(words) ? undefined : words,
    question,
    asked: told?.createdAt,
  };
  /** A decision opened from the queue starts from the exact reading just verified. */
  const [opened, countOpened] = useState(0);
  const cardKey = lost ? `lost:${lost.id}` : deciding ? `${deciding.id}:${opened}` : first?.key;
  const drawnCard = useRef<HTMLElement>(null);
  const height = useRef(0);
  /** The pointer was on the act of the one that left. */
  const onAct = useRef(false);
  /** What waits can leave with the focus, even during a poll. */
  const card = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    drawnCard.current = el;
    if (height.current) {
      el.style.minHeight = height.current + 'px';
      el.parentElement?.style.removeProperty('min-height');
      /** A question comes up from under the one that left. */
      const page = el.querySelector<HTMLElement>('[data-part=asking]');
      if (page) {
        el.classList.remove('appear');
        riseFrom(page, height.current);
      }
    }
    return () => {
      height.current = el.offsetHeight;
      if (el.parentElement) el.parentElement.style.minHeight = height.current + 'px';
      onAct.current = !!el.querySelector('.acts:hover');
      const held = document.activeElement;
      if (!(held instanceof HTMLElement) || !el.contains(held)) return;
      const seen = inView(held);
      // Snapshot anchoring finishes after layout effects. Respect any newer focus.
      queueMicrotask(() => {
        if (document.activeElement !== document.body) return;
        title.current?.focus({ preventScroll: true });
        if (seen) title.current?.parentElement?.scrollIntoView({ block: 'nearest' });
      });
    };
  }, []);
  /** Until the next request is read, its place stays as tall as the one that got its answer: what follows moves once. */
  const awaited = read === undefined && !!deciding && !props.disabled;
  useLayoutEffect(() => {
    const release = () => {
      height.current = 0;
      const card = drawnCard.current;
      const host = card?.parentElement ?? holder;
      if (!card?.style.minHeight && !host.style.minHeight) return;
      const box = card?.isConnected ? card : host;
      const scroller = box.closest<HTMLElement>('[data-part=day]');
      const before = scroller && !scroller.hasAttribute('data-hand') ? box.getBoundingClientRect().bottom : undefined;
      const above = before !== undefined && scroller!.scrollTop > 0 && before <= clearing(scroller!).top;
      card?.style.removeProperty('min-height');
      host.style.removeProperty('min-height');
      if (above) scroller!.scrollTop = Math.max(0, scroller!.scrollTop + box.getBoundingClientRect().bottom - before!);
    };
    if (awaited) {
      const timer = setTimeout(release, 1000);
      return () => clearTimeout(timer);
    }
    const place = drawnCard.current?.parentElement;
    /** The next act comes under the pointer that has just pressed one, and what gets shorter by itself brings nothing else there. */
    if (!(onAct.current || lost) || !place?.matches(':hover') || !matchMedia('(hover: hover)').matches) return release();
    place.addEventListener('pointerleave', release, { once: true });
    return () => place.removeEventListener('pointerleave', release);
  }, [awaited, cardKey]);
  useLayoutEffect(() => {
    if (day && stands && (staged || !first) && !kept && !lost && first?.key !== picked?.key) pick(first);
  }, [day, stands, staged, kept, lost, first, picked]);

  /** One that leaves the reading before its answer makes way for the next one, unless its owner wrote in it. It stays under
   *  the pointer until this one goes. One that had left when it was opened is told instead: nothing takes its place. */
  const alive = useRef<string>(undefined);
  useLayoutEffect(() => {
    if (!lost) alive.current = top;
    if (!day || !lost?.id || known || alive.current !== top || draftOf(props, lost.id, props.drafts)) return;
    const leave = () => pick(undefined);
    const place = drawnCard.current?.parentElement;
    if (!place?.matches(':hover')) return leave();
    place.addEventListener('pointerleave', leave, { once: true });
    return () => place.removeEventListener('pointerleave', leave);
  }, [day, lost, known, top]);

  const launchWork = useLaunch(props, (id, name) => {
    factory.act();
    const form = daySlot?.querySelector('[data-part=begin]');
    /** Who reads something else by then, or turned to the Chief, keeps their page. */
    const left = !form?.getClientRects().length || !!document.activeElement?.closest('#main-pane');
    if (form) form.closest('.scroller')?.scrollTo(0, 0);
    const closed = inHand.met(id) === 'closed';
    flushSync(() => {
      begin(id, name);
      if (!left && !closed) acts.current.openOrder({ id, starts: true }, name);
      else if (shown.current === 'new') stayWithChief();
    });
  });

  useLayoutEffect(() => {
    if (
      (space === 'order' && (!orders || !tab)) ||
      (space === 'project' && (!orders || !d.lines || projectName === undefined)) ||
      (space === 'new' && (!orders || !d.lines || (!!factory.page && !factory.page.projects.length && !launchWork.busy))) ||
      (space === 'outage' && !orders) ||
      (space === 'settled' && !d.dialogue) ||
      ((space === 'personal' || space === 'reviews') && !tab)
    ) go('day');
  }, [space, orders, d.lines, d.dialogue, tab, projectName, factory.page, launchWork.busy]);

  /** A title that takes the focus shows it once a key was used: not when the app opens, nor after a click. */
  const pointed = (on = true) => {
    for (const pane of [main.current, ...['day-pane', 'order-pane'].map((id) => document.getElementById(id))]) pane?.toggleAttribute('data-pointer-focus', on);
  };
  /** The answers that the owner gave before this visit. */
  const [earlier, forget] = useState(0);
  /** The app opened again while another space was on screen: these start from what waits once they are back. */
  const late = useRef(new Set<Space>());
  /** The app opens again, on what waits first now, unless the owner had left something open or half written. */
  const visit = useVisit(board.at, () => {
    forget(given.length);
    back();
    if (pages.opened || pages.drafted() || modalOpen() || conversationDraft || decisionDraft) return;
    flushSync(() => {
      if (!kept && !lost) pick(undefined);
      bring(undefined);
      stand(undefined);
      raise({ answers: given.length });
    });
    late.current = new Set((['day'] as const).filter((one) => one !== space));
    if (!sheet) return;
    place.start();
    dayPage()?.scrollTo(0, 0);
    pointed();
    title.current?.focus({ preventScroll: true });
  });
  const asked = { raised, visit: visit.count };
  const recap = useReturn(
    props,
    space,
    asked,
    (decided) => openList({ kind: 'decided', decided, board }),
    !!d.dialogue && isSheet(space),
  );
  const moved = useMoved(props, asked, recap);
  /** The work that its owner has just closed. Its page and its place stay as long as they can take it back. */
  const [shut, keepShut] = useState<Taken>();
  const pages = usePages(props, daemonKey, roster, moved.act, waits, shut?.thread);
  useLayoutEffect(() => {
    if (space === 'agent' && !pages.opened) go('day');
  }, [space, pages.opened]);
  const greeting = headline({
    board,
    now: board.at,
    opened: visit.before,
    answered: given.length > earlier,
    committed,
    error: props.disabled ? 'unavailable' : null,
  });
  /** What the owner went through since the day, up to this place. An open agent or list page can lead back there. */
  const [trail, setTrail] = useState<(Stand & { linked?: boolean; project?: string })[]>(day ? [] : [{ space }]);
  const behind: (Stand & { linked?: boolean; project?: string })[] = day && !trail.at(-1)?.linked ? [] : space === 'agent' && !pages.leads && trail.at(-1)?.space !== 'agent' ? [{ space: 'agent', tab }] : trail;
  const hour = clock.read().at;
  const seen = (hour: string): Late => ({ of: dated('de', hour, new Date().toISOString()), at: dated('à', hour, new Date().toISOString()) });
  /** The order that could not be read. */
  const [unknown, lose] = useState<string>();
  /** The older attempts that colleague review tracking was asked for. */
  const [attempts, setAttempts] = useState<HistoryPage[]>([]);
  const reviewArchive = useReviewArchive(props, day || space === 'reviews', attempts, setAttempts, retry, loaded);
  const followed = useMemo(() => followedReviews(board, reviewArchive.archive.flatMap(({ items }) => items)), [board, reviewArchive.archive]);
  const [personalRead, readPersonal] = useState<string>();
  const [reviewRead, readReview] = useState<string>();
  const pull = space === 'personal' ? personalRead : space === 'reviews' ? reviewRead : undefined;
  const visible = works.waits
    .filter((work) =>
      space === 'agent' ? pages.thread && work.thread === pages.thread : pull && work.pr === pull,
    )
    .map(({ key }) => key);
  const inHand = useInHand(props.target, works, {
    visible,
    today: day && !(exchange && isSheet(space) && !(canSide && isSheet(space) && !!d.dialogue) && !!d.dialogue),
    tab,
    shows: ({ id, thread = '' }: Taken) => id === tab && (space !== 'agent' || thread === pages.thread),
    launched,
    unknown,
    followed,
    requestsUnavailable: !board.prs?.requests,
    requestsPartial: reviewPartial(board),
    orders: reading ? 'reading' : orders && !factory.page ? 'failed' : undefined,
    late: props.disabled ? seen(hour) : undefined,
    stale: orders && factory.failure && factory.page ? seen(factory.page.at) : undefined,
    drafted(thread, work) {
      if (space === 'agent' && thread === pages.thread) return false;
      const ref = (work?.leads.to === 'agent' ? work.leads.ref : undefined) ?? pages.find(thread);
      if (ref) {
        const to = targetOf(props, ref);
        return !!to && hasAgentDraft(props, to);
      }
      return board.desktop.missions.some((mission) =>
        mission.members.some((member) => {
          if (member.id !== thread || !member.generation || !member.privateRoot) return false;
          const to = targetOf(props, { memberId: member.id, generation: member.generation, privateRoot: member.privateRoot });
          return !!to && hasAgentDraft(props, to);
        }),
      );
    },
  });
  const [listed, list] = useState(false);
  if (!thumb && listed) list(false);
  const undo = useUndo(listed);
  const keptTabs = shut ? [...inHand.tabs, shut] : inHand.tabs;
  const lit = day ? 'day' : (inHand.on?.id ?? 'apart');
  const sheeted = space === 'order' ? inHand.on?.order : undefined;
  /** While a newly launched order is read for the first time, keep the Chief beside the page until it arrives. */
  const awaitingStart = space === 'order' && !!sheeted && !!led?.starts && led.id === sheeted && begun !== led;
  /** The sheet of an order takes the whole window. */
  const alone = space === 'order' && !awaitingStart;
  const sheet = isSheet(space) || awaitingStart;
  /** It is beside the day and every non-work sheet. In a narrower window its field alone stays under it. */
  const sided = canSide && sheet && !!d.dialogue;
  const exchangeOpen = exchange && sheet && !sided && !!d.dialogue;
  exchangeRef.current = exchangeOpen;
  if (exchange && (!sheet || !d.dialogue)) setExchange(false);
  /** The request that the app opens on is there at once. The next ones appear in its place when the owner is already on the day. */
  const [inPlace, putInPlace] = useState({ card: cardKey, follows: false });
  if (inPlace.card !== cardKey) putInPlace({ card: cardKey, follows: day && !exchangeOpen });
  /** The sheet of a lone PR or a colleague's PR takes the whole window too. */
  const personalSheet = (space === 'personal' || space === 'reviews') && !!tab;
  const home = (!!d.dialogue || outbox.items.length > 0) && sheet;
  const chiefVisible = !!d.dialogue && sheet && (sided || exchangeOpen);
  const low = useMedia('(height < 30rem)');
  const typing = useKeyboard();
  /** Where the card of a work that calls stands: in the foot of the right column, else of the only page, else in a row. The day shows them all: none calls there. */
  const talks = sheet && !!d.dialogue;
  const seat: Seat = alone || personalSheet ? 'sheet'
    : low && !sided ? (exchangeOpen && talks ? 'talk-row' : 'row')
    : space === 'agent' && pages.subjects.some(({ hidden }) => !hidden) ? 'page'
    : talks ? 'talk' : 'row';
  const count = countOf(waits);
  const voice = useVoice([count, greeting.leftOut].filter(Boolean).join(' '), inHand.calling);
  const last = given.length > raised.answers ? given.at(-1)?.receipt : undefined;

  /** The place of what shows, for when its owner is back. On a phone a field does not take the focus by itself. */
  function keepPlace() {
    const [from, work] = [shown.current, shownTab.current];
    if (!main.current) return;
    const last = work ? within.current : touched.current;
    const key = placeOf(from, work, from === 'project' ? shownProject.current : undefined);
    const pane = isSheet(from) ? daySlot : main.current;
    const own =
      last &&
      !(host && last.matches('input, textarea')) &&
      (work
        ? last.getClientRects().length || (from === 'agent' && last.isConnected && !!last.closest('#side-pane > aside:not([data-list])'))
        : pane?.contains(last) || (isSheet(from) && last !== main.current && main.current.contains(last)));
    const focus = own ? last : work ? undefined : positions.current[key]?.focus;
    const page = work && from !== 'agent' ? pageOf(from) : undefined;
    const left = page ? leave(page, focus) : undefined;
    if (isSheet(from)) positions.current[key] = { top: dayPage()?.scrollTop ?? 0, focus };
    else if (from !== 'order' || !work) positions.current[key] = { ...remember(main.current, focus), left, target: work && soughtIn(from) };
    else if (page) positions.current[key] = { top: 0, left };
  }

  /** The sheet of an order gives the focus back to what had it when its owner left. It keeps its lines by itself. */
  function toOrder(page: HTMLElement) {
    const key = placeOf('order', tab);
    const left = positions.current[key]?.left;
    positions.current[key] = undefined;
    ((left && comeBack(page, left)) ?? page.querySelector('h1') ?? page)?.focus({ preventScroll: true });
  }

  /** The focus is out of the order sheet: what comes there by itself leaves it where it is. */
  const elsewhere = () => document.activeElement !== document.body && !orderSlot?.contains(document.activeElement);

  /** The view shows this work from here on. Its own place goes with the pull request that it was reading, or is over. */
  function handOver(to: Space, work: string, target?: string) {
    const reads = target && main.current?.querySelector(`[data-target="${CSS.escape(target)}"][aria-current=true]`);
    if (reads && positions.current[to]) positions.current[placeOf(to, work)] ??= { ...positions.current[to], target };
    if (to !== 'personal' && to !== 'reviews') positions.current[to] = undefined;
  }

  /** Goes to a view, for itself or for a work in hand. Inside Fleet the page that comes takes the focus by itself. */
  function go(to: Space, quiet = false, inside = true, work?: string, linked = false, project?: string) {
    if (!isPopping()) cancelLeaving();
    defer(quiet);
    setAbsent(undefined);
    setBlockedBySend(undefined);
    const wasExchange = exchangeRef.current;
    setExchange(false);
    const from = shown.current;
    const left = shownTab.current;
    const now = inHand.find(work);
    const page = now && pageIn(now, to);
    /** Without orders the page of one stays its own, for the daemon that has them again. */
    if (now && page && (orders || now.page.to !== 'order')) inHand.turn(now.id, page);
    if (to === from && work === left && (to !== 'project' || project === undefined || project === projectName)) {
      if (inside) setDirect(true);
      return;
    }
    if (!main.current) return;
    // Each space sees every move: one that is left and asked for again before
    // it was redrawn would otherwise not know, and would not read its facts again.
    settle();
    keepPlace();
    if (work && to !== 'agent') handOver(to, work, now && page?.to === 'pull' ? targetIn(to, now) : undefined);
    if (from === 'agent') setRevealComposer(false);
    // The owner moves: what is open no longer leads back to where it was opened, unless a link leads further.
    if (to !== from && !linked) pages.stay();
    move.current ||= to !== from || to !== 'agent';
    // A space that has been opened stays mounted: leaving it at once must not reset it.
    setComplete(true);
    landed.current = null;
    setDirect(inside);
    setMoves((n) => n + 1);
    setSpace(to);
    setTab(work);
    const nextProject = to === 'project' ? (project ?? projectName) : undefined;
    const keptExchange = to === from && behind.some((one) => one.space === to && one.exchange);
    const here: Stand & { linked?: boolean } = {
      space: to,
      tab: work,
      ...(nextProject !== undefined && { project: nextProject }),
      ...(to === 'finished' && { finished: finishedProject }),
      ...(((wasExchange && to !== from) || keptExchange) && { exchange: true }),
    };
    if (to === 'day' && !linked) setTrail([]);
    else if (to === 'new' && !linked && from !== 'machine' && from !== 'project') setTrail([here]);
    else if (linked) {
      const origin = (
        from === 'agent' && pages.leads
          ? [...behind.filter((one) => one.space !== 'agent'), { space: 'agent' as const, tab: left }]
          : behind
      ).map((one) => (from === 'finished' && one.space === 'finished' ? { ...one, finished: finishedProject } : one));
      const kept = origin.filter((one) => !(one.space === to && one.tab === work && one.project === nextProject));
      const stayed =
        from === 'agent' ||
        from === 'settled' ||
        from === 'machine' ||
        from === 'back' ||
        from === 'evening' ||
        from === 'finished' ||
        from === 'project' ||
        from === 'outage' ||
        from === 'new' ||
        (from === 'order' && left !== work) ||
        wasExchange;
      setTrail([...kept, stayed ? { ...here, linked: true } : here]);
    } else {
      const exact = behind.findIndex((one) => one.space === to && one.tab === work && one.project === nextProject);
      const met = exact >= 0 ? exact : behind.findIndex((one) => one.space === to);
      /** What opens from the page of a machine leads back to it, even where its owner had been before. */
      const route =
        from === 'new' && to === 'order'
          ? behind.filter((one) => one.space !== 'new')
          : from === 'machine'
            ? behind.filter((one) => one.space !== to)
            : met < 0
              ? behind
              : behind.slice(0, met);
      const same = from !== 'machine' && exact >= 0 ? behind[exact] : here;
      setTrail(to === from ? [...behind.filter((one) => !(one.space === to && one.project === nextProject)), here] : [...route, same]);
    }
    announce(spaces[to]);
  }

  /** Leaves a launching screen to Aujourd’hui without closing phone « Échange » or moving focus out of the Chief. */
  function stayWithChief() {
    const wasExchange = exchangeRef.current;
    go('day', false, true);
    if (wasExchange) {
      setExchange(true);
      move.current = false;
    }
  }

  /** Where the owner answers: always on the day. From the page of a machine, Back returns to it. */
  const toAnswer = (quiet = false, linked = false) => go('day', quiet, true, undefined, linked);

  /**
   * The day from its first line, even from the middle of it, and from under a dialog. The page of a machine or the
   * Chief too, or one of their sections: its heading takes the focus.
   */
  function toSheet(to: SheetSpace, quiet = false, list: Wanted = {}) {
    flushSync(() => {
      uncover();
      go(to, quiet, false);
      want(({ times }) => ({ ...list, times: list.part ? times + 1 : times }));
    });
    const page = dayPage();
    page?.scrollTo(0, 0);
    ((list.part && page?.querySelector<HTMLElement>(`[data-part=${list.part}] h2, [data-section=${list.part}] h2`)) || title.current)?.focus({ preventScroll: true });
  }
  const toDay = () => toSheet('day');
  const toMachine = (list?: Wanted, searched = false) => toSheet('machine', searched && unchecked, list);
  const toChiefPage = (searched = false, part?: 'alerts') => toSheet('settled', searched && unchecked, part ? { part } : {});
  const toBack = (searched = false) => toSheet('back', searched && unchecked);
  const toEvening = (searched = false) => toSheet('evening', searched && unchecked);
  const toFinished = (searched = false, onlyProject: string | null = null) => {
    setFinishedProject(onlyProject);
    flushSync(() => {
      uncover();
      go('finished', searched && unchecked, false, undefined, onlyProject !== null && shown.current === 'project');
      setTrail((was) => was.map((one, i) => (i === was.length - 1 && one.space === 'finished' ? { ...one, finished: onlyProject } : one)));
      want(({ times }) => ({ times }));
    });
    dayPage('finished')?.scrollTo(0, 0);
    title.current?.focus({ preventScroll: true });
  };
  function toProject(name: string, linked = false, searched = false) {
    positions.current[placeOf('project', undefined, name)] = undefined;
    flushSync(() => {
      uncover();
      setDialog(undefined);
      go('project', searched && unchecked, true, undefined, linked, name);
      setProjectName(name);
    });
    dayPage('project')?.scrollTo(0, 0);
  }
  function toNewWork(linked = false) {
    flushSync(() => {
      uncover();
      setDialog(undefined);
      go('new', false, true, undefined, linked || shown.current === 'project' || shown.current === 'machine');
      setNewAim((n) => n + 1);
    });
  }
  function toOutage(linked = false) {
    flushSync(() => {
      uncover();
      setDialog(undefined);
      go('outage', false, true, undefined, linked);
    });
    dayPage('outage')?.scrollTo(0, 0);
    title.current?.focus({ preventScroll: true });
  }

  /** What waits shows from its first line on Aujourd’hui, with its keys. */
  function toRequest(item?: Waiting, decision?: Held, quiet = false, linked = false, keepFocus = false) {
    flushSync(() => {
      setDialog(undefined);
      positions.current.day = undefined;
      toAnswer(quiet, linked);
      bring(item?.key);
      if (pending && (item || decision)) {
        if ((decision?.id ?? item?.question?.id) !== pending) setBlockedBySend(pending);
      } else if (item || decision) {
        if (item) {
          const work = inHand.calling.find(({ asks }) => asks.includes(item.key));
          if (work) inHand.hush(work.key);
          pick(item);
        }
        hold(decision);
        pages.clear();
      }
      if (!matchMedia(beside).matches) raise({ answers: given.length });
    });
    dayPage()?.scrollTo(0, 0);
    if (!keepFocus) title.current?.focus({ preventScroll: true });
  }
  const reach = (item?: Waiting) => () => toRequest(item);

  /** The daemon has the answer: what waits next takes the place, and the answer goes on in the conversation. */
  function confirm(receipt: Receipt, draft: Draft | undefined, sent: boolean) {
    const focused = document.activeElement;
    const opening = title.current?.closest('[data-part=opening], [data-part=top]');
    const asked = opening?.querySelector('[data-part=lead]');
    /** On one page the owner can read something else by the time the answer is there: the page stays with them. */
    const there = !asked || isRead(asked);
    const mine = day && (!!opening?.contains(focused) ||
      (there && (!focused || [document.body, main.current, dayPage()].some((el) => el === focused))));
    const ids = [receipt.id, ...predecessors(draft?.detail), ...(draft?.detail.questions ?? []).map(({ id }) => id)];
    if (sent) moved.act();
    flushSync(() => {
      add(receipt, draft);
      setCommitted((all) => [...new Set([...all, ...ids])]);
      hold(undefined);
    });
    if (day && there && mine) dayPage()?.scrollTo(0, 0);
    if (mine) title.current?.focus({ preventScroll: true });
  }

  const canMessage = !props.disabled && !board.paused && isDesktopMessageAvailable(d) && conversationAvailable !== false;
  const discussion = d.dialogue ? { open: talkAbout, label: canMessage ? 'En parler à Fleet' : 'Préparer un brouillon' } : undefined;

  function talkAbout(ref: ChatReference) {
    const cur = shown.current;
    const hasBeside = isSheet(cur);
    if (!hasBeside) go('day', false, true);
    if (!matchMedia(beside).matches) setExchange(true);
    writeToChief();
    setChatRef(ref);
  }

  function selectDecisionById(id: string, detail?: Detail) {
    const found = waits.find((one) => one.question?.id === id && one.question.actionable);
    if (detail) toRequest(found, { id, text: detail.title ?? detail.questions[0]?.text ?? 'Décision', kind: 'requested', detail });
    else if (found) toRequest(found);
  }

  function decideExactly(detail: Detail) {
    countOpened((n) => n + 1);
    selectDecisionById(detail.id, detail);
  }

  function search() {
    // The palette lists what the spaces have loaded, once, when it opens.
    if (!complete) flushSync(() => setComplete(true));
    setDialog('search');
  }

  /** Full-window agent and list pages. Returns where the page is opened from: closing leads back there. */
  function toPages(searched = false, work = shown.current === 'agent' ? shownTab.current : undefined): Stand | undefined {
    const from: Stand = {
      space: shown.current,
      tab: shownTab.current,
      ...(shown.current === 'project' && { project: shownProject.current }),
      ...(shown.current === 'finished' && { finished: finishedProject }),
      ...(exchangeRef.current && { exchange: true }),
    };
    go('agent', from.space === 'agent' ? deferred : searched, true, work);
    setDialog(undefined);
    if (from.space === 'agent') return undefined;
    setTrail(behind);
    return from;
  }
  /** Takes in hand the work that these tell, on one of its pages. One that was closed starts anew: nothing takes that back any more. */
  function take(refs: Pick<Work, 'order' | 'thread' | 'pr'>, page: Page, name: string) {
    const work = { ...refs, ...same(inHand.works, refs) };
    if (shut && same([shut], work)) {
      /** A hidden view defers its drawing. Finish it without this page before taking the same work again. */
      flushSync(() => {
        undo.end();
        finish((n) => n + 1);
      });
    }
    return inHand.take({ name: same(inHand.tabs, refs)?.name ?? name, ...work, page });
  }
  /**
   * A link that names a step leads there, wherever its owner left the order. Going there first draws what is still being
   * drawn: the order is told after, so that it comes with its page on screen.
   */
  function openOrder(to: Aim, name = to.id, linked = false) {
    const work = take({ order: to.id }, { to: 'order' }, name);
    go('order', false, true, work, linked);
    setLed(to);
  }
  /** One that could be answered here is told lost in its own place, with its draft. */
  const answerable = (question: Waiting['question']) =>
    !!question?.id && question.actionable && d.decisions && !committed.includes(question.id);
  /** Every work of the day opens the page that this window has of it: the one of its tab, where its owner left it. */
  function openWork(work: Work, searched = false) {
    const { leads } = work;
    const held = leads.to === 'request' ? undefined : same(inHand.tabs, work);
    const subSheet = space === 'back' || space === 'evening' || space === 'finished' || space === 'project' || space === 'outage';
    if (held && !(searched && (leads.to === 'pull' || leads.to === 'agent')))
      openTab(held.id, {
        space,
        tab,
        ...(space === 'project' && { project: projectName }),
        ...(space === 'finished' && { finished: finishedProject }),
        ...(exchangeRef.current && { exchange: true }),
      });
    else if (leads.to === 'order') openOrder({ id: leads.id }, undefined, subSheet);
    else if (leads.to === 'agent') inspectAgent({ exactRef: leads.ref }, searched);
    else if (leads.to === 'pull') follow({ space: leads.space, target: leads.target }, work, subSheet);
    else {
      const { item } = leads;
      const quiet = searched && !item.question && unchecked;
      if (waits.some(({ key }) => key === item.key) || answerable(item.question)) return toRequest(item, undefined, quiet, space === 'machine');
      // It left while a hand held its row: nothing takes its place.
      toAnswer(quiet, space === 'machine');
      setAbsent(item.question ? 'Décision' : 'Vérification');
      title.current?.focus({ preventScroll: true });
    }
  }
  /** Its place along the top, up to the ninth: the key that goes there opens what its card does. */
  function figureOf(work: Mine) {
    const place = inHand.tabs.findIndex(({ id }) => id === same(inHand.tabs, work)?.id) + 1;
    return place > 0 && place < 10 ? place : undefined;
  }
  function openCall(work: Mine) {
    inHand.hush(work.key);
    openWork(work);
  }
  function openList(list: List, searched?: boolean) {
    pages.openList(list, toPages(searched));
  }
  /** A name never selects a particular activity: the list holds the ones that nothing else can open. */
  function inspectAgent({ exactRef: ref }: Pick<ObservedAgent, 'exactRef'>, searched?: boolean, reference?: ChatReference) {
    if (!ref) return openList({ kind: 'every' }, searched);
    const matched = revalidateAgentRef(board, ref, {
      offline: props.disabled,
      target: props.target,
      connection: daemonKey,
    });
    const work = matched ? take({ thread: ref.memberId }, { to: 'agent' }, shortName(ref.memberId, board)) : undefined;
    pages.open(ref, !matched, toPages(searched, work), reference, undefined, searched);
  }
  /**
   * The same from its tab, where its owner left it: closing it leads to the day, whatever came before, or to the page
   * of a machine that opened it. What its agent asks stands beside it, unless an answer is on its way.
   */
  function openTab(id: string, from: Stand & { project?: string } = { space: 'day' }) {
    const wasExchange = exchangeRef.current;
    const held = inHand.find(id);
    if (!held) return;
    const { order, thread = '', name } = held;
    /** A daemon that gives no order has no page for one: its agent tells it. */
    const page = held.page.to === 'order' && !orders ? pageIn(held, 'agent') : held.page;
    const target = page.to === 'pull' ? targetIn(page.space, held) : undefined;
    /** Its page shows, unless its order has taken another pull request since. */
    if (id === inHand.on?.id && target === soughtIn(spaceOf(page))) return;
    const key = placeOf(spaceOf(page), id);
    if (positions.current[key]?.target !== target) positions.current[key] = undefined;
    const was = positions.current[key];
    if (page.to === 'order') {
      go('order', false, true, id);
      setLed(order ? { id: order } : undefined);
    } else if (page.to === 'pull') {
      go(page.space, false, true, id);
      seek(page.space, target);
      if (!was) aim({ space: page.space, target });
    } else {
      const agent = pages.find(thread);
      go('agent', false, true, id);
      if (agent) pages.open(agent, false, from, undefined, was?.focus, true);
      else pages.miss({ id, thread, name }, from);
    }
    const subSheet = from.space === 'back' || from.space === 'evening' || from.space === 'finished' || from.space === 'project' || from.space === 'outage';
    setTrail([
      ...(from.space === 'day' ? [] : [from]),
      ...(page.to === 'agent'
        ? []
        : [{
            space: spaceOf(page),
            tab: id,
            ...(subSheet && { linked: true }),
            ...(wasExchange && spaceOf(page) !== from.space && { exchange: true }),
          }]),
    ]);
  }
  function leaveTab() {
    if (shownTab.current === undefined) return;
    shownTab.current = undefined;
    setTab(undefined);
    setTrail((all) => {
      const last = all.at(-1);
      return [...all.slice(0, -1), { space: shown.current, ...(last?.exchange && { exchange: true }) }];
    });
  }
  /** In a view its owner chooses something else than the work in hand that it showed. */
  function chose() {
    if (shownTab.current === undefined) return;
    keepPlace();
    leaveTab();
  }
  /** The agent goes on. The page of the one that shows leaves with its tab, and its place once nobody can take that back. */
  function closeTab(id: string) {
    const closed = inHand.close(id);
    if (!closed) return;
    const shows = lit === id;
    const from = trail.filter((one) => one.tab !== id).at(-1);
    if (shows) {
      go('day');
      if (space === 'agent') pages.clear();
    } else {
      if (id === tab) leaveTab();
      setTrail((all) => all.filter((one) => one.tab !== id));
    }
    pages.drop(id);
    const work = same(inHand.works, closed.tab);
    undo.offer({
      says: `${closed.tab.name}\u00a0: onglet fermé${work && (work.order || work.thread) && !works.aside.includes(work) ? ', son agent continue' : ''}`,
      back: () => acts.current.reopen(closed, shows, from),
      over() {
        for (const key of Object.keys(positions.current)) if (key.endsWith('/' + id)) positions.current[key] = undefined;
        keepShut((now) => (now === closed.tab ? undefined : now));
      },
    });
    keepShut(closed.tab);
  }
  /** The page that showed shows again. Else nothing moves but the tab, which takes the focus when no page has it. */
  function reopen(closed: Closed, shows: boolean, from?: Stand) {
    const at = document.activeElement;
    const free = at === document.body || at?.closest('[data-part=in-hand], [data-part=thumb], [data-part=undo]');
    let id = closed.tab.id;
    flushSync(() => {
      keepShut(undefined);
      id = inHand.restore(closed);
      if (shows) openTab(id, from);
    });
    if (listed || (free && !shows)) [...document.querySelectorAll<HTMLElement>(`[data-tab="${CSS.escape(id)}"]`)].at(-1)?.focus();
  }
  /** The owner takes back a decision that was made for them: a draft opens for who can hear it, and nothing leaves. */
  function correct(item: DecidedItem, origin?: Reading) {
    const { agent, reference } = takeBack(item, roster.items, d, origin ?? board);
    if (agent) inspectAgent(agent, false, reference);
    else talkAbout(reference);
  }
  function closePage(kind = pages.top) {
    let returned = false;
    pages.close(kind, (from) => {
      if (!from) return;
      returned = true;
      const back =
        from.space === 'day' || behind.some((one) => one.space === from.space && one.tab === from.tab && one.project === from.project)
          ? from
          : (behind.at(-1) ?? { space: 'day' as const });
      const closed = kind === 'subject' ? shownTab.current : undefined;
      if (back.space === 'project' && back.project !== undefined) setProjectName(back.project);
      if (back.space === 'finished' && back.finished !== undefined) setFinishedProject(back.finished);
      go(back.space, deferred, true, back.tab, false, back.project);
      if (closed) positions.current[placeOf('agent', closed)] = undefined;
      if (back.exchange && isSheet(back.space)) setExchange(true);
    });
    if (!returned && kind === 'subject') leaveTab();
  }
  function stepBack() {
    if (space === 'agent' && pages.opened) closePage();
    else {
      const leaving = behind.at(-1);
      const prev = behind.at(-2) ?? { space: 'day' as const };
      const { space: to, tab: next, project: prevProject, finished: prevFinished } = prev;
      const kept = to === 'agent' && pages.leads;
      go(to, false, true, next, kept, prevProject);
      /** After the move, which can draw at once what is still on its way: drawn there, it would come before the move is known, and nothing would take the focus. */
      if (to === 'project' && prevProject !== undefined) setProjectName(prevProject);
      if (to === 'finished' && prevFinished !== undefined) setFinishedProject(prevFinished);
      if (leaving?.exchange && isSheet(to)) setExchange(true);
      if (to === 'order') setLed((was) => (was?.starts && was !== begun && was.id === inHand.find(next)?.order ? was : undefined));
      setTrail(kept ? behind.slice(0, -2) : behind.slice(0, -1));
    }
  }
  const backTarget: BackTarget = (() => {
    if (space === 'agent' && pages.opened) {
      const from = pages.from;
      if (from) {
        const back =
          from.space === 'day' || behind.some((one) => one.space === from.space && one.tab === from.tab)
            ? from
            : (behind.at(-1) ?? { space: 'day' as const });
        return {
          kind: 'space',
          space: back.space,
          tab: back.tab,
          order: back.space === 'order' ? inHand.find(back.tab)?.order : undefined,
          exchange: !!(back.exchange && isSheet(back.space) && !sided && d.dialogue),
        };
      }
      if (pages.top === 'subject' && pages.list) return { kind: 'side', list: true };
      if (pages.top === 'list' && pages.subjectKey) return { kind: 'side', subject: pages.subjectKey };
      return { kind: 'space', space: 'day' };
    }
    const leaving = behind.at(-1);
    const { space: to, tab: next } = behind.at(-2) ?? { space: 'day' as const };
    if (to === 'agent' && pages.leads) {
      return {
        kind: 'side',
        subject: pages.top === 'subject' ? pages.subjectKey : undefined,
        list: pages.top === 'list',
      };
    }
    return {
      kind: 'space',
      space: to,
      tab: next,
      order: to === 'order' ? inHand.find(next)?.order : undefined,
      exchange: !!(leaving?.exchange && isSheet(to) && !sided && d.dialogue),
    };
  })();
  const exchangeBehind =
    (space === 'agent' && pages.fromExchange) ||
    (keepSheets && space === 'order' && backTarget.kind === 'space' && !!backTarget.exchange);
  /** Behind sheet already kept laid out behind another space on Android so gesture start does zero layout work. */
  const warmSheet: 'day' | 'settled' | undefined =
    keepSheets &&
    !sheet &&
    !exchangeOpen &&
    !exchangeBehind &&
    backTarget.kind === 'space' &&
    !backTarget.exchange &&
    (backTarget.space === 'day' || backTarget.space === 'settled') &&
    seenSheets.current.has(backTarget.space)
      ? backTarget.space
      : undefined;
  /** Whether the warm day behind also keeps `#main-pane` warm as the bottom/side Chief strip, or only `#day-pane` behind `#main-pane`. */
  const warmKind: 'strip' | 'pane' | undefined = warmSheet
    ? space === 'order' || (space === 'agent' && pages.opened)
      ? 'strip'
      : 'pane'
    : undefined;
  const mainHidden = warmKind === 'strip' || (!home && exchangeBehind);

  const pageGesture: BackGesture = {
    kind: 'page',
    peek: () => ({
      open() {
        // Wide windows (>= 1200 px) do not slide pages under the finger (M3).
        if (roomy) return null;
        const split = main.current?.closest<HTMLElement>('[data-part=split]');
        const mainPane = main.current?.parentElement;
        if (!split || !mainPane) return null;

        const target = backTarget;

        /** Same-container transitions inside `#day-pane`: only show a behind sheet already warm. */
        if (sheet && target.kind === 'space' && isSheet(target.space) && !target.exchange && target.space !== space) {
          if (!daySlot) return null;
          const front = dayPage(space);
          if (!front) return null;
          const alreadyWarm = keepSheets && (target.space === 'day' || target.space === 'settled') && seenSheets.current.has(target.space);
          if (!alreadyWarm) return { container: daySlot, front, under: null };
          if (target.space === 'day' && request && stands) flushSync(() => daySnapshot.set(true));
          const under = dayPage(target.space);
          if (!under || under === front) {
            if (daySnapshot.get()) flushSync(() => daySnapshot.set(false));
            return { container: daySlot, front, under: null };
          }
          const wantedTop = positions.current[target.space]?.top ?? 0;
          if (Math.abs(under.scrollTop - wantedTop) > 1) under.scrollTop = wantedTop;
          return { container: daySlot, front, under };
        }
        /** Order -> Order inside `#order-pane`: never build hidden order sheets at gesture start; slide over plain ground. */
        if (space === 'order' && target.kind === 'space' && target.space === 'order') {
          if (!orderSlot) return null;
          const currentOrder = inHand.on?.order;
          if (!currentOrder || target.order === currentOrder) return null;
          const front = orderSlot.querySelector<HTMLElement>(`[data-sheet-id="${CSS.escape(currentOrder)}"]`);
          if (!front) return null;
          return { container: orderSlot, front, under: null };
        }

        // Identify the leaving layer across `[data-part=split]`.
        const front =
          space === 'agent' && pages.opened
            ? paneSlot?.querySelector<HTMLElement>(':scope > aside:not([hidden])') ?? null
            : space === 'order' && !awaitingStart
              ? orderSlot
              : sheet
                ? daySlot
                : mainPane;
        if (!front) return null;

        // Already-mounted list or subject (`#side-pane > aside`) behind the active page on narrow screens.
        if (target.kind === 'side' && space === 'agent' && paneSlot) {
          const under = target.list
            ? paneSlot.querySelector<HTMLElement>(':scope > aside[data-list]')
            : target.subject
              ? paneSlot.querySelector<HTMLElement>(`:scope > aside[data-page-key="${CSS.escape(target.subject)}"]`)
              : null;
          if (under && under !== front) return { container: split, front, under, side: true };
        }

        // Two views sharing `#main-pane`'s single `<main>` scroller stay calm during drag.
        if (
          front === mainPane &&
          target.kind === 'space' &&
          (target.exchange || target.space === 'personal' || target.space === 'reviews')
        ) {
          return null;
        }

        // Warm `#day-pane` (`day` or `settled`) already laid out behind the active pane.
        if (target.kind === 'space' && !target.exchange && warmSheet === target.space && daySlot) {
          const page = dayPage(target.space);
          if (page) page.setAttribute('data-peek-shown', '');
          if (target.space === 'day' && request && stands) flushSync(() => daySnapshot.set(true));
          const extra = front !== mainPane && warmKind === 'strip' ? mainPane : undefined;
          return { container: split, front, under: daySlot, extra, day: !!extra };
        }

        // Already-mounted `#main-pane` behind an open page (phone « Échange » behind an agent, order, or « Ce qu’il fait pour toi »).
        if (front !== mainPane && target.kind === 'space' && target.exchange && (exchangeBehind || sheet)) {
          return { container: split, front, under: mainPane, exchange: !!(target.exchange && sheet) };
        }

        // Any other behind page is not warm: slide the leaving page over the plain ground of the window without building it at start.
        return { container: split, front, under: null };
      },
      close() {
        daySlot?.querySelector('[data-peek-shown]')?.removeAttribute('data-peek-shown');
        if (daySnapshot.get()) flushSync(() => daySnapshot.set(false));
      },
    }),
  };
  const barSwipe: BarSwipeSpec = {
    lit: () => lit,
    blocked: () => roomy || modalOpen() || listed || lit === 'apart',
    target(side) {
      const places: ('day' | string)[] = ['day', ...inHand.tabs.map(({ id }) => id)];
      const i = places.indexOf(lit);
      return i >= 0 ? places[i + side] : undefined;
    },
    open(to) {
      const split = main.current?.closest<HTMLElement>('[data-part=split]');
      const mainPane = main.current?.parentElement;
      if (!split || !mainPane || lit === 'apart') return null;

      // Leaving `Aujourd'hui`: move `#day-pane` and `#main-pane` (Chief strip upright or Chief beside) together unless `Échange` covers it.
      if (lit === 'day') {
        if (exchangeOpen) return { container: split, front: mainPane, under: null, close() {} };
        if (!daySlot) return null;
        const held = to ? inHand.find(to) : undefined;
        const dest = held ? (held.page.to === 'order' && !orders ? pageIn(held, 'agent') : held.page) : undefined;
        const keepWarmDay = keepSheets && (dest?.to === 'order' || dest?.to === 'agent');
        const freezeDay =
          keepWarmDay && request && stands
            ? (on: boolean) => {
                if (on) daySnapshot.set(true);
                else if (daySnapshot.get()) daySnapshot.set(false);
              }
            : undefined;
        return { container: split, front: daySlot, frontExtra: mainPane, under: null, fromDay: true, keepWarmDay, freezeDay, close() {} };
      }

      const front =
        space === 'agent' && pages.opened
          ? paneSlot?.querySelector<HTMLElement>(':scope > aside:not([hidden])') ?? null
          : space === 'order' && !awaitingStart
            ? orderSlot
            : mainPane;
      if (!front) return null;

      // Only reveal `Aujourd'hui` behind when it is already kept warm on Android; otherwise slide over plain window ground.
      if (to === 'day' && warmSheet === 'day' && daySlot) {
        const page = dayPage('day');
        if (request && stands) flushSync(() => daySnapshot.set(true));
        const extra = front !== mainPane && warmKind === 'strip' ? mainPane : undefined;
        return {
          container: split,
          front,
          under: daySlot,
          underPage: page,
          extra,
          close() {
            if (daySnapshot.get()) flushSync(() => daySnapshot.set(false));
          },
        };
      }

      return { container: split, front, under: null, close() {} };
    },
    go(to) {
      flushSync(() => bar.open(to, true));
    },
    arrived(to) {
      const mainPane = main.current?.parentElement ?? null;
      if (to === 'day') return [daySlot, mainPane].filter((el): el is HTMLElement => !!el?.isConnected);
      const held = inHand.find(to);
      if (!held) return [];
      const page = held.page.to === 'order' && !orders ? pageIn(held, 'agent') : held.page;
      if (page.to === 'order') return orderSlot?.isConnected ? [orderSlot] : [];
      if (page.to === 'agent') {
        const aside = paneSlot?.querySelector<HTMLElement>(':scope > aside:not([hidden])');
        return aside?.isConnected ? [aside] : [];
      }
      return mainPane?.isConnected ? [mainPane] : [];
    },
  };
  const exchangeGesture: BackGesture = {
    kind: 'page',
    peek: () => ({
      open() {
        if (roomy || !daySlot) return null;
        const split = main.current?.closest<HTMLElement>('[data-part=split]');
        const mainPane = main.current?.parentElement;
        if (!split || !mainPane) return null;
        const page = dayPage(space);
        if (page) page.setAttribute('data-peek-shown', '');
        return { container: split, front: mainPane, under: daySlot };
      },
      close() {
        daySlot?.querySelector('[data-peek-shown]')?.removeAttribute('data-peek-shown');
      },
    }),
  };
  function openExchange() {
    exchangeOpener.current = document.activeElement?.closest('[data-part=open-exchange]')
      ? 'button'
      : (document.activeElement as HTMLElement | null);
    flushSync(() => setExchange(true));
    place.back();
    chiefTitle.current?.focus({ preventScroll: true });
  }
  function closeExchange() {
    flushSync(() => setExchange(false));
    const back =
      exchangeOpener.current === 'button'
        ? main.current?.querySelector<HTMLElement>('[data-part=open-exchange]')
        : exchangeOpener.current;
    exchangeOpener.current = null;
    (takes(back) ? back : dayTitle.current)?.focus({ preventScroll: true });
  }
  useEffect(() => {
    if (!daySlot || !sided || !exchange) return;
    const end = () => setExchange(false);
    daySlot.addEventListener('focusin', end);
    daySlot.addEventListener('pointerdown', end, true);
    return () => {
      daySlot.removeEventListener('focusin', end);
      daySlot.removeEventListener('pointerdown', end, true);
    };
  }, [daySlot, sided, exchange]);
  useBack(behind.length + (space === 'agent' ? pages.count : 0), stepBack, sheeted || personalSheet || listed ? 'page' : false, pageGesture);
  useBack(exchangeOpen, closeExchange, 'sheet', exchangeGesture);
  /** Goes to the field for the Chief. */
  function writeToChief() {
    setRevealComposer(true);
  }
  /** The same from any place, at once. */
  function toField() {
    if (!sheet) flushSync(() => go('day', false, true));
    const box = main.current?.querySelector<HTMLTextAreaElement>('[data-part=composer] textarea');
    if (box) {
      box.focus();
      // With its button, and why nothing can be sent.
      box.closest('[data-part=composer]')?.scrollIntoView({ block: 'nearest' });
    } else if (d.dialogue) setRevealComposer(true);
  }
  /** A link and the menu keep the functions of an earlier drawing. */
  const acts = useRef({ inspectAgent, openList, openOrder, openWork, reopen, toDay, toMachine, toChiefPage, toBack, toEvening, toFinished, toProject, toNewWork, toOutage });
  useLayoutEffect(() => {
    acts.current = { inspectAgent, openList, openOrder, openWork, reopen, toDay, toMachine, toChiefPage, toBack, toEvening, toFinished, toProject, toNewWork, toOutage };
  });
  /** An alert of the phone leads to the day of an app that is already open (`MainActivity.kt`). */
  useEffect(() => {
    const called = () => acts.current.toDay();
    window.addEventListener('fleet:day', called);
    return () => window.removeEventListener('fleet:day', called);
  }, []);
  // A thread named in a reply opens like its observed activity.
  const threadLink = useMemo<ThreadLink>(() => {
    const find = threadLinks(board, { offline: props.disabled, target: props.target, connection: daemonKey });
    return (token) => {
      const [id, asked] = token.split(':');
      const order = openOrders?.find((one) => one.id === id) ?? closedOrders.find((one) => one.id === id);
      if (order) {
        const step = line.find(({ phase }) => phase === asked);
        const name = (order.title || order.slug) + (step ? `, ${step.name}` : '');
        return { open: () => acts.current.openOrder({ id, step: step?.phase }, undefined, true), name };
      }
      const item = find(token);
      if (item) return { open: () => acts.current.inspectAgent(item), subject: item.exactRef ? exactSubjectKey(item.exactRef) : undefined };
      const step = line.find(({ phase }) => phase === asked);
      // An older order is in no list here.
      if (!openOrders || !isOrder(id)) return null;
      return { open: () => acts.current.openOrder({ id, step: step?.phase }, undefined, true), name: id + (step ? `, ${step.name}` : '') };
    };
  }, [board, props.disabled, props.target, daemonKey, openOrders, closedOrders]);

  /** One that starts takes its place, and moves nobody. The list can have it first: what its owner did with it since stays. */
  function begin(id: string, name: string) {
    launch((all) => new Set([...all, id]));
    if (!inHand.met(id)) take({ order: id }, { to: 'order' }, name);
  }
  const drafting = orders && d.lines ? { scope: props, orders: factory, offline: !connection, open: (id: string) => openOrder({ id }), started: begin } : null;

  /** Opens a moved PR on its sheet when this reading still has it. */
  function openMovedPull(pull: MovedPull): (() => void) | undefined {
    const parsed = pullAt(pull.url) ?? (() => {
      const m = /^([^#]+)#(\d+)$/.exec(pull.subject);
      return m ? { repo: m[1], number: Number(m[2]) } : null;
    })();
    if (!parsed) return undefined;
    const personalTarget = pullKey('personal', parsed);
    if (board.prs?.groups?.some((g) => g.items.some((item) => pullKey('personal', item) === personalTarget))) {
      return () => {
        setDialog(undefined);
        follow({ space: 'personal', target: personalTarget });
      };
    }
    const reviewTarget = pullKey('reviews', parsed);
    if (
      board.prs?.requests?.some((item) => pullKey('reviews', item) === reviewTarget) ||
      reviewArchive.items.some(({ group }) => pullKey('reviews', group) === reviewTarget)
    ) {
      return () => {
        setDialog(undefined);
        follow({ space: 'reviews', target: reviewTarget });
      };
    }
    return undefined;
  }

  /** What a name or a number of the Chief's words opens. Null when its agent can no longer open. */
  function reachTold(opens: Opens, origin?: Reading) {
    if (opens.to === 'subject') return threadLink(opens.subject.thread);
    if (opens.to === 'pulls') {
      if (opens.pulls?.length === 1) {
        const direct = openMovedPull(opens.pulls[0]);
        if (direct) return { open: direct };
      }
      return opens.pulls?.length
        ? { open: () => setDialog({ kind: 'pulls', pulls: opens.pulls! }) }
        : { open: () => toDay() };
    }
    if (opens.to === 'decided') return { open: () => openList({ kind: 'decided', decided: opens.decided, board: origin ?? board }) };
    const { title, subjects } = opens;
    const rows = subjects.map(({ id: missionId, thread: id, name, fact }) => {
      const exact = roster.items.filter(
        (one) => one.exactRef?.missionId === missionId && one.exactRef.memberId === id,
      );
      return {
        id,
        key: exact.length === 1 && exact[0].exactRef ? exactSubjectKey(exact[0].exactRef) : undefined,
        name,
        does: fact,
      };
    });
    return { open: () => openList({ kind: 'counted', title, rows }) };
  }

  /** Two agents can have one pull request: `work` says whose it is. */
  function takePull(space: Space, target: string, work: Pick<Work, 'order' | 'thread' | 'pr'> = { pr: target.replace(/^\w+/, 'personal') }) {
    if (space !== 'personal' && space !== 'reviews') return;
    const found = [...(board.prs?.groups?.flatMap(({ items }) => items) ?? []), ...(board.prs?.requests ?? []), ...loaded.current]
      .find((pr) => pullKey(space, pr) === target);
    const { subject = '' } = found?.title ? pullHeading(found.title) : {};
    return take(work, { to: 'pull', space }, subject ? capital(subject) : target.slice(space.length + 1));
  }

  /** Opens a colleague's pull request as a work on the shared sheet. */
  function openReview(pr: { repo: string; number: number }) {
    const target = pullKey('reviews', pr);
    const work = takePull('reviews', target);
    go('reviews', false, true, work);
    setReviewJump((was) => ({ target, seq: (was?.seq ?? 0) + 1 }));
    aim({ space: 'reviews', target });
  }

  /** The pull request that a view was led to last. */
  const soughtIn = (space: Space) => (space === 'reviews' ? reviewJump?.target : space === 'personal' && personalJump ? `personal:${personalJump.pull}` : undefined);
  /** Shows a pull request in its view, whatever was filtered there. */
  function seek(space: Space, target?: string) {
    if (space === 'reviews') setReviewJump((was) => ({ target, seq: (was?.seq ?? 0) + 1 }));
    if (space !== 'personal' || !target) return;
    setPersonalJump((was) => ({ pull: target.slice(space.length + 1), seq: (was?.seq ?? 0) + 1 }));
  }

  /**
   * Only a decision chosen there looks for the receipt of a message that is held back. Beside a page and in Fleet nothing
   * is held back: the conversation looks for it at each of its readings, whatever the owner opens or does not. So a
   * check chosen there changes nothing: it leaves the message held back when it was, and only then.
   */
  const unchecked = !sheet || deferred;

  /** Follow the palette. It only moves the view and the focus. */
  function follow(to: Goal, work?: Work, linked = false) {
    if (to.work) {
      setDialog(undefined);
      openWork(to.work, true);
      return;
    }
    if (to.tool) {
      // The search lists what the menu held when it opened. The tool may have left since.
      const tool = offered.find((tool) => tool.label === to.tool && !tool.disabled);
      setAbsent(tool ? undefined : to.tool);
      // The focus is back where it was before the search: what the tool opens returns it there.
      flushSync(() => setDialog(undefined));
      if (tool) queueMicrotask(tool.open);
      return;
    }
    if (to.agentRef || to.agentsSection) {
      inspectAgent({ exactRef: to.agentRef ?? null }, true);
      return;
    }

    const quiet = !to.question && unchecked;
    /** What the search led to has left the reading: nothing takes its place. */
    const miss = (what: string) => {
      setDialog(undefined);
      toAnswer(quiet);
      setAbsent(what);
    };
    if (to.accessList) {
      const scope = to.accessList;
      if (checks && !props.disabled && scope.target === props.target && scope.connection === daemonKey &&
          scope.epoch === d.feed.cursor.epoch) {
        toMachine({ part: 'access' }, true);
      } else miss('Vérification');
      return;
    }
    if (to.verification) {
      const v = to.verification;
      const sameScope = v.target === props.target && v.epoch === board.desktop.feed.cursor.epoch;
      const item = waits.find(({ key }) => key === v.key);
      if (sameScope && (v.key ? item : omitted.total)) toRequest(item, undefined, quiet);
      else miss('Vérification');
      return;
    }
    if (to.question) {
      const { question } = to;
      const { id } = question;
      const found = waits.find((one) => one.question && (id ? one.question.id === id : one.question === question));
      if (found) toRequest(found);
      else if (answerable(question)) {
        toRequest(waitingList({ questionEntries: [{ key: questionKey(question), question }], verifications: [] }, board)[0]);
      } else miss('Décision');
      return;
    }

    if (to.project !== undefined) {
      setDialog(undefined);
      if (orders && d.lines && (to.project === '' ? !!studied : projectNames.includes(to.project))) {
        toProject(to.project, shown.current !== 'day', true);
      } else miss('Projet');
      return;
    }

    if (to.target === 'alert-settings') {
      setDialog(undefined);
      if (d.dialogue && !props.disabled) toChiefPage(true, 'alerts');
      else setAbsent('Réglage des alertes');
      return;
    }

    const dest: Space = (to.space === 'personal' || to.space === 'reviews') && !to.target ? 'day' : to.space;
    go(dest, dest === 'day', true, to.target && takePull(dest, to.target, work), linked);
    setDialog(undefined);
    seek(dest, to.target);
    aim({ ...to, space: dest });
  }

  useLayoutEffect(() => {
    shown.current = space;
    announce(space === 'agent' && pages.listTitle ? pages.listTitle : spaces[space]);
    if (daySlot) {
      const hidden = !sheet || exchangeOpen;
      daySlot.inert = hidden;
      if (hidden) daySlot.setAttribute('aria-hidden', 'true');
      else daySlot.removeAttribute('aria-hidden');
    }
    return () => {
      if (daySlot) {
        daySlot.inert = false;
        daySlot.removeAttribute('aria-hidden');
      }
    };
  }, [space, pages.listTitle, sheet, exchangeOpen, daySlot, announce]);
  /** Make the entire warm `#main-pane` (including `<main tabIndex={0}>`) inert and hidden from assistive tech while behind another space (M1). */
  useLayoutEffect(() => {
    const mainPane = main.current?.parentElement;
    if (!mainPane) return;
    mainPane.inert = mainHidden;
    if (mainHidden) mainPane.setAttribute('aria-hidden', 'true');
    else mainPane.removeAttribute('aria-hidden');
    return () => {
      mainPane.inert = false;
      mainPane.removeAttribute('aria-hidden');
    };
  }, [mainHidden, main]);
  useLayoutEffect(() => void (shownTab.current = tab), [tab]);
  useLayoutEffect(() => void (shownProject.current = projectName), [projectName]);
  useLayoutEffect(() => {
    settling.current = unsettled;
  }, [unsettled]);
  /** Keeps `consumeBackScroll()` across both the immediate and settled layout effects of one arrival. */
  const backScroll = useRef(false);
  useLayoutEffect(() => {
    if (!move.current || !main.current) return;
    if (consumeBackScroll()) backScroll.current = true;
    const fromBack = backScroll.current;
    // What the space draws once settled can move the reading position. It is
    // placed again, unless the reader has moved in between.
    const at = landed.current;
    const focus = document.activeElement;
    const page = (sheet && dayPage()) || main.current;
    if (!at || (at.focus === focus && at.top === page.scrollTop)) {
      const was = positions.current[placeOf(space, tab, space === 'project' ? projectName : undefined)];
      const work = tab && !sheet && space !== 'agent' ? pageOf(space) : undefined;
      if (space === 'order') {
        if (!awaitingStart) {
          const target = work ?? orderSlot?.querySelector<HTMLElement>('[data-part=sheet]');
          if (target) toOrder(target);
        }
      } else if (space !== 'agent' && !sheet) {
        restore(main.current, work && was?.left ? { ...was, focus: comeBack(work, was.left) } : was);
      } else if (sheet) {
        const anew = late.current.has(space);
        if (!at || at.mainTop === main.current.scrollTop) {
          if (anew) place.start();
          else place.back();
        }
        const left = anew ? undefined : was;
        /** The day, project and Chief pages are drawn again each time: their rows are other elements. */
        const row = left?.focus?.closest<HTMLElement>('[data-work]')?.dataset.work;
        const settledRow = !row && left?.focus?.closest<HTMLElement>('[data-decided]')?.dataset.decided;
        const projectLink = !row && !settledRow && left?.focus?.closest<HTMLElement>('[data-project-link]')?.dataset.projectLink;
        const pick = left?.focus?.hasAttribute('data-act') ? '[data-act]' : left?.focus?.hasAttribute('data-title') ? '[data-title]' : 'button';
        const last = row
          ? (page.querySelector<HTMLElement>(`[data-work="${CSS.escape(row)}"] ${pick}`) ??
            page.querySelector<HTMLElement>(`[data-work="${CSS.escape(row)}"] button`))
          : settledRow
            ? page.querySelector<HTMLElement>(`[data-decided="${CSS.escape(settledRow)}"] button`)
            : projectLink
              ? page.querySelector<HTMLElement>(`[data-project-link="${CSS.escape(projectLink)}"]`)
              : left?.focus;
        const shows = last && takes(last) && (page.contains(last) || (sided && main.current.contains(last))) ? last : undefined;
        // Meanwhile the row can have moved, or left: the title then takes the focus.
        page.scrollTo(0, (row || settledRow) && !shows ? 0 : (left?.top ?? 0));
        if ((row || settledRow || projectLink) && !fromBack) shows?.scrollIntoView({ block: 'nearest' });
        if (space !== 'new' && !focus?.closest('main [data-part=composer]')) (shows ?? title.current)?.focus({ preventScroll: true });
      }
    }
    landed.current = settled === space ? null : { focus: document.activeElement, top: page.scrollTop, mainTop: main.current.scrollTop };
    move.current = settled !== space;
    if (!move.current) {
      backScroll.current = false;
      late.current.delete(space);
    }
  }, [space, tab, projectName, settled, main, place, awaitingStart]);
  /** Nothing pinned in the window may move with its page: only what this space shows comes from its side. */
  const came = useRef(space);
  useLayoutEffect(() => {
    const from = came.current;
    came.current = space;
    if (from === space || consumeLeft()) return;
    const split = main.current?.closest('[data-part=split]');
    const places: Space[] = [...all, 'order', 'personal', 'reviews', 'machine', 'settled', 'back', 'evening', 'finished', 'project', 'new', 'outage'];
    arrive(sheet ? daySlot : space === 'order' ? orderSlot : roomy ? split : split?.firstElementChild, places.indexOf(space) > places.indexOf(from));
  }, [space]);
  /** The keys of the answers act as soon as the app opens. */
  useLayoutEffect(() => {
    pointed();
    const at = document.activeElement;
    if (at === document.body || (askedFor && at?.matches('[data-part=machines], main'))) title.current?.focus({ preventScroll: true });
    const press = () => pointed();
    /** Before the control itself, which can keep its key. */
    const type = () => pointed(false);
    document.addEventListener('pointerdown', press, true);
    document.addEventListener('keydown', type, true);
    return () => {
      document.removeEventListener('pointerdown', press, true);
      document.removeEventListener('keydown', type, true);
    };
  }, []);

  // A slow conversation must not reclaim focus after a new interaction.
  useLayoutEffect(() => {
    if (!revealComposer) return;
    const cancel = () => setRevealComposer(false);
    document.addEventListener('focusin', cancel);
    document.addEventListener('pointerdown', cancel, true);
    document.addEventListener('wheel', cancel, { capture: true, passive: true });
    return () => {
      document.removeEventListener('focusin', cancel);
      document.removeEventListener('pointerdown', cancel, true);
      document.removeEventListener('wheel', cancel, true);
    };
  }, [revealComposer]);

  useLayoutEffect(() => {
    if (!goal || !main.current) return;
    aim(undefined);
    const section = main.current.querySelector('[data-part=workspace] > section:not([hidden])');
    const found = goal.target && section?.querySelector<HTMLElement>(`[data-target="${CSS.escape(goal.target)}"]`);
    if (found) {
      let ancestor = found.closest('details');
      while (ancestor) {
        if (!ancestor.open) ancestor.open = true;
        ancestor = ancestor.parentElement?.closest('details') ?? null;
      }
    }
    const row: HTMLElement | null =
      (found && (found.querySelector<HTMLElement>(':scope > :is(summary, h1, h2)') ?? found)) || null;
    if (row) {
      const target = row.matches('[data-part=sheet]') ? row.querySelector<HTMLElement>('h1, [data-part=missing-pull]') ?? row : row;
      if (!target.matches('button, summary') && target.tabIndex < 0) target.tabIndex = -1;
      if (!target.closest('[data-part=sheet]')) target.scrollIntoView({ block: 'center' });
      target.focus({ preventScroll: true });
    } else if (goal.target) {
      /** A pull sheet says it in its place, over what was read of it too, and knows whether this reading is whole. */
      const sheet = section?.querySelector<HTMLElement>('[data-part=sheet]:not([hidden])');
      if (sheet) (sheet.querySelector<HTMLElement>('h1, [data-part=missing-pull]') ?? sheet).focus({ preventScroll: true });
      else {
        if (!section?.querySelector('[data-part=missing-pull]')) setAbsent('Pull request');
        main.current.scrollTop = 0;
        focusTitle();
      }
    } else if (space !== 'order' && !(sheet ? daySlot : main.current)?.contains(document.activeElement)) focusTitle();
  }, [goal, main]);

  /** The page does not move: what was being read stays. A digit from there shows the answer that it picks. */
  const toTitle = () => title.current?.focus({ preventScroll: true });
  /** The page or the column beside the conversation that had the focus last. The browser can take it from a hidden one before this knows. */
  const aside = useRef<Element | null>(null);
  /**
   * What had the focus left. The page that shows in its place takes it: the one under it, or the one that covers it in
   * a narrower window. For a column that has no room any more, the conversation does. What the owner closed gives it
   * back to its opener first.
   */
  useLayoutEffect(() => {
    queueMicrotask(() => {
      const now = document.activeElement;
      const left = aside.current;
      if (!left || (now !== document.body && now?.getClientRects().length)) return;
      const page = (!left.isConnected || left.matches('[hidden]')) && document.querySelector<HTMLElement>('#side-pane > aside:not([hidden]) h2');
      if (page) page.focus({ preventScroll: true });
      else toTitle();
    });
  }, [pages.page, pages.list?.key]);
  const agentAsking =
    space === 'agent'
      ? pages.subjects.find((p) => {
          const q = p.waits?.question;
          if (p.hidden || !answerable(q)) return false;
          if (q!.id && q!.id === asking?.decision && asking.question) return asking.question.options.length > 0;
          return q!.options ? q!.options.length > 0 : true;
        })?.waits
      : undefined;
  useEffect(() => {
    const forget = (e: Event) => {
      if (!(e instanceof KeyboardEvent && e.repeat)) pendingDigit.current = null;
    };
    document.addEventListener('keydown', forget, true);
    document.addEventListener('pointerdown', forget, true);
    return () => {
      document.removeEventListener('keydown', forget, true);
      document.removeEventListener('pointerdown', forget, true);
    };
  }, []);
  useLayoutEffect(() => {
    const want = pendingDigit.current;
    if (!want) return;
    if (!day) {
      if (space !== 'agent') pendingDigit.current = null;
      return;
    }
    if (deciding?.id !== want.id || asking?.decision !== want.id || !keys.current) return;
    pendingDigit.current = null;
    const target = title.current;
    if (!target) return;
    keys.current({
      key: want.key,
      target,
      nativeEvent: { isComposing: false },
      defaultPrevented: false,
      metaKey: false,
      ctrlKey: false,
      altKey: false,
      shiftKey: false,
      repeat: false,
      preventDefault() {},
      stopPropagation() {},
    } as unknown as ReactKeyboardEvent<HTMLElement>);
  }, [space, day, deciding?.id, asking]);

  const steps = useWalk(pages, main);
  /**
   * Escape leaves one thing at a time: the text being written, what is unfolded in the conversation, the page
   * opened last, then the answers. A name that opens is no control of the answers: every key keeps its meaning
   * there. The headline and the question are none either, but the digits stay with the options.
   * The search opens from anywhere: the line of a menu that is off refuses every key but Tab.
   */
  const key = useEffectEvent((e: KeyboardEvent) => {
    if (composing(e) || !(e.target instanceof HTMLElement)) return;
    if (behindModal(e)) return;
    /** On a Mac the same keys write signs, `{` and `«` among them: a field keeps them. */
    const figure = mac() && e.target.matches('input, textarea') ? undefined : placeOfKey(e);
    if (figure !== undefined) {
      const to = figure ? inHand.tabs[figure - 1]?.id : 'day';
      const call = document.querySelector<HTMLElement>(`[data-part=call-open][aria-keyshortcuts="Alt+${figure}"]`);
      if (call) call.click();
      else if (to) flushSync(() => bar.open(to, false));
      e.preventDefault();
      return;
    }
    if (e.altKey) return;
    const key = e.key.toLowerCase();
    if (e.metaKey || e.ctrlKey) {
      if (key === 'k') {
        e.preventDefault();
        search();
      }
      return;
    }
    if (e.defaultPrevented) return;
    const at = e.target;
    if (at.matches('[data-part=opening] :is(h1, h2, h3)') && place.page(e)) {
      e.preventDefault();
      return;
    }
    if (key.length === 1 && !singleKeys()) return;
    const answers = at.closest('[data-part=ask-decision]');
    if (key === 'escape') {
      const fold = at.closest(':is(main, #day-pane) details[open]');
      if (at.matches('[data-part=composer] textarea, [data-part=ask-decision] textarea')) toTitle();
      else if (fold instanceof HTMLDetailsElement) {
        fold.open = false;
        fold.querySelector('summary')?.focus();
      } else if (exchangeOpen) closeExchange();
      else if (space === 'agent' && pages.opened) closePage();
      else if (at.closest('input, textarea, select') && !at.closest('[data-part=ask-decision]')) return;
      else if (behind.at(-1)?.linked) stepBack();
      else if (day) toDay();
      else go('day');
      e.preventDefault();
      return;
    }
    /** A menu that leaves keeps the focus until it is gone, and takes no key any more. */
    if (at.closest('input, select, [role=combobox], [role=listbox], [role=menu]:not([data-closed]), [contenteditable=true]')) return;
    if (space === 'agent' && (key === 'arrowup' || key === 'arrowdown') && !e.shiftKey) {
      if (steps.key(e)) e.preventDefault();
      return;
    }
    if (at.closest('textarea')) return;
    if (!at.closest(named)) {
      if (answers && !at.matches('h2, h3')) return;
      if (/^[1-9]$/.test(key) && day && deciding && staged && (answers || at === title.current)) {
        if (deciding.id && !keys.current) pendingDigit.current = { id: deciding.id, key };
        return;
      }
      if (/^[1-9]$/.test(key) && agentAsking) {
        e.preventDefault();
        const q = agentAsking.question!;
        const optionsCount = ((q.id === asking?.decision && asking?.question) || q).options?.length;
        if (optionsCount === undefined || Number(key) <= optionsCount + 1) {
          pendingDigit.current = { id: q.id!, key };
          toRequest(agentAsking, undefined, false, false, true);
        }
        return;
      }
    }
    const item = e.target.closest<HTMLElement>('[data-item]');
    if (key === '?') setDialog('help');
    else if (spaceAt(key, all, !!d.dialogue)) {
      const to = spaceAt(key, all, !!d.dialogue)!;
      if (to === 'day' && day) toDay();
      else if (to === 'settled') toChiefPage();
      else flushSync(() => go(to, false, false));
    } else if ((key === 'j' || key === 'k') && (space === 'agent' || (sheet && main.current?.contains(at)))) steps.key(e);
    else if (key === 'j' || key === 'k') {
      const root = sheet ? daySlot : space === 'order' ? orderSlot : main.current;
      const items = [...(root?.querySelectorAll<HTMLElement>('[data-item]') ?? [])].filter(
        (el) => el.getClientRects().length && !el.matches(':disabled, details:not([open]) details > summary'),
      );
      const index = item ? items.indexOf(item) : -1;
      const next = index === -1 ? (key === 'j' ? 0 : items.length - 1) : index + (key === 'j' ? 1 : -1);
      items[next]?.focus();
    } else if (key === '/') toField();
    else if (key === 'n' && create) create();
    else if ((key === 'arrowleft' || key === 'arrowright') && !e.shiftKey && !slides(at)) {
      const places = ['day', ...inHand.tabs.map(({ id }) => id), ...(lit === 'apart' ? ['apart'] : [])];
      const to = places[(places.indexOf(lit) + (key === 'arrowleft' ? -1 : 1) + places.length) % places.length];
      flushSync(() => bar.open(to, false));
    } else return;
    e.preventDefault();
  });
  useLayoutEffect(() => {
    const listen = (e: KeyboardEvent) => {
      const taken = e.defaultPrevented;
      key(e);
      if (!taken && e.defaultPrevented) forgetChosen();
    };
    document.addEventListener('keydown', listen);
    return () => document.removeEventListener('keydown', listen);
  }, []);

  useLayoutEffect(() => {
    let held = false;
    // Before the control itself: the focus stays on it when the pointer scrolls it away.
    const show = (e: KeyboardEvent) => {
      held &&= e.repeat;
      if (!(e.target instanceof HTMLElement) || !/^(Enter| )$/.test(e.key)) return;
      /** This key was for the question before the one that has just come. */
      const arriving = '[data-part=ask-decision]:not([data-awake])';
      if (e.key === 'Enter') held ||= !!e.target.closest('[data-part=opening], [data-part=top], [data-step=question]')?.querySelector(arriving);
      else if (e.target.matches('button, input[data-option-input]')) held ||= !!e.target.closest(arriving);
      if (!held) {
        if (e.altKey || e.ctrlKey || e.metaKey || !e.target.matches('button, summary, a, input:not([type=text], [type=search])')) return;
        held = broughtBack(e.target) !== 'visible';
        if (!held) return;
      }
      e.preventDefault();
      e.stopPropagation();
    };
    const scrollers = [main.current, daySlot, document.getElementById('side-pane'), document.getElementById('order-pane')];
    for (const scroller of scrollers) scroller?.addEventListener('keydown', show, true);
    return () => {
      for (const scroller of scrollers) scroller?.removeEventListener('keydown', show, true);
    };
  }, [main]);

  const openQueue = entire && !props.disabled ? () => setDialog('queue') : undefined;
  const openAccess = checks && !props.disabled ? () => toMachine({ part: 'access' }) : undefined;
  const { counts } = omitted;
  /** The windows that hold what this reading leaves out. */
  const leads = [
    { label: 'Toutes les demandes', left: counts.questions + counts.unknown + counts.proposals, open: openQueue },
    { label: 'Voir les agents bloqués', left: counts.blocked, open: openBlockages },
    { label: 'Voir les accès', left: counts.trust, open: openAccess },
  ].filter(({ left }) => left > 0);
  const ways = { next, reach, openAll: () => openList({ kind: 'waits' }) };
  const talk = d.dialogue && first ? () => talkAbout(about(first)) : undefined;
  const advice = asks?.options?.find((o) => o.key === asks.recommended)?.label || asks?.recommendedText;
  const leftOut = greeting.leftOut && (
    <>
      <StatusLabel tone="warning">{greeting.leftOut}</StatusLabel>
      {leads.map(({ label, open }) => open && (
        <Fragment key={label}>
          {' '}
          <Button variant="link" className="mr-2 border-0 p-0 text-foreground" onClick={open}>
            {label}
          </Button>
        </Fragment>
      ))}
      {leads.some(({ open }) => !open) && ' ' + verificationRecourse(props.target)}
    </>
  );
  /** What became of the last answer. The conversation says it too, where it shows. */
  const became = last && handed(last.recipients, board, true).join(' ');
  /** The next question says in two words that the agent has its answer. One that slept is told in a sentence, which keeps its place. */
  const [slept, setSlept] = useState<string>();
  const handedOver = !!last?.recipients.length && last.recipients.every(({ state }) => state === 'delivered');
  if (last && !handedOver && last.operation !== slept) setSlept(last.operation);
  const remitted = !!deciding && handedOver && last.operation !== slept;
  const activeSheetOrder =
    space === 'order' && inHand.on?.order && factory.page
      ? factory.page.open.find(({ id }) => id === inHand.on?.order)
      : undefined;
  const sheetCarriesDay =
    !!deciding &&
    !!activeSheetOrder &&
    sheetQuestionsOf(activeSheetOrder, board, waits, kept).some((one) => one.question?.id === deciding.id);
  const label = lost || asks ? 'À décider' : 'À vérifier';
  /** What the owner is asked. It has one drawing, whichever page shows it: its draft, and what is unfolded in it, go with it. */
  const requestCard = request && (
    <div
      key={cardKey}
      ref={card}
      data-target={(lost ?? asks)?.id && `question:${(lost ?? asks)?.id}`}
      className={inPlace.follows ? 'appear' : undefined}
    >
      {lost ? (
        <LostDecision
          question={lost}
          name={picked?.name}
          whole={picked?.whole}
          thread={picked?.thread}
          headingId={askedId}
          at={board.at}
          readOnly={!!known}
          leftOut={counts.questions > 0}
          openQueue={openQueue}
          saved={lost.id ? draftOf(props, lost.id, props.drafts) : undefined}
          leave={() => {
            pick(undefined);
            toRequest(next[0]);
          }}
          {...ways}
        />
      ) : deciding ? (
        !sheetCarriesDay && (
          <>
            {pending && blockedBySend === pending && (
              <p role="status" className="mt-0 mb-2 text-sm/5">
                Un envoi attend sa confirmation. Vérifie-le avant de changer de décision.
              </p>
            )}
            <Decision
              words={deciding.text || 'Décision'}
              comes={inPlace.follows}
              told={remitted ? 'Réponse remise' : undefined}
              memory={props.drafts}
              scope={props}
              id={deciding.id}
              open={selectDecisionById}
              initialDetail={!pending && held?.kind === 'requested' ? held.detail : undefined}
              onConflict={() => hold({ ...deciding, kind: 'conflict' })}
              onDismiss={() => {
                pick(undefined);
                hold(undefined);
              }}
              onAsk={(question, name) => setAsking({ decision: deciding.id, question, name })}
              onAnswered={confirm}
              headingId={askedId}
              keys={keys}
              idle={!day || exchangeOpen}
              refresh={retry}
              {...ways}
            />
          </>
        )
      ) : first?.check ? (
        <Check
          item={first.check}
          refresh={retry}
          name={first.name}
          whole={first.whole}
          target={props.target}
          headingId={askedId}
          openQueue={openQueue}
          openAccess={openAccess}
          openBlockages={openBlockages}
          talk={talk}
          written={conversationDraft}
          close={() => {
            flushSync(() => pick(undefined));
            title.current?.focus({ preventScroll: true });
          }}
          {...ways}
        />
      ) : asks ? (
        <div data-part="readonly-decision">
          <Asked
            headingId={askedId}
            name={first?.name}
            whole={first?.whole}
            text={asks.text}
            project={asks.project}
            since={asks.createdAt}
            until={asks.deadline}
            at={board.at}
          >
            {advice && <p className={prose}>Recommandation · {advice.split('\n')[0]}</p>}
          </Asked>
          <StatusLabel as="p" tone="warning" className="mt-3 mb-0 text-sm/5">
            Tu ne peux pas y répondre d’ici.
          </StatusLabel>
          <Acts {...ways}>
            {talk && (
              <Button variant={conversationDraft ? 'outline' : 'default'} onClick={talk}>
                M’en parler
              </Button>
            )}
          </Acts>
        </div>
      ) : null}
    </div>
  );
  const sheetOpening = (forSettled: boolean, showClose: boolean) => (
    <Opening
      headline="Le Chief"
      heading={chiefTitle}
      write={d.dialogue ? writeToChief : undefined}
      end={
        <>
          {d.dialogue && !forSettled && (
            <Button variant="link" data-part="open-chief-page" className="ml-auto min-w-0 shrink border-0 p-0 text-right text-muted-foreground phone:min-h-11" onClick={() => toChiefPage()}>
              Ce qu’il fait pour toi
            </Button>
          )}
          {showClose && (
            <Button
              variant="ghost"
              data-part="close-exchange"
              className={d.dialogue && !forSettled ? '-mr-2 px-2 py-1 font-normal -outline-offset-2 phone:min-h-11' : 'ml-auto -mr-2 px-2 py-1 font-normal -outline-offset-2 phone:min-h-11'}
              onClick={closeExchange}
            >
              <X aria-hidden className="size-4" />
              Fermer<span className="sr-only"> l’échange</span>
            </Button>
          )}
        </>
      }
    />
  );
  /** What stops Fleet, over the title of the day or of a machine. */
  const strip = halted && (
    <>
      {halted}
      {stopped.run && <Run {...stopped.run} on={hostOf(props.target)} />}
    </>
  );
  const lacking = orders && factory.failure && (connection || !factory.page) && (
    <StatusLabel as="p" tone="warning">
      {connection && `${factory.failure}. `}
      {factory.page ? `Les ordres de cette page datent ${dated('de', factory.page.at, board.at)}.` : 'Il manque les ordres à cette page.'}
    </StatusLabel>
  );
  const actsEnabled = !!d.lines;
  const ownProjects = actsEnabled && !!factory.page?.projects.length;
  const study = actsEnabled ? factory.page?.study : undefined;
  const studied = study && (ownProjects || study.last || study.unread > 0 || study.improvements.length || study.diagnostics) ? study : undefined;
  const dueReviewItems = dueReviews(factory.page?.study, board.at);
  const projectNames = actsEnabled && factory.page
    ? [...new Set([
        ...factory.page.projects,
        ...factory.page.open.map((one) => one.project),
        ...factory.past.rows.map((one) => one.project),
        ...(study?.improvements.map((one) => one.target) ?? []),
        ...Object.keys(study?.last?.projects ?? {}),
      ])]
    : [];
  const lineProposals = (name: string) => (factory.page?.lessons?.[name] ?? 0) + (factory.page?.blockedLessons?.[name] ?? 0);
  const projectEntries: (ProjectEntry & { count: number; countLabel: string })[] = [
    ...projectNames.map((name) => {
      const proposals = lineProposals(name) + (study?.improvements.filter((one) => one.state === 'open' && one.target === name).length ?? 0);
      const decisions = dueReviewItems.filter((one) => one.target === name).length;
      const { count, label } = badge(proposals, decisions);
      return { id: name, name, count, countLabel: label, detail: label || undefined };
    }),
    ...(!projectNames.length && studied ? [{ id: '', name: 'Analyse des traces', count: 0, countLabel: '', detail: undefined }] : []),
  ];
  const readOnlyDue = !studied && dueReviewItems.length > 0 ? dueReviewItems.map(({ id, title }) => ({ id, title })) : undefined;

  /** Whether a project takes orders is known with them: until then Nouveau travail says that it reads. */
  const order = d.lines && (reading || factory.page?.projects.length) ? () => toNewWork() : undefined;
  const create = order ?? (d.dialogue ? toField : undefined);
  /** One that it held goes on again. Put aside, over or stopped by something else, they say nothing of the command. */
  const recovered =
    !works.outage &&
    !!factory.page?.open.some(({ id, who, suspended }) => heldByOutage.current.ids.includes(id) && who !== 'owner' && typeof suspended !== 'string');
  const n = works.waits.length + (works.outage ? 1 : 0);
  /** What goes on from a work that is over: the first one that waits for its owner, but for itself. */
  const upNext = works.waits.find((work) => inHand.on && !same([inHand.on], work));
  const atLeast = (!!board.prs && board.prs.read < board.prs.total) || reviewRequestsCapped(board) || d.requestsMore > 0;
  const toMe = (n: number, more = false) => (n ? { word: `${more ? 'au moins ' : ''}${n} pour toi`, mine: true } : {});
  const counted = reading
    ? { word: 'lecture…', mine: false }
    : props.disabled
      ? { word: `état ${dated('de', hour, new Date().toISOString())}`, mine: false }
      : { word: greeting.leftOut ? 'relevé incomplet' : 'rien pour toi', mine: false, says: greeting.leftOut ?? undefined, ...toMe(n, atLeast) };
  // Drawn only while it shows: each work has its name there and in the page that it opens.
  const bar = {
    day: { ...counted, calls: inHand.calls },
    hands: inHand.hands,
    apart:
      lit !== 'apart'
        ? undefined
        : space === 'project'
          ? { name: projectName || 'Analyse des traces' }
          : space === 'new'
            ? { name: 'Nouveau travail', word: 'pas encore lancé' }
            : space === 'outage'
              ? { name: 'La commande de Fleet', word: works.outage ? 'En panne' : recovered ? 'Revenue' : undefined, mine: !!works.outage }
              : { name: space === 'machine' ? machines[props.target] : space === 'agent' ? (pages.listTitle ?? spaces.agent) : spaces[space] },
    lit,
    open(id: string, pointer: boolean) {
      pointed(pointer);
      if (id === 'day') go('day', false, false);
      else openTab(id);
    },
    close: closeTab,
    leave: () => go('day'),
    create: space === 'new' ? undefined : create,
  };
  const listedIn = (rows: readonly Work[]) =>
    !inspect ? [] : rows.flatMap((work) => {
      const match = work.pr && /^personal:(.+)#(\d+)$/.exec(work.pr);
      return match ? [{ repo: match[1], number: Number(match[2]) }] : [];
    });
  const ofOrders: WorkActs = {
    scope: props,
    orders: d.lines ? openOrders : undefined,
    offline: !connection,
    acted: factory.act,
    leads: (id) => openOrder({ id }),
  };
  const dayKept = keepSheets && seenSheets.current.has('day');
  const todayNode = (
    <Today
      day={works}
      acts={ofOrders}
      skew={factory.skew}
      offline={!connection}
      reading={reading}
      whole={greeting.complete && (!orders || (!!factory.page && !factory.failure))}
      atLeast={atLeast}
      visit={visit.count}
      unfolded={unfolded}
      heading={day ? dayTitle : undefined}
      shown={day}
      hidden={!day && dayKept}
      tools={thumb && (
        <>
          <Find search={search} />
          <span ref={slot} className="contents" />
        </>
      )}
      keys={keys}
      request={
        request && stands
          ? {
              key: top ?? '',
              headingId: askedId,
              label,
              chosen,
              card: day ? <Stage card={holder} shows={stage} /> : <SnapshotWhen store={daySnapshot} of={holder} />,
            }
          : undefined
      }
      strip={strip}
      notes={
        <>
          {leftOut && <p>{leftOut}</p>}
          {lacking}
          {became && !sided && !remitted && <p>{became}</p>}
          {!d.dialogue && outbox.items.length > 0 && <QueuedMessages queue={outbox} held />}
        </>
      }
      requests={consult && ((rows) => <Requests scope={props} active={day && !result} listed={listedIn(rows)} consult={consult} />)}
      followedReviews={(rows) => (
        <FollowedReviews
          scope={props}
          data={reviewArchive}
          shown={rows}
          unfolded={unfolded}
          open={openReview}
        />
      )}
      open={openWork}
      repair={() => toOutage(true)}
      links={[
        { label: spaces.back, open: () => toBack() },
        { label: spaces.evening, open: () => toEvening() },
        { label: spaces.finished, open: () => toFinished() },
      ]}
      projects={projectEntries.map(({ id, name, count, countLabel }) => ({
        name,
        count,
        countLabel,
        open: () => toProject(id),
      }))}
      dueReviews={readOnlyDue}
      noProjects={orders && !!factory.page && !factory.page.projects.length}
      create={order}
      write={d.dialogue ? writeToChief : undefined}
    />
  );
  const today =
    daySlot &&
    (day || dayKept) &&
    createPortal(
      <Tab active={day} from={from} immediateHide>
        {todayNode}
      </Tab>,
      daySlot,
    );
  const listOf = (part: 'access' | 'blockages', offered: boolean) => ({
    scope: props,
    offered: space === 'machine' && offered,
    connection: space === 'machine' && offered ? connection : null,
    /** A page that comes back by itself, after a restart, reads nothing. */
    asks: askedFor || moves > 0 || wanted.times > 0,
    led: wanted.part === part,
    turn,
    openQueue: wanted.part === part && wanted.queue ? openQueue : undefined,
  });
  const machine =
    space === 'machine' &&
    daySlot &&
    createPortal(
      <Machine
        target={props.target}
        board={board}
        error={props.error}
        freshness={props.freshness}
        day={works}
        agents={roster.items}
        acts={ofOrders}
        skew={factory.skew}
        reading={reading}
        whole={orders ? !!factory.page && !factory.failure : !!(d.dialogue || d.decisions)}
        visit={visit.count}
        unfolded={unfolded}
        heading={dayTitle}
        shown
        strip={!props.error && strip}
        run={stopped?.run && <Run {...stopped.run} on={hostOf(props.target)} />}
        notes={lacking}
        lists={
          <Fragment key={wanted.times}>
            <Blockages {...listOf('blockages', blockages)} />
            <Access {...listOf('access', checks)} />
          </Fragment>
        }
        kept={drafted}
        retry={props.refresh}
        open={(work) => (openBlockages && inTerminal(work) ? openBlockages() : openWork(work))}
        create={order}
        write={d.dialogue ? writeToChief : undefined}
      />,
      daySlot,
    );
  const settledKept = keepSheets && seenSheets.current.has('settled');
  const chiefPageNode = (
    <ChiefPage
      scope={props}
      decided={moved.decided ?? recap.decided}
      decidedBoard={moved.decidedBoard ?? recap.decidedBoard ?? board}
      decidedLate={recap.late}
      decidedError={recap.decidedProblem}
      reloadDecided={recap.reread}
      attention={chiefAttention.data}
      attentionError={chiefAttention.error}
      watchBusy={chiefAttention.busy}
      sending={chiefAttention.sending}
      watchNotice={chiefAttention.notice}
      reloadAttention={() => chiefOps.current?.reload()}
      changeWatch={(input, onWait) => chiefOps.current?.change(input, onWait) ?? Promise.resolve(false)}
      heading={space === 'settled' ? dayTitle : undefined}
      shown={space === 'settled'}
      hidden={space !== 'settled' && settledKept}
      strip={strip}
      takeBack={correct}
      inspect={inspect}
      consult={consult}
      write={writeToChief}
      unfolded={unfolded}
    />
  );
  const chiefPage =
    d.dialogue &&
    daySlot &&
    (space === 'settled' || settledKept) &&
    createPortal(
      <Tab active={space === 'settled'} from={from} immediateHide>
        {chiefPageNode}
      </Tab>,
      daySlot,
    );
  const backPage = space === 'back' && daySlot && createPortal(
    <Back
      day={works}
      orders={factory.page?.open}
      acts={ofOrders}
      skew={factory.skew}
      offline={!connection}
      reading={reading}
      whole={greeting.complete && (!orders || (!!factory.page && !factory.failure))}
      visit={visit.count}
      unfolded={unfolded}
      heading={dayTitle}
      strip={strip}
      notes={
        <>
          {leftOut && <p>{leftOut}</p>}
          {lacking}
        </>
      }
      moved={moved.column}
      movedLate={recap.late}
      movedError={recap.decidedProblem}
      reloadMoved={recap.reread}
      recapSummary={recap.summary}
      decided={moved.decided ?? recap.decided}
      reach={reachTold}
      open={openWork}
      repair={() => toOutage(true)}
      openChiefPage={d.dialogue ? () => toChiefPage() : undefined}
      write={d.dialogue ? writeToChief : undefined}
    />,
    daySlot,
  );
  const eveningPage = space === 'evening' && daySlot && createPortal(
    <Evening
      scope={props}
      day={works}
      acts={ofOrders}
      hasOrders={!!orders}
      ordersLoaded={!!factory.page}
      closed={factory.past.rows}
      hasMoreClosed={!!factory.past.next}
      skew={factory.skew}
      offline={!connection}
      reading={reading}
      whole={greeting.complete && (!orders || (!!factory.page && !factory.failure))}
      visit={visit.count}
      unfolded={unfolded}
      heading={dayTitle}
      strip={strip}
      notes={
        <>
          {leftOut && <p>{leftOut}</p>}
          {lacking}
        </>
      }
      open={openWork}
      openOrder={(id) => openOrder({ id }, undefined, true)}
      repair={() => toOutage(true)}
      openFinished={() => toFinished()}
      write={d.dialogue ? writeToChief : undefined}
    />,
    daySlot,
  );
  const finishedPage = space === 'finished' && daySlot && createPortal(
    <Finished
      hasOrders={orders}
      ordersLoaded={!!factory.page}
      closed={factory.past.rows}
      projects={factory.page?.projects ?? []}
      project={finishedProject}
      setProject={setFinishedProject}
      hasMore={!!factory.past.next}
      loadingMore={factory.busy}
      moreError={factory.moreFailure}
      loadMore={factory.more}
      aside={works.aside}
      offline={!connection}
      reading={reading}
      visit={visit.count}
      heading={dayTitle}
      strip={strip}
      notes={lacking}
      openOrder={(id) => openOrder({ id }, undefined, true)}
      openWork={openWork}
      write={d.dialogue ? writeToChief : undefined}
    />,
    daySlot,
  );
  const labelOfStand = (stand?: Stand & { project?: string }) =>
    !stand || stand.space === 'day'
      ? spaces.day
      : stand.space === 'project'
        ? (stand.project || 'Analyse des traces')
        : stand.space === 'machine'
          ? machines[props.target]
          : stand.space === 'order'
            ? (inHand.find(stand.tab)?.name ?? spaces.order)
            : spaces[stand.space];
  const projectOfStand = (stand?: Stand & { project?: string }) => (stand?.space === 'project' ? stand.project : undefined);
  const members = d.missions.flatMap((mission) => mission.members);
  const memberOfOrder = (one: OrderRow): Member | undefined => {
    const id = one.threadId ?? threadOf(`${one.project}/${one.slug}`, d.missions) ?? undefined;
    return id ? members.find((member) => member.id === id) : undefined;
  };
  const byOfOrder = (one: OrderRow) => {
    const harness = memberOfOrder(one)?.pane?.harness;
    return harness ? providerLabel(harness) : 'Son agent';
  };
  const staleOrders = !connection && factory.page ? (
    <StatusLabel as="p" tone="warning">
      Hors connexion. Les ordres de cette page datent {dated('de', factory.page.at, board.at)}.
    </StatusLabel>
  ) : lacking;
  const rankedOpen = ranked(factory.page?.open ?? []);
  if (!actsEnabled && visitedProjects.length) setVisitedProjects([]);
  if (space === 'project' && projectName !== undefined && actsEnabled && !visitedProjects.includes(projectName))
    setVisitedProjects([...visitedProjects, projectName]);
  const projectPageNode = visitedProjects.length > 0 && actsEnabled && daySlot && createPortal(
    <>
      {visitedProjects.map((name) => {
        const active = space === 'project' && name === projectName;
        return (
          <Activity key={name} mode={active ? 'visible' : 'hidden'}>
            <Project
              project={name}
              active={active}
              scope={props}
              offline={!connection}
              now={board.at}
              acted={factory.act}
              agent={(thread) => (thread && threadLink(thread)?.open) || undefined}
              learning={factory.page?.learning === true}
              started={(id, orderName) => begin(id, orderName)}
              going={improving.map(({ one }) => one.id)}
              opens={(id, knownOrder) =>
                knownOrder || [...rankedOpen, ...factory.past.rows].some((one) => one.id === id)
                  ? () => openOrder({ id }, undefined, true)
                  : undefined
              }
              study={studied}
              open={rankedOpen.filter((one) => one.project === name)}
              closed={factory.past.rows.filter((one) => one.project === name)}
              heading={active ? dayTitle : undefined}
              strip={strip}
              back={stepBack}
              backLabel={active ? labelOfStand(behind.at(-2)) : 'Aujourd’hui'}
              more={factory.past.next || factory.past.rows.some((one) => one.project === name) ? () => toFinished(false, name) : undefined}
              by={byOfOrder}
              member={memberOfOrder}
            >
              {staleOrders}
            </Project>
          </Activity>
        );
      })}
    </>,
    daySlot,
  );
  const newWorkPageNode = space === 'new' && daySlot && createPortal(
    <section
      data-part="new-work-page"
      data-sheet-page=""
      aria-label="Nouveau travail"
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
    >
      {strip && <div data-part="strip">{strip}</div>}
      {!factory.page && !factory.failure ? (
        <p className="my-6 text-muted-foreground">Lecture des ordres…</p>
      ) : factory.page ? (
        <NewWork
          scope={props}
          projects={factory.page.projects}
          expects={!!factory.page.expectations}
          orders={[...factory.page.open, ...factory.past.rows]}
          offline={!connection}
          aim={newAim}
          launch={launchWork}
          show={(id) => openOrder({ id }, undefined, true)}
        />
      ) : (
        lacking
      )}
    </section>,
    daySlot,
  );
  const outagePageNode = space === 'outage' && daySlot && createPortal(
    <OutagePage
      outage={works.outage}
      recovered={recovered}
      target={props.target}
      now={board.at}
      heading={dayTitle}
      strip={strip}
      notes={staleOrders}
      back={stepBack}
      backLabel={labelOfStand(behind.at(-2))}
      openOrder={(one) => openOrder({ id: one.id }, one.title || one.slug, true)}
      write={d.dialogue ? writeToChief : undefined}
    />,
    daySlot,
  );
  const startingOrderNode = awaitingStart && daySlot && createPortal(
    <section
      data-part="starting-order"
      data-sheet-page=""
      aria-label="Ordre"
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
    >
      <p className="appear my-6 text-muted-foreground [animation-delay:300ms] [animation-fill-mode:backwards]">
        {!connection && sheeted ? `L’ordre ${sheeted} sera lu au prochain relevé.` : 'Lecture de l’ordre…'}
      </p>
    </section>,
    daySlot,
  );

  return (
    <ThreadLinks.Provider value={threadLink}>
    <Calling seat={seat} works={inHand.calling} away={typing} figure={figureOf} open={openCall} later={({ key }) => inHand.hush(key)}>
    <div
      data-part="workspace"
      // Read by the columns around it, so that what it shows can take the focus at once.
      data-sheet={alone || undefined}
      data-personal-sheet={personalSheet || undefined}
      data-day={sheet || undefined}
      data-agent={space === 'agent' || undefined}
      data-chief={!!d.dialogue || undefined}
      data-warm-day={warmKind}
      data-exchange={exchangeOpen || undefined}
      onFocus={({ target }) => {
        aside.current = target.closest('#side-pane > aside');
      }}
    >
      {nav &&
        createPortal(
          thumb ? (
            <ThumbTabs {...bar} listed={listed} list={list} undo={undo} swipe={barSwipe} />
          ) : (
            <>
              <Tabs {...bar} letters={letters} />
              <Find search={search} />
            </>
          ),
          nav,
        )}
      {paneSlot?.parentElement && createPortal(<Undo undo={undo} off={listed} />, paneSlot.parentElement)}
      {/* What arrives is said once, politely: the request itself never takes the focus. */}
      <p role="status" data-part="waiting-news" className="sr-only">
        {voice}
      </p>
      <CallRow />
      {noticeSlot && (notice || absent || outage) && createPortal(
        <>
          {outage && (
            <Notice tone="destructive">
              La commande de Fleet ne se lance plus{'\u00a0'}: {ordersOf(outage.held.length).replace(' ', '\u00a0')}{' '}
              {outage.held.length > 1 ? 'l’attendent' : 'l’attend'}.
              <Button variant="outline" onClick={() => toOutage(true)}>
                Voir ce qui bloque
              </Button>
            </Notice>
          )}
          {notice && (
            <Notice>
              Journal réinitialisé · La continuité de lecture est interrompue.
              <Button variant="outline" onClick={() => setNotice(false)}>
                Compris
              </Button>
            </Notice>
          )}
          {absent && (
            <Notice>
              <p className="m-0 text-foreground">
                {absent} · <span>Absent du dernier relevé</span>
              </p>
            </Notice>
          )}
        </>,
        noticeSlot,
      )}
      {result && readable && (
        <ResultDialog
          scope={props}
          pr={{ repo: result.repo, number: result.number }}
          review={!!result.review}
          close={() => openResult(undefined)}
        />
      )}
      {dialog === 'help' && <Help dialogue={!!d.dialogue} orders={orders} close={() => setDialog(undefined)} />}
      {dialog === 'search' && (
        <Palette
          board={board}
          works={works}
          target={props.target}
          connection={daemonKey}
          offline={props.disabled}
          committed={committed}
          loaded={loaded.current}
          tools={offered}
          projects={projectEntries}
          go={follow}
          create={
            order &&
            ((task) => {
              setDialog(undefined);
              seedNewWork(props, task);
              toNewWork();
            })
          }
          close={() => setDialog(undefined)}
        />
      )}
      {dialog === 'queue' && entire && (
        <Queue
          scope={props}
          connection={connection}
          sending={!!pending}
          blocked={blocked}
          trust={trust}
          decide={decideExactly}
          openAccess={checks ? () => toMachine({ part: 'access', queue: true }) : undefined}
          openBlockages={blockages ? () => toMachine({ part: 'blockages', queue: true }) : undefined}
          close={() => setDialog(undefined)}
        />
      )}
      {typeof dialog === 'object' && (
        <PullsDialog
          pulls={dialog.pulls}
          openPull={openMovedPull}
          openDay={() => {
            setDialog(undefined);
            toDay();
          }}
          close={() => setDialog(undefined)}
        />
      )}
      {paneSlot && createPortal(
        <Tab active={space === 'agent'} from={from} immediateHide>
          <Pages
            pages={pages}
            scope={props}
            waits={waits}
            shown={space === 'agent'}
            open={(ref) => inspectAgent({ exactRef: ref })}
            close={closePage}
            reach={reach}
            talk={d.dialogue ? talkAbout : undefined}
            takeBack={d.dialogue ? correct : undefined}
            onSent={moved.act}
            openQueue={openQueue}
            openBlockages={openBlockages}
            stopped={stopped}
            read={retry}
            drop={closeTab}
            search={search}
          />
        </Tab>,
        paneSlot,
      )}
      {today}
      {machine}
      {chiefPage}
      {backPage}
      {eveningPage}
      {finishedPage}
      {projectPageNode}
      {newWorkPageNode}
      {outagePageNode}
      {startingOrderNode}
      {orderSlot && orders && createPortal(
        (complete || space === 'order') && (
          <Tab active={space === 'order'} from={from} immediateHide>
            <OrderSheets
              scope={props}
              connection={connection}
              orders={factory}
              shown={space === 'order'}
              starting={awaitingStart}
              answer={(thread) => {
                const asked = thread && waits.find((one) => one.question && one.thread === thread);
                return asked ? reach(asked) : undefined;
              }}
              question={
                d.decisions
                  ? {
                      of: (order) => sheetQuestionsOf(order, board, waits, kept),
                      waits,
                      committed,
                      leftOut: counts.questions > 0,
                      openQueue,
                      reach,
                      openAll: () => openList({ kind: 'waits' }),
                      memory: props.drafts,
                      open: selectDecisionById,
                      onAnswered: confirm,
                      refresh: retry,
                    }
                  : undefined
              }
              work={(thread) => (thread && threadLink(thread)?.open) || undefined}
              order={inHand.on?.order}
              held={keptTabs.flatMap(({ order }) => order ?? [])}
              aim={led}
              onProject={actsEnabled ? (name) => toProject(name, true) : undefined}
              toOutage={() => toOutage(true)}
              toNew={ownProjects ? () => toNewWork(true) : undefined}
              up={behind.at(-1)?.linked ? stepBack : undefined}
              upLabel={labelOfStand(behind.at(-2))}
              upProject={projectOfStand(behind.at(-2))}
              onward={{
                next: upNext && {
                  key: upNext.key,
                  name: upNext.name,
                  open: () => {
                    /** Open it from the day so that Back cannot return to the tab that just closed. */
                    flushSync(() => closeTab(inHand.on!.id));
                    acts.current.openWork(upNext);
                  },
                },
                drop: () => closeTab(inHand.on!.id),
              }}
              arrived={(page) => {
                if (!move.current && (!elsewhere() || led?.starts)) toOrder(page);
              }}
              loses={lose}
              missing={inHand.on && {
                name: inHand.on.name,
                page: (
                  <Missing
                    scope={props}
                    thread={inHand.on.thread}
                    read={() => {
                      factory.act();
                      return retry();
                    }}
                    drop={() => closeTab(inHand.on!.id)}
                    search={search}
                  />
                ),
              }}
              talk={discussion}
              begins={sheets}
              stayedWithChief={stayWithChief}
              onSent={moved.act}
            />
          </Tab>
        ),
        orderSlot,
      )}
      {d.dialogue && (() => {
        const peekSheet = !exchangeOpen && !exchangeBehind && warmKind === 'strip';
        const showFleet = home || peekSheet || exchangeBehind;
        const exchangeTarget = backTarget.kind === 'space' && !!backTarget.exchange;
        const forSettled = exchangeTarget
          ? backTarget.space === 'settled'
          : space === 'settled' || (!sheet && !exchangeBehind && warmSheet === 'settled');
        const fleetOpening = sheetOpening(forSettled, exchangeOpen || exchangeTarget);
        const stripAlone = ((sheet && !sided) || (peekSheet && !canSide)) && !exchangeOpen && !exchangeBehind;
        return (
          <section hidden={!showFleet} inert={mainHidden || undefined} aria-label="Le Chief" className="flex min-h-[calc(100cqh-var(--over,0px))] flex-col">
            <Tab active={showFleet} from={from}>
              <Drafts.Provider value={drafting}>
                <Conversation
                  key="global"
                  chiefHome
                  active={home && !mainHidden}
                  outbox={outbox}
                  inspect={inspect}
                  consult={consult}
                  scope={props}
                  open={() => go('day')}
                  deferred={deferred}
                  settle={() => defer(false)}
                  place={place}
                  opening={fleetOpening}
                  pinned={(sided && (tall || thumb)) || exchangeOpen || exchangeBehind || (peekSheet && canSide && (tall || thumb))}
                  alone={stripAlone}
                  openExchange={stripAlone ? openExchange : undefined}
                  raised={raised}
                  given={given}
                  onRead={learn}
                  since={moved.here || space === 'back' ? undefined : recap.summary}
                  spoken={moved.spoken && (chiefVisible ? moved.spoken : { ...moved.spoken, drew: () => {} })}
                  reach={reachTold}
                  onSent={() => {
                    moved.act();
                    // Its field stands alone under the day: Échange shows what becomes of a message sent from there, unless its owner has turned to something else since.
                    if (movesRef.current !== moves || !sheet || exchangeOpen || exchangeRef.current || shown.current !== space || !document.activeElement?.matches('body, [data-part=composer] *') || matchMedia(beside).matches) return;
                    flushSync(() => setExchange(true));
                    place.leaves();
                  }}
                  reference={chatRef}
                  onReferenced={() => setChatRef(null)}
                  revealComposer={revealComposer}
                  onRevealed={() => setRevealComposer(false)}
                  onMessageAvailabilityChange={setConversationAvailable}
                  onDraftChange={setConversationDraft}
                  openChiefPage={() => toChiefPage()}
                  onChiefPage={space === 'settled'}
                  onAttention={space === 'settled' ? reportAttention : undefined}
                  chiefOps={chiefOps}
                  stopped={(sheet || peekSheet) && !exchangeOpen && halted ? <></> : halted}
                />
              </Drafts.Provider>
            </Tab>
          </section>
        );
      })()}

      <section hidden={space !== 'personal'} data-pull-space="personal" aria-label={spaces.personal}>
        <Tab active={space === 'personal' && (settled === 'personal' || !complete)} from={from}>
          {(complete || space === 'personal') && (
            <Personal
              visible={settled === 'personal'}
              {...props}
              active={settled === 'personal' && !result}
              jump={personalJump}
              held={keptTabs}
              tab={space === 'personal' ? tab : undefined}
              onReading={readPersonal}
              toDay={toDay}
              drop={tab ? () => closeTab(tab) : undefined}
              inspect={inspect}
              consult={consult}
              talkAbout={discussion}
              onSent={moved.act}
            />
          )}
        </Tab>
      </section>

      <section hidden={space !== 'reviews'} data-pull-space="reviews" aria-label={spaces.reviews}>
        <Tab active={space === 'reviews' && (settled === 'reviews' || !complete)} from={from}>
          {(complete || space === 'reviews') && (
            <Reviews
              visible={settled === 'reviews'}
              {...props}
              active={settled === 'reviews'}
              items={reviewArchive.items}
              jump={reviewJump}
              held={keptTabs}
              tab={space === 'reviews' ? tab : undefined}
              toDay={toDay}
              drop={tab ? () => closeTab(tab) : undefined}
              onReading={readReview}
              talkAbout={discussion}
              onSent={moved.act}
            />
          )}
        </Tab>
      </section>
      {/* After the page that holds it, so that it is in its place when it measures itself. */}
      {(stands || reading) && createPortal(requestCard, holder)}
    </div>
    </Calling>
    </ThreadLinks.Provider>
  );
});
