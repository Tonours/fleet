import { hand } from './hand';
import { along, clearing, inView, isPinned, rowOf, says } from './inView';
import { offscreen } from './offscreen';
import { rises, spare } from './softKeyboard';
import { strut } from './strut';

/** What the page does not show, that a line or a button above the field leads to. */
export interface Unseen {
  /** The last message. */
  latest: boolean;
}

export type Place = ReturnType<typeof createPlace>;

/** A part of the page, by its place in it and in what shows of it. Without a width it has no height either: it never shows. */
interface Line {
  el: Element;
  top: number;
  under: number;
  height: number;
}

/** An act of the owner that sends the page on. In a field, the same keys move what they write. */
const sendsOn = (act: Event) =>
  act instanceof WheelEvent
    ? act.deltaY > 0
    : act instanceof KeyboardEvent &&
      !act.shiftKey &&
      ['End', 'PageDown', 'ArrowDown', ' '].includes(act.key) &&
      !(act.target as Element).closest('input, textarea, select');

/**
 * Where the owner reads in the conversation. Nothing that comes, leaves or grows moves it: read to
 * its end, it stays at its end, read above, the first lines in view keep their place. The opening is
 * pinned over it with columns. On one page it is in it, and it never moves by itself.
 */
export function createPlace() {
  let list!: HTMLElement;
  let main!: HTMLElement;
  let foot!: HTMLElement;
  let pinned = false;
  /**
   * What the view follows: the end of the conversation, the last message from its first line, what waits from
   * its own, or only what shows. The page can be too short for a while: it gets there as soon as it can.
   */
  let follows: 'end' | 'last' | 'request' | 'lines' = 'end';
  /** What was in view. The first one still there holds the view. */
  let lines: Line[] = [];
  /** All the parts of the conversation, in view or not, and the height that showed. */
  let parts: Line[] = [];
  let room = 0;
  /** The foot of the page, and what had the keyboard. */
  let field!: Line;
  let written!: Line;
  /** Where the page was put or read last. A scroll that ends there is not the owner's. */
  let put = 0;
  /** Something shorter shows in its place, and the browser takes the page up to that end. */
  let covered = false;
  /** Where it ended when its sizes were last told. What has grown since is not the owner's doing. */
  let ended = 0;
  /** Where it ended when it was last drawn. */
  let drawn = 0;
  /** Where it ended when the owner sent the view on. The browser takes some frames to get there. */
  let goal: { at: number; endKey: boolean } | undefined;
  /** How far up the owner has gone since they sent something. */
  let away = 0;
  const owner = hand();
  /** Keeps the page as long as it was while it changes. */
  let support!: ReturnType<typeof strut>;
  let messages!: ReturnType<typeof offscreen>;
  /** What had the keyboard in the request, if it showed, and the room it showed in. */
  let held: HTMLElement | null = null;
  let size = '';
  /** Where the page stood in the window, and how tall it was. */
  let stood = '';
  let frame = 0;
  /** The next look at a page that a key is about to move. */
  let waits = 0;
  let unseen: Unseen = { latest: false };
  let tell = (_: Unseen) => {};
  /** The Chief's summary already placed from its first line, so scrolling down in it is not undone. */
  let placed: Element | null = null;

  const hidden = () => !list?.getClientRects().length;
  const opening = () => list.querySelector<HTMLElement>(':scope > [data-part=opening]')!;
  /** Where it stands in the window, without the scroll. The opening goes with its page, or its first line would be covered. */
  const top = (el: Element) =>
    el.getBoundingClientRect().top + main.scrollTop - (el === opening() ? main.getBoundingClientRect().top : 0);
  /** The field stays at the foot of the window, unless it is too low to read between what is pinned. */
  const sticks = () => getComputedStyle(foot).position === 'sticky';
  /** The owner writes in a field that scrolls with the page. It holds the view if half of it shows, `by` further. */
  const writes = (by = 0) => {
    const el = document.activeElement!;
    const goes = foot.contains(el) ? !sticks() : !pinned && el.matches('textarea') && opening().contains(el);
    return goes && written.under + written.height > by && written.under + written.height / 2 < by + room;
  };
  /** How long the page is. A keyboard on its way pushes the foot under the end of the page, which grows by as much for a moment. */
  const length = () => {
    if (!main.parentElement?.hasAttribute('data-clips')) return main.scrollHeight;
    const pushed = new DOMMatrixReadOnly(getComputedStyle(foot).transform).m42;
    return Math.max(main.scrollTop + main.clientHeight, main.scrollHeight - Math.max(0, Math.round(pushed)));
  };
  const end = () => length() - main.clientHeight;
  /** The column can take its width after the window: the agents come beside it a moment later. */
  const measure = () => `${main.offsetWidth} × ${innerHeight}`;
  /** A line that comes over the page, or leaves, moves it in the window. */
  const stands = () => `${main.getBoundingClientRect().top} × ${main.clientHeight}`;
  /** The window has just taken another size: its styles have, its columns come or leave a moment later. */
  const turning = () => isPinned(opening()) === !!list.querySelector(':scope > [data-part=room]');

  /** The last exchange, if it came after the opening. */
  function news() {
    const last = [...list.querySelectorAll(':scope > article')].at(-1);
    const after = Node.DOCUMENT_POSITION_FOLLOWING;
    return last && (pinned || opening().compareDocumentPosition(last) & after) ? last : undefined;
  }

  /** What shows of them `by` further. Where only the space between two of them shows, the one after it holds the view. */
  const shown = (from: Line[], by = 0) =>
    from
      .filter(({ under, height }) => height > 0 && under + height > by + 8)
      .filter(({ under }, i) => !i || under < by + room);

  function settle() {
    put = main.scrollTop;
    size = measure();
    stood = stands();
    const focused = document.activeElement as HTMLElement | null;
    /** With columns its headings always show: one that has the keyboard says nothing of what is read under them. */
    const names = pinned && focused?.matches('h1, h2, h3');
    held = focused && opening().contains(focused) && !names && inView(rowOf(focused)) ? focused : null;
    const view = clearing(main);
    room = view.bottom - view.top;
    const line = (el: Element): Line => {
      const box = el.getBoundingClientRect();
      return { el, top: top(el), under: box.top - view.top, height: el.clientWidth && box.height };
    };
    parts = [...list.children].filter((el) => !(pinned && el === opening())).map(line);
    const items = shown(parts);
    const block =
      items[0]?.under < 0 &&
      shown([...items[0].el.querySelectorAll('h1, h2, h3, p, li, pre, blockquote')].map(line)).find(
        ({ under }) => under < room,
      );
    field = line(foot);
    written = line(focused ?? foot);
    lines = [...(writes() ? [written] : []), ...(block ? [block] : []), ...items];
    support.holds();
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(look);
  }

  /** Gives the opening and the field the room they take, and the heads of the other columns the height of the headline. Hidden, they have none. */
  function make() {
    if (hidden()) return false;
    const { style } = main.closest<HTMLElement>('[data-part=split]')!;
    const rooms = {
      '--composer': `${foot.offsetHeight}px`,
      '--opening': `${opening().offsetHeight}px`,
      /** To the fraction of a pixel: on a large screen its lines do not end on a whole one. */
      '--head': `${opening().querySelector('[data-part=head]')!.getBoundingClientRect().height}px`,
    };
    const changed = Object.entries(rooms).filter(([name, room]) => style.getPropertyValue(name) !== room);
    for (const [name, room] of changed) style.setProperty(name, room);
    return changed.length > 0;
  }

  /** A frame later than what it follows: a size read while sizes are being told would be told again. */
  function look() {
    if (hidden()) return;
    if (make()) return hold();
    drawn = end();
    if (follows === 'end' && drawn > ended) return hold();
    const { top: first, bottom } = clearing(main);
    const last = news();
    const next = {
      /** Its button hangs over the field, 40 px high with its margin. */
      latest:
        sticks() &&
        (follows === 'request' || follows === 'lines') &&
        bottom - first >= 40 &&
        (last
          ? last.getBoundingClientRect().bottom > bottom + 1
          : !pinned && opening().getBoundingClientRect().top > bottom - 40),
    };
    if (next.latest === unseen.latest) return;
    unseen = next;
    tell(next);
  }

  /** Told to stay where it is, Safari ends the scroll that a key has begun. */
  function go(to: number) {
    if (Math.abs(to - main.scrollTop) >= 1) main.scrollTop = to;
  }

  /** The Chief's summary when nothing came after it: on a low screen its first line stays in view. */
  function summary() {
    const last = list.lastElementChild;
    return last?.matches('[data-part=return]') ? last : last?.querySelector('[data-part=return]') ?? null;
  }

  function reach() {
    support.yields();
    const last = news();
    const recap = pinned && follows === 'end' ? summary() : null;
    if (follows === 'request') go(top(opening()));
    else if (recap) {
      const first = Math.max(0, main.scrollTop + recap.getBoundingClientRect().top - clearing(main).top);
      if (recap !== placed || main.scrollTop <= first + 1) {
        placed = recap;
        go(Math.min(end(), first));
      } else go(end());
    } else if (pinned || follows === 'end') go(end());
    else if (last) {
      const view = clearing(main);
      const { top: first, bottom } = last.getBoundingClientRect();
      go(main.scrollTop + Math.max(0, Math.min(first - view.top, bottom + 24 - view.bottom)));
    }
  }

  /** How far up `reach` will take what is read once `by` less of the page shows. Under its last line it can have some room. */
  function lifts(by: number) {
    if (hidden() || writes() || follows === 'lines' || (follows === 'request' && !pinned)) return 0;
    const last = news();
    const { top: first, bottom } = clearing(main);
    if (last && follows === 'last' && !pinned) {
      const box = last.getBoundingClientRect();
      return Math.max(0, Math.min(box.top - first, box.bottom + 24 - bottom + by));
    }
    return Math.max(0, by - spare(foot));
  }

  /** The page got shorter than where it was: nobody scrolled it. */
  const cut = () => main.scrollTop < put && main.scrollTop + main.clientHeight >= main.scrollHeight - 1;
  /** A scroll begun before what they sent left still goes on: the view stays where that message led it. */
  const drifts = () => owner.holds && follows !== 'lines';
  /** A phone can scroll an answer by just one pixel to clear its buttons before the scroll event arrives. */
  const unread = () => {
    const by = Math.abs(main.scrollTop - put);
    return (by > 1 || (by === 1 && held instanceof HTMLTextAreaElement && !!held.style.scrollMarginBottom)) && !cut() && !drifts();
  };
  /** Where they read from. */
  const from = () => (unread() ? main.scrollTop : put);
  /** They went up to read since they sent something. `away` does not count yet what is still to come. */
  const gone = () => !owner.rests && away + put - from() >= 48;

  /** The owner scrolled, or something was brought into view: from there the view follows the end, or only what shows. */
  function moved() {
    const up = put - main.scrollTop;
    /**
     * What a scroll does by itself says nothing of where they want to read, whatever ends it: a key can be the next
     * message. What they scroll from there on counts.
     */
    away = owner.rests ? 0 : away + up;
    owner.went(up);
    const able = pinned || !!news();
    /** One step of the End key can cross the old end. A wheel can stop between there and the new end on purpose. */
    const crossed = goal?.endKey && put < goal.at && main.scrollTop > goal.at;
    if (able && goal && (crossed || Math.abs(goal.at - main.scrollTop) <= 1)) {
      ended = Math.min(ended, goal.at);
      /** The view got there. Who comes back to that place later, by the scroll bar, reads there. */
      goal = undefined;
    }
    /** What comes next does not take them back, however near the end they still are. */
    const near = able && !owner.climbs && Math.min(ended, end()) - main.scrollTop < 48;
    /** Who has left it does not go back there by going up. */
    follows = near && (up < 0 || follows !== 'lines') ? 'end' : 'lines';
  }

  /** The columns came, or left. What was read shows on. A scroll still to come was made in the page as it is now. */
  function turn() {
    const line = lines.find(({ el }) => el.isConnected);
    const home = follows !== 'lines' || !line || (!pinned && opening().contains(line.el));
    pinned = !pinned;
    if (home) start();
    else if (!unread()) main.scrollTop += line.el.getBoundingClientRect().top - clearing(main).top - line.under;
  }

  function hold() {
    if (hidden()) {
      covered = true;
      return;
    }
    if (covered) main.scrollTop = put;
    covered = false;
    messages.fits();
    if (follows !== 'lines' && owner.starts) {
      cancelAnimationFrame(waits);
      waits = requestAnimationFrame(hold);
      return;
    }
    const at = from();
    if (unread()) {
      moved();
      const by = main.scrollTop - put;
      /** The owner went there before anything changed: what stood there then holds the view. */
      lines = writes(by) ? [written] : shown(parts, by);
    }
    support.yields();
    const unfolds = follows !== 'request' && main.querySelector('details[open]:focus-within');
    /**
     * At its very end they stay there, whatever comes and leaves. From a little above it, only what pushes the end
     * away is followed. A field that gets shorter brings it nearer: nobody moves.
     */
    const nearer = follows === 'end' && ended - at > 1 && end() <= ended;
    /** In a room of another size, what has the keyboard in the request shows on. */
    const kept = size !== measure() && held === document.activeElement ? held : null;
    if (pinned !== isPinned(opening())) turn();
    else if (follows !== 'lines' && !nearer && !writes() && !unfolds) reach();
    else {
      const line = lines.find(({ el }) => el.isConnected && el.getClientRects().length);
      const by = line ? top(line.el) - line.top : 0;
      const to = at + (line && line === written ? along(main, line.el, by, line.under + put - at, at) : by);
      /** Told to stay where it is, Safari ends the scroll that a key has begun. */
      if (main.scrollTop !== to) main.scrollTop = to;
    }
    if (kept) {
      const at = main.scrollTop;
      rowOf(kept).scrollIntoView({ block: 'nearest' });
      if (main.scrollTop !== at) follows = 'lines';
    }
    settle();
    ended = end();
  }

  /** Something came or left. The opening and the field get their room before the page is drawn, then the view is held. */
  function change(all: MutationRecord[]) {
    /** What is written at its foot moves nothing until it takes one more line, or one less. */
    if (all.every(({ target }) => foot.contains(target)) && foot.getBoundingClientRect().height === field?.height) return;
    if (hidden()) return;
    /** What shows in between is no place to hold, unless they went there: the columns that change have the page held. */
    if (turning() && !unread()) return;
    make();
    /** What the owner unfolds is no news: from now on the page ends there for them. */
    if (all.some(({ attributeName }) => attributeName === 'open')) ended = end();
    hold();
  }

  function read() {
    if (hidden() || main.scrollTop === put || cut()) return;
    /** A scroll told in the frame that moved the page too: read now, its lines would keep the move. */
    if (size !== measure() || stood !== stands()) return hold();
    if (drifts()) return hold();
    moved();
    settle();
  }

  /** What the owner does in the request keeps it in place, whatever comes under it. */
  function touch({ target, type }: Event) {
    if (hidden()) return;
    /** The page that takes another form loses its focus and gets it back while it is drawn, then its scroll too: it is held once it is. */
    if (size !== measure() && type === 'focusin') return;
    /** The column has just taken another width, and its lines are not back in their place yet. */
    if (size !== measure()) hold();
    else if (unread()) moved();
    if (target instanceof Node && !pinned && follows !== 'request' && opening().contains(target)) follows = 'lines';
    settle();
  }

  /** What waits shows from its first line. With columns the conversation under it does not move. */
  function request() {
    if (hidden()) return;
    if (!pinned) {
      follows = 'request';
      reach();
    }
    settle();
  }

  /** A new opening: the first line of the request, and with columns the end of the conversation under it. */
  function start() {
    if (hidden()) return;
    placed = null;
    make();
    pinned = isPinned(opening());
    if (pinned) {
      follows = 'end';
      reach();
    }
    request();
  }

  return {
    start,
    /** The owner goes to what waits. On one page, the view no longer leaves it for what they sent before. */
    request() {
      owner.acts();
      if (!pinned) away = Infinity;
      request();
    },
    /** The owner sends something, from where they read now. */
    sends() {
      owner.sends();
      away = from() - put;
    },
    /**
     * What they send leaves, from wherever they read: the view goes down to the end, and follows it. On one page
     * what waits is the end until something is said after it: it shows from its first line. Files take a moment to
     * be kept: who has gone up to read meanwhile stays there.
     */
    leaves() {
      if (hidden() || gone()) return;
      owner.leaves();
      follows = pinned || news() ? 'end' : 'request';
      reach();
      settle();
      ended = end();
      away = 0;
    },
    /**
     * What the owner has `sent` shows: the view follows its end, and the reply that grows under it. Who has gone up to
     * read since they sent it stays there. Who asks for the last message has it by what does not fit: past the first
     * line of a long one, its end is what is left to see.
     */
    follow(sent = false) {
      if (hidden() || (sent && gone())) return;
      const last = news();
      const begun = last && last.getBoundingClientRect().top < clearing(main).top - 1;
      follows = sent || begun ? 'end' : pinned || last ? 'last' : 'request';
      reach();
      settle();
      /** The field may have lost a line just before: what grows by as much would pass for nothing. */
      ended = end();
    },
    /** With columns what waits stands outside what scrolls. From its headings too, the keys that read on move the page. */
    page({ key, shiftKey }: KeyboardEvent) {
      const view = main.clientHeight - 40;
      const steps: Record<string, number> = {
        ArrowUp: -40,
        ArrowDown: 40,
        PageUp: -view,
        PageDown: view,
        ' ': shiftKey ? -view : view,
        Home: -main.scrollHeight,
        End: main.scrollHeight,
      };
      if (!pinned || !steps[key]) return false;
      main.scrollTop += steps[key];
      return true;
    },
    /** Back from another space, which scrolled the same page. */
    back() {
      if (hidden()) return;
      if (!lines.length) return start();
      main.scrollTop = put;
      hold();
    },
    attach(conversation: HTMLElement, field: HTMLElement, changed: (unseen: Unseen) => void) {
      [list, main, foot, tell] = [conversation, conversation.closest('main')!, field, changed];
      support = strut(main, list, length);
      /** Before the observers of this place: they read the heights that it corrects. */
      messages = offscreen(main, list);
      start();
      rises.set(main, lifts);
      const sizes = new ResizeObserver(hold);
      for (const el of [list, main, foot, opening()]) sizes.observe(el);
      /** Something can leave and come back within a frame, at its size: the browser has cut the scroll in between. */
      const changes = new MutationObserver(change);
      changes.observe(main, { childList: true, characterData: true, subtree: true, attributeFilter: ['open'] });
      /** A line typed too: its size comes with the next frame, and the owner can have scrolled before. */
      changes.observe(foot, { subtree: true, attributeFilter: ['style'] });
      main.addEventListener('scroll', read, { passive: true });
      for (const act of ['pointerdown', 'focusin']) main.addEventListener(act, touch);
      const aim = (act: Event) => {
        goal = drawn > 1 && sendsOn(act)
          ? { at: drawn, endKey: act instanceof KeyboardEvent && act.key === 'End' }
          : undefined;
      };
      const free = owner.attach(main);
      for (const act of ['keydown', 'wheel', 'pointerdown']) main.addEventListener(act, aim, { passive: true });
      return () => {
        cancelAnimationFrame(frame);
        cancelAnimationFrame(waits);
        free();
        support.remove();
        messages.remove();
        sizes.disconnect();
        changes.disconnect();
        main.removeEventListener('scroll', read);
        for (const act of ['pointerdown', 'focusin']) main.removeEventListener(act, touch);
        for (const act of ['keydown', 'wheel', 'pointerdown']) main.removeEventListener(act, aim);
      };
    },
  };
}
