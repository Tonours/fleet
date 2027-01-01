import { flushSync } from 'react-dom';
import type { Correction } from './correction';
import { lineOf, showLine, showRemark } from './inView';
import { host } from './phone';
import type { Pull } from './proofs';
import { rowsOf } from './pull';
import { writeIn } from './Remark';
import { identity } from './requests';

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
 * Leads to a correction, wherever it is: it shows whole with its line, and the caret is where it was left. On a phone it is
 * only read again: the keyboard comes once a finger touches its words.
 */
export function leadTo({ id, file }: Correction, pull: Pull) {
  const card = unfold(pull, file, () => shown(`[data-remark="${id}"]`));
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
