import { anchorTranscript, rememberTranscriptTop } from './transcriptAnchor';
import { PollClock } from './pollClock';
import { QuestionHeading, questionLabel } from './Titles';
import {
  ArrowDown,
  ArrowUp,
  ChevronRight,
  CircleHelp,
  GitPullRequest,
  ListChecks,
  MessageCircle,
  Search,
  TriangleAlert,
} from 'lucide-react';
import {
  Fragment,
  memo,
  startTransition,
  useCallback,
  useContext,
  useDeferredValue,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from 'react';
import { createPortal, flushSync } from 'react-dom';
import { ChecksMenu } from '#components/checks-menu';
import { DecisionPicker } from '#components/decision-picker';
import { StatusLabel } from '#components/status-label';
import { VerificationsSection } from '#components/verifications';
import { Button } from '#components/ui/button';
import { Kbd } from '#components/ui/kbd';
import { dateLabel, present, queueCueSummary, questionKey, type QuestionEntry } from './board';
import { type Cursor, type Scope, type Space, keyOf, pullKey, shortcuts, spaces } from './desktop';
import { isDesktopMessageAvailable } from './dialogueState';
import { Decision } from './Decision';
import { Help } from './Help';
import { singleKeys, useSingleKeys } from './singleKeys';
import { holdTracking, trackingPlace } from './ReviewTracking';
import { type Detail, type Draft, display, hasDecisionDraft, peek, pendingId } from './decisions';
import { broughtBack, inView } from './inView';
import { behindModal, focusTitle, ReturnFocus } from './modal';
import { Palette, type Goal, type Loaded } from './Palette';
import { Access } from './AccessDialog';
import { AgentPane, AgentsDialog } from './AgentDetail';
import { AgentOverview } from './AgentOverview';
import { blockedThreadLabel, needsActivityCheck, observedAgents, revalidateAgentRef, threadLinks, type AgentExactRef, type ObservedAgent } from './agents';
import { ThreadLinks, type ThreadLink } from './Markdown';
import { Blockages } from './BlockagesDialog';
import { Queue } from './QueueDialog';
import { ResultDialog } from './ResultDialog';
import type { Pull } from './proofs';
import { identity } from './requests';
import { Conversation, type ChatReference } from './Conversation';
import { useChiefQueue } from './ChiefQueue';
import { useReturn } from './Return';
import { Reviews } from './Reviews';
import { isRecent, Personal } from './Work';

/**
 * Keeps native disclosure state and scroll anchors mounted while hidden. A hidden
 * space is redrawn after the visible one when the owner moves, so that it only has
 * to appear when it is asked for. A change of `from` is drawn at once.
 */
function Tab({ active, from, children }: { active: boolean; from: object; children: React.ReactNode }) {
  const later = useDeferredValue(children);
  const drawn = useDeferredValue(from);
  return active || from !== drawn || !later ? children : later;
}

/** A private observation of its own, apart from the queue. */
type Private = 'access' | 'blockages';

type DialogState =
  | 'help'
  | 'search'
  | { kind: 'agents'; filter?: string; activityFilter?: 'blocked' | 'check' }
  | 'queue'
  | Private
  | `${Private}FromQueue`;

type Pane = { ref: AgentExactRef; initialName: string; invalid: boolean };

interface Props extends Scope {
  drafts: Map<string, Draft>;
  main: RefObject<HTMLElement | null>;
  context: RefObject<{ cursor?: Cursor; threads?: string[] }>;
  retry: () => void;
  /** The scroller is announced under the name of the space it shows. */
  announce: (space: string) => void;
  /** Report whether a local conversation or decision draft is preserved. */
  onDraftStateChange?: (hasDraft: boolean) => void;
}

type Position = { top: number; focus?: HTMLElement; anchor?: HTMLElement; offset?: number; tracking?: number };

type ReadingBookmark = {
  scrollTop: number;
  anchor?: HTMLElement;
  turnSeq?: string;
  blockIndex?: number;
  offset?: number;
  returnFocus?: HTMLElement | null;
};

const READABLE_BLOCK_SELECTOR = 'h1, h2, h3, h4, p, li, pre, blockquote, [data-part=web-link]';

function captureReadingBookmark(main: HTMLElement, lastReadingFocus: HTMLElement | null): ReadingBookmark {
  const mainRect = main.getBoundingClientRect();
  const transcript = main.querySelector<HTMLElement>('[data-part=transcript]');
  let anchor: HTMLElement | undefined;
  let turnSeq: string | undefined;
  let blockIndex: number | undefined;

  if (transcript) {
    const turns = [...transcript.querySelectorAll<HTMLElement>('article[data-part=message][data-turn-seq]')];
    const visibleTurns = turns.filter((turn) => {
      const rect = turn.getBoundingClientRect();
      return rect.height > 0 && rect.bottom > mainRect.top + 8 && rect.top < mainRect.bottom - 8;
    });
    for (const turn of visibleTurns) {
      const blocks = [...turn.querySelectorAll<HTMLElement>(READABLE_BLOCK_SELECTOR)].filter(
        (el) => el.getBoundingClientRect().height > 0,
      );
      const exactIndex = blocks.findIndex((el) => {
        const rect = el.getBoundingClientRect();
        return rect.top >= mainRect.top + 4 && rect.top < mainRect.bottom - 16;
      });
      const fallbackIndex =
        exactIndex >= 0
          ? exactIndex
          : blocks.findIndex((el) => el.getBoundingClientRect().bottom > mainRect.top + 8);
      if (fallbackIndex >= 0) {
        anchor = blocks[fallbackIndex];
        turnSeq = turn.dataset.turnSeq;
        blockIndex = fallbackIndex;
        break;
      }
    }
    if (!anchor && visibleTurns[0]) {
      anchor = visibleTurns[0];
      turnSeq = visibleTurns[0].dataset.turnSeq;
    }
  }

  const returnFocus =
    lastReadingFocus &&
    lastReadingFocus.isConnected &&
    main.contains(lastReadingFocus) &&
    !!lastReadingFocus.closest('[data-part=composer], [data-part=transcript]')
      ? lastReadingFocus
      : null;

  return {
    scrollTop: main.scrollTop,
    anchor,
    turnSeq,
    blockIndex,
    offset: anchor ? anchor.getBoundingClientRect().top - mainRect.top : undefined,
    returnFocus,
  };
}

function resolveBookmarkAnchor(main: HTMLElement, bookmark: ReadingBookmark): HTMLElement | undefined {
  if (bookmark.anchor?.isConnected && bookmark.anchor.getClientRects().length > 0) {
    return bookmark.anchor;
  }
  if (!bookmark.turnSeq) return undefined;
  const turn = main.querySelector<HTMLElement>(
    `[data-part=transcript] article[data-part=message][data-turn-seq="${CSS.escape(bookmark.turnSeq)}"]`,
  );
  if (!turn) return undefined;
  if (bookmark.blockIndex !== undefined) {
    const blocks = [...turn.querySelectorAll<HTMLElement>(READABLE_BLOCK_SELECTOR)].filter(
      (el) => el.getBoundingClientRect().height > 0,
    );
    if (blocks[bookmark.blockIndex]) return blocks[bookmark.blockIndex];
  }
  return turn;
}

function remember(main: HTMLElement, focus?: HTMLElement): Position {
  const top = main.getBoundingClientRect().top;
  const bounds = focus?.getBoundingClientRect();
  // The inspector is sticky on wide screens. Its button cannot identify the
  // passage being read when the same inspector moves below the discussion.
  if (focus?.matches('[data-part=pr-discussion], [data-part=pr-result]')) {
    const comments = focus.closest('[data-pull]')?.querySelectorAll<HTMLElement>('[data-part=pr-comment]');
    const bottom = main.getBoundingClientRect().bottom;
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
      if (anchor) return { top: main.scrollTop, focus, anchor, offset: anchor.getBoundingClientRect().top - top };
    }
  }
  const candidates = main.querySelectorAll<HTMLElement>(
    '[data-part=workspace] > :not([hidden]) [data-anchor]',
  );
  const focused = bounds && bounds.bottom > top && bounds.top < main.getBoundingClientRect().bottom;
  const tracking = trackingPlace(main);
  // The focus is often on the row of the list, which stays in sight on its own.
  if (tracking !== undefined && !(focused && focus?.closest('[data-part=review-tracking]'))) {
    return { top: main.scrollTop, focus, tracking };
  }
  const anchor = focused
    ? focus
    : [...candidates].find((el) => el.getBoundingClientRect().bottom > top);
  return { top: main.scrollTop, focus, anchor, offset: anchor && anchor.getBoundingClientRect().top - top };
}

function restore(main: HTMLElement, position?: Position) {
  main.scrollTop = position?.top ?? 0;
  if (position?.tracking !== undefined) holdTracking(main, position.tracking);
  if (position?.anchor?.isConnected && position.offset !== undefined && position.top > 0) {
    main.scrollTop +=
      position.anchor.getBoundingClientRect().top - main.getBoundingClientRect().top - position.offset;
  }
  let element = position?.focus;
  const comment = position?.anchor;
  if (element?.matches('[data-part=pr-discussion], [data-part=pr-result]')) {
    element = element.closest('[data-pull]')?.querySelector<HTMLElement>('[data-part=changed-comment]') ?? element;
  }
  if (element?.isConnected && comment?.isConnected && comment.closest('[data-part=pr-comment]')) {
    const button = element.getBoundingClientRect();
    const text = comment.getBoundingClientRect();
    if (!comment.matches('[data-part=pr-comment]') ||
        Math.max(button.bottom, text.bottom) - Math.min(button.top, text.top) > main.clientHeight - 8) {
      if (comment.tabIndex < 0) comment.tabIndex = -1;
      element = comment;
    }
  }
  const target = element?.isConnected && element.getClientRects().length
    ? element
    : main.querySelector<HTMLElement>('section:not([hidden])[aria-label="Mes PR"] [data-part=missing-pull]') ?? main;
  target.focus({ preventScroll: true });
  if (target !== main) {
    const rect = target.getBoundingClientRect();
    const viewport = main.getBoundingClientRect();
    if (rect.top < viewport.top + 4 || rect.bottom > viewport.bottom - 4) {
      target.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    }
  }
}

const spaceIcons = {
  chief: MessageCircle,
  personal: GitPullRequest,
  reviews: ListChecks,
};

/** What waits on the owner is above or below the part of Fleet that shows. */
function priorityOutOfView(scroller: HTMLElement, fleet: HTMLElement) {
  const primary = fleet.querySelector('[data-part=priority]') ?? fleet.querySelector('[data-part=verifications]');
  if (!primary) return false;
  const view = scroller.getBoundingClientRect();
  const rect = primary.getBoundingClientRect();
  return rect.height > 0 && (rect.bottom <= view.top + 12 || rect.top >= view.bottom - 12);
}

export const Workspace = memo(function Workspace(props: Props) {
  const { board, main, retry, announce, onDraftStateChange } = props;
  const clock = useContext(PollClock);
  const d = board.desktop;
  const outbox = useChiefQueue(props);
  const [space, setSpace] = useState<Space>('chief');
  // A space first appears as it was last drawn, then takes its new role. One that
  // is asked for something in it, like a pull request, takes both at once.
  const drawn = useDeferredValue(space);
  const [direct, setDirect] = useState(true);
  const settled = direct ? space : drawn;
  const [moves, setMoves] = useState(0);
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
  const [pinnedDecision, setPinnedDecision] = useState<
    | { id: string; text: string; kind: 'receipt' | 'conflict' }
    | { id: string; text: string; kind: 'requested'; detail: Detail }
  >();
  const [chatRef, setChatRef] = useState<ChatReference | null>(null);
  const [revealComposer, setRevealComposer] = useState(false);
  const [conversationAvailable, setConversationAvailable] = useState<boolean>();
  const [conversationDraft, setConversationDraft] = useState(false);
  const [priorityOffscreen, setPriorityOffscreen] = useState(false);
  const [readingBookmark, setReadingBookmark] = useState<ReadingBookmark | null>(null);
  const fleetRef = useRef<HTMLElement>(null);
  const lastReadingFocus = useRef<HTMLElement | null>(null);
  function markCommitted(id: string) {
    setCommitted((ids) => (ids.includes(id) ? ids : [...ids, id]));
  }
  const decisionDraft = d.decisions && hasDecisionDraft(props, props.drafts);
  useEffect(() => {
    onDraftStateChange?.(conversationDraft || !!decisionDraft || outbox.items.length > 0);
  }, [conversationDraft, decisionDraft, outbox.items.length, onDraftStateChange]);

  // `review` opens the request panel at once, without waiting for GitHub.
  const [result, openResult] = useState<Pull & { review?: boolean }>();
  const resultPosition = useRef<Position | undefined>(undefined);
  const inspect = d.proofs ? (pr: Pull) => {
    const opener = document.activeElement;
    if (main.current && opener instanceof HTMLElement && opener.matches('[data-part=pr-result]')) {
      const position = remember(main.current, opener);
      if (position.anchor?.closest('[data-part=pr-comment]')) resultPosition.current = position;
    }
    openResult(pr);
  } : undefined;
  useLayoutEffect(() => {
    if (result || !resultPosition.current) return;
    if (main.current) restore(main.current, resultPosition.current);
    resultPosition.current = undefined;
  }, [result, main]);
  const consult = d.reviewRequest ? (pr: Pull) => openResult({ ...pr, review: true }) : undefined;
  const readable = d.proofs || d.reviewRequest;
  useLayoutEffect(() => {
    if (!readable) openResult(undefined);
  }, [readable]);

  const pending = d.decisions ? pendingId(props) : undefined;
  const [dialog, setDialog] = useState<DialogState>();
  const [pane, setPane] = useState<Pane>();
  const paneSlot = document.getElementById('side-pane');
  const entire = !!d.attention;
  useLayoutEffect(() => {
    // Offered again later, the queue waits for a new gesture.
    if (!entire) setDialog((open) => (open === 'queue' ? undefined : open));
  }, [entire]);
  const checks = !!d.access;
  const blockages = !!d.blockages;
  const openBlockages = blockages && !props.disabled ? () => setDialog('blockages') : undefined;
  // Another source or journal replaces this whole workspace, dialogs included.
  const connection = props.disabled ? null : JSON.stringify(board.daemon ?? null);
  const daemonKey = board.daemon ? JSON.stringify(board.daemon) : null;
  const roster = useMemo(() => observedAgents(board, {
    offline: props.disabled, target: props.target, connection: daemonKey,
  }), [board, props.disabled, props.target, daemonKey]);
  const checksNeeded = roster.items.filter(needsActivityCheck);
  const threadsOnly = checksNeeded.every(item => item.statusLabel === blockedThreadLabel);
  const count = checksNeeded.length;
  useLayoutEffect(() => {
    if (!checks) setDialog((open) => (typeof open === 'string' && open.startsWith('access') ? undefined : open));
    if (!blockages) setDialog((open) => (typeof open === 'string' && open.startsWith('blockages') ? undefined : open));
  }, [checks, blockages]);
  const [recent, setRecent] = useState(false);
  const [personalReset, resetPersonal] = useState(0);
  const [reviewJump, setReviewJump] = useState<{ target?: string }>();
  const [personalJump, setPersonalJump] = useState<{ pull: string; seq: number }>();
  const [notice, setNotice] = useState(d.feed.reset);
  const positions = useRef<Partial<Record<Space, Position>>>({});
  const move = useRef(false);
  // The place kept in Reviews belongs to the review that was being read, not its focus.
  const readAnotherReview = useCallback(() => {
    positions.current.reviews = { top: 0, focus: positions.current.reviews?.focus };
    if (main.current) main.current.scrollTop = 0;
  }, [main]);
  const landed = useRef<{ focus: Element | null; top: number }>(null);
  // A space not redrawn yet still holds the actions of an earlier drawing.
  const shown = useRef(space);
  const [picked, pick] = useState<QuestionEntry | undefined>(() =>
    pending ? undefined : present(board).questionEntries[0],
  );
  const loaded = useRef<Loaded[]>([]);
  // What had the focus when the palette opened: the palette owns it from then on.
  const before = useRef<Element>(null);
  const [goal, aim] = useState<Goal>();
  const [alertsVisit, visitAlerts] = useState(0);
  const [blockedBySend, setBlockedBySend] = useState<string>();
  const [absent, setAbsent] = useState<string>();
  // A general conversation reached through the palette checks no pending message by itself.
  const [deferred, defer] = useState(false);
  const { summary } = useReturn(props, space);
  const nav = document.getElementById('spaces');
  const prioritySlot = document.getElementById('fleet-priority');

  const presented = present(board, { committed });
  const {
    attention,
    questions: visibleQuestions,
    questionEntries,
    verifications,
    omitted,
    partial,
  } = presented;
  const pendingExtra = !!pending && !visibleQuestions.some((q) => q.id === pending);
  const queueCue = queueCueSummary(presented, pendingExtra);
  const letters = useSingleKeys();
  const blocked = board.needsYou.blocked.items.length + omitted.counts.blocked;
  const trust = board.needsYou.trust.items.length + omitted.counts.trust;
  // The observation the known needs call for comes first.
  const observations = [
    blockages && { label: 'Agents bloqués', direct: 'Vérifier les blocages', open: () => setDialog('blockages') },
    checks && { label: 'Accès par dépôt', direct: 'Accès par dépôt', open: () => setDialog('access') },
  ].filter((check) => !!check);
  if (trust > 0 && !blocked) observations.reverse();

  const Observation = typeof dialog === 'string' && dialog.startsWith('blockages') ? Blockages : Access;

  // Keep the exact question being read. Another group sharing a member can
  // have different choices, and an omission does not prove a resolution.
  const currentEntry = picked && questionEntries.find(entry => entry.key === picked.key);
  const lost = picked?.question.id && d.decisions && picked.question.actionable &&
    !currentEntry?.question.actionable && !pinnedDecision && !pending && !committed.includes(picked.question.id)
    ? picked.question : undefined;
  const selectedEntry = lost ? undefined : currentEntry ?? questionEntries[0];
  const selectedQuestion = selectedEntry?.question;
  const saved = lost?.id && peek(props, lost.id, props.drafts);
  const alternatives = lost ? questionEntries.filter(entry => entry !== currentEntry) : [];
  const lostHeading = useRef<HTMLHeadingElement>(null);
  const decisionRoot = useRef<HTMLElement | null>(null);
  // Both the editor and its suspended draft can disappear during a poll.
  const editorRef = useCallback((editor: HTMLElement | null) => {
    decisionRoot.current = editor;
    if (!editor) return;
    return () => {
      decisionRoot.current = null;
      const focused = document.activeElement;
      if (!focused || !editor.contains(focused)) return;
      // Wheel scrolling can leave keyboard focus inside a card above the reader.
      const viewport = editor.closest('main')?.getBoundingClientRect();
      const bounds = focused.getBoundingClientRect();
      const visible = viewport && bounds.bottom > viewport.top && bounds.top < viewport.bottom;
      // Snapshot anchoring finishes after layout effects. Respect any newer focus.
      queueMicrotask(() => {
        if (document.activeElement !== document.body) return;
        const heading = decisionRoot.current?.querySelector('h2');
        heading?.focus({ preventScroll: true });
        if (visible) heading?.scrollIntoView({ block: 'nearest' });
      });
    };
  }, []);
  useLayoutEffect(() => {
    if (space === 'chief' && !pending && !pinnedDecision && !lost && selectedEntry?.key !== picked?.key) {
      pick(selectedEntry);
    }
  }, [space, pending, pinnedDecision, lost, selectedEntry, picked]);

  const hasQuestionsOrPending = visibleQuestions.length > 0 || !!pending;
  const hasVerificationsOrOmitted = verifications.length > 0 || omitted.total > 0;
  const waiting = space !== 'chief' && (attention > 0 || !!pending);
  const waitingLabel = hasQuestionsOrPending
    ? hasVerificationsOrOmitted
      ? 'Décisions et vérifications en attente'
      : 'Décisions en attente'
    : 'Vérifications en attente';

  const hasAnotherActionable = visibleQuestions.some((q) => q.actionable && q.id);
  const activeDecision =
    pending && d.decisions
      ? { id: pending, text: selectedQuestion?.id === pending ? selectedQuestion.text : 'Envoi en attente' }
      : pinnedDecision && d.decisions
        ? pinnedDecision
        : selectedQuestion && selectedQuestion.actionable && selectedQuestion.id && d.decisions
          ? { id: selectedQuestion.id, text: selectedQuestion.text }
          : undefined;
  const showReadOnlyCard = !activeDecision && !!selectedQuestion;
  const showingReceipt = !!(
    pinnedDecision?.kind === 'receipt' &&
    activeDecision?.id === pinnedDecision.id &&
    !pending
  );
  const showingPinned = !!(pinnedDecision && activeDecision?.id === pinnedDecision.id && !pending);
  // ADR 0046: at most one filled (variant="default") CTA visible across `main`.
  const hasFilledDecisionCta = !!activeDecision && (!showingReceipt || hasAnotherActionable);

  function go(to: Space, quiet = false, inside = true) {
    defer(quiet);
    setAbsent(undefined);
    setBlockedBySend(undefined);
    const from = shown.current;
    if (to === from) {
      if (inside) setDirect(true);
      return;
    }
    if (!main.current) return;
    // Each space sees every move: one that is left and asked for again before
    // it was redrawn would otherwise not know, and would not read its facts again.
    settle();
    const active = dialog === 'search' ? before.current : document.activeElement;
    const focus =
      active instanceof HTMLElement && main.current.contains(active)
        ? active
        : positions.current[from]?.focus;
    positions.current[from] = remember(main.current, focus);
    if (from === 'chief') {
      setRevealComposer(false);
      visitAlerts(0);
    }
    move.current = true;
    // A space that has been opened stays mounted: leaving it at once must not reset it.
    setComplete(true);
    landed.current = null;
    // The last hour goes by without redrawing the list: rows may have left it.
    setDirect(inside || (recent && to === 'personal'));
    setMoves((n) => n + 1);
    setSpace(to);
  }

  const canMessage = !props.disabled && !board.paused && isDesktopMessageAvailable(d) && conversationAvailable !== false;
  const discussion = d.dialogue ? { open: talkAbout, label: canMessage ? 'En parler à Fleet' : 'Préparer un brouillon' } : undefined;

  function talkAbout(ref: ChatReference) {
    setReadingBookmark(null);
    setRevealComposer(true);
    setChatRef(ref);
    go('chief');
  }

  function selectDecisionById(id: string, detail?: Detail) {
    const found = questionEntries.find((entry) => entry.question.id === id && entry.question.actionable);
    if (detail) {
      const text = detail.title ?? detail.questions[0]?.text ?? 'Décision';
      setPinnedDecision({ id, text, kind: 'requested', detail });
      if (found) pick(found);
    } else if (found) {
      pick(found);
      setPinnedDecision(undefined);
    } else return;
    aim({ space: 'chief', target: 'question:' + id });
  }

  // A decision opened from the queue starts from the exact reading just verified.
  const [opened, countOpened] = useState(0);
  function decideExactly(detail: Detail) {
    setDialog(undefined);
    countOpened((n) => n + 1);
    selectDecisionById(detail.id, detail);
  }

  function search() {
    before.current = document.activeElement;
    // The palette lists what the spaces have loaded, once, when it opens.
    if (!complete) flushSync(() => setComplete(true));
    setDialog('search');
  }

  function inspectAgent(item: Pick<ObservedAgent, 'exactRef' | 'name'>) {
    const ref = item.exactRef;
    if (!ref) {
      // Only narrow the list by text. A name never selects a particular activity.
      setDialog({ kind: 'agents', filter: item.name });
      return;
    }
    const matched = revalidateAgentRef(board, ref, {
      offline: props.disabled,
      target: props.target,
      connection: daemonKey,
    });
    setDialog(undefined);
    setPane({ ref, initialName: ref.agentName, invalid: !matched });
  }
  // A thread named in a reply opens like its observed activity. `inspectAgent` reads the board this lookup was built from.
  const threadLink = useMemo<ThreadLink>(() => {
    const find = threadLinks(board, { offline: props.disabled, target: props.target, connection: daemonKey });
    return (token) => {
      const item = find(token);
      return item ? () => inspectAgent(item) : null;
    };
  }, [board, props.disabled, props.target, daemonKey]);

  /** Follow the palette. It only moves the view and the focus. */
  function reach(to: Goal) {
    if (to.agentRef || to.agentsSection) {
      inspectAgent({ exactRef: to.agentRef ?? null, name: to.agentName ?? '' });
      return;
    }

    let resolved: Goal = to;
    if (to.accessList) {
      const scope = to.accessList;
      if (checks && !props.disabled && scope.target === props.target && scope.connection === daemonKey &&
          scope.epoch === d.feed.cursor.epoch) {
        setDialog('access');
        return;
      }
      resolved = { space: 'chief', target: 'missing:verification' };
    } else if (to.verification) {
      const v = to.verification;
      const sameScope = v.target === props.target && v.epoch === board.desktop.feed.cursor.epoch;
      if (!sameScope) {
        resolved = { space: 'chief', target: 'missing:verification' };
      } else if (v.omitted) {
        resolved =
          omitted.total > 0
            ? { space: 'chief', target: verifications.length > 0 ? 'verifications:more' : 'verifications' }
            : { space: 'chief', target: 'missing:verification' };
      } else {
        const currentIndex = verifications.findIndex(
          (item) => item.kind === v.kind && item.title === v.title && item.detail === v.detail,
        );
        if (currentIndex === -1) {
          resolved = { space: 'chief', target: 'missing:verification' };
        } else if (currentIndex === 0) {
          resolved = { space: 'chief', target: 'verifications' };
        } else {
          resolved = { space: 'chief', target: 'verifications:more' };
        }
      }
    }

    const stayInChief = resolved.space === 'chief' && space === 'chief' && !resolved.question;
    go(resolved.space, stayInChief ? deferred : resolved.space === 'chief' && !resolved.question);
    setDialog(undefined);
    if (resolved.space === 'personal') resetPersonal(n => n + 1);
    if (resolved.space === 'reviews') setReviewJump({ target: resolved.target });
    if (resolved.question) {
      if (pending && resolved.question.id !== pending) {
        setBlockedBySend(pending);
        aim({ space: 'chief', target: 'question:' + pending });
        return;
      }
      setPinnedDecision(undefined);
      const matched =
        questionEntries.find((entry) => entry.question.id && entry.question.id === resolved.question!.id) ?? {
          key: questionKey(resolved.question),
          question: resolved.question,
        };
      pick(matched);
    }
    const pr = board.prs?.groups?.flatMap((g) => g.items).find((x) => pullKey('personal', x) === resolved.target);
    if (pr && !isRecent(pr, clock.read().at)) setRecent(false);
    if (resolved.space === 'personal' && pr) {
      setPersonalJump((prev) => ({ pull: identity(pr), seq: (prev?.seq ?? 0) + 1 }));
    }
    // The conversation can still be loading when the palette closes.
    if (resolved.target === 'alert-settings' && d.dialogue && !props.disabled) {
      visitAlerts(visit => visit + 1);
    } else aim(resolved);
  }

  useEffect(() => {
    const fleet = fleetRef.current;
    if (!fleet) return;
    const onFocusIn = (event: FocusEvent) => {
      const target = event.target;
      if (target instanceof HTMLElement && target.closest('[data-part=composer], [data-part=transcript]')) {
        lastReadingFocus.current = target;
      }
    };
    fleet.addEventListener('focusin', onFocusIn);
    return () => fleet.removeEventListener('focusin', onFocusIn);
  }, []);

  useLayoutEffect(() => {
    const scroller = main.current;
    const fleet = fleetRef.current;
    if (!scroller || !fleet || space !== 'chief') {
      setPriorityOffscreen(false);
      return;
    }
    const measure = () => {
      const off = !!queueCue && priorityOutOfView(scroller, fleet);
      setPriorityOffscreen(off);
      if (off && scroller.scrollTop > 24) {
        const transcript = fleet.querySelector<HTMLElement>('[data-part=transcript]');
        if (transcript && transcript.getBoundingClientRect().top <= scroller.getBoundingClientRect().top + 24) {
          setReadingBookmark(null);
        }
      }
    };
    measure();
    scroller.addEventListener('scroll', measure, { passive: true });
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    observer.observe(fleet);
    return () => {
      scroller.removeEventListener('scroll', measure);
      observer.disconnect();
    };
  }, [
    main,
    space,
    queueCue?.label,
    attention,
    visibleQuestions.length,
    verifications.length,
    omitted.total,
    Boolean(activeDecision),
    showReadOnlyCard,
  ]);

  function jumpToPriority(pointer: boolean) {
    const scroller = main.current;
    const fleet = fleetRef.current;
    if (!scroller || !fleet) return;
    // A detail may have arrived in this frame, before its resize notification.
    const transcript = fleet.querySelector<HTMLElement>('[data-part=transcript]');
    if (transcript) anchorTranscript(transcript, scroller);
    const heading =
      // An answered card keeps its place with the way to the next decision.
      fleet.querySelector<HTMLElement>('[data-part=priority] [data-action=next-decision]') ??
      fleet.querySelector<HTMLElement>(
        '[data-part=priority] [data-part=ask-decision]:not([data-settled]) :is(h1, h2), [data-part=priority] [data-part=readonly-decision] :is(h1, h2), [data-part=verifications] [data-part=verification-lead] h2',
      ) ??
      fleet.querySelector<HTMLElement>('[data-part=priority], [data-part=verifications]');
    // In view already, nothing is left behind to come back to. Measured now: a scroll may not have been handled yet.
    if (priorityOutOfView(scroller, fleet) || (scroller.scrollTop > 0 && heading && !inView(heading))) {
      const bookmark = captureReadingBookmark(scroller, lastReadingFocus.current);
      flushSync(() => {
        setReadingBookmark(bookmark);
        setPriorityOffscreen(false);
      });
    }
    if (pointer) scroller.setAttribute('data-pointer-focus', '');
    else scroller.removeAttribute('data-pointer-focus');
    scroller.scrollTop = 0;
    if (heading) {
      if (heading.tabIndex < 0) heading.tabIndex = -1;
      heading.focus({ preventScroll: true });
      // From the top, what waits may still be below a short window.
      heading.scrollIntoView({ block: 'nearest' });
    } else {
      scroller.focus({ preventScroll: true });
    }
  }

  function returnToReading(pointer: boolean) {
    const scroller = main.current;
    const bookmark = readingBookmark;
    if (!scroller || !bookmark) return;
    const targetEl = resolveBookmarkAnchor(scroller, bookmark);
    flushSync(() => {
      setReadingBookmark(null);
      // Restore the docked composer before returning keyboard focus to it.
      // Waiting for the scroll event can reveal the field at the end of the list.
      setPriorityOffscreen(true);
    });
    if (targetEl && bookmark.offset !== undefined) {
      const currentOffset = targetEl.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
      scroller.scrollTop += currentOffset - bookmark.offset;
    } else {
      scroller.scrollTop = bookmark.scrollTop;
    }
    if (pointer) scroller.setAttribute('data-pointer-focus', '');
    else scroller.removeAttribute('data-pointer-focus');
    // A disclosure may have resized above the bookmark in this very frame.
    // The restored offset already includes it. Do not apply it again on resize.
    const transcript = scroller.querySelector<HTMLElement>('[data-part=transcript]');
    if (transcript) rememberTranscriptTop(transcript, scroller);
    const restoreFocus = bookmark.returnFocus;
    if (restoreFocus && restoreFocus.isConnected && restoreFocus.getClientRects().length > 0) {
      restoreFocus.focus({ preventScroll: true });
    } else if (!pointer && targetEl && targetEl.isConnected) {
      if (targetEl.tabIndex < 0) targetEl.tabIndex = -1;
      targetEl.focus({ preventScroll: true });
    } else {
      scroller.focus({ preventScroll: true });
    }
  }

  useLayoutEffect(() => {
    shown.current = space;
    announce(spaces[space]);
  }, [space, announce]);
  useLayoutEffect(() => {
    settling.current = unsettled;
  }, [unsettled]);
  useLayoutEffect(() => {
    if (!move.current || !main.current) return;
    // What the space draws once settled can move the reading position. It is
    // placed again, unless the reader has moved in between.
    const at = landed.current;
    const focus = document.activeElement;
    if (!at || (at.focus === focus && at.top === main.current.scrollTop)) {
      restore(main.current, positions.current[space]);
    }
    landed.current = settled === space ? null : { focus: document.activeElement, top: main.current.scrollTop };
    move.current = settled !== space;
  }, [space, settled, main]);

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
    const found =
      goal.target &&
      (section?.querySelector<HTMLElement>(`[data-target="${CSS.escape(goal.target)}"]`) ??
        (goal.target === 'verifications:more'
          ? section?.querySelector<HTMLElement>('[data-target="verifications"]')
          : null));
    if (found) {
      let ancestor = found.closest('details');
      while (ancestor) {
        if (!ancestor.open) ancestor.open = true;
        ancestor = ancestor.parentElement?.closest('details') ?? null;
      }
    }
    const row: HTMLElement | null =
      (found &&
        (found.querySelector<HTMLElement>(
          ':scope > :is(summary, h1, h2), :scope [data-part=ask-decision] :is(h1, h2), :scope [data-part=verification-lead] h2',
        ) ??
          found)) ||
      null;
    if (row) {
      const isPersonalRow = row.matches('[data-part="personal-desk"] button[data-pull]');
      if (!isPersonalRow && !row.matches('summary')) row.tabIndex = -1;
      const target =
        isPersonalRow && !row.getClientRects().length
          ? section?.querySelector<HTMLElement>('[aria-label="Détail GitHub"] h2') ?? row
          : row;
      if (target !== row) target.tabIndex = -1;
      const { scrollTop } = main.current;
      target.scrollIntoView({ block: 'center' });
      target.focus({ preventScroll: true });
      // The list holding this row stays in sight: only the list scrolls, not the review being read.
      if (row.matches('[data-part=reviews-desk] button[data-item]')) main.current.scrollTop = scrollTop;
    } else if (goal.target) {
      setAbsent(goal.question ? 'Décision' : goal.space === 'chief' ? 'Vérification' : 'Pull request');
      main.current.scrollTop = 0;
      focusTitle();
    } else if (!main.current.contains(document.activeElement)) focusTitle();
  }, [goal, main]);

  const key = useEffectEvent((e: KeyboardEvent) => {
    main.current?.removeAttribute('data-pointer-focus');
    if (e.isComposing || e.defaultPrevented || e.altKey || !(e.target instanceof HTMLElement)) return;
    if (behindModal(e)) return;
    const key = e.key.toLowerCase();
    if (e.metaKey || e.ctrlKey) {
      if (key === 'k') {
        e.preventDefault();
        search();
      }
      return;
    }
    if (key.length === 1 && !singleKeys()) return;
    // Global shortcuts never fire inside inputs (including radios/checkboxes), textareas, or inline AskDecisionCard.
    // Its title is no control: the letters work from there. The digits stay with its options.
    if ((/^\d$/.test(key) || !e.target.matches('[data-part=ask-decision] :is(h2, h3)')) && e.target.closest(
      'input, textarea, select, [role=combobox]:not([data-part=decision-picker]), [role=listbox], [role=menu], [contenteditable=true], [data-part=ask-decision]',
    )) return;
    const item = e.target.closest<HTMLElement>('[data-item]');
    if (key === '?') setDialog('help');
    else if (Object.hasOwn(shortcuts, key)) {
      const jump = shortcuts[key] === 'chief' && space === 'chief' && queueCue && !e.repeat;
      flushSync(() => go(shortcuts[key], false, false));
      if (jump) jumpToPriority(false);
    } else if (key === 'h' && space === 'personal') setRecent(!recent);
    else if (key === 'escape') {
      const open = e.target.closest('details[open]');
      if (open instanceof HTMLDetailsElement) {
        open.open = false;
        open.querySelector('summary')?.focus();
      } else if (pane) setPane(undefined);
      else go('chief');
    } else if (key === 'j' || key === 'k') {
      const items = [...(main.current?.querySelectorAll<HTMLElement>('[data-item]') ?? [])].filter(
        (el) => el.getClientRects().length && !el.matches(':disabled, details:not([open]) details > summary'),
      );
      const index = item ? items.indexOf(item) : -1;
      const next = index === -1 ? (key === 'j' ? 0 : items.length - 1) : index + (key === 'j' ? 1 : -1);
      items[next]?.focus();
    } else if (key === '/') {
      // The message field may still be there, hidden: show it before the focus.
      flushSync(() => go('chief'));
      const box = main.current?.querySelector<HTMLTextAreaElement>('[data-part=composer] textarea');
      if (box) {
        box.focus();
        // With its button, and why nothing can be sent.
        box.closest('[data-part=composer]')?.scrollIntoView({ block: 'nearest' });
      } else if (d.dialogue) setRevealComposer(true);
    } else return;
    e.preventDefault();
  });
  useLayoutEffect(() => {
    document.addEventListener('keydown', key);
    return () => document.removeEventListener('keydown', key);
  }, []);

  useLayoutEffect(() => {
    const scroller = main.current;
    if (!scroller) return;
    let held = false;
    // Before the control itself: the focus stays on it when the pointer scrolls it away.
    const show = (e: KeyboardEvent) => {
      held &&= e.repeat;
      if (!(e.target instanceof HTMLElement) || !/^(Enter| )$/.test(e.key)) return;
      if (!held) {
        if (e.altKey || e.ctrlKey || e.metaKey || !e.target.matches('button, summary, a, input:not([type=text], [type=search])')) return;
        held = broughtBack(e.target);
        if (!held) return;
        scroller.removeAttribute('data-pointer-focus');
      }
      e.preventDefault();
      e.stopPropagation();
    };
    scroller.addEventListener('keydown', show, true);
    return () => scroller.removeEventListener('keydown', show, true);
  }, [main]);

  // Reserve the header space across all tabs so polling cannot move their targets.
  const activityCue = space === 'chief' && count > 0 && (
    <button
      type="button"
      className="max-w-full cursor-pointer truncate rounded-sm bg-secondary px-2 py-1 text-sm text-muted-foreground hover:text-foreground"
      onClick={() => setDialog({ kind: 'agents', activityFilter: threadsOnly ? 'blocked' : 'check' })}
    >
      {roster.stale && <><span className="sr-only">Dernier relevé à </span>{roster.timeLabel} · </>}
      {threadsOnly
        ? count === 1 ? '1 fil bloqué' : `${count} fils bloqués`
        : <>{count} <span className={roster.stale ? 'sr-only' : undefined}>{count === 1 ? 'activité' : 'activités'} </span>à vérifier</>}
    </button>
  );

  const selectedAdvice =
    selectedQuestion?.options?.find((o) => o.key === selectedQuestion.recommended)?.label ||
    selectedQuestion?.recommendedText;

  return (
    <ThreadLinks.Provider value={threadLink}>
    <div data-part="workspace" data-reading-priority={readingBookmark ? '' : undefined} className={space === 'chief' ? '' : 'pb-6'}>
      {nav &&
        createPortal(
          <>
            <div className="hidden w-44 shrink-0 min-[50rem]:block min-[94rem]:hidden">{activityCue}</div>
            <nav
              aria-label="Espaces"
              className="order-last flex w-full min-w-0 flex-wrap items-center justify-center gap-0.5 pb-1.5 @min-[50rem]:pb-0 @min-[67rem]:gap-1 @min-[50rem]:order-none @min-[50rem]:w-auto @min-[50rem]:flex-1"
            >
              {(Object.keys(spaces) as Space[]).map((id) => {
                const key = keyOf(id);
                const Icon = spaceIcons[id];
                return (
                  <Fragment key={id}>
                    {id === 'reviews' && (
                      <span
                        data-part="rule"
                        className="mx-0.5 my-auto hidden h-4 w-px shrink-0 bg-border @min-[20rem]:block @min-[50rem]:mx-2"
                      />
                    )}
                    <Button
                      variant="ghost"
                      className="group relative h-8 min-w-6 shrink-0 gap-2 px-1 text-xs/5 hover:bg-secondary aria-[current]:bg-secondary aria-[current]:font-semibold aria-[current]:text-foreground @min-[34rem]:px-2 @min-[34rem]:text-sm @min-[50rem]:h-[2.1875rem] @min-[67rem]:px-3 @min-[67rem]:text-sm"
                      aria-current={space === id ? 'page' : undefined}
                      aria-keyshortcuts={letters ? key : undefined}
                      aria-describedby={id === 'chief' && waiting ? 'waiting' : undefined}
                      onClick={(e) => {
                        if (e.detail > 0) main.current?.setAttribute('data-pointer-focus', '');
                        else main.current?.removeAttribute('data-pointer-focus');
                        go(id, false, false);
                      }}
                    >
                      <Icon aria-hidden className="hidden size-4 stroke-[1.6] @min-[67rem]:block" />
                      {/* The mark belongs to the word, not to the key beside it. */}
                      <span className="relative">
                        {spaces[id]}
                        {id === 'chief' && waiting && (
                          <span
                            aria-hidden
                            data-part="dot"
                            className="absolute top-0.5 -right-1.5 size-1.5 rounded-xs bg-attention"
                          />
                        )}
                      </span>
                      {letters && <span
                        aria-hidden
                        data-part="shortcut-hint"
                        className="pointer-events-none absolute top-full left-1/2 z-20 mt-1 hidden -translate-x-1/2 items-center gap-1 rounded-sm bg-popover px-1.5 py-0.5 text-xs font-normal whitespace-nowrap text-muted-foreground shadow-overlay @min-[50rem]:group-hover:inline-flex @min-[50rem]:group-focus-visible:inline-flex"
                      >
                        <span>Touche</span>
                        <Kbd>{key}</Kbd>
                      </span>}
                    </Button>
                  </Fragment>
                );
              })}
              {waiting && (
                <span id="waiting" className="sr-only">
                  {waitingLabel}
                </span>
              )}
            </nav>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Rechercher"
              aria-keyshortcuts="Control+K Meta+K"
              onClick={search}
            >
              <Search className="size-4" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              aria-label="Raccourcis"
              aria-keyshortcuts={letters ? '?' : undefined}
              onClick={() => setDialog('help')}
            >
              <CircleHelp className="size-4" />
            </Button>
          </>,
          nav,
        )}
      {/* A decision that arrives is said once, politely: the card itself never takes the focus. */}
      <p role="status" data-part="waiting-news" className="sr-only">{queueCue?.label}</p>
      {notice && (
        <p role="status">
          Journal réinitialisé · La continuité de lecture est interrompue.{' '}
          <Button variant="outline" onClick={() => setNotice(false)}>
            Compris
          </Button>
        </p>
      )}
      {result && readable && (
        <ResultDialog
          scope={props}
          pr={{ repo: result.repo, number: result.number }}
          review={!!result.review}
          close={() => openResult(undefined)}
        />
      )}
      {dialog === 'help' && <Help close={() => setDialog(undefined)} />}
      {(dialog === 'search' ||
        typeof dialog === 'object' ||
        (dialog === 'queue' && entire) ||
        (typeof dialog === 'string' && dialog.startsWith('access') && checks) ||
        (typeof dialog === 'string' && dialog.startsWith('blockages') && blockages)) && (
        <ReturnFocus>
          {dialog === 'search' ? (
            <Palette
              board={board}
              target={props.target}
              connection={daemonKey}
              offline={props.disabled}
              committed={committed}
              loaded={loaded.current}
              go={reach}
              openAgents={() => setDialog({ kind: 'agents' })}
              close={() => setDialog(undefined)}
            />
          ) : typeof dialog === 'object' && dialog.kind === 'agents' ? (
            <AgentsDialog
              initialFilter={dialog.filter}
              activityFilter={dialog.activityFilter}
              onCheckBlockages={openBlockages}
              board={board}
              offline={props.disabled}
              target={props.target}
              connection={daemonKey}
              onInspect={inspectAgent}
              close={() => setDialog(undefined)}
            />
          ) : dialog === 'queue' ? (
            <Queue
              scope={props}
              connection={connection}
              sending={!!pending}
              blocked={blocked}
              trust={trust}
              decide={decideExactly}
              openAccess={checks ? () => setDialog('accessFromQueue') : undefined}
              openBlockages={blockages ? () => setDialog('blockagesFromQueue') : undefined}
              close={() => setDialog(undefined)}
            />
          ) : (
            <Observation
              scope={props}
              connection={connection}
              openQueue={typeof dialog === 'string' && dialog.endsWith('FromQueue') && entire ? () => setDialog('queue') : undefined}
              close={() => setDialog(undefined)}
            />
          )}
        </ReturnFocus>
      )}
      {pane && paneSlot && createPortal(
        <AgentPane
          key={`${pane.ref.memberId}:${pane.ref.generation}`}
          scope={props}
          connection={daemonKey}
          exactRef={pane.ref}
          initialName={pane.initialName}
          invalid={pane.invalid}
          openList={() => setDialog({ kind: 'agents' })}
          close={() => setPane(undefined)}
        />,
        paneSlot,
      )}
      {absent && (
        <p role="status" className="mb-4">
          {absent} · <span>Absent du dernier relevé</span>
        </p>
      )}

      {(space === 'chief' || settled === 'chief') && (
        <AgentOverview
          hidden={!!pane || space !== 'chief'}
          roster={roster}
          onInspect={inspectAgent}
          onCheckBlockages={openBlockages}
          onOpenList={() => setDialog({ kind: 'agents' })}
        />
      )}

      <section ref={fleetRef} hidden={space !== 'chief'} aria-label="Fleet" className="flex min-h-[calc(100dvh-7.5rem)] flex-col">
        {space === 'chief' && prioritySlot && readingBookmark && createPortal(
          <Button
            type="button"
            variant="outline"
            data-part="return-reading"
            className="h-6 gap-1.5 px-2 text-xs"
            onClick={(e) => returnToReading(e.detail > 0)}
          >
            <ArrowDown aria-hidden className="size-3.5 shrink-0" />
            Revenir à la lecture
          </Button>,
          prioritySlot,
        )}
        {space === 'chief' && !readingBookmark && priorityOffscreen && queueCue && prioritySlot && createPortal(
            <button
              type="button"
              data-part="offscreen-priority"
              aria-label={queueCue.ariaLabel}
              title={queueCue.ariaLabel}
              onClick={(e) => jumpToPriority(e.detail > 0)}
              className="inline-flex h-6 max-w-full cursor-pointer items-center gap-1.5 rounded-sm bg-secondary px-2 text-xs font-medium text-foreground hover:bg-surface-strong"
            >
              {queueCue.tone === 'attention' ? (
                <span aria-hidden data-part="dot" className="size-1.5 shrink-0 rounded-xs bg-attention" />
              ) : (
                <TriangleAlert aria-hidden className="size-3.5 shrink-0 text-warning" />
              )}
              <ArrowUp aria-hidden className="size-3.5 shrink-0 text-muted-foreground" />
              <span className="truncate">{queueCue.label}</span>
            </button>,
            prioritySlot,
        )}
        <Tab active={space === 'chief'} from={from}>
        <div data-anchor className="mb-2 flex min-h-11 flex-wrap items-center justify-between gap-1 short:mb-1 short:min-h-8">
          <div className="flex items-center gap-2 text-sm text-muted-foreground">
            <h1 className="m-0 text-sm font-medium tracking-tight">Fleet</h1>
            <ChevronRight className="size-3.5 opacity-60" aria-hidden />
            <span className="font-medium text-foreground">
              {d.dialogue
                ? (conversationAvailable ?? isDesktopMessageAvailable(d))
                  ? 'Chief of Staff · actions actives'
                  : 'Chief of Staff'
                : 'Lecture seule'}
            </span>
          </div>
          {activityCue && <div className="min-w-0 min-[50rem]:hidden">{activityCue}</div>}
          <div className="flex flex-wrap items-center gap-1 empty:hidden">
            {!pending && !showingPinned && questionEntries.length > 1 && selectedEntry && (
              <DecisionPicker entries={questionEntries} current={selectedEntry} onPick={pick} />
            )}
            {entire && (
              <Button variant="outline" aria-disabled={props.disabled} onClick={() => !props.disabled && setDialog('queue')}>
                Toutes les demandes
              </Button>
            )}
            {observations.length > 1 ? (
              <ChecksMenu checks={observations} disabled={props.disabled} />
            ) : (
              observations.map(({ label, direct, open }) => (
                <Button key={label} variant="outline" aria-disabled={props.disabled} onClick={() => !props.disabled && open()}>
                  {direct}
                </Button>
              ))
            )}
          </div>
        </div>

        {(activeDecision || showReadOnlyCard || lost) && (
          <section data-anchor data-part="priority" aria-label="À décider" className="mb-2 grid gap-2.5 short:mb-1">
            {lost && (
              <article ref={editorRef} data-part="ask-decision" className="decision-surface grid gap-3">
                <QuestionHeading as="h2" heading={lostHeading} text={lost.text} compact />
                <StatusLabel as="p" role="status" tone="warning" className="m-0 text-sm/5">
                  {currentEntry ? 'Décision en lecture seule.' : 'Décision absente du dernier relevé des demandes à traiter.'} Envoi suspendu.
                </StatusLabel>
                {saved && (
                  <section className="grid gap-2">
                    <h3 className="text-sm font-semibold">Brouillon conservé</h3>
                    <p className="m-0 text-sm/5">Tu pourras retrouver ces réponses si la même décision redevient modifiable.</p>
                    {saved.detail.questions.map((q, i) => {
                      const answer = display(q, saved.answers[i]);
                      return (
                        <div key={q.id}>
                          <p className="m-0 text-sm/5">{q.text}</p>
                          <p className="m-0 text-sm/5 whitespace-pre-wrap">
                            {answer ? <strong className="text-foreground">{answer}</strong> : 'Sans réponse'}
                          </p>
                        </div>
                      );
                    })}
                  </section>
                )}
                {alternatives.length > 0 && (
                  <p className="m-0 text-sm/5">{alternatives.length === 1 ? '1 autre demande' : `${alternatives.length} autres demandes`}</p>
                )}
                <Button variant="outline" className="justify-self-start" onClick={() => {
                  const next = alternatives[0];
                  pick(next);
                  if (next?.question.id) aim({ space: 'chief', target: 'question:' + next.question.id });
                  else focusTitle();
                }}>
                  {alternatives.length ? 'Décision suivante' : 'Fermer'}
                </Button>
              </article>
            )}
            {activeDecision && (
              <div ref={editorRef} data-target={'question:' + activeDecision.id}>
                {pending && blockedBySend === pending && (
                  <p role="status" className="mb-2 text-sm/5">Un envoi attend sa confirmation. Vérifie-le avant de changer de décision.</p>
                )}
                <Decision
                  key={activeDecision.id + ':' + opened}
                  inline={activeDecision.text || 'Décision'}
                  memory={props.drafts}
                  scope={props}
                  id={activeDecision.id}
                  open={selectDecisionById}
                  initialDetail={showingPinned && pinnedDecision?.kind === 'requested' ? pinnedDecision.detail : undefined}
                  committed={committed}
                  onCommit={(cid) => {
                    markCommitted(cid);
                    setPinnedDecision({ id: activeDecision.id, text: activeDecision.text, kind: 'receipt' });
                  }}
                  onConflict={() => {
                    setPinnedDecision({ id: activeDecision.id, text: activeDecision.text, kind: 'conflict' });
                  }}
                  onDismiss={() => { pick(undefined); setPinnedDecision(undefined); }}
                  idle={space !== 'chief'}
                  refresh={retry}
                />
              </div>
            )}

            {showReadOnlyCard && selectedQuestion && (
              <article
                data-part="readonly-decision"
                data-target={selectedQuestion.id ? 'question:' + selectedQuestion.id : undefined}
                className="decision-surface grid gap-2"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <StatusLabel as="p" tone={selectedQuestion.actionable ? 'attention' : 'warning'} className="m-0 font-semibold">
                    {selectedQuestion.actionable ? 'À décider' : 'À vérifier'}
                  </StatusLabel>
                  {selectedQuestion.createdAt && (
                    <time className="text-xs text-muted-foreground">
                      {dateLabel(selectedQuestion.createdAt, board.at)}
                    </time>
                  )}
                </div>
                <QuestionHeading as="h2" text={selectedQuestion.text} compact />
                <p className="m-0 text-xs text-muted-foreground">
                  {[selectedQuestion.project, selectedQuestion.asker].filter(Boolean).join(' · ')}
                </p>
                {selectedAdvice && (
                  <p className="m-0 text-sm text-foreground">
                    <strong>Recommandation · {selectedAdvice.split('\n')[0]}</strong>
                  </p>
                )}
                {d.dialogue && (
                  <div className="pt-1">
                    <Button
                      variant="outline"
                      className="h-8 px-3 text-xs"
                      onClick={() =>
                        talkAbout({
                          label: questionLabel(selectedQuestion.text),
                          canonical: selectedQuestion.id
                            ? `question:${selectedQuestion.id}`
                            : `question:${selectedQuestion.project}:${questionLabel(selectedQuestion.text)}`,
                        })
                      }
                    >
                      {canMessage ? 'En parler au Chief' : 'Préparer un brouillon'}
                    </Button>
                  </div>
                )}
              </article>
            )}
          </section>
        )}

        <VerificationsSection
          openQueue={entire && !props.disabled ? () => setDialog('queue') : undefined}
          openAccess={checks && !props.disabled ? () => setDialog('access') : undefined}
          openBlockages={openBlockages}
          verifications={verifications}
          omitted={omitted}
          target={props.target}
          compact={Boolean(activeDecision || showReadOnlyCard || lost)}
        />

        {d.dialogue && summary}

        {d.dialogue ? (
          space === 'chief' && (
            <Conversation
              chiefHome
              outbox={outbox}
              alertsVisit={alertsVisit}
              inspect={inspect}
              consult={consult}
              key="global"
              scope={props}
              main={!hasFilledDecisionCta}
              open={() => go('chief')}
              deferred={deferred}
              settle={() => defer(false)}
              around={() => null}
              reference={chatRef}
              revealComposer={revealComposer}
              onRevealed={() => setRevealComposer(false)}
              onClearReference={() => setChatRef(null)}
              onMessageAvailabilityChange={setConversationAvailable}
              onDraftChange={setConversationDraft}
              stickyComposer={priorityOffscreen}
              clearDecisions={() => props.drafts.clear()}
            />
          )
        ) : (
          <div
            data-anchor
            className="mt-2 rounded-xl border border-border bg-surface-subtle/60 p-4 text-sm text-muted-foreground"
          >
            <p className="m-0 text-sm/5 text-foreground">
              {d.decisions
                ? 'Lecture seule · La conversation avec Fleet n’est pas activée sur ce poste.'
                : 'Mode lecture seule · Les décisions et la conversation ne sont pas disponibles sur cette source.'}
            </p>
            {attention === 0 && !pending && !showingPinned && (
              <p className="mt-1.5 mb-0 text-sm/5 text-muted-foreground">
                {partial || props.disabled
                  ? 'Dernier état connu · relevé partiel ou source à actualiser.'
                  : 'Aucune décision en attente.'}
              </p>
            )}
          </div>
        )}
        </Tab>
      </section>

      <section hidden={space !== 'personal'} aria-label="Mes PR">
        <Tab active={space === 'personal' && (settled === 'personal' || !complete)} from={from}>
          {(complete || space === 'personal') && (
            <Personal
              visible={settled === 'personal'}
              {...props}
              active={settled === 'personal' && !result}
              recent={recent}
              setRecent={setRecent}
              resetFilter={personalReset}
              jump={personalJump}
              inspect={inspect}
              consult={consult}
              talkAbout={discussion}
            />
          )}
        </Tab>
      </section>

      <section hidden={space !== 'reviews'} aria-label="Reviews">
        <Tab active={space === 'reviews' && (settled === 'reviews' || !complete)} from={from}>
          {(complete || space === 'reviews') && (
          <Reviews
            {...props}
            active={settled === 'reviews'}
            loaded={loaded}
            jump={reviewJump}
            readAnother={readAnotherReview}
            talkAbout={discussion}
          />
          )}
        </Tab>
      </section>
    </div>
    </ThreadLinks.Provider>
  );
});
