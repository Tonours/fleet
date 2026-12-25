import type { Receipt } from './decisions';
import type { Answered, Page, Turn } from './dialogue';
import type { Given } from './useAnswers';

/** A question that the owner answered, as the conversation tells it. */
export interface Told extends Omit<Answered, 'question' | 'answer'> {
  /** Null when an answer is found again without its words. */
  question: string | null;
  answer: string | null;
  /** What became of it, told once, after the last of the answers given together. */
  recipients: Receipt['recipients'] | null;
}

/** What the conversation holds, in the order it was lived. */
type Lived = { turn: Turn } | { answer: Told };

/** What is hidden on this device: the turns up to `seq`, and the answers given up to `at`. */
export interface Cleared {
  seq: number;
  /** In milliseconds, by the clock of the daemon. A mark of an older app has none. */
  at: number;
}

/** When it was answered, in milliseconds. */
export const moment = ({ at }: { at: string }) => Date.parse(at);

/** The daemon keeps an answer, not what became of it: it went to the agents that asked. */
const delivered = (answers: readonly Pick<Answered, 'thread' | 'asker'>[]): Receipt['recipients'] =>
  [...new Set(answers.map(({ thread, asker }) => thread ?? asker ?? ''))].map((thread) => ({ thread, state: 'delivered' }));

/**
 * One page of the Chief's conversation in the order it was lived: its turns, and between them what the owner
 * answered to the agents. `mine` holds the answers of this window, `until` is when the first turn of the next
 * page was sent: each exchange shows once, by its id, on one page. What this window knows of an answer goes
 * before the copy of the daemon, which has a cut text and no receipt: nothing changes when it comes. A turn
 * that is `cleared` hides what came before it, and still says where the page starts.
 */
export function weave(
  { turns, more, answers = [] }: Pick<Page, 'turns' | 'more' | 'answers'>,
  mine: readonly Given[] = [],
  until = Infinity,
  cleared: Cleared = { seq: 0, at: 0 },
): Lived[] {
  const hidden = turns.filter(({ seq }) => seq <= cleared.seq).at(-1);
  const from = (hidden ?? (more ? turns[0] : undefined))?.sent ?? 0;
  const shows = (one: { at: string }) => moment(one) > cleared.at && moment(one) >= from && moment(one) < until;
  const told = answers.filter(shows);
  /** The answers sent at once have one time, the one of their receipt, written the same way. */
  const known = mine.filter((one) => shows(one) && (one.question !== null || !told.some(({ at }) => at === one.at)));
  const rest = [...known, ...told.filter(({ id }) => !known.some((one) => one.id === id))]
    /** Answers sent at once have one time. The id of a question starts with when it was asked, as the daemon sorts them. */
    .sort((a, b) => moment(a) - moment(b) || (a.id < b.id ? -1 : 1))
    .map((one, i, all): Told => {
      const together = all.filter(({ at }) => at === one.at);
      const receipt = mine.find((given) => given.receipt && given.at === one.at)?.receipt;
      const recipients = all[i + 1]?.at === one.at ? null : (receipt?.recipients ?? delivered(together));
      return { ...one, recipients };
    });
  const page: Lived[] = [];
  for (const turn of turns) {
    if (turn.seq <= cleared.seq) continue;
    while (rest.length && moment(rest[0]) < turn.sent) page.push({ answer: rest.shift()! });
    page.push({ turn });
  }
  return [...page, ...rest.map((answer) => ({ answer }))];
}
