import type { RefObject } from 'react';
import { inView } from './inView';
import type { usePages } from './Pages';
import { walk } from './walk';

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
 * J and K in the Chief conversation, and ↑/↓ in an open subject or list page.
 * They never scroll the conversation, so only the names that show there count.
 */
export function useWalk(pages: ReturnType<typeof usePages>, main: RefObject<HTMLElement | null>) {
  return {
    /** Whether this key did something here. */
    key({ key, target: at }: KeyboardEvent) {
      if (!(at instanceof HTMLElement)) return false;
      const pane = document.querySelector<HTMLElement>('#side-pane > aside:not([hidden])');
      const box = pane?.contains(at) ? pane : main.current?.contains(at) ? main.current : pane ?? main.current;
      if (!box) return false;
      const arrow = key.startsWith('Arrow');
      /** What scrolls keeps the keys that scroll it. */
      if (arrow && (at.closest('pre') || (at.matches('.scroller') && /Up|Down/.test(key)))) return false;
      const isMain = box === main.current;
      const names = [...box.querySelectorAll<HTMLElement>(isMain ? named : '[data-item]')]
        .filter((name) => !name.matches(idle) && (isMain ? shows(name) : name.getClientRects().length))
        .map((name) => ({
          name,
          subject: name.dataset.subject ? pages.subjectId(name.dataset.subject) : undefined,
          row: !isMain,
        }));
      const move = walk(arrow ? key : key.toLowerCase(), {
        names,
        focus: names.findIndex(({ name }) => name.contains(at)),
        draft: at instanceof HTMLTextAreaElement ? at.value : undefined,
        subject: isMain ? null : pages.subject,
        every: pages.every,
      });
      if (!move) return false;
      if ('name' in move) {
        const { name, row } = names[move.name];
        name.focus({ preventScroll: true });
        if (row) name.scrollIntoView({ block: 'nearest' });
      } else {
        if (pages.drafted()) return false;
        pages.turn(move.subject);
      }
      return true;
    },
  };
}
