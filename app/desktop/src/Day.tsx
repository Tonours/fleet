import {
  memo,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type FocusEvent,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  type Ref,
  type RefObject,
  type TouchEvent,
} from 'react';
import { flushSync } from 'react-dom';
import { Go } from '#components/request';
import { StatusMark } from '#components/status-label';
import { ToolLine, ToolMenu, type Hung } from '#components/tool-menu';
import { Button } from '#components/ui/button';
import { dayAndHour } from './board';
import type { AnswerKeys } from './Decision';
import { heed, useHold } from './drag';
import { Asked, Sending, Steady, useOrderMenu, type WorkActs } from './FactoryLine';
import { clearing, inView, leads } from './inView';
import { moving } from './motion';
import { Since } from './OrderFlow';
import { usePoll } from './pollClock';
import { pullUrl } from './references';
import { Ring } from './Ring';
import { singleKeys } from './singleKeys';
import { useWebLink } from './WebLink';
import { aloneOf, gestures, haltOf, holding, titleOf, worksOf, type Day, type Gesture, type Held, type Kept, type Mine, type Work } from './works';

/** What the owner is asked, when it stands open at the top of the day. */
export interface Request {
  key: string;
  /** The id of its words: a screen reader says them after the title. */
  headingId: string;
  /** Its name, for a screen reader. */
  label: string;
  /** The owner opened it: it takes the top at once, even while a hand is on the list. */
  chosen: boolean;
  card: ReactNode;
}

interface Props {
  day: Day;
  acts: WorkActs;
  /** The hour of the daemon, against the one of this window. */
  skew: number;
  offline: boolean;
  /** The orders are still on their way: nothing is counted yet. */
  reading: boolean;
  /** Every source of the day answered. */
  whole: boolean;
  /** The waiting count is a lower bound (e.g. partial PR list or 50-request cap). */
  atLeast?: boolean;
  /** Counts the visits: another one starts without a hand on the list. */
  visit: number;
  /** The groups that the owner unfolded, kept while another page shows. */
  unfolded: RefObject<readonly string[]>;
  heading?: Ref<HTMLHeadingElement>;
  /** Under a finger: the search, the other views and the source, that the bar has no room for. */
  tools?: ReactNode;
  keys: AnswerKeys;
  /** The one that the page shows. An outage goes before it, unless it stood there first. */
  request?: Request;
  /** What stops Fleet, over the page. */
  strip?: ReactNode;
  /** What this reading leaves out, and what became of the last answer. */
  notes?: ReactNode;
  /** Existing review requests not already reachable from a PR row on this page, given the rows that it shows. */
  requests?: (rows: readonly Work[]) => ReactNode;
  /** Quiet tracked reviews, GitHub completeness gaps, and archive pagination kept folded on the day. */
  followedReviews?: (rows: readonly Work[]) => ReactNode;
  open: (work: Work) => void;
  /** Leads to what puts Fleet's own command back. */
  repair: () => void;
  /** Quiet links at the foot of the day (« À ton retour », « Ce soir », « Travaux finis »). */
  links?: readonly { label: string; open: () => void }[];
  /** Project pages reachable from the foot of the day, with any pending proposal or due review count. */
  projects?: readonly { name: string; count?: number; countLabel?: string; open: () => void }[];
  /** Due improvement reviews shown in a read-only factory where project pages are unavailable. */
  dueReviews?: readonly { id: string; title: string }[];
  /** True when the daemon supports orders but no project currently accepts them. */
  noProjects?: boolean;
  /** Writes a new work. */
  create?: () => void;
  /** Goes to the field for the Chief. */
  write?: () => void;
  /** False while hidden or peeking behind a back gesture. */
  shown?: boolean;
  /** Hidden while kept mounted in `<Activity mode="hidden">`. */
  hidden?: boolean;
}

/** How many rows show under a gesture, and in what goes on alone, before the others are asked for. */
const few = 5;
export const many = 8;

/** What can be on the list. Each finger is one, by its number. */
type Hand = 'mouse' | 'keys' | 'menu' | number;

/**
 * Whether a hand is on the list: the pointer over it, a finger, the keyboard in it, or the menu of one of its rows, with
 * what that menu asks. It is still there a moment after it left, so that who comes back finds the rows where they were.
 */
export function useHand(anew: unknown) {
  const [on, hold] = useState(false);
  const hands = useRef(new Set<Hand>());
  const later = useRef<ReturnType<typeof setTimeout>>(undefined);
  /** The menu that a finger asked for gives the focus back to its row: that is not the keyboard. */
  const given = useRef(false);
  const release = () => {
    clearTimeout(later.current);
    hands.current.clear();
    given.current = false;
    hold(false);
  };
  const comes = (hand: Hand) => {
    clearTimeout(later.current);
    hands.current.add(hand);
    hold(true);
  };
  const leaves = (hand: Hand, after: number) => {
    if (!hands.current.delete(hand) || hands.current.size) return;
    clearTimeout(later.current);
    later.current = setTimeout(hold, after, false);
  };
  /** What a menu opened can still stand: the list goes on being the one that it was opened on. */
  useLayoutEffect(() => {
    const menu = hands.current.has('menu');
    release();
    if (menu) comes('menu');
  }, [anew]);
  useEffect(() => () => clearTimeout(later.current), []);
  return {
    on,
    release,
    /** Only a finger asks for it, and takes as long to come back. */
    menu(open: boolean) {
      given.current = !open;
      if (open) comes('menu');
      else leaves('menu', 1200);
    },
    list: {
      onPointerMove: ({ pointerType }: PointerEvent) => pointerType !== 'touch' && comes('mouse'),
      onPointerLeave: ({ pointerType }: PointerEvent) => pointerType !== 'touch' && leaves('mouse', 350),
      onTouchStart({ changedTouches }: TouchEvent) {
        for (const touch of Array.from(changedTouches)) {
          comes(touch.identifier);
          heed(touch, () => leaves(touch.identifier, 1200));
        }
      },
      onFocus({ target }: FocusEvent) {
        if (!given.current && target.matches(':focus-visible')) comes('keys');
        given.current = false;
      },
      onBlur: ({ currentTarget, relatedTarget }: FocusEvent) => !currentTarget.contains(relatedTarget) && leaves('keys', 350),
    },
  };
}

/**
 * Under a hand each row stays where it is on the screen, whatever becomes of its words and of what comes over the list, in the
 * page or over it. A hand on a `part` of the list keeps that one where it is, whatever comes over it in the list.
 */
export function useStill(held: unknown, page: RefObject<HTMLElement | null>, over: RefObject<HTMLElement | null>, list: RefObject<HTMLElement | null>, part = list) {
  const keep = useRef<() => void>(undefined);
  useLayoutEffect(() => keep.current?.());
  useLayoutEffect(() => {
    if (!held || !page.current || !over.current || !list.current || !part.current) return;
    const [scroller, top, rows, still] = [page.current, over.current, list.current, part.current];
    /** The rows that the hand unfolds are there later. */
    const texts = () => [...scroller.querySelectorAll<HTMLElement>('.work, .work > span, [data-group=halted] p, [data-part=lead] > :is(h2, p)')];
    /** A row never shrinks under a hand, and still grows for what is said under it. */
    const items = () => [...scroller.querySelectorAll<HTMLElement>('[data-work]')];
    const place = () => Math.round(still.getBoundingClientRect().top + scroller.scrollTop);
    /** What is written over them holds the page instead (`steady.ts`). */
    const writes = () => {
      const field = document.activeElement;
      return field instanceof HTMLTextAreaElement && top.contains(field) && inView(field) && leads(field, clearing(scroller).bottom);
    };
    let [at, wide, read] = [0, 0, scroller.scrollTop];
    const scrolled = () => void (read = scroller.scrollTop);
    keep.current = () => {
      if (!still.isConnected) return;
      const turned = wide !== rows.clientWidth;
      if (turned) {
        for (const { style } of texts()) style.height = '';
        for (const { style } of items()) style.minHeight = '';
      }
      const free = texts().filter(({ style }) => !style.height);
      const tall = free.map((text) => text.getBoundingClientRect().height);
      free.forEach(({ style }, i) => void (style.height = `${tall[i]}px`));
      const rowsNow = items();
      const rowsTall = rowsNow.map((row) => row.getBoundingClientRect().height);
      rowsNow.forEach(({ style }, i) => {
        const had = parseFloat(style.minHeight) || 0;
        if (rowsTall[i] > had) style.minHeight = `${rowsTall[i]}px`;
      });
      if (turned) [at, wide] = [place(), rows.clientWidth];
      const moved = place() - at;
      if (moved < 0) {
        top.style.minHeight = `${top.offsetHeight - moved}px`;
        // Read to its end, the page went back while it was shorter.
        if (scroller.scrollTop < read) scroller.scrollTop = read;
      } else if (moved) {
        // A short page has nothing to scroll by.
        rows.style.minHeight = `${scroller.clientHeight + still.getBoundingClientRect().top - rows.getBoundingClientRect().top}px`;
        /** A focused list may already have scrolled to its heading in this resize. */
        if (!writes()) scroller.scrollTop = (still === rows ? scroller.scrollTop : read) + moved;
      }
      /** Keep the scroll range while a shorter list above the hand would force the browser back from the end. */
      if (still !== rows) rows.style.minHeight = `${rows.offsetHeight}px`;
      at = place();
      scrolled();
    };
    keep.current();
    scroller.addEventListener('scroll', scrolled, { passive: true });
    // The request changes height by itself, once it is read, a line under the bar the height of the page, and the owner the width of the window.
    const grows = new ResizeObserver(keep.current);
    for (const part of [scroller, top, rows]) grows.observe(part);
    if (still !== rows && still.parentElement) grows.observe(still.parentElement);
    return () => {
      grows.disconnect();
      scroller.removeEventListener('scroll', scrolled);
      keep.current = undefined;
      top.style.minHeight = rows.style.minHeight = '';
      for (const { style } of texts()) style.height = '';
      for (const { style } of items()) style.minHeight = '';
    };
  }, [held]);
}

/**
 * When the owner scrolled past `over` (headline and leading request) without holding a hand on the list,
 * any height change in `over` (a taller/shorter request or the last request leaving) would yank the rows
 * under their eyes. Shift `scrollTop` by the exact uncompensated delta so what is being read stays put.
 * A line that comes over the request does the same to its words, under a pointer that rests on them.
 */
function useAnchorOver(held: unknown, shown: boolean, page: RefObject<HTMLElement | null>, over: RefObject<HTMLElement | null>) {
  useLayoutEffect(() => {
    if (held || !shown || !page.current || !over.current) return;
    const scroller = page.current;
    const top = over.current;
    let wide = scroller.clientWidth;
    let height = top.offsetHeight;
    let bottom = top.getBoundingClientRect().bottom;
    let viewTop = clearing(scroller).top;
    const placeOf = (el: HTMLElement) => {
      const at = el.getBoundingClientRect().top;
      return { el, at, within: at - top.getBoundingClientRect().top };
    };
    const standing = () => {
      const el = top.querySelector<HTMLElement>('[data-part=lead]');
      return el ? placeOf(el) : undefined;
    };
    let lead = standing();
    const note = () => {
      lead = standing();
      wide = scroller.clientWidth;
      height = top.offsetHeight;
      bottom = top.getBoundingClientRect().bottom;
      viewTop = clearing(scroller).top;
    };
    const adjust = () => {
      if (!top.isConnected || !scroller.offsetHeight || !top.offsetHeight) return;
      if (scroller.clientWidth !== wide) return note();
      const nowHeight = top.offsetHeight;
      const delta = nowHeight - height;
      const nowBottom = top.getBoundingClientRect().bottom;
      if (delta !== 0 && scroller.scrollTop > 0 && bottom <= viewTop) {
        const shift = nowBottom - bottom;
        if (Math.sign(shift) === Math.sign(delta)) {
          const by = Math.sign(delta) * Math.min(Math.abs(delta), Math.abs(shift));
          scroller.scrollTop = Math.max(0, scroller.scrollTop + by);
        }
      } else if (scroller.scrollTop > 0 && lead?.el.matches(':hover')) {
        const now = placeOf(lead.el);
        const grown = now.within - lead.within;
        const shift = now.at - lead.at;
        if (Math.sign(shift) === Math.sign(grown)) scroller.scrollTop += Math.sign(shift) * Math.min(Math.abs(grown), Math.abs(shift));
      }
      note();
    };
    scroller.addEventListener('scroll', note, { passive: true });
    const observer = new ResizeObserver(adjust);
    observer.observe(top);
    observer.observe(scroller);
    return () => {
      observer.disconnect();
      scroller.removeEventListener('scroll', note);
    };
  }, [held, shown]);
}

/**
 * What stays glides to its new place, what leaves fades where it stood, and what comes rises. The list is in its new
 * state at once, and a second change starts from where the rows are.
 */
export function useMoves(list: RefObject<HTMLElement | null>, ghosts: RefObject<HTMLElement | null>, known: ReadonlySet<string>, active = true) {
  const before = useRef<{ width: number; known: ReadonlySet<string>; rows: Map<string, { el: HTMLElement; left: number; top: number }> }>(undefined);
  /** Returning from a hidden sheet starts fresh instead of sliding rows from before the page was left. */
  useLayoutEffect(() => () => void (before.current = undefined), []);
  useLayoutEffect(() => {
    if (!active || !list.current) return void (before.current = undefined);
    const was = before.current;
    const drawn = [...list.current.querySelectorAll<HTMLElement>('[data-work]')];
    const rows = new Map(drawn.map((el) => [el.dataset.work!, { el, left: el.offsetLeft, top: el.offsetTop }]));
    before.current = { width: list.current.clientWidth, known, rows };
    const timed = was?.width === list.current.clientWidth ? moving() : undefined;
    if (!was || !timed) return;
    for (const [key, { el, left, top }] of rows) {
      const from = was.rows.get(key);
      const [x = 0, y = 0] = getComputedStyle(el).translate.split(' ').map((side) => parseFloat(side) || 0);
      if (from) {
        const [dx, dy] = [from.left + x - left, from.top + y - top];
        if (from.left !== left || from.top !== top) el.animate([{ translate: `${dx}px ${dy}px` }, { translate: '0 0' }], timed('settle', 'out'));
      } else if (!was.known.has(key)) el.animate([{ opacity: 0, translate: '0 8px' }, {}], timed('settle', 'out'));
    }
    for (const [key, { el, left, top }] of was.rows) {
      if (rows.has(key) || !ghosts.current) continue;
      const ghost = el.cloneNode(true) as HTMLElement;
      // What fades is no row any more, for the next change as for the keys.
      delete ghost.dataset.work;
      delete ghost.querySelector<HTMLElement>('[data-item]')!.dataset.item;
      Object.assign(ghost.style, { position: 'absolute', left: `${left}px`, top: `${top}px`, width: `${was.width - left}px` });
      ghosts.current.append(ghost);
      const fades = ghost.animate([{}, { opacity: 0 }], timed('leave', 'in'));
      fades.onfinish = fades.oncancel = () => ghost.remove();
    }
  });
}

/** The request has one drawing, whichever page shows it: its draft, and what is unfolded in it, go with it. */
export function Stage({ card, shows }: { card: HTMLElement; shows: (on: boolean) => void }) {
  const here = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (card.parentElement !== here.current) here.current!.append(card);
  });
  useLayoutEffect(() => {
    shows(true);
    return () => shows(false);
  }, []);
  return <div ref={here} className="contents" />;
}

/** Passive copy of `Stage`'s live card while `Today` peeks behind a gesture, so the real node never leaves its page. */
export function Snapshot({ of }: { of: HTMLElement }) {
  const here = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const box = here.current;
    if (!box) return;
    const copy = of.cloneNode(true) as HTMLElement;
    copy.inert = true;
    // Strip `name` before inserting so cloned radio buttons never untick the live ones in the document.
    for (const one of [copy, ...copy.querySelectorAll('[id], [name]')]) {
      one.removeAttribute('id');
      one.removeAttribute('name');
    }
    const src = [...of.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('textarea, input, select')];
    const dst = [...copy.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('textarea, input, select')];
    src.forEach((field, i) => {
      const target = dst[i];
      if (!target) return;
      if (field instanceof HTMLInputElement && target instanceof HTMLInputElement && (field.type === 'checkbox' || field.type === 'radio'))
        target.checked = field.checked;
      else target.value = field.value;
    });
    box.replaceChildren(copy);
    return () => box.replaceChildren();
  }, [of]);
  return <div ref={here} className="contents" />;
}

/**
 * The arrows go from a row of the page to the next one. What was pressed can leave with the focus: the title takes it,
 * once what stands in its place had its turn.
 */
export function useRows(page: RefObject<HTMLElement | null>) {
  const focused = useRef<Element>(null);
  useLayoutEffect(() => {
    if (!focused.current || focused.current.isConnected) return;
    focused.current = null;
    queueMicrotask(() => {
      if (document.activeElement === document.body) page.current?.querySelector<HTMLElement>('h1')?.focus({ preventScroll: true });
    });
  });
  return {
    onFocus: ({ target }: FocusEvent) => void (focused.current = target),
    onKeyDown: (e: KeyboardEvent) => {
      if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || !(e.target instanceof HTMLElement) || !e.target.matches('[data-item]')) return;
      const works = [...e.currentTarget.querySelectorAll<HTMLElement>('[data-item]')].filter((row) => row.getClientRects().length);
      const at = works.indexOf(e.target);
      const to = { ArrowUp: at - 1, ArrowDown: at + 1, Home: 0, End: works.length - 1 }[e.key];
      if (to === undefined) return;
      works[Math.max(0, Math.min(works.length - 1, to))].focus();
      e.preventDefault();
    },
  };
}

const Waits = ({ since, skew }: { since?: number; skew: number }) =>
  since !== undefined && (
    <span className="fact">
      depuis <Since at={since} skew={skew} />
    </span>
  );

/**
 * « ⊙ Corriger la redirection  portail #251 », then since when at the end of the line, or under it when both do not fit.
 * Offline nothing says that it goes on: its mark rests.
 */
function Line({ at, mark, name, whole, project, pull, offline, children }: Pick<Work, 'at' | 'mark' | 'name' | 'whole' | 'project' | 'pull'> & { offline: boolean; children: ReactNode }) {
  const tone = offline && mark === 'running' ? 'resting' : mark;
  return (
    <>
      {at === undefined ? <StatusMark tone={tone} className="h-lh w-4.5" /> : <Ring at={at} tone={tone} className="h-lh" />}
      <span className="flex min-w-0 grow flex-wrap items-baseline gap-x-3">
        <span title={whole} className="w-min min-w-0 grow font-medium wrap-break-word">
          {name}
          {(project || pull) && (
            <span className="font-normal text-muted-foreground">{`\u2002${[project, pull && `#${pull}`].filter(Boolean).join('\u00a0')}`}</span>
          )}
        </span>
        {children}
      </span>
    </>
  );
}

/** Where its PR is read on GitHub: its key has the repository. */
function pullOf({ pr = '' }: Work) {
  const [, repo, number] = /^personal:(.+)#(\d+)$/.exec(pr) ?? [];
  return repo && pullUrl(repo, Number(number));
}

/** The menu of the row that a finger stays on, and what it asks once it is gone. `works` are all that show. */
export function useRowMenu(works: readonly Kept<Work | Mine>[], hand: ReturnType<typeof useHand>, press: (work: Work) => void, acts: WorkActs, shown = true) {
  /** The work that a finger stayed on, and the one before it while its menu leaves. */
  const [menu, hang] = useState<Omit<Hung, 'name'> & { work: Kept<Work | Mine> }>();
  const hold = useHold<Kept<Work | Mine>>((work, on) => {
    hand.menu(true);
    hang({ work, on, open: true });
  });
  /** As its row tells it now. */
  const kept = menu && (works.find(({ key }) => key === menu.work.key) ?? menu.work);
  const pull = useWebLink(kept && pullOf(kept));
  const first = kept && 'act' in kept && !kept.left ? kept.act : 'Ouvrir';
  const order = useOrderMenu({
    ...acts, work: kept, asking: hand.menu,
    leads(id) {
      hand.release();
      acts.leads(id);
    },
  });
  /** Its order, as what it was asked is read. */
  const of = (work: Work) => {
    const its = acts.orders?.find(({ id }) => id === work.order);
    return its && { scope: acts.scope, order: its, quiet: order.asked === its.id, shows: shown };
  };
  return {
    hold,
    opened: ({ key }: Work) => (menu?.open && menu.work.key === key) || undefined,
    /** What it says, unless something was just asked of it. */
    says(work: Work, says = work.says) {
      const its = of(work);
      return its ? <Sending key={work.order} {...its}>{says}</Sending> : says;
    },
    /** What became of what was asked of it. */
    became(work: Work) {
      const its = of(work);
      return (
        <>
          {menu?.work.key === work.key && pull.failure}
          {its && <Asked key={work.order} {...its} />}
        </>
      );
    },
    menu: (
      <>
        {menu && kept && (
          <ToolMenu
            hung={{ ...menu, name: kept.name }}
            side="bottom"
            align="start"
            toggled={(open) => {
              hand.menu(open);
              hang({ ...menu, open });
            }}
          >
            <Steady acts={`${first} ${pull.item?.label} ${order.offers}`}>
              <ToolLine tool={{ label: first, open: () => press(kept) }} />
              {pull.item && <ToolLine tool={{ label: 'Ouvrir la PR', detail: pull.item.label.replace(/.*#/, '#'), open: pull.activate }} />}
              {order.lines}
            </Steady>
          </ToolMenu>
        )}
        {order.question}
      </>
    ),
  };
}

/** Some works, a row each. After the first ones the others are asked for. */
export function Rows({ works, most, all, unfold, skew, offline, row, press }: {
  /** `end` is said at the end of a line, in place of since when. */
  works: readonly (Kept<Work> & { since?: number; end?: string })[];
  most: number;
  /** The others were asked for. */
  all: boolean;
  unfold: () => void;
  skew: number;
  offline: boolean;
  row: ReturnType<typeof useRowMenu>;
  press: (work: Work) => void;
}) {
  /** « 1 autre » would take the place of that one. */
  const whole = all || works.length <= most + 1;
  return (
    <>
      <ul>
        {(whole ? works : works.slice(0, most)).map((work) => (
          <li key={work.key} data-work={work.key} data-order-id={work.order || undefined} data-left={work.left || undefined}>
            <button
              type="button"
              data-item
              data-pull={work.leads.to === 'pull' ? work.leads.target.slice(work.leads.target.indexOf(':') + 1) : undefined}
              data-popup-open={row.opened(work)}
              className="work"
              {...row.hold(work)}
              onClick={({ currentTarget }) => {
                currentTarget.focus({ preventScroll: true });
                press(work);
              }}
            >
              <Line {...work} offline={offline}>
                {work.end === undefined ? !work.left && !offline && <Waits since={work.since} skew={skew} /> : <span className="fact empty:hidden">{row.says(work, work.end)}</span>}
              </Line>
              {work.says && (
                <span data-part="says" className="fact">
                  {row.says(work)}
                </span>
              )}
            </button>
            {row.became(work)}
          </li>
        ))}
      </ul>
      {!whole && (
        <Button
          variant="link"
          className="border-0 px-0 py-2 no-underline"
          onClick={({ currentTarget }) => {
            const rows = currentTarget.previousElementSibling;
            flushSync(unfold);
            rows?.children[most].querySelector('button')?.focus({ preventScroll: true });
          }}
        >
          {works.length - most} autres
        </Button>
      )}
    </>
  );
}

/** The hour of the last reading. It goes by even when nothing else has changed. */
const Hour = () => <span>{dayAndHour(usePoll().at)}</span>;

/** The work that stands open: the one that the request comes from, else the first one. */
const topOf = ({ waits }: Day, request?: Request) => (request ? waits.find(({ asks }) => asks.includes(request.key)) : waits[0])?.key;

/** What comes after the one that stands open. */
const Then = ({ works }: { works: readonly Work[] }) =>
  works.length > 0 && <span className="text-muted-foreground">Puis {works.slice(0, 2).map(({ name }) => name).join(' et ')}</span>;

/**
 * What waits for the owner, by what they do of it, and what goes on without them. The first one stands open at the top.
 * Nothing changes place under a hand, so that a press never lands on another work.
 */
export const Today = memo(function Today({ day, acts, skew, offline, reading, whole, atLeast, visit, unfolded, heading, tools, keys, request, strip, notes, requests, followedReviews, open, repair, links, projects, dueReviews, noProjects, create, write, shown: isShown = true, hidden }: Props) {
  const page = useRef<HTMLElement>(null);
  const over = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const ghosts = useRef<HTMLDivElement>(null);
  const names = useId();
  const hand = useHand(visit);
  useLayoutEffect(() => {
    if (!isShown) hand.release();
  }, [isShown]);
  /** What was drawn when the hand came, with the request and the work that stood at the top. Only a request that the owner opens changes them. */
  const [drawn, draw] = useState({ day, request: request?.key, top: topOf(day, request) });
  if (hand.on ? request?.chosen && request.key !== drawn.request : drawn.day !== day || drawn.request !== request?.key)
    draw({ day: hand.on ? drawn.day : day, request: request?.key, top: topOf(day, request) });
  const asked = !hand.on || drawn.request !== undefined ? request : undefined;
  const seen: Held = hand.on ? holding(drawn.day, day, asked?.key) : { ...day, more: 0, came: [] };
  const [groups, unfold] = useState(unfolded.current);

  const outage = asked ? undefined : seen.outage;
  /** The work at the top has no row. The one of a request that got its answer under a hand comes back as a row once the hand has left. */
  const first: Kept<Mine> | undefined = outage ? undefined : seen.waits.find(({ key }) => key === drawn.top);
  const rows = (Object.keys(gestures) as Gesture[]).map((gesture) => ({
    gesture,
    works: seen.waits.filter((work) => work !== first && work.gesture === gesture),
  }));
  const next = rows.flatMap(({ works }) => works).filter(({ left }) => !left);
  /** One that is over, or put aside by its owner, has not started again. */
  const ended = (id?: string) => seen.aside.some(({ order }) => order === id);
  /** One reason is said for all of them: what became of one stands at the end of its line. */
  const halted = seen.halted.map((work) => ({ ...work, says: '', end: ended(work.order) ? work.word : '' }));
  const alone = aloneOf(day);
  /** What came since the hand did, and has no place yet. While a request stands open, the line under the bar tells the outage. */
  const came = [
    !!day.outage && !seen.outage && !asked && '1 panne',
    seen.more > 0 && `${seen.more} ${seen.more > 1 ? 'travaux' : 'travail'}`,
  ].filter(Boolean).join(' et ');
  useStill(hand.on, page, over, list);
  useAnchorOver(hand.on, isShown, page, over);
  const shown: Kept<Work | Mine>[] = [...seen.waits, ...seen.going, ...seen.halted];
  useMoves(list, ghosts, new Set(shown.map(({ key }) => key)), isShown);

  const press = (work: Work) => {
    hand.release();
    open(work);
  };
  const row = useRowMenu(shown, hand, press, acts, isShown);
  /** What Enter does from the title. An answer has its own keys: from there it goes to the field, as in Fleet. */
  const act = reading || asked || outage?.left ? undefined : outage ? repair : first ? () => press(first) : seen.waits.length ? undefined : (create ?? write);
  const walk = useRows(page);

  const waits = (since?: number) => !offline && <Waits since={since} skew={skew} />;
  const group = (id: string, title: string, works: readonly Kept<Work>[], most: number, before?: ReactNode) =>
    works.length > 0 && (
      <section key={id} data-group={id} aria-labelledby={names + id}>
        <h2 id={names + id}>{title}</h2>
        <div className="min-w-0">
          {before}
          <Rows
            works={works}
            most={most}
            all={groups.includes(id)}
            unfold={() => unfold((unfolded.current = [...groups, id]))}
            skew={skew}
            offline={offline}
            row={row}
            press={press}
          />
        </div>
      </section>
    );

  return (
    <section
      ref={page}
      aria-label="Aujourd’hui"
      data-part="day"
      data-hand={hand.on || undefined}
      data-kept-hidden={hidden || undefined}
      inert={!isShown || undefined}
      className="column scroller h-full min-w-0 wrap-anywhere [overflow-anchor:none]"
      {...walk}
    >
      {strip && <div data-part="strip">{strip}</div>}
      <div ref={over} data-part="top" className="group/decision">
        <header>
          <p className="fact">
            <span className="flex flex-wrap gap-x-4">
              <Hour />
              {hand.on && came && (
                <button
                  type="button"
                  data-part="more"
                  className="-mx-2 -my-0.75 inline-flex min-h-6 cursor-pointer items-center gap-1.5 rounded-sm px-2 font-medium text-foreground hover:bg-secondary phone:-my-3.25 phone:min-h-11"
                  onClick={({ currentTarget }) => {
                    currentTarget.focus({ preventScroll: true });
                    hand.release();
                  }}
                >
                  <StatusMark tone="attention" className="size-3.5" />
                  {came} de plus
                </button>
              )}
            </span>
            {tools && <span data-part="tools">{tools}</span>}
            {!reading && !offline && alone && <span data-part="alone">{alone}</span>}
          </p>
          <h1
            ref={heading}
            tabIndex={-1}
            aria-describedby={asked?.headingId}
            data-enter={act && ''}
            className="outline-none"
            onKeyDown={(e) => {
              if (/^[1-9]$/.test(e.key) && singleKeys() && asked) keys.current?.(e);
              const go = act ?? write;
              if (e.key !== 'Enter' || !go) return;
              e.preventDefault();
              go();
            }}
          >
            {reading ? 'Lecture de la journée…' : titleOf(day, whole, atLeast)}
          </h1>
        </header>
        {notes}
        {!reading && dueReviews && dueReviews.length > 0 && (
          <section aria-label="Améliorations à suivre" className="my-3 text-sm">
            <p className="m-0">Pour suivre ces décisions, lance <code>fleet order study</code> dans le terminal du propriétaire.</p>
            <ul className="mt-2 list-disc pl-5">
              {dueReviews.map(({ title, id }) => <li key={id}>{title} ({id})</li>)}
            </ul>
          </section>
        )}
        {!reading && (outage || asked || first || act || noProjects) && (
          <section
            data-part="lead"
            data-lead-work={(!asked && first?.key) || undefined}
            data-lead-order={(!asked && first?.order) || undefined}
            data-left={(!asked && (first ?? outage)?.left) || undefined}
            aria-label={asked ? asked.label : outage ? 'À réparer' : first ? gestures[first.gesture] : 'À commencer'}
            {...(asked ? {} : hand.list)}
          >
            {asked ? (
              <>
                {asked.card}
                {first && row.became(first)}
              </>
            ) : (
              <>
                <h2 {...(first && { tabIndex: -1, ...row.hold(first) })}>
                  {outage ? (
                    <Line mark={outage.left ? 'resting' : 'destructive'} name="La commande de Fleet" offline={offline}>{!outage.left && waits(outage.since)}</Line>
                  ) : first ? (
                    <Line {...first} offline={offline}>{!first.left && waits(first.since)}</Line>
                  ) : act ? (
                    'Une idée\u00a0?'
                  ) : (
                    'Aucun projet ne prend d’ordre'
                  )}
                </h2>
                <p>
                  {outage
                    ? outage.left
                      ? outage.held.every(({ id }) => ended(id)) ? 'Plus aucun travail ne l’attend.' : 'Elle se lance de nouveau.'
                      : `Elle ne se lance plus\u00a0: ${worksOf(outage.held.length)} ${outage.held.length > 1 ? 'l’attendent' : 'l’attend'}.`
                    : first
                      ? row.says(first)
                      : act
                        ? 'Écris-la, un agent peut commencer tout de suite.'
                        : (
                          <>
                            Pour ouvrir un projet aux ordres, ajoute <code>orders: true</code> dans sa configuration, puis lance avec <code>fleet order start</code>.
                          </>
                        )}
                </p>
                {first && row.became(first)}
                {(outage || first || act || next.length > 0) && (
                  <div className="flex flex-wrap items-center gap-x-4 gap-y-3">
                    {(outage || first || act) && (
                      <Go able={!!act} onClick={act} className="aria-disabled:opacity-100">
                        {outage ? 'Voir ce qui bloque' : first ? first.act : 'Nouveau travail'}
                      </Go>
                    )}
                    <Then works={next} />
                  </div>
                )}
                {!outage && !first && act && noProjects && (
                  <p className="fact m-0">
                    Aucun projet ne prend d’ordre. Ajoute <code>orders: true</code> dans sa configuration, puis lance avec <code>fleet order start</code>.
                  </p>
                )}
              </>
            )}
          </section>
        )}
      </div>
      {reading ? (
        <div aria-hidden data-part="ghost">
          {Array.from({ length: 6 }, (_, i) => <i key={i} />)}
        </div>
      ) : (
        <div ref={list} data-part="works" {...hand.list}>
          <div>
            {rows.map(({ gesture, works }) => group(gesture, gestures[gesture], works, few))}
          </div>
          <div>
            {group('going', 'Sans toi', seen.going, many)}
            {group('halted', 'À l’arrêt', halted, many, <p data-left={halted.every(({ left }) => left) || undefined}>{haltOf(halted.filter(({ end }) => !end))}</p>)}
          </div>
          <div ref={ghosts} aria-hidden inert className="pointer-events-none absolute inset-0" />
        </div>
      )}
      {!reading && requests?.(shown)}
      {!reading && followedReviews && <div {...hand.list}>{followedReviews(shown)}</div>}
      {!reading && ((links && links.length > 0) || (projects && projects.length > 0) || (noProjects && (outage || asked || first))) && (
        <div className="mt-4 grid gap-2 border-t border-border pt-3">
          {links && links.length > 0 && (
            <div role="group" aria-label="Autres repères" data-part="day-links" className="flex flex-wrap gap-x-5 gap-y-1">
              {links.map(({ label, open }) => (
                <Button key={label} variant="link" className="border-0 px-0 py-1 font-normal no-underline phone:min-h-11" onClick={open}>
                  {label}
                </Button>
              ))}
            </div>
          )}
          {projects && projects.length > 0 && (
            <div role="group" aria-label="Projets" data-part="day-projects" className="flex flex-wrap items-baseline gap-x-4 gap-y-1">
              <span className="fact">Projets</span>
              {projects.map(({ name, count, countLabel, open }) => (
                <Button
                  key={name}
                  variant="link"
                  data-project-link={name}
                  className="gap-1.5 border-0 px-0 py-1 font-normal no-underline phone:min-h-11"
                  onClick={open}
                >
                  <span>{name}</span>
                  {!!count && (
                    <>
                      <span aria-hidden="true" className="fact text-foreground">{count}</span>
                      <span className="sr-only"> {countLabel}</span>
                    </>
                  )}
                </Button>
              ))}
            </div>
          )}
          {noProjects && (outage || asked || first) && (
            <p className="fact m-0">
              Aucun projet ne prend d’ordre. Ajoute <code>orders: true</code> dans sa configuration, puis lance avec <code>fleet order start</code>.
            </p>
          )}
        </div>
      )}
      {row.menu}
    </section>
  );
});
