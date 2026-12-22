import { present } from './board';
import { pendingId } from './decisions';
import type { Scope } from './desktop';
import { exchange } from './dialogue';

const ask = (scope: Scope, id: string) =>
  exchange(scope, 'decision', { epoch: scope.board.desktop.feed.cursor.epoch, id });

let asked: { id: string; detail: ReturnType<typeof ask> } | undefined;

/** Draws the first board while the decision it opens on is being read. */
export function drawWithFirstDecision(scope: Scope, draw: () => void) {
  const question = present(scope.board).questionEntries[0]?.question;
  if (scope.board.desktop.decisions && question?.actionable && question.id && !pendingId(scope)) {
    asked = { id: question.id, detail: ask(scope, question.id) };
    // Read below by the decision, or of no use.
    asked.detail.catch(() => {});
  }
  try {
    draw();
  } finally {
    asked = undefined;
  }
}

/** The reading already started for this decision, once. */
export function takeFirstDecision(id: string) {
  const detail = asked?.id === id ? asked.detail : undefined;
  if (detail) asked = undefined;
  return detail;
}
