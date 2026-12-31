import { useRef, type RefObject } from 'react';
import { inView } from './inView';
import type { usePages } from './Pages';
import { walk, type Place } from './walk';

/** A name inside a sentence of the conversation, or a line of a list. No key of the answers acts on it. */
export const named = '[data-part=door], [data-part=thread-link], [data-item]';
/** What cannot be pressed now takes no focus: the keys would stay before it. */
const idle = ':disabled, details:not([open]) details > summary';

/** Whether a name shows: it can be on two lines. */
const shows = (name: HTMLElement) =>
  [...name.getClientRects()].some(({ left, top, width, height }) =>
    name.contains(document.elementFromPoint(left + width / 2, top + height / 2)),
  ) || inView(name);

/**
 * J, K and the arrows in Fleet: the names of the conversation, its lists, and the subjects one after the other.
 * They never scroll the conversation, so only the names that show there count.
 */
export function useWalk(pages: ReturnType<typeof usePages> & { enter: (id: string) => void }, main: RefObject<HTMLElement | null>, headline: RefObject<HTMLElement | null>) {
  /** The last name that had the focus. */
  const last = useRef<HTMLElement>(undefined);

  /** What each column holds now. On one page there is one, the page that covers the conversation or the conversation. */
  function columns() {
    const aside = [...document.querySelectorAll<HTMLElement>('#side-pane > aside:not([hidden])')];
    const third = pages.three ? (aside.find((page) => page.matches('[data-list]')) ?? document.getElementById('list-pane')) : null;
    const second = aside.find((page) => page !== third);
    /** The second one keeps its place in the count while the owner hides it. */
    return pages.columns ? (third ? [main.current, second, third] : [main.current, second]) : [second ?? main.current];
  }

  return {
    /** What has the focus, for the column that J and K go on in. On macOS a click gives none to a name: it tells it here. */
    met(target: Element) {
      last.current = target.closest<HTMLElement>(named) ?? last.current;
    },
    /** Whether this key did something here. */
    key({ key, target: at }: KeyboardEvent) {
      if (!(at instanceof HTMLElement)) return false;
      const every = columns();
      const column = every.findIndex((one) => one?.contains(at));
      const arrow = key.startsWith('Arrow');
      /** What scrolls keeps the keys that scroll it. The changes of a file also go left and right. */
      if (arrow && (column < 0 || at.matches('pre') || (at.matches('.scroller') && /Up|Down/.test(key)))) return false;
      const names = every.flatMap((one, column) =>
        [...(one ? one.querySelectorAll<HTMLElement>(one === main.current ? named : '[data-item]') : [])]
          .filter((name) => !name.matches(idle) && (one === main.current ? shows(name) : name.getClientRects().length))
          .map((name) => ({
          name,
          column,
          subject: name.dataset.subject ? pages.subjectId(name.dataset.subject) : undefined,
          row: one !== main.current,
        })),
      );
      const from = every.findIndex((one) => !!last.current && one?.contains(last.current));
      const opener = last.current ? names.findIndex(({ name }) => name === last.current) : -1;
      const place: Place = {
        columns: every.length as Place['columns'],
        column: Math.max(column, 0),
        names,
        focus: names.findIndex(({ name }) => name.contains(at)),
        draft: at instanceof HTMLTextAreaElement ? at.value : undefined,
        subject: pages.subject,
        from: from < 0 ? undefined : from,
        opener: opener < 0 ? undefined : opener,
        every: pages.every,
      };
      const move = walk(arrow ? key : key.toLowerCase(), place);
      if (!move) return false;
      if ('name' in move) {
        const { name, row } = names[move.name];
        name.focus({ preventScroll: true });
        if (row) name.scrollIntoView({ block: 'nearest' });
        if (move.beside) pages.walk(move.beside);
      } else if ('enter' in move) {
        if (place.focus >= 0) last.current = names[place.focus].name;
        pages.enter(move.enter);
      } else if ('subject' in move) {
        if (pages.drafted()) return false;
        pages.turn(move.subject);
      }
      else {
        /** Over the second column while it is hidden. */
        const to = every[move.column] ?? every[2 * move.column - column];
        if (!to) return false;
        const title = to === main.current ? headline.current : to.querySelector<HTMLElement>('h2');
        if (title) title.tabIndex = -1;
        title?.focus({ preventScroll: true });
      }
      return true;
    },
  };
}
