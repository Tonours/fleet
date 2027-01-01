import { X } from 'lucide-react';
import { createContext, use, useLayoutEffect, useRef, useState, type MouseEvent, type ReactNode, type RefObject } from 'react';
import { createPortal } from 'react-dom';
import { option } from '#components/spaces';
import { StatusMark } from '#components/status-label';
import { useFalls } from '#components/ui/button';
import { freeOver, gap } from './free';
import type { Called } from './inHand';
import { clearing, isPinned } from './inView';
import { phone } from './media';
import { moving } from './motion';
import { Ring } from './Ring';

/** The foot of the conversation, of the page of an agent or of the sheet of an order, or a row of its own under a page that has none. */
export type Seat = 'talk' | 'page' | 'sheet' | 'row' | 'talk-row';

interface Given {
  seat: Seat;
  /** The works that began to wait elsewhere. The card holds the first one and counts the others. */
  works: readonly Called[];
  /** The one whose question stands in the conversation: in view, it needs no card. */
  stands?: Called;
  /** The keyboard of a phone has its room. */
  away: boolean;
  /** Its figure along the top, which a key goes to. */
  figure: (work: Called) => number | undefined;
  open: (work: Called) => void;
  later: (work: Called) => void;
}

const Calls = createContext<(Given & { risen: RefObject<boolean> }) | undefined>(undefined);

/** Under it each foot can hold the card. It rises once: it is there on the next page, and once the keyboard has gone. */
export function Calling({ children, ...given }: Given & { children: ReactNode }) {
  const risen = useRef(false);
  const calls = given.works.length > 0;
  useLayoutEffect(() => {
    if (!calls) risen.current = false;
  }, [calls]);
  return <Calls.Provider value={{ ...given, risen }}>{children}</Calls.Provider>;
}

/** A page that is kept out of sight hears of no call: no card has it drawn again. */
export function Hearing({ hears, children }: { hears: boolean; children: ReactNode }) {
  const given = use(Calls);
  return <Calls.Provider value={hears ? given : undefined}>{children}</Calls.Provider>;
}

/**
 * The card, for the foot that says where it is. `inSight` when the question that stands there is in view. The foot of a
 * page that is out of sight says nothing: no card has it drawn again.
 */
export function useCall(here: Seat | false, inSight = true): ReactNode {
  const given = here ? use(Calls) : undefined;
  const below = here === 'talk' && given?.seat === 'talk-row';
  const works = !given || given.away || (!below && given.seat !== here) ? [] : given.works.filter((work) => !inSight || work !== given.stands);
  const [work] = works;
  const falls = useFalls(work?.turn);
  if (!given || !work) return null;
  const card = <Card {...given} work={work} others={works.length - 1} falls={falls} />;
  return below ? inRow(card) : card;
}

function inRow(card: ReactNode) {
  const slot = document.getElementById('calls');
  return slot && createPortal(<div className="call-row gutter">{card}</div>, slot);
}

/** The row that it has under a page without a foot, or in a window so low that a foot scrolls away with its page. */
export function CallRow({ here = 'row' }: { here?: 'row' | 'sheet' }) {
  const call = useCall(here);
  return call && inRow(call);
}

const sentence = ({ says }: Called) => (/[.?!…]$/.test(says) ? says : `${says}.`);
const counted = (others: number) => (others > 1 ? `${others} autres` : '1 autre');

/** One voice: the last of these works, once it begins to call, else what waits, once that changes. Neither is said twice. */
export function useVoice(count: string, works: readonly Called[], stands?: Called) {
  const calls = works.filter((work) => work !== stands);
  const call = calls.at(-1);
  const turn = works.at(-1)?.turn ?? 0;
  const others = calls.length - 1;
  const [voice, speak] = useState({ count, turn, told: turn, says: count });
  if (voice.count !== count || voice.turn !== turn)
    speak({
      count,
      turn,
      told: Math.max(voice.told, turn),
      says:
        call && call.turn > voice.told
          ? `${call.name} t’attend. ${sentence(call)}${others > 0 ? ` Et ${counted(others)}.` : ''}`
          : voice.count !== count ? count : '',
    });
  return voice.says;
}

/** What the card never stands on, on the page of each foot. */
const blocks =
  '[data-part=transcript] > *, :is([data-part=subject], .order-notes) > :not([data-part=strut]) > :not(.foot), .order-who, .order-sheet > *';

/** What stands in another column than this foot, or nowhere. */
const isBeside = (one: DOMRect, foot: DOMRect) => one.right <= foot.left || one.left >= foot.right;

/** What goes by over this foot: its page, or the talk with the agent of an order where that one moves alone. */
function passing(foot: HTMLElement, page: HTMLElement) {
  const talk = foot.parentElement!.querySelector<HTMLElement>(':scope > [data-whole]');
  return talk && getComputedStyle(talk).overflowY === 'auto' ? talk : page;
}

/**
 * How far under this `foot`, which has grown by the `room` of the card, is what has the keyboard on its page. Nothing
 * when it was out of view already, nor for a page or a box that has it as a whole.
 */
function hidden(page: Element, foot: Element, room: number) {
  const held = document.activeElement;
  if (!held || !page.contains(held) || held.querySelector('button, a')) return 0;
  const opening = held.closest('[data-part=opening]');
  if (opening && isPinned(opening)) return 0;
  const acts = opening && !held.closest('.acts') && held.closest('[data-part=ask-decision]')?.querySelector('.acts');
  const more = acts && getComputedStyle(acts).position === 'sticky' ? acts.getBoundingClientRect().height : 0;
  const box = (held.closest('.choice-row') ?? held).getBoundingClientRect();
  const edge = foot.getBoundingClientRect();
  const by = box.bottom + gap + more - edge.top;
  return by <= room + 2 * gap && !isBeside(box, edge) ? Math.max(0, by) : 0;
}

/** Puts the card in a free place over its foot, else in it. As it goes there, what was in view stays in view. */
function settle(card: HTMLElement, foot: HTMLElement, page: HTMLElement) {
  const over = passing(foot, page);
  const stood = card.dataset.free !== undefined;
  const own = card.getBoundingClientRect().height;
  const room = () => own + parseFloat(getComputedStyle(card).marginBottom);
  const left = () => over.scrollHeight - over.clientHeight - over.scrollTop;
  const { top, bottom } = clearing(over);
  const gives = stood ? 0 : room();
  /** The page gets shorter as the card leaves the foot: what is read there can come down by as much as it then lacks. */
  const lacks = Math.max(0, gives - left());
  const edge = foot.getBoundingClientRect();
  const by = bottom <= top || matchMedia(phone).matches
    ? undefined
    : freeOver(
        { top, bottom: bottom + gives, own },
        [...over.querySelectorAll(blocks)]
          .map((el) => el.getBoundingClientRect())
          .filter((box) => !isBeside(box, edge))
          .map(({ top, bottom }) => ({ top, bottom: bottom + lacks })),
      );
  if (by !== undefined) {
    card.dataset.free = '';
    card.style.setProperty('--free', `${by}px`);
    return;
  }
  if (!stood) return;
  /** What was read to its end still is: the conversation alone sees to that by itself. */
  const ended = !page.matches('main') && over.scrollTop > 0 && left() < 1;
  delete card.dataset.free;
  const further = Math.max(ended ? left() : 0, foot.contains(document.activeElement) ? 0 : hidden(over, foot, room()));
  if (further) over.scrollTop += further;
}

/** Where the card stood before it began to take other places, and when it took the last one. */
interface Moved {
  from: DOMRect;
  since: number;
}
const moves = (moved?: Moved): moved is Moved => !!moved && Date.now() - moved.since < 300;
/** A press meant for what stood where the card has just come. The keyboard, which reports no count, is not concerned. */
const strays = ({ detail, clientY }: MouseEvent, moved?: Moved) =>
  detail > 0 && moves(moved) && (clientY < moved.from.top || clientY > moved.from.bottom);

/** What is put off fades where it stood. It has already given its room back: this is a picture of it. */
function fade(card: HTMLElement) {
  const timed = moving();
  if (!timed) return;
  const { left, top, width } = card.getBoundingClientRect();
  const picture = card.cloneNode(true) as HTMLElement;
  picture.inert = true;
  delete picture.dataset.free;
  Object.assign(picture.style, { position: 'fixed', zIndex: 20, left: `${left}px`, top: `${top}px`, width: `${width}px`, margin: 0 });
  document.body.append(picture);
  void picture.animate({ opacity: [1, 0] }, timed('leave', 'in')).finished.finally(() => picture.remove());
}

function Card({ work, others, figure, open, later, falls, risen }: Given & {
  work: Called;
  others: number;
  falls: (e: MouseEvent) => boolean;
  risen: RefObject<boolean>;
}) {
  const card = useRef<HTMLElement>(null);
  const moved = useRef<Moved>(undefined);
  const misses = (e: MouseEvent) => falls(e) || strays(e, moved.current);
  const { turn, name, whole = name, at, mark, word, says } = work;
  const place = figure(work);

  useLayoutEffect(() => {
    const el = card.current!;
    const timed = !risen.current && moving();
    risen.current = true;
    if (timed) el.animate([{ translate: '0 0.5rem' }, {}], timed('settle', 'out'));
    const page = el.closest<HTMLElement>('[data-part=split] > *') ?? document.querySelector<HTMLElement>('[data-part=split]')!;
    /** What had the focus leaves: the sheet title or the reading area takes it, where Enter presses nothing. */
    return () => {
      if (!el.contains(document.activeElement)) return;
      queueMicrotask(() => {
        if (document.activeElement !== document.body) return;
        const title = [...page.querySelectorAll<HTMLElement>('.order-head h1, [data-part=subject], [data-part=sheet], main')].find(
          (one) => one.getClientRects().length && getComputedStyle(one).visibility === 'visible',
        );
        const target = title?.querySelector<HTMLElement>('.order-head h1') ?? title;
        const rest = target?.getClientRects().length ? target : title ?? page;
        if (rest.tabIndex < 0) rest.tabIndex = -1;
        rest.focus({ preventScroll: true });
      });
    };
  }, []);

  /** Another work takes its place: the card itself has the focus, not an act that would open or put off that one. */
  const shown = useRef(turn);
  useLayoutEffect(() => {
    if (shown.current !== turn && card.current!.contains(document.activeElement)) card.current!.focus({ preventScroll: true });
    shown.current = turn;
  }, [turn]);

  useLayoutEffect(() => {
    const el = card.current!;
    const foot = el.closest<HTMLElement>('.foot');
    const page = foot?.closest<HTMLElement>('main, [data-part=subject], [data-part=sheet]');
    if (!foot || !page) {
      delete el.dataset.free;
      const row = el.parentElement!;
      const by = hidden(document.querySelector('[data-part=split]')!, row, row.offsetHeight);
      const main = document.activeElement?.closest('[data-part=opening]')?.closest('main');
      if (main) main.scrollTop += by;
      else if (by) document.activeElement!.scrollIntoView({ block: 'nearest' });
      return;
    }
    settle(el, foot, page);
    let at = el.getBoundingClientRect();
    const look = () => {
      const from = at;
      settle(el, foot, page);
      at = el.getBoundingClientRect();
      if (Math.abs(at.top - from.top) > 1) moved.current = { from: moves(moved.current) ? moved.current.from : from, since: Date.now() };
    };
    const sizes = new ResizeObserver(look);
    const met = new WeakSet<Element>();
    const watch = () => {
      for (const one of [page, foot, ...page.querySelectorAll(blocks)]) {
        if (!met.has(one)) sizes.observe(one);
        met.add(one);
      }
    };
    const changes = new MutationObserver(() => {
      watch();
      look();
    });
    watch();
    changes.observe(page, { childList: true, characterData: true, subtree: true });
    page.addEventListener('scroll', look, { passive: true, capture: true });
    return () => {
      sizes.disconnect();
      changes.disconnect();
      page.removeEventListener('scroll', look, true);
    };
  }, []);

  return (
    <section
      ref={card}
      data-part="call"
      /** Out of the page until it has its place (`settle`). */
      data-free=""
      aria-label={`${name} t’attend`}
      tabIndex={-1}
      /** The field where its owner writes keeps the focus, and its caret. */
      onMouseDown={(e) => e.preventDefault()}
      className="relative mb-2.5 rounded-lg data-free:absolute data-free:inset-x-(--inset) data-free:bottom-[calc(100%+var(--free))] data-free:mb-0"
    >
      <button
        type="button"
        data-part="call-open"
        aria-keyshortcuts={place ? `Alt+${place}` : undefined}
        onClick={(e) => misses(e) || open(work)}
        className="grid w-full cursor-pointer grid-cols-[1.125rem_minmax(0,1fr)_auto] items-center gap-x-2.5 rounded-lg px-3 text-left phone:grid-cols-[1.125rem_minmax(0,1fr)] phone:pr-12"
      >
        {at === undefined ? <StatusMark tone={mark} className="size-4.5 animate-none phone:row-span-2" /> : <Ring at={at} tone={mark} className="phone:row-span-2" />}
        <span title={whole} className="col-span-2 truncate pr-7 text-sm/5 font-medium text-foreground phone:col-span-1 phone:pr-0">
          {name}
        </span>
        <span className="fact col-start-2 flex min-w-0 phone:hidden">
          <span title={says} className="truncate">{word}{others > 0 && ','}</span>
          {others > 0 && <span className="shrink-0 whitespace-pre"> et {counted(others)}</span>}
        </span>
        <span className="fact col-start-2 hidden min-w-0 phone:flex">
          <span className="truncate">{sentence(work)}</span>
          {others > 0 && <span className="shrink-0 whitespace-pre"> Et {counted(others)}.</span>}
        </span>
        <span className="flex items-baseline gap-2 text-sm/5 font-medium phone:hidden">
          Ouvrir
          {place && <span aria-hidden className="font-normal text-muted-foreground">{option(place)}</span>}
        </span>
      </button>
      <button
        type="button"
        data-part="call-later"
        aria-label={`Plus tard : ${name}`}
        title="Plus tard"
        onClick={(e) => {
          if (misses(e)) return;
          if (!others) fade(card.current!);
          later(work);
        }}
        className="absolute top-1.5 right-2 flex size-6 cursor-pointer items-center justify-center rounded-sm text-muted-foreground hover:bg-surface-strong hover:text-foreground phone:inset-y-0 phone:right-0 phone:h-full phone:w-12"
      >
        <X aria-hidden className="size-3.5" />
      </button>
    </section>
  );
}
