import { Check, Plus, X } from 'lucide-react';
import { useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type MouseEvent, type ReactNode, type RefObject } from 'react';
import { flushSync } from 'react-dom';
import { option, toolLook, toolSign } from '#components/spaces';
import { StatusMark } from '#components/status-label';
import { Button } from '#components/ui/button';
import { Dialog } from '#components/ui/dialog';
import { cn } from '#lib/utils';
import { fitting, type Told } from './inHand';
import { attachBarSwipe, type BarSwipeSpec } from './leaving';
import { moving } from './motion';
import { Ring, ringSays } from './Ring';
import { UndoHere, type Undoes } from './undo';

/** A work in hand, as its tab says it. */
export interface Hand extends Told {
  id: string;
  name: string;
  /** It began to wait since its owner looked. */
  calls: boolean;
}

/** A page of the window that is no work, while it shows. */
export interface Apart {
  name: string;
  word?: string;
  /** Its word says that something waits for the owner. */
  mine?: boolean;
}

/** Where the owner is: the day, a work in hand, or a page that is none. */
export type Lit = 'day' | 'apart' | (string & {});

interface Props {
  day: { word: string; says?: string; mine: boolean; calls: boolean };
  hands: readonly Hand[];
  apart?: Apart;
  lit: Lit;
  /** The keys of one letter are on. */
  letters: boolean;
  open: (id: 'day' | (string & {}), pointer: boolean) => void;
  close: (id: string) => void;
  /** Leaves the page that is no work, for the day. */
  leave: () => void;
  /** Writes a new work. */
  create?: () => void;
  /** The menu of the other views. Its words leave when the works need the room. */
  views: ReactNode;
}

/** Works after the day are reached by their figure, up to nine. */
const keyOf = (at: number) => (at < 9 ? `Alt+${at + 1}` : undefined);

/** A press on a cross takes nothing from the field where its owner writes. */
const leavesFocus = (press: MouseEvent) => press.preventDefault();

const markOf = ({ at, mark }: Hand, lit?: boolean) => (at === undefined ? <StatusMark tone={mark} className="size-4.5 animate-none" /> : <Ring at={at} tone={mark} seen={lit} />);
const toneOf = ({ mark, waits }: Hand) => (mark === 'destructive' ? 'text-destructive' : waits && 'text-foreground');
const closes = (name: string) => `Fermer l’onglet ${name}, son agent continue`;
const leaves = 'Fermer, revenir à la journée';

/** Closes this place. The one that comes where it was, or else the last one, takes the focus that nothing else took. */
function shut(within: HTMLElement, act: () => void) {
  const bar = within.closest('nav')!;
  const tabs = () => [...bar.querySelectorAll<HTMLElement>('[data-tab]')];
  const at = tabs().findIndex((tab) => tab.parentElement!.contains(within));
  flushSync(act);
  if (document.activeElement === document.body) (tabs()[at] ?? tabs().at(-1))?.focus();
}

/** One place of the bar. It keeps its width and its place whatever becomes of its words. */
function Place({
  id,
  name,
  word,
  tone,
  mark,
  lit,
  calls,
  line,
  title,
  keys,
  leads,
  open,
  close,
  drop,
}: {
  id: string;
  name: string;
  word?: string;
  /** The colour of its word, when it is not grey. */
  tone?: string | false;
  mark?: ReactNode;
  lit: boolean;
  calls?: boolean;
  /** A line divides it from the next one: neither of them is open. */
  line: boolean;
  title?: string;
  keys?: string;
  /** It opens a list, and no page. */
  leads?: boolean;
  open: (pointer: boolean) => void;
  /** Its cross. */
  close?: { says: string; act: () => void };
  /** What the key does that closes a tab. */
  drop?: () => void;
}) {
  return (
    <div className="tab" data-lit={lit || undefined} data-calls={calls || undefined} data-line={line || undefined} data-marked={!!mark || undefined}>
      <button
        type="button"
        draggable={false}
        data-tab={id}
        title={title}
        aria-current={lit ? 'page' : undefined}
        aria-haspopup={leads ? 'dialog' : undefined}
        aria-keyshortcuts={keys}
        onClick={({ detail }) => open(detail > 0)}
        onKeyDown={(e: KeyboardEvent<HTMLElement>) => {
          if (e.key !== 'Delete' || !drop || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
          e.preventDefault();
          shut(e.currentTarget, drop);
        }}
      >
        {mark}
        <span data-part="tab-name">{name}</span>
        {word && (
          <span data-part="tab-word" className={cn('fact', tone)}>
            {word}
          </span>
        )}
      </button>
      {close && (
        <button type="button" tabIndex={-1} data-part="close-tab" aria-label={close.says} title={close.says} onMouseDown={leavesFocus} onClick={(e) => shut(e.currentTarget, close.act)}>
          <X aria-hidden className="size-3.5 stroke-[1.8]" />
        </button>
      )}
    </div>
  );
}

/** Says on the list which of its ends hides a work, so that it fades there. */
function edges(list: HTMLElement) {
  const left = list.scrollWidth - list.clientWidth - list.scrollLeft;
  list.toggleAttribute('data-before', list.scrollLeft > 1);
  list.toggleAttribute('data-after', left > 1);
}

interface Placed {
  el: HTMLElement;
  tab: boolean;
  inList: boolean;
  left: number;
  top: number;
  width: number;
  height: number;
}

/**
 * What comes fades in at its place, what closes fades where it stood, and its neighbours glide to their new places.
 * Only while the page stays the same: when the page changes, the bar is at its new places in the first frame.
 */
function useTabMoves(
  box: RefObject<HTMLElement | null>,
  ghosts: RefObject<HTMLElement | null>,
  lit: Lit,
  ready = true,
  scrolled?: RefObject<number>,
) {
  const before = useRef<{ lit: Lit; width: number; items: Map<string, Placed> }>(undefined);
  const own = useRef(new Map<HTMLElement, Animation>());
  useLayoutEffect(() => () => {
    for (const [el, anim] of own.current) {
      anim.onfinish = anim.oncancel = null;
      anim.cancel();
      delete el.dataset.moving;
    }
    own.current.clear();
  }, []);
  useLayoutEffect(() => {
    const root = box.current;
    if (!root || !ready || !root.clientWidth) {
      before.current = undefined;
      if (scrolled) scrolled.current = 0;
      return;
    }
    const was = before.current;
    const width = root.clientWidth;
    const list = root.querySelector<HTMLElement>('[data-part=tabs]');
    const seen = scrolled ? scrolled.current : 0;
    const scroll = list?.scrollLeft ?? 0;
    const items: [string, HTMLElement, boolean][] = [
      ...[...root.querySelectorAll<HTMLElement>('.tab')].flatMap((el) => {
        const id = el.querySelector<HTMLElement>('[data-tab]')?.dataset.tab;
        return id ? [[id, el, true] as [string, HTMLElement, boolean]] : [];
      }),
      ...[...root.querySelectorAll<HTMLElement>(':scope > [data-part=new-work], :scope > [data-part=views]')].map(
        (el) => [el.dataset.part!, el, false] as [string, HTMLElement, boolean],
      ),
    ];
    const sameKeys = !!was && was.items.size === items.length && items.every(([key]) => was.items.has(key));
    if (sameKeys && was.lit === lit && was.width === width && own.current.size > 0) {
      if (scrolled) scrolled.current = scroll;
      return;
    }
    const live = new Map<HTMLElement, number>();
    for (const [, el] of items) {
      const prev = own.current.get(el);
      if (!prev) continue;
      const x = parseFloat(getComputedStyle(el).translate) || 0;
      if (x) live.set(el, x);
      prev.onfinish = prev.oncancel = null;
      prev.cancel();
      own.current.delete(el);
      delete el.dataset.moving;
    }
    const origin = root.getBoundingClientRect();
    const now = new Map<string, Placed>(
      items.map(([key, el, tab]) => {
        const rect = el.getBoundingClientRect();
        const inList = !!list?.contains(el);
        return [key, { el, tab, inList, left: rect.left - origin.left + (inList ? scroll : 0), top: rect.top - origin.top, width: rect.width, height: rect.height }];
      }),
    );
    before.current = { lit, width, items: now };
    if (scrolled) scrolled.current = scroll;
    if (was && was.lit !== lit) ghosts.current?.replaceChildren();
    const timed = was && was.lit === lit && was.width === width && !sameKeys ? moving() : undefined;
    if (!was || !timed) return;
    for (const [key, { el, tab, inList, left }] of now) {
      const from = was.items.get(key);
      if (from) {
        const dx = (inList ? from.left - seen - (left - scroll) : from.left - left) + (live.get(el) ?? 0);
        if (Math.abs(dx) >= 1) {
          const glide = el.animate([{ translate: `${dx}px 0` }, { translate: '0 0' }], timed('settle', 'out'));
          own.current.set(el, glide);
          if (tab) el.dataset.moving = '';
          glide.onfinish = glide.oncancel = () => {
            if (own.current.get(el) === glide) own.current.delete(el);
            delete el.dataset.moving;
          };
        }
      } else if (tab) {
        const enters = el.animate([{ opacity: 0 }, { opacity: 1 }], timed('settle', 'out'));
        own.current.set(el, enters);
        enters.onfinish = enters.oncancel = () => {
          if (own.current.get(el) === enters) own.current.delete(el);
        };
      }
    }
    const clip = list ? list.getBoundingClientRect().right - origin.left : width;
    for (const [key, { el, tab, inList, left, top, width: w, height: h }] of was.items) {
      if (!tab || now.has(key) || !ghosts.current) continue;
      const at = inList ? left - seen : left;
      if (at + w <= 0 || at >= clip) continue;
      const ghost = el.cloneNode(true) as HTMLElement;
      delete ghost.dataset.moving;
      for (const node of [ghost, ...ghost.querySelectorAll<HTMLElement>('[data-tab], [data-lit], [id], [aria-current]')]) {
        if ('tab' in node.dataset) node.dataset.ghost = '';
        delete node.dataset.tab;
        delete node.dataset.lit;
        node.removeAttribute('id');
        node.removeAttribute('aria-current');
      }
      Object.assign(ghost.style, {
        position: 'absolute',
        left: `${at}px`,
        top: `${top}px`,
        width: `${w}px`,
        height: `${h}px`,
        minWidth: `${w}px`,
        margin: '0',
      });
      ghosts.current.append(ghost);
      const fades = ghost.animate([{ opacity: 1 }, { opacity: 0 }], timed('leave', 'in'));
      fades.onfinish = fades.oncancel = () => ghost.remove();
    }
  });
}

/**
 * The works in hand, along the top: the day, then each work where it was opened, whatever happens in it. The one that
 * shows has the ground of its page.
 */
export function Tabs({ day, hands, apart, lit, letters, open, close, leave, create, views }: Props) {
  const list = useRef<HTMLDivElement>(null);
  const handsBox = useRef<HTMLDivElement>(null);
  const ghosts = useRef<HTMLSpanElement>(null);
  const scrolled = useRef(0);
  const places: Lit[] = ['day', ...hands.map(({ id }) => id), ...(apart ? ['apart'] : [])];
  const alone = (id: Lit) => id !== lit && places[places.indexOf(id) + 1] !== lit;
  /** Those that share the room of the bar, and the ones among them that are not open. */
  const count = Math.max(1, places.length - 1);
  const rest = lit === 'day' ? 0 : count - 1;
  useLayoutEffect(() => {
    const el = list.current;
    if (!el) return;
    const read = () => {
      scrolled.current = el.scrollLeft;
      edges(el);
    };
    const sizes = new ResizeObserver(read);
    sizes.observe(el);
    el.addEventListener('scroll', read, { passive: true });
    return () => {
      sizes.disconnect();
      el.removeEventListener('scroll', read);
    };
  }, [hands.length > 0]);
  useLayoutEffect(() => {
    const el = list.current;
    if (!el) return;
    const on = el.querySelector<HTMLElement>('[data-lit]');
    if (on) el.scrollLeft += on.getBoundingClientRect().left - el.getBoundingClientRect().left - (el.clientWidth - on.offsetWidth) / 2;
    edges(el);
  }, [lit, hands.length]);
  useTabMoves(handsBox, ghosts, lit, true, scrolled);
  return (
    <nav aria-label="Travaux ouverts" data-part="in-hand">
      <Place
        id="day"
        name="Aujourd’hui"
        word={day.word}
        tone={day.mine && 'text-foreground'}
        lit={lit === 'day'}
        calls={day.calls}
        line={alone('day')}
        title={[letters ? 'Touche 0' : option(0), day.says].filter(Boolean).join('\n')}
        keys={letters ? '0' : 'Alt+0'}
        open={(pointer) => open('day', pointer)}
      />
      <div ref={handsBox} data-part="hands" className="relative" style={{ '--n': count, '--beside': rest || 0.001 } as CSSProperties}>
        <span ref={ghosts} aria-hidden inert data-part="tab-ghosts" className="pointer-events-none absolute inset-0 overflow-hidden" />
        {hands.length > 0 && (
          <div ref={list} data-part="tabs">
            {hands.map((hand, i) => {
              const { id, name, word, says, at, calls } = hand;
              return (
                <Place
                  key={id}
                  id={id}
                  name={name}
                  word={word}
                  tone={toneOf(hand)}
                  mark={markOf(hand, lit === id)}
                  lit={lit === id}
                  calls={calls}
                  line={alone(id)}
                  title={[i < 9 ? `${name}, ${option(i + 1)}` : name, says, at !== undefined && ringSays(at)].filter(Boolean).join('\n')}
                  keys={keyOf(i)}
                  open={(pointer) => open(id, pointer)}
                  close={{ says: closes(name), act: () => close(id) }}
                  drop={() => close(id)}
                />
              );
            })}
          </div>
        )}
        {apart && (
          <Place
            id="apart"
            name={apart.name}
            word={apart.word}
            tone={apart.mine && 'text-foreground'}
            lit={lit === 'apart'}
            line={false}
            open={() => {}}
            close={{ says: leaves, act: leave }}
          />
        )}
        {create && (
          <Button
            variant="ghost"
            data-part="new-work"
            aria-label="Nouveau travail"
            aria-keyshortcuts={letters ? 'N' : undefined}
            title={letters ? 'Nouveau travail, N' : 'Nouveau travail'}
            className={cn(toolLook, 'mr-2 ml-2.5 max-w-[calc(2.1875rem+var(--words))] justify-start overflow-hidden')}
            onClick={create}
          >
            <Plus aria-hidden className={toolSign} />
            <span>Nouveau travail</span>
          </Button>
        )}
        {views}
      </div>
    </nav>
  );
}

/** The room of the bar, and the size of its text over the usual one: a phone enlarges the letters alone, and no `rem` tells it. */
function useRoom() {
  const bar = useRef<HTMLElement>(null);
  const letters = useRef<HTMLElement>(null);
  const [room, measure] = useState({ width: 0, scale: 1 });
  useLayoutEffect(() => {
    const read = () => {
      const width = bar.current!.clientWidth;
      const scale = letters.current!.getBoundingClientRect().width / 60;
      measure((was) => (was.width === width && was.scale === scale ? was : { width, scale }));
    };
    read();
    /** Drawn in the same frame: a bar that is too full would show for one. */
    const sizes = new ResizeObserver(() => flushSync(read));
    for (const part of [bar, letters]) sizes.observe(part.current!);
    return () => sizes.disconnect();
  }, []);
  return { bar, letters, ...room };
}

/** Ten letters of the same width: 60 pixels at the usual size of the text. */
const Letters = ({ part }: { part: RefObject<HTMLElement | null> }) => (
  <span ref={part} aria-hidden className="invisible absolute font-mono text-[0.625rem]">
    0000000000
  </span>
);

/**
 * The same under a finger. The bar stands at the bottom and holds whole places only: the day, the works that fit, then
 * the others behind their number. With a larger text no name would be whole: their number takes the place of them all.
 * A press on the number, or on the work that shows, opens the list where one closes them, and takes that back.
 */
export function ThumbTabs({ day, hands, apart, lit, open, close, leave, create, listed, list, undo, swipe }: Omit<Props, 'letters' | 'views'> & {
  /** Its list is open. */
  listed: boolean;
  list: (open: boolean) => void;
  undo: Undoes;
  /** Horizontal work swipe along the phone bottom bar. */
  swipe?: BarSwipeSpec;
}) {
  const { bar, letters, width, scale } = useRoom();
  const swipeRef = useRef(swipe);
  swipeRef.current = swipe;
  useLayoutEffect(() => {
    const el = bar.current;
    if (!el || !swipeRef.current) return;
    return attachBarSwipe(el, () => swipeRef.current);
  }, [!!swipe]);
  const ghosts = useRef<HTMLSpanElement>(null);
  const [recent, keep] = useState(lit);
  const first = useRef<HTMLButtonElement>(null);
  const at = hands.findIndex(({ id }) => id === lit);
  if (at >= 0 && recent !== lit) keep(lit);
  useTabMoves(bar, ghosts, lit, width > 0);
  const large = scale > 1.3;
  const fit = (more: boolean) =>
    fitting({ width, scale, count: hands.length, at: at < 0 ? hands.findIndex(({ id }) => id === recent) : at, page: !!apart, more });
  const bare = fit(false);
  const adds = create && (!large || width >= (apart ? 480 : 380) || bare.to - bare.from === hands.length);
  const { from, to } = adds ? fit(true) : bare;
  const shown = hands.slice(from, to);
  const rest = hands.filter((hand) => !shown.includes(hand));
  const asks = rest.filter(({ waits }) => waits).length;
  const holds = rest.some(({ id }) => id === lit);
  const places: Lit[] = ['day', ...shown.map(({ id }) => id), ...(apart ? ['apart'] : []), ...(rest.length ? ['others'] : [])];
  const alone = (id: Lit) => id !== lit && places[places.indexOf(id) + 1] !== (holds ? 'others' : lit);
  const go = (act: () => void) => {
    flushSync(() => list(false));
    act();
  };
  return (
    <nav ref={bar} aria-label="Travaux ouverts" data-part="thumb" data-large={large || undefined} className="relative">
      <span ref={ghosts} aria-hidden inert data-part="tab-ghosts" className="pointer-events-none absolute inset-0 overflow-hidden" />
      <Letters part={letters} />
      <Place
        id="day"
        name="Aujourd’hui"
        word={day.word}
        tone={day.mine && 'text-foreground'}
        lit={lit === 'day'}
        calls={day.calls}
        line={alone('day')}
        title={day.says}
        open={(pointer) => open('day', pointer)}
      />
      {shown.map((hand) => (
        <Place
          key={hand.id}
          id={hand.id}
          name={hand.name}
          word={hand.word}
          tone={toneOf(hand)}
          mark={markOf(hand, lit === hand.id)}
          lit={lit === hand.id}
          calls={hand.calls}
          line={alone(hand.id)}
          title={[hand.name, hand.says].join('\n')}
          leads={lit === hand.id}
          open={(pointer) => (lit === hand.id ? list(true) : open(hand.id, pointer))}
          drop={() => close(hand.id)}
        />
      ))}
      {apart && (
        <Place
          id="apart"
          name={apart.name}
          word={apart.word}
          tone={apart.mine && 'text-foreground'}
          lit={lit === 'apart'}
          line={false}
          open={() => {}}
          close={{ says: leaves, act: leave }}
        />
      )}
      {rest.length > 0 && (
        <Place
          id="others"
          name={`${rest.length} ${shown.length || apart ? (rest.length > 1 ? 'autres' : 'autre') : rest.length > 1 ? 'travaux' : 'travail'}`}
          word={asks ? `${asks} pour toi` : rest.length > 1 ? 'ouverts' : 'ouvert'}
          tone={asks > 0 && 'text-foreground'}
          lit={holds}
          calls={rest.some(({ calls }) => calls)}
          line={false}
          leads
          open={() => list(true)}
        />
      )}
      {adds && (
        <Button variant="ghost" data-part="new-work" aria-label="Nouveau travail" title="Nouveau travail" className="h-auto shrink-0 rounded-none p-0 -outline-offset-2" onClick={create}>
          <Plus aria-hidden className={toolSign} />
        </Button>
      )}
      {listed && hands.length > 0 && (
        <Dialog
          label="Travaux ouverts"
          header={
            <>
              <h1 className={cn('m-0 text-base font-semibold', undo.told && 'sr-only')}>Travaux ouverts</h1>
              <UndoHere undo={undo} says="Onglet fermé" />
            </>
          }
          footer={
            create && !adds && (
              <Button variant="outline" className="w-full" onClick={() => go(create)}>
                Nouveau travail
              </Button>
            )
          }
          dismissible
          focus={first}
          close={() => list(false)}
        >
          <ul className="-mt-4 mb-0 list-none p-0">
            {hands.map((hand, i) => (
              <li key={hand.id} className="flex items-center border-border not-first:border-t">
                <button
                  ref={i ? undefined : first}
                  type="button"
                  data-part="hand"
                  data-tab={hand.id}
                  aria-current={lit === hand.id ? 'page' : undefined}
                  className="grid min-h-14 min-w-0 flex-1 cursor-pointer grid-cols-[1.125rem_minmax(0,1fr)_auto] items-center gap-x-3 py-1.75 text-left -outline-offset-2"
                  onClick={() => go(() => open(hand.id, true))}
                >
                  <span className="row-span-2">{markOf(hand)}</span>
                  <span className="font-medium text-foreground">{hand.name}</span>
                  {lit === hand.id && <Check aria-hidden className="row-span-2 size-4 text-muted-foreground" />}
                  <span className={cn('fact col-start-2', toneOf(hand))}>{hand.word}</span>
                </button>
                <Button
                  variant="ghost"
                  size="icon"
                  className="-mr-2.5 phone:size-11"
                  aria-label={closes(hand.name)}
                  onClick={({ currentTarget }) => {
                    const row = currentTarget.closest('li')!;
                    const next = (row.nextElementSibling ?? row.previousElementSibling)?.querySelector<HTMLElement>('button:last-child');
                    if (!next) return go(() => close(hand.id));
                    flushSync(() => close(hand.id));
                    next.focus();
                  }}
                >
                  <X aria-hidden className="size-4" />
                </Button>
              </li>
            ))}
          </ul>
        </Dialog>
      )}
    </nav>
  );
}
