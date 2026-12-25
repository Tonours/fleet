import { present, sourceFreshness, type Failure } from './board.ts';
import type { Reading } from './desktop';
import { capital } from './names.ts';
import { counted, some } from './waiting.ts';

const day = (at: string) => new Date(at).toDateString();

/** What waits for the owner, counted. A late source is told in the menu, a request left out is told here. */
export function headline({
  board,
  now,
  opened,
  answered,
  ...options
}: {
  board: Reading;
  now: string;
  /** When this device opened Fleet before, if it ever did. */
  opened: string | null;
  /** The owner has answered since the window opened. */
  answered?: boolean;
  committed?: readonly string[];
  error?: Failure | null;
}): { text: string; leftOut: string | null } {
  const { questions, verifications, omitted } = present(board, options);
  const complete = ['fresh', 'idle'].includes(sourceFreshness(board, options).kind);
  const text =
    counted(questions.length, verifications.length) ||
    `${answered ? 'Plus rien' : 'Rien'} ne t’attend${complete ? '' : ' dans ce relevé'}.`;
  const left = omitted.total;
  return {
    text: !answered && (!opened || day(opened) !== day(now)) ? `Bonjour. ${text}` : text,
    leftOut: left
      ? `${capital(some(left, 'demande'))} ${left > 1 ? 'ne sont' : 'n’est'} pas dans ce relevé.`
      : null,
  };
}
