import { flushSync } from 'react-dom';
import { isPoint, type Correction, type PointCorrection } from './correction';
import { lineOf, showLine, showRemark } from './inView';
import { host } from './phone';
import type { Pull } from './proofs';
import { rowsOf } from './pull';
import { writeIn } from './Remark';
import { identity } from './requests';

/** Listeners that open a result picture at the width and side where a point correction was made. */
const pointHandlers = new Map<string, Set<(one: PointCorrection) => void>>();

/** Registers a result view to switch width, side and framing when `leadTo` targets one of its point corrections. */
export function watchPointLead(pull: Pull, act: (one: PointCorrection) => void) {
  const key = identity(pull);
  let set = pointHandlers.get(key);
  if (!set) {
    set = new Set();
    pointHandlers.set(key, set);
  }
  set.add(act);
  return () => {
    set.delete(act);
    if (!set.size) pointHandlers.delete(key);
  };
}

/** The one that shows: a page that is kept behind another one has its own. */
const shown = (name: string) => [...document.querySelectorAll<HTMLElement>(name)].find((part) => part.getClientRects().length);

/** Unfolds the folder of a file, then the file, until what is looked for there is on the page. */
function unfold(pull: Pull, file: string, there: (change?: HTMLElement) => HTMLElement | null | undefined) {
  const change = shown(`[data-part=agent-pull][data-pull="${CSS.escape(identity(pull))}"]`);
  for (const row of rowsOf(file).reverse()) {
    if (there(change)) break;
    const folded = change?.querySelector<HTMLElement>(`[data-row="${CSS.escape(row)}"] > details:not([open]) > summary`);
    if (folded) flushSync(() => folded.click());
  }
  return there(change);
}

/**
 * Leads to a correction, wherever it is: it shows whole with its line or pin, and the caret is where it was left. On a phone it is
 * only read again: the keyboard comes once a finger touches its words.
 */
export function leadTo(one: Correction, pull: Pull) {
  if (isPoint(one)) {
    for (const open of pointHandlers.get(identity(pull)) ?? []) flushSync(() => open(one));
    const card = shown(`[data-remark="${CSS.escape(one.id)}"]`);
    if (card) {
      if (!host) return writeIn(card);
      showRemark(card);
      lineOf(card)?.focus({ preventScroll: true });
      return;
    }
    const result = shown('[data-part=order-part][data-step=result]');
    if (result) {
      result.scrollIntoView({ block: 'start' });
      result.querySelector<HTMLElement>('h2')?.focus({ preventScroll: true });
    }
    return;
  }
  const card = unfold(pull, one.file, () => shown(`[data-remark="${one.id}"]`));
  if (!card) return;
  if (!host) return writeIn(card);
  showRemark(card);
  lineOf(card)?.focus({ preventScroll: true });
}

/** Leads to a line of a file, by its place in the changes that are read. */
export function leadToLine(file: string, index: number, pull: Pull) {
  const line = unfold(pull, file, (change) => change?.querySelector<HTMLElement>(`[data-row="${CSS.escape(file)}"] [data-line="${index}"]`));
  if (!line) return;
  (line.closest<HTMLElement>('[tabindex="-1"]') ?? line.closest('pre')!).focus({ preventScroll: true });
  showLine(line);
}
