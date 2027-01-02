import { ChevronLeft, Ellipsis } from 'lucide-react';
import { useCallback, useContext, useEffectEvent, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type ReactNode, type Ref, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { LostDecision } from '#components/lost-decision';
import { MenuRule, ToolLine, ToolMenu } from '#components/tool-menu';
import { Button, useFalls } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { useBack } from './back';
import { dated } from './board';
import { targetOf } from './AgentDialogue';
import type { DiscussionAction } from './Conversation';
import { correctionsOf, useLeftToSend } from './corrections';
import { Decision, type AnswerKeys } from './Decision';
import { draftOf, type Detail, type Draft, type Receipt } from './decisions';
import { hears, isFinished, pullAt, type Member, type Scope } from './desktop';
import { OrderDraftChange } from './DraftChange';
import { composing } from './dialogue';
import { costIn, costOf, isGiven, isStarting, line, remarksOf, span, type FullOrder, type OrderRow } from './factory';
import { useActs } from './FactoryLine';
import { SheetMount } from './sheetMount';
import { asks, briefly, cautionOf, flowOf, heardOf, leftOf, markSays, objections, rereads, sameVersion, type Mark, type Place, type State, type Step, type StepPhase } from './flow';
import { blocks } from './holds';
import { agentOf, Choose, heldBy, Holding, Silent } from './Holding';
import { clearing } from './inView';
import { Act, actOf, addressOf, adrift, Margin, type Onward } from './Margin';
import { beside, folded, useMedia } from './media';
import { fixDraftAt, Objection } from './Objection';
import { fixWent, objectionModeOf, objectionStamp } from './settle';
import { Change, Checks, Course, Plan, planAt, Reviews, Sigil, standOf, type Look } from './OrderFlow';
import { moving, rise } from './motion';
import { onToField } from './phone';
import { figure } from './pull';
import { PullSection, seenPull } from './PullSection';
import { ResultSection, type ResultStatus } from './ResultSection';
import { singleKeys } from './singleKeys';
import { useStill } from './still';
import { handed, type Waiting } from './waiting';
import { useWebLink } from './WebLink';
import { Withdrawn } from './Withdrawn';
import { questionOf } from './works';
import type { ChatReference } from './writing';

/** What Fleet reads once more is no longer sure. */
const again = { look: 'muted', says: 'à relire par Fleet' } as const;
const looks: Record<Mark, Look> = { done: 'success', now: 'running', mine: 'attention', bad: 'destructive', again: 'muted', next: 'next', stopped: 'resting' };
/** A step as it shows and as it is said. What is held has its own part, where its owner has something to do. */
const stateIn = (step: Step, held: boolean): { look: Look; says: string } => {
  const mark = held && step.mark === 'mine' ? 'stopped' : step.mark;
  return rereads(step) ? again : { look: looks[mark], says: markSays[mark] };
};

/** What the row of the steps has past its right edge fades there. */
const fade = (row: HTMLElement) => row.toggleAttribute('data-more', row.scrollWidth - row.scrollLeft - row.clientWidth > 1);

/** Writes the heights of what stays in place over the page where its styles read them: what `Tab` reaches always shows whole. */
export function usePinned(box: RefObject<HTMLElement | null>) {
  const [pinned] = useState(() => {
    const parts = new Map<string, HTMLElement>();
    /** All of them are read before one is written: what is read after a writing lays the whole page out again. */
    const measure = () => {
      const heights = [...parts].map(([name, part]) => [name, `${part.offsetHeight}px`]);
      const row = parts.get('--steps');
      if (row) fade(row);
      const { style } = box.current!;
      for (const [name, height] of heights) if (style.getPropertyValue(name) !== height) style.setProperty(name, height);
    };
    const sizes = new ResizeObserver(measure);
    const as = (name: string) => (part: HTMLElement | null) => {
      if (!part) return;
      parts.set(name, part);
      sizes.observe(part);
      return () => {
        parts.delete(name);
        sizes.unobserve(part);
      };
    };
    return { measure, steps: as('--steps'), who: as('--who'), foot: as('--foot') };
  });
  useLayoutEffect(pinned.measure, []);
  return pinned;
}

export function PullLink({ pr: { number, url } }: { pr: Pick<NonNullable<OrderRow['pr']>, 'number' | 'url'> }) {
  const { activate, failure } = useWebLink(url);
  return (
    <>
      <Button variant="ghost" role="link" className="px-1.5 text-fact font-normal" onClick={activate}>
        PR #{number}
        <span className="sr-only"> sur GitHub</span>
      </Button>
      {failure}
    </>
  );
}

export interface StepEntry<T extends string = Place> {
  id: T;
  name: string;
  count?: string;
  look: Look;
  says: string;
}
type Entry = StepEntry<Place>;
export interface Contents<T extends string = Place> {
  /** The part that is read. At its top, the whole page is. */
  readonly at?: T;
  /** The one that the owner asked for, until they go elsewhere on the page. */
  readonly asked?: T;
  ask: (step: T) => void;
  /** After a scroll, or once the page was `drawn` again. */
  track: (drawn?: boolean) => void;
}

/** The steps of a work: its state, and the contents of its page. A scroll draws nothing else again. */
export function Steps<T extends string = Place>({ ref, row, box, all, go }: { ref: Ref<Contents<T>>; row: Ref<HTMLElement>; box: RefObject<HTMLElement | null>; all: StepEntry<T>[]; go: (step: T) => void }) {
  const [at, read] = useState<T>(all[0].id);
  const asked = useRef<{ step: T; top: number; end: number }>(undefined);
  /** Where a step leads, on screen, and how far the page goes. The act stays there: the page moves under it. */
  const placeOf = (step: T) => {
    const el = box.current!;
    const part = el.querySelector(`[data-part=order-part][data-step=${step}]`);
    return { step, top: part ? part.getBoundingClientRect().top - el.getBoundingClientRect().top : -el.scrollTop, end: el.scrollHeight - el.clientHeight };
  };
  const track = (drawn = false) => {
    const el = box.current;
    if (!el?.getClientRects().length) return;
    if (asked.current) {
      const { step, top, end } = asked.current;
      const now = placeOf(step);
      /** What comes or leaves on a page moves it too. */
      if (drawn || now.end !== end) asked.current = now;
      else if (Math.abs(now.top - top) > 1) asked.current = undefined;
    }
    const edge = el.getBoundingClientRect().top + 130;
    const parts = [...el.querySelectorAll<HTMLElement>('[data-part=order-part][data-step]')].map((part) => ({ step: part.dataset.step, place: part.getBoundingClientRect() }));
    if (!parts.length) return;
    /** What stands beside the first column is not under it; prefer the first column in visual top order. */
    const leftEdge = Math.min(...parts.map(({ place }) => place.left));
    const leftCol = parts
      .filter(({ place }) => place.left < leftEdge + 8)
      .sort((a, b) => a.place.top - b.place.top);
    const passed = leftCol.filter(({ place }) => place.top < edge);
    const firstVisual = leftCol[0] ?? [...parts].sort((a, b) => a.place.top - b.place.top)[0];
    const step = asked.current?.step ?? passed.at(-1)?.step ?? firstVisual?.step;
    if (all.some(({ id }) => id === step)) read(step as T);
  };
  useImperativeHandle(ref, () => ({
    get at() {
      return asked.current || box.current!.scrollTop > 0 ? at : undefined;
    },
    get asked() {
      return asked.current?.step;
    },
    track,
    ask(step) {
      asked.current = placeOf(step);
      read(step);
    },
  }));
  const line = () => box.current?.querySelector<HTMLElement>('.order-steps');
  useLayoutEffect(() => {
    const own = line();
    if (own) fade(own);
  });
  /** The one that is read stays in sight in its row, which goes on past its edge on a phone. */
  useLayoutEffect(() => {
    const own = line();
    const one = own?.querySelector<HTMLElement>('[aria-current]');
    if (!own || !one) return;
    const room = 64;
    const last = one.offsetLeft + one.offsetWidth + room - own.clientWidth;
    own.scrollLeft = Math.max(0, last, Math.min(own.scrollLeft, one.offsetLeft - room));
  }, [at]);
  return (
    <nav ref={row} aria-label="Dans ce travail" className="order-steps" onScroll={(e) => fade(e.currentTarget)}>
      {all.map(({ id, name, count, look, says }) => (
        <button
          key={id}
          type="button"
          data-to={id}
          aria-current={id === at || undefined}
          aria-label={[name, count, says].filter(Boolean).join(', ')}
          onClick={() => go(id)}
        >
          <Sigil tone={look} />
          <span>
            {name}
            {count && `, ${count}`}
          </span>
        </button>
      ))}
    </nav>
  );
}

/** What each step took, and what all of them did. */
function Spent({ order, title, close }: { order: OrderRow; title: string; close: () => void }) {
  const { tally, cost } = order;
  const rows = line.filter(({ phase }) => tally.ms[phase] !== undefined || cost?.steps[phase] !== undefined);
  return (
    <Dialog
      label="Temps et jetons"
      header={
        <>
          <h1 className="m-0 text-lead font-semibold">Temps et jetons</h1>
          <p className="m-0">{title}</p>
        </>
      }
      close={close}
      dismissible
    >
      <table className="order-spent">
        <thead>
          <tr>
            <th scope="col">Étape</th>
            <th scope="col">Temps</th>
            <th scope="col">Jetons</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(({ phase, name }) => (
            <tr key={name}>
              <th scope="row">{name}</th>
              <td>{tally.ms[phase] !== undefined && span(tally.ms[phase])}</td>
              <td>{costIn(order, phase)}</td>
            </tr>
          ))}
        </tbody>
        <tfoot>
          <tr>
            <th scope="row">En tout</th>
            <td>{span(rows.reduce((sum, { phase }) => sum + (tally.ms[phase] ?? 0), 0))}</td>
            <td>{costOf(order)}</td>
          </tr>
        </tfoot>
      </table>
      {!!cost?.total && (
        <p className="mb-0 mt-3">
          {!cost.whole && '« Au moins » : une partie n’a pas pu être comptée. '}Ce sont des jetons, pas un prix.
        </p>
      )}
    </Dialog>
  );
}

/** What a page tells of one version of an order: its line, its own reading, and its pull request with the commit of its files. */
interface Version {
  order: OrderRow;
  full?: FullOrder;
  seen: ReturnType<typeof seenPull>;
}
const moves = (one?: string, other?: string) => !!one && !!other && one !== other;
/** Whether another version came since. The first one replaces none, and files that catch up with the commit of their order complete it. */
function isNext({ order, seen }: Version, now: Version) {
  const { pr, tally } = order;
  const files = now.seen?.known?.head;
  /** Its files were read first: the order only catches up with them. */
  if (moves(pr?.head, now.order.pr?.head) && now.order.pr?.head === seen?.known?.head && !moves(seen?.known?.head, files)) return false;
  return (
    (tally.versions > 0 && now.order.tally.versions > tally.versions) ||
    moves(pr?.head, now.order.pr?.head) ||
    (moves(seen?.known?.head, files) && files !== pr?.head)
  );
}

/** Actionable questions belonging to this order, answered directly inside its sheet. */
export interface SheetQuestion {
  items: readonly Waiting[];
  waits: readonly Waiting[];
  committed: readonly string[];
  leftOut: boolean;
  openQueue?: () => void;
  reach: (item: Waiting) => () => void;
  openAll: () => void;
  memory: Map<string, Draft>;
  open: (id: string, detail?: Detail) => void;
  onAnswered: (receipt: Receipt, draft: Draft | undefined, sent: boolean) => void;
  refresh: () => void;
}

interface Props {
  scope: Scope;
  order: OrderRow;
  /** What only its own reading has. */
  full?: FullOrder;
  /** The later reading of it, which tells the other work on its files. */
  crossed: OrderRow;
  outcome?: ReactNode;
  /** Its line in the list, another object at each reading. */
  listing: OrderRow;
  /** The same as on its line. */
  state: State;
  /** Its agent, when Fleet sees it. */
  member?: Member;
  by: string;
  now: string;
  skew: number;
  /** While nothing is read, nothing is told as going on. */
  offline: boolean;
  /** The hour of the reading that its line is of, when it is not the last one. */
  late?: string;
  /** Reading its full details failed. */
  lost?: boolean;
  /** The space is on screen. */
  shown: boolean;
  /** It shows as it was read last, and can be over: nothing can be done of it until it is read again. */
  recalled: boolean;
  /** Leads to the question that its agent asks, when it cannot be answered inline. */
  answer?: () => void;
  /** The question that its agent asks, answered inside this sheet. */
  question?: SheetQuestion;
  /** Leads to what holds every order. */
  blocked?: () => void;
  /** Opens the page of its agent. */
  work?: () => void;
  /** Opens the page of the order's project. */
  onProject?: () => void;
  /** Opens the page of a new one. */
  start?: () => void;
  /** Back to the linked page that opened this sheet, when one did. */
  up?: () => void;
  /** Label of the linked page that `up` returns to. */
  upLabel?: string;
  /** The project whose page `up` returns to, when it is one. */
  upProject?: string;
  onward: Onward;
  /** The link that led to it, to one of its steps when it names one. */
  aim?: { step?: StepPhase; starts?: boolean };
  /** It shows, and takes the focus of what led to it. */
  arrived: (page: HTMLElement) => void;
  talk?: DiscussionAction;
  acted: () => void;
  onSent: () => void;
  /** What could not be read of it. */
  children?: ReactNode;
}

/** One order on one page: at the left what it is worth, at the right who works on it and what is left to its owner. */
export function Sheet({ scope, order, full, crossed, outcome, listing, state, member, by, now, skew, offline, late, lost, shown, recalled, answer, question, blocked, work, onProject, start, up, upLabel = 'Retour', upProject, onward, aim, arrived, talk, acted, onSent, children }: Props) {
  const box = useRef<HTMLElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const questionKeys: AnswerKeys = useRef(null);
  const contents = useRef<Contents>(null);
  const pinned = usePinned(box);
  const still = useStill(box, false, () => contents.current?.asked);
  useLayoutEffect(() => contents.current!.track(true));
  const sided = useMedia(beside);
  const folds = useMedia(folded);
  const [whole, open] = useState(false);
  const [told, tell] = useState(false);
  const [spent, show] = useState(false);
  const [slot, hold] = useState<HTMLElement | null>(null);
  const [levels, level] = useState<HTMLElement | null>(null);
  const [handled, under] = useState<HTMLElement | null>(null);
  /** How many files of the change its owner has not read, once some are there. */
  const [unread, count] = useState<number>();
  const [resultStatus, setResultStatus] = useState<ResultStatus>({ shown: false });
  const { cause } = state;
  const holds = cause && heldBy(cause, { scope, order, full, member, by, now, start });
  const falls = useFalls(cause?.kind);

  /** A commit on the agent's other PR changes nothing on this sheet. */
  const seen = useMemo(() => {
    const pull = member && seenPull(member, scope.board);
    return pull && pull.url.toLowerCase() === order.pr?.url.toLowerCase() ? pull : null;
  }, [member, scope.board, order.pr?.url]);
  const decides = state.act === 'Fusionner' || state.act === 'Trancher';
  const latest: Version = { order, full, seen };
  const [read, turn] = useState(latest);
  /** Another version came while its owner reads this one: the page stays, until they ask for it. Its agent and its act go on. */
  const waits = shown && isNext(read, latest);
  /** The commit that Fleet had checked when files that came after took their place on this page. */
  const [checked, passes] = useState<string>();
  const ahead = !!checked && checked === order.pr?.head && seen?.known?.head !== checked;
  const turnOn = () => {
    const head = order.pr?.head;
    const files = seen?.known?.head;
    turn(latest);
    passes((was) => (files !== head && (was === head || moves(read.seen?.known?.head, files)) ? head : undefined));
  };
  if (!waits && (read.order !== order || read.full !== full || read.seen !== seen)) turnOn();
  const version = waits ? read : latest;
  const acts = useActs({ scope, order, listed: listing, offline, recalled, shown, seen: version.order, acted });
  /** Who comes to the page has its last version. */
  const renew = useEffectEvent(() => waits && turnOn());
  useLayoutEffect(() => void renew(), [aim, shown]);

  const flow = flowOf(version.order);
  const [plan, code, checks, review, merge] = flow.steps;
  const { pr, tally, expectations: expected } = version.order;
  const newer = order.tally.versions > tally.versions ? order.tally.versions : undefined;
  const came = newer ? `Version ${newer} est là` : 'Un nouveau commit est là';
  const mount = useContext(SheetMount);
  const cardOnScreen = shown && mount >= 0;
  const visit = Math.max(0, mount);
  const closed = order.closedAt !== null;
  const orderQid = questionOf(order);
  const carried = !closed && question ? question.items : [];
  const [pinnedItem, setPinnedItem] = useState<Waiting>();
  const [lostItem, setLostItem] = useState<Waiting>();
  const [remitted, setRemitted] = useState<{ for: string; orderQuestion?: string; text: string; afterMove: boolean }>();
  const [successor, setSuccessor] = useState<{ of: string; id: string; detail?: Detail }>();

  let currentItem = pinnedItem;
  let currentLost = lostItem;
  if (closed) {
    currentItem = undefined;
    currentLost = undefined;
  } else {
    if (currentLost && carried.some((one) => one.question?.id === currentLost?.question?.id)) currentLost = undefined;
    if (currentItem?.question?.id) {
      const same = carried.find((one) => one.question?.id === currentItem?.question?.id);
      const followed = !same && successor?.of === currentItem.question.id ? successor.id : undefined;
      if (same) currentItem = same;
      else if (followed) currentItem = carried.find((one) => one.question?.id === followed) ?? currentItem;
      else {
        const goneId = currentItem.question.id;
        const wasCommitted = !!question?.committed.includes(goneId);
        const stillInWaits = question?.waits.find(({ key }) => key === currentItem?.key);
        const hasDraft = !!question && !!draftOf(scope, goneId, question.memory);
        if (!wasCommitted && cardOnScreen && (hasDraft || stillInWaits)) currentLost = currentItem;
        currentItem = undefined;
      }
    }
    if (!currentItem && !currentLost && carried.length > 0) currentItem = carried[0];
  }
  if (currentItem !== pinnedItem) setPinnedItem(currentItem);
  if (currentLost !== lostItem) setLostItem(currentLost);

  const inlineQuestion =
    !closed && question && currentItem?.question?.id
      ? successor?.of === currentItem.question.id
        ? {
            id: successor.id,
            words: successor.detail?.title ?? successor.detail?.questions[0]?.text ?? currentItem.question.text ?? 'Décision',
            detail: successor.detail,
          }
        : { id: currentItem.question.id, words: currentItem.question.text || 'Décision', detail: undefined }
      : undefined;
  const lostQuestion = !closed && question && currentLost?.question ? currentLost : undefined;
  const lostKnown = lostQuestion && question ? question.waits.find(({ key }) => key === lostQuestion.key) : undefined;
  const shownId = inlineQuestion?.id;
  const [cardState, setCardState] = useState({ on: cardOnScreen, id: shownId, follows: false });
  if (cardState.on !== cardOnScreen || cardState.id !== shownId) {
    setCardState({
      on: cardOnScreen,
      id: shownId,
      follows: cardOnScreen && cardState.on && !!shownId && cardState.id !== shownId,
    });
  }
  if (
    remitted &&
    (closed ||
      (remitted.afterMove ? !cardOnScreen || !!inlineQuestion : !asks(order) && !inlineQuestion) ||
      (!!orderQid && orderQid !== remitted.orderQuestion && orderQid !== remitted.for))
  ) {
    setRemitted(undefined);
  }
  if (successor && (!currentItem?.question?.id || successor.of !== currentItem.question.id)) setSuccessor(undefined);
  const shownQuestionId = inlineQuestion?.id ?? currentItem?.question?.id;
  const otherOrderQuestions = carried.filter(
    (one) => one.question?.id !== currentItem?.question?.id && one.question?.id !== shownQuestionId,
  );
  const otherWaits = (question?.waits ?? []).filter(
    (one) =>
      one.question?.id !== currentItem?.question?.id &&
      one.question?.id !== shownQuestionId &&
      !otherOrderQuestions.includes(one),
  );
  const nextQuestions = [...otherOrderQuestions, ...otherWaits];
  const reachQuestion = question
    ? (item: Waiting) =>
        otherOrderQuestions.includes(item)
          ? () => {
              setLostItem(undefined);
              setPinnedItem(item);
            }
          : question.reach(item)
    : undefined;
  const onSheetAnswered = (receipt: Receipt, draft: Draft | undefined, sent: boolean) => {
    const delivered = receipt.recipients.length > 0 && receipt.recipients.every(({ state }) => state === 'delivered');
    const text = !sent
      ? (handed(receipt.recipients, scope.board, true).join(' ') || 'C’est transmis.')
      : delivered
        ? 'Réponse remise'
        : (handed(receipt.recipients, scope.board, true).join(' ') || 'Réponse remise');
    setRemitted({ for: inlineQuestion?.id ?? receipt.id, orderQuestion: orderQid, text, afterMove: !sent || !asks(order) });
    setPinnedItem(undefined);
    setSuccessor(undefined);
    question?.onAnswered(receipt, draft, sent);
    queueMicrotask(() => {
      if (document.activeElement === document.body) heading.current?.focus({ preventScroll: true });
    });
  };
  const openSheetQuestion = (id: string, detail?: Detail) => {
    if (currentItem?.question?.id && id !== inlineQuestion?.id) setSuccessor({ of: currentItem.question.id, id, detail });
    else question?.open(id, detail);
  };
  const rescueQuestionFocus = useCallback((el: HTMLElement | null) => {
    if (!el) return;
    return () => {
      if (el.contains(document.activeElement))
        queueMicrotask(() => {
          if (document.activeElement === document.body) heading.current?.focus({ preventScroll: true });
        });
    };
  }, []);
  const hasQuestionCard = !!(inlineQuestion || lostQuestion);
  const [questionSeen, seeQuestion] = useState(true);
  useLayoutEffect(() => {
    if (!cardOnScreen || !hasQuestionCard || whole) {
      seeQuestion(true);
      return;
    }
    const root = box.current;
    const card = root?.querySelector<HTMLElement>('[data-part=order-part][data-step=question]');
    if (!root || !card) {
      seeQuestion(true);
      return;
    }
    const check = () => {
      const r = root.getBoundingClientRect();
      const c = card.getBoundingClientRect();
      if (!r.height || !c.height) return;
      const top = Math.max(r.top, clearing(root).top);
      const visible = Math.min(c.bottom, r.bottom) - Math.max(c.top, top);
      seeQuestion(visible >= Math.min(c.height * 0.35, 64));
    };
    check();
    root.addEventListener('scroll', check, { passive: true });
    const sizes = new ResizeObserver(check);
    sizes.observe(root);
    sizes.observe(card);
    return () => {
      root.removeEventListener('scroll', check);
      sizes.disconnect();
    };
  }, [cardOnScreen, hasQuestionCard, inlineQuestion?.id, lostQuestion?.key, whole]);
  const started = !!pr || tally.versions > 0;
  const starts = isStarting(order);
  const objected = objections(version.order);
  const objectionMode = objectionModeOf(version.order);
  const sameObjection = version.full && objectionStamp(version.full) === objectionStamp(version.order) ? version.full : undefined;
  const fixTarget = agentOf(scope, member);
  const fixTo = fixTarget ? JSON.stringify(fixTarget) : undefined;
  const fix = fixDraftAt(scope, order.id).use();
  const fixSent = !!fix?.sent && fixWent(fix, objectionStamp(order), fixTo);
  const [objectionSeen, seeObjection] = useState(false);
  useLayoutEffect(() => {
    if (objectionMode !== 'settle' || whole) {
      seeObjection(false);
      return;
    }
    const root = box.current;
    const card = root?.querySelector<HTMLElement>('[data-part=objection]');
    if (!root || !card) {
      seeObjection(false);
      return;
    }
    const stickyTop = (root: HTMLElement) => {
      const bar = root.querySelector<HTMLElement>(sided ? '.order-who' : '.order-steps');
      return bar && getComputedStyle(bar).position === 'sticky' ? bar.getBoundingClientRect().bottom : root.getBoundingClientRect().top;
    };
    const check = () => {
      const r = root.getBoundingClientRect();
      const focus = card.querySelector<HTMLElement>('.order-choices') ?? card;
      const c = focus.getBoundingClientRect();
      const top = Math.max(r.top, stickyTop(root));
      const bottom = Math.min(r.bottom, root.querySelector<HTMLElement>('.order-foot')?.getBoundingClientRect().top ?? r.bottom);
      const visible = Math.min(c.bottom, bottom) - Math.max(c.top, top);
      seeObjection(visible >= Math.min(c.height * 0.6, Math.max(24, (bottom - top) * 0.5)));
    };
    check();
    root.addEventListener('scroll', check, { passive: true });
    const sizes = new ResizeObserver(check);
    sizes.observe(root);
    sizes.observe(card);
    return () => {
      root.removeEventListener('scroll', check);
      sizes.disconnect();
    };
  }, [objectionMode, whole, sided, told]);
  const toObjection = () => {
    if (whole) flushSync(() => open(false));
    if (told) flushSync(() => tell(false));
    const root = box.current;
    const card = root?.querySelector<HTMLElement>('[data-part=objection]');
    if (!root || !card) return;
    /** Focus leaves `.order-foot` first so `--end` restores its full foot height before scrolling. */
    card.focus({ preventScroll: true });
    const choices = card.querySelector<HTMLElement>('.order-choices') ?? card;
    const r = root.getBoundingClientRect();
    const bar = root.querySelector<HTMLElement>(sided ? '.order-who' : '.order-steps');
    const topBar = Math.max(r.top, bar && getComputedStyle(bar).position === 'sticky' ? bar.getBoundingClientRect().bottom : r.top);
    const footTop = root.querySelector<HTMLElement>('.order-foot')?.getBoundingClientRect().top ?? r.bottom;
    const pad = 8;
    const cr = card.getBoundingClientRect();
    const ch = choices.getBoundingClientRect();
    if (cr.height + pad * 2 <= footTop - topBar) {
      if (cr.top < topBar + pad) root.scrollTop += cr.top - (topBar + pad);
      else if (cr.bottom > footTop - pad) root.scrollTop += cr.bottom - (footTop - pad);
    } else {
      root.scrollTop += ch.bottom - (footTop - pad);
    }
    still.hold();
  };
  const afterAside = () => {
    const target =
      box.current?.querySelector<HTMLElement>('[data-part=act] [data-part=does] [role=link], [data-part=act] [data-part=does] button:not([aria-label^="Écrire"])') ??
      box.current?.querySelector<HTMLElement>('[data-part=objection] [data-part=reopen]') ??
      box.current?.querySelector<HTMLElement>('[data-part=act]');
    target?.focus({ preventScroll: true });
  };
  const onObjectionLeave = () => {
    for (const one of [box.current?.querySelector<HTMLElement>('[data-part=act]'), box.current?.querySelector<HTMLElement>('.order-notes'), heading.current])
      if (document.activeElement === document.body) one?.focus({ preventScroll: true });
  };
  /** What others say of the change has its own column once there is some of it, or once its owner needs it. */
  const wide = started && (version.order.who === 'owner' || review.mark !== 'next' || tally.logic + tally.threat > 0 || checks.mark === 'bad');
  const pull = version.seen;
  const known = scope.board.desktop.personalDetail ? pull?.known : undefined;
  /** The merge is not offered while the owner has corrections that did not leave. */
  const held = useLeftToSend(scope, pr?.url);
  /** Even without the files or their agent, what waits can still be read and withdrawn. */
  const address = pullAt(pr?.url);
  const writing = correctionsOf(scope, address).open.useOf(Boolean);
  const change = pull ?? (address && { ...address, state: '' });
  const merging = state.act === 'Fusionner' && !recalled;
  const title = order.title || order.slug;
  const heard = heardOf(version.order);
  const stand = expected && standOf(expected, heard);
  const resultEntry =
    resultStatus.step?.[0] === 'destructive'
      ? { id: 'result' as const, name: 'Résultat', look: resultStatus.step[0], says: resultStatus.step[1] }
      : stand
        ? { id: 'result' as const, name: 'Résultat', ...(heard === 'again' ? again : { look: stand[0], says: stand[1] }) }
        : resultStatus.shown
          ? { id: 'result' as const, name: 'Résultat', look: resultStatus.step?.[0] ?? ('muted' as const), says: resultStatus.step?.[1] ?? 'à voir' }
          : undefined;
  const counted = objected ? `${objected} ${objected > 1 ? 'objections' : 'objection'}` : version.order.remarks ? remarksOf(version.order.remarks) : undefined;
  const parts: Entry[] = [
    ...(cause
      ? [
          { id: 'held' as const, name: 'Ce qui bloque', look: state.mark, says: '' },
          { id: 'ways' as const, name: 'Reprendre', look: 'attention' as const, says: markSays.mine },
        ]
      : []),
    ...(hasQuestionCard ? [{ id: 'question' as const, name: 'Question', look: 'attention' as const, says: markSays.mine }] : []),
    ...(!started ? [{ id: plan.phase, name: plan.name, count: planAt(plan, order), ...stateIn(plan, !!cause) }] : resultEntry ? [resultEntry] : []),
    {
      ...{ id: code.phase, name: started ? 'Changement' : code.name, ...stateIn(code, !!cause) },
      ...(unread !== undefined && { count: unread ? `${figure(unread)} à lire` : 'tout lu' }),
      ...(unread && code.mark === 'done' && !rereads(code) && { look: 'read' }),
    },
    { id: checks.phase, name: checks.name, ...stateIn(checks, !!cause) },
    { id: review.phase, name: review.name, count: counted, ...stateIn(review, !!cause), ...(review.mark === 'mine' && objected > 0 && { look: 'warning' }) },
    ...(cause ? [] : [{ id: merge.phase, name: merge.name, ...stateIn(merge, false) }]),
  ];

  /** Leads to one of its steps, and takes the focus there unless it is `apart`, with who went elsewhere. */
  function go(step: Place, apart = false) {
    /** The talk covers the page in one column, and the act wherever the foot has one line. */
    if (whole && (step === 'ready' ? folds : !sided)) flushSync(() => open(false));
    /** What is left to its owner is what holds it: the top of the page says it. */
    if (cause && step === 'ready') {
      still.toTop();
      contents.current!.ask('held');
      box.current!.querySelector<HTMLElement>('[data-step=held] h2')!.focus({ preventScroll: true });
      return;
    }
    if (step === 'ready') {
      flushSync(() => tell(true));
      contents.current!.ask(step);
      const act = box.current!.querySelector<HTMLElement>('[data-part=act]');
      /** Without a connection nobody knows what is left: the last words of its agent say of when they are. */
      if (!apart) (act ?? box.current!.querySelector<HTMLElement>('.order-notes')!).focus({ preventScroll: !!act });
      return;
    }
    const part = box.current!.querySelector<HTMLElement>(`[data-part=order-part][data-step=${step}]`);
    if (!part) return;
    /** An open foot covers what it leads to. */
    if (told) flushSync(() => tell(false));
    part.scrollIntoView({ block: 'start' });
    contents.current!.ask(step);
    still.hold();
    if (!apart) part.querySelector<HTMLElement>('h2, h3, [tabindex]')?.focus({ preventScroll: true });
  }
  const page = useRef<HTMLElement>(null);
  const arrive = useEffectEvent(() => {
    if (!aim) return;
    if (aim.starts) rise(box.current!);
    arrived(page.current!);
    /** Its page has its place by then, and the talk that covers a step can leave: both wait for the end of this drawing. */
    if (aim.step) queueMicrotask(() => go(aim.step!, !page.current!.contains(document.activeElement)));
  });
  useLayoutEffect(() => arrive(), [aim]);

  /** To the version that came: its page is read from its first line. */
  const toLatest = () => {
    flushSync(() => {
      if (!sided) open(false);
      turnOn();
    });
    still.toTop();
    heading.current!.focus({ preventScroll: true });
  };

  /** Where the page was read when its talk took its place. */
  const left = useRef(0);
  /** Where the talk was read before a rotation moved it between the sheet and its margin. */
  const talkAt = useRef<{ end: boolean; row?: string; top?: number }>({ end: true });
  const talking = (to: boolean) => {
    if (to && !whole) {
      left.current = box.current!.scrollTop;
      talkAt.current = { end: true };
    }
    open(to);
    tell(false);
  };
  const layout = useRef({ whole, sided });
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const track = () => {
      if (layout.current.sided !== matchMedia(beside).matches) return;
      if (!layout.current.whole || layout.current.sided) left.current = el.scrollTop;
      else talkAt.current = still.where();
    };
    for (const moves of ['scroll', 'click']) el.addEventListener(moves, track, { passive: true });
    return () => {
      for (const moves of ['scroll', 'click']) el.removeEventListener(moves, track);
    };
  }, []);
  useLayoutEffect(() => {
    const was = layout.current;
    layout.current = { whole, sided };
    if (!was.whole) return;
    if (!whole || (!was.sided && sided)) still.toTop(was.sided ? box.current!.scrollTop : left.current);
    else if (was.sided && !sided) {
      if (talkAt.current.end) still.toEnd();
      else still.at(talkAt.current.row, talkAt.current.top);
    }
  }, [whole, sided]);
  /** The field can leave with the talk: who wrote in it goes on from the title. */
  const close = () => {
    flushSync(() => talking(false));
    if (adrift() || document.activeElement?.matches('[data-hides=field] textarea')) heading.current!.focus({ preventScroll: true });
  };
  useBack(shown && whole, close, 'sheet');

  /** The act that freed it leaves with the focus: who pressed it goes on from the title, which says that the work does too. */
  const freed = useRef(false);
  const leaves = useCallback((el: HTMLElement | null) => () => {
    freed.current = !!el?.contains(document.activeElement);
    /** A hint that left alone changes nothing else here: only the focus has to go on. */
    queueMicrotask(() => {
      if (freed.current && document.activeElement === document.body) heading.current?.focus({ preventScroll: true });
      freed.current = false;
    });
  }, []);
  const was = useRef(cause?.kind);
  useLayoutEffect(() => {
    if (was.current === cause?.kind) return;
    was.current = cause?.kind;
    if (freed.current) {
      still.toTop();
      const pending = acts.waits && box.current!.querySelector<HTMLElement>('[data-part=act] [data-part=does] > button:last-child');
      if (pending) pending.focus();
      else heading.current!.focus({ preventScroll: true });
    }
    freed.current = false;
    const timed = shown ? moving() : undefined;
    if (timed) box.current!.querySelector(cause ? '.order-held' : '.order-body')!.animate([{ opacity: 0.3, translate: '0 8px' }, {}], timed('settle', 'out'));
  }, [cause?.kind]);
  const chief = talk && ((words?: Partial<ChatReference>) => {
    const one = parts.find(({ id }) => id === contents.current!.at);
    const step = one ? `, ${one.name}` : '';
    talk.open({ label: title + step, canonical: `order:${order.id} « ${title.replace(/\s+/g, ' ')} » (${order.project})${step}`, ...words });
  });
  /** What holds it, and its foot, speak of the last version: what they lead to is shown first. */
  const goNow = (to: Place) => {
    if (waits) toLatest();
    go(to);
  };
  /** What stops it is asked from its menu: it waits in the foot, unless one of the ways out has it. */
  const apart = !cause || ((acts.waits || !!acts.problem) && !holds!.ways.some(({ does }) => (does?.act === 'hint' ? 'retry' : does?.act) === acts.about));
  const chooses = !apart && folds;
  /** Nobody decides here of a version that this page did not show them. */
  const button =
    !apart || (cause && !acts.waits) ? undefined : waits && decides && !acts.waits ? (
      <Button key="version" variant="default" onClick={toLatest}>
        {newer ? `Lire la version ${newer}` : 'Lire le nouveau commit'}
      </Button>
    ) : ahead && decides && !acts.waits ? (
      <p key="ahead" className="fact">
        Fleet n’a pas encore contrôlé ce commit. {state.act} revient quand ce sera fait.
      </p>
    ) : merging && held > 0 && !acts.waits ? (
      <p key="held" className="fact">
        Pour fusionner sans attendre, retire {held > 1 ? 'tes corrections' : 'ta correction'}.
      </p>
    ) : (
      actOf({
        order, state, acts, recalled, answer: hasQuestionCard || remitted ? undefined : answer, blocked,
        question: hasQuestionCard && !questionSeen ? () => go('question') : undefined,
        objection: objectionMode === 'settle' ? { seen: objectionSeen, go: toObjection, fixSent } : undefined,
        next: onward.next,
      })
    );
  /** Whom the owner can write to, when this window can hold a talk with them. */
  const target = addressOf(scope, member);
  const write = target
    ? () => {
        flushSync(() => talking(true));
        onToField(field.current);
      }
    : undefined;

  function key(e: KeyboardEvent<HTMLElement>) {
    if (e.key !== 'Escape' || e.defaultPrevented || composing(e.nativeEvent) || !e.currentTarget.contains(e.target as Node)) return;
    const writes = e.target instanceof HTMLTextAreaElement;
    /** In one column the title is under the talk. */
    if (whole && !(writes && sided)) close();
    else if (!writes && !up) return;
    else if (!writes) up!();
    if (writes) heading.current!.focus({ preventScroll: true });
    e.preventDefault();
  }

  /** Its own reading says what its merge did not wait for, or that nothing was noted. Until it comes, what is not given does. */
  const lacked = full?.phase === 'delivered' ? full.missingAtMerge : order.evidence.filter((piece) => !isGiven(piece)).map(({ name }) => name);
  const missing = (order.phase === 'delivered' && lacked) || [];
  const arrivedAt = version.full && sameVersion(version.full, version.order) ? version.full.facts.filter(({ kind }) => kind === 'submit').at(-1)?.at : undefined;
  const last = full?.facts.at(-1);
  /** Since when it is held, or since when it goes on again, takes the place of its version. */
  const stands = cause && blocks(cause)
    ? { word: 'Bloqué', says: [order.waitsSince && dated('depuis', order.waitsSince, now), holds!.after].filter(Boolean).join(', ') }
    : !cause && !closed && last?.kind === 'retry' && last.at !== null
      ? { word: 'Reparti', says: dated('à', last.at, now) }
      : undefined;
  return (
    <section
      ref={box}
      aria-label="Ordre"
      data-part="sheet"
      data-sheet-id={order.id}
      data-question={hasQuestionCard || undefined}
      data-question-away={(hasQuestionCard && !questionSeen) || undefined}
      data-talk={whole || undefined}
      data-offline={offline || undefined}
      className="scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none] data-offline:**:data-[part=turning]:animate-none"
      onScroll={() => contents.current!.track()}
      onKeyDown={key}
    >
      <article ref={page} aria-label={title} className="order-one">
        <div className="order-sheet">
          <header className="order-head">
            <div data-part="meta">
              {up && (
                <Button variant="ghost" data-part="up" className="gap-1 px-1.5 text-fact font-normal" onClick={up}>
                  <ChevronLeft aria-hidden className="-ml-1.5 size-4" />
                  {upLabel}
                </Button>
              )}
              {up && upProject === order.project ? null : onProject ? (
                <Button variant="ghost" className="px-1.5 text-fact font-normal" onClick={onProject}>
                  {order.project}
                </Button>
              ) : (
                <span>{order.project}</span>
              )}
              {pr && <PullLink pr={pr} />}
              <span className={closed ? undefined : 'under:hidden'}>
                {closed ? `${order.phase === 'delivered' ? 'fusionné' : 'abandonné'} ${dated('à', order.closedAt!, now)}` : `demandé ${dated('à', order.createdAt, now)}`}
              </span>
              <ToolMenu
                side="bottom"
                align="end"
                trigger={
                  <Button variant="ghost" size="icon" className="ml-auto" aria-label="Autres actions">
                    <Ellipsis aria-hidden className="size-4" />
                  </Button>
                }
              >
                <ToolLine tool={{ label: 'Temps et jetons', open: () => show(true) }} />
                {work && <ToolLine tool={{ label: 'Voir son travail', open: work }} />}
                {chief && <ToolLine tool={{ label: talk!.label, open: chief }} />}
                {acts.tools.length > 0 && <MenuRule />}
                {acts.tools.map((tool) => <ToolLine key={tool.label} tool={tool} />)}
              </ToolMenu>
            </div>
            <div data-part="name">
              <h1
                ref={heading}
                tabIndex={-1}
                className="outline-none"
                onKeyDown={(e) => {
                  if (inlineQuestion && !whole && /^[1-9]$/.test(e.key) && singleKeys()) questionKeys.current?.(e);
                }}
              >
                {title}
              </h1>
              <p>
                {stands ? <b>{stands.word}</b> : tally.versions > 0 ? <b>Version {tally.versions}</b> : !started && !closed && <b>Lancé</b>}
                {waits ? (
                  <Button variant="link" className="arrive border-0 p-0 text-fact text-foreground pointer-coarse:-my-3.25" onClick={toLatest}>
                    {came}
                  </Button>
                ) : stands ? (
                  stands.says && <span>{stands.says}</span>
                ) : tally.versions > 0 ? (
                  arrivedAt && <span>arrivée {dated('à', arrivedAt, now)}</span>
                ) : (
                  !started && !closed && <span>{starts ? dated('à', order.createdAt, now) : 'pas encore de version'}</span>
                )}
              </p>
            </div>
            {children}
          </header>
          <Steps ref={contents} row={pinned.steps} box={box} all={parts} go={go} />
          {!closed && order.who === 'agent' && order.suspended == null && <Silent scope={scope} member={member} offline={offline || recalled} onSent={onSent} />}
          {!closed && <Holding ref={leaves} {...{ scope, order, member, acts, offline, now, start, acted, onSent, cause, hold: holds, go: goNow, falls }} />}
          {cardOnScreen && hasQuestionCard && question && (
            <section
              data-part="order-part"
              data-step="question"
              aria-label="Question"
              className="order-question group/decision"
            >
              {lostQuestion?.question ? (
                <LostDecision
                  question={lostQuestion.question}
                  name={lostQuestion.name}
                  whole={lostQuestion.whole}
                  thread={lostQuestion.thread}
                  headingId={`lost-${order.id}`}
                  at={now}
                  readOnly={!!lostKnown}
                  leftOut={question.leftOut}
                  openQueue={question.openQueue}
                  saved={lostQuestion.question.id ? draftOf(scope, lostQuestion.question.id, question.memory) : undefined}
                  next={otherOrderQuestions}
                  reach={reachQuestion}
                  openAll={question.openAll}
                  leave={() => {
                    flushSync(() => setLostItem(undefined));
                    if (document.activeElement === document.body) heading.current?.focus({ preventScroll: true });
                  }}
                />
              ) : inlineQuestion ? (
                <div key={`${inlineQuestion.id}:${visit}`} ref={rescueQuestionFocus}>
                  <Decision
                    words={inlineQuestion.words}
                    comes={cardState.follows}
                    told={remitted && remitted.for !== inlineQuestion.id ? remitted.text : undefined}
                    memory={question.memory}
                    scope={scope}
                    id={inlineQuestion.id}
                    initialDetail={inlineQuestion.detail}
                    open={openSheetQuestion}
                    onAnswered={onSheetAnswered}
                    keys={questionKeys}
                    idle={whole && !sided}
                    refresh={question.refresh}
                    next={nextQuestions}
                    reach={reachQuestion}
                    openAll={question.openAll}
                  />
                </div>
              ) : null}
            </section>
          )}
          {!hasQuestionCard && remitted && !closed && (
            <p role="status" data-part="answered" className="order-answered">
              {remitted.text}
            </p>
          )}
          <div className="order-body" data-wide={wide || undefined}>
            <div>
              {outcome}
              {!started ? (
                <Plan step={plan} look={stateIn(plan, !!cause).look} order={version.order} by={by} skew={skew} offline={offline} />
              ) : (
                <ResultSection
                  scope={scope}
                  pull={change}
                  head={known?.head ?? pr?.head}
                  expectations={expected}
                  heard={heard}
                  active={shown && (sided || !whole)}
                  corrects={!!member && !isFinished(member) && hears(member) && !!target && !!scope.board.desktop.agentSend}
                  past={waits}
                  margin={sided && !whole ? levels : null}
                  onStatus={setResultStatus}
                />
              )}
              <Change
                step={code}
                order={version.order}
                crossed={crossed}
                head={known?.head}
                slot={hold}
                draft={<OrderDraftChange scope={scope} order={order} member={member} opens={sided ? 1 : 0} />}
              >
                {change && (known || held || writing) ? (
                  <PullSection
                    scope={scope}
                    pull={change}
                    opens={sided ? Infinity : 0}
                    active={shown && (sided || !whole)}
                    corrects={!!member && !isFinished(member) && hears(member) && !!target && !!scope.board.desktop.agentSend}
                    past={waits}
                    title={heading}
                    holder={{ said: slot, left: count, margin: sided && !whole ? levels : null, handled }}
                  />
                ) : undefined}
              </Change>
            </div>
            <div>
              <Checks
                step={checks}
                order={version.order}
                caution={cautionOf(version.order)}
                scope={scope}
                newer={
                  waits
                    ? { label: newer ? `Lire la version ${newer}` : 'Lire le nouveau commit', act: toLatest }
                    : { label: 'Actualiser l’ordre', act: acted, disabled: offline }
                }
              />
              <Reviews
                step={review}
                order={version.order}
                full={objectionMode ? sameObjection : decides && version.full && !sameVersion(version.full, version.order) ? undefined : version.full}
                inCard={!!objectionMode}
              />
            </div>
            <Course flow={flow} order={version.order} started={started} />
          </div>
          {change && <Withdrawn scope={scope} pull={change} shown={shown} />}
        </div>
        <Margin
          scope={scope}
          title={title}
          order={order}
          full={full}
          state={state}
          member={member}
          pull={change}
          seenHead={known?.head ?? pr?.head}
          staleVersion={waits}
          onReadLatest={toLatest}
          held={merging && !waits}
          by={by}
          skew={skew}
          offline={offline}
          shown={shown}
          whole={whole}
          talk={talking}
          chief={chief}
          onSent={onSent}
          folds={folds}
          acts={!!button || chooses}
          told={apart && (acts.waits || !!acts.problem)}
          field={field}
          head={pinned.who}
          foot={pinned.foot}
          levels={level}
          handled={under}
          hold={(comes, keep) => !sided && still.hold(comes, keep)}
          toEnd={(asks) => !sided && still.toEnd(asks)}
          lead={(row) => !sided && still.lead(row)}
          talkAt={talkAt}
          objection={
            objectionMode && (
              <Objection
                scope={scope}
                order={version.order}
                full={sameObjection}
                lost={lost}
                mode={objectionMode}
                member={member}
                by={by}
                acts={acts}
                offline={offline}
                recalled={recalled}
                waits={waits}
                newer={newer}
                toLatest={toLatest}
                ahead={ahead}
                afterAside={afterAside}
                onLeave={onObjectionLeave}
                onSent={onSent}
              />
            )
          }
        >
          {chooses && <Choose box={box} go={() => go('ways')} write={write} />}
          {apart && (
            <Act
              order={order}
              state={state}
              acts={acts}
              files={{ left: unread, apart: !!known && !!order.pr?.head && known.head !== order.pr.head }}
              missing={missing}
              late={late}
              at={now}
              button={button}
              drop={onward.drop}
              offline={offline}
              folds={folds}
              open={told}
              unfold={tell}
              go={goNow}
              write={write}
              inCard={objectionMode === 'settle' && !whole}
            />
          )}
        </Margin>
      </article>
      <p role="status" className="sr-only">
        {title} : {state.now} {[briefly(leftOf(order)), late && `État ${dated('de', late, now)}`, waits && came].filter(Boolean).join('. ')}
      </p>
      {acts.asks}
      {spent && <Spent order={order} title={title} close={() => show(false)} />}
    </section>
  );
}
