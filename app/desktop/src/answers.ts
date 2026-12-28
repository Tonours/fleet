import type { Receipt } from './decisions';
import type { Answered, Page, Turn } from './dialogue';
import type { Telling } from './opening';
import type { Given } from './useAnswers';

/** A question that the owner answered, as the conversation tells it. */
export interface Told extends Omit<Answered, 'question' | 'answer' | 'state'> {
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
  /** The decisions of that very time that showed. One that has the same time and did not show is new. */
  decisions?: readonly string[];
}

/** When it was answered, in milliseconds. */
export const moment = ({ at }: { at: string }) => Date.parse(at);

/** The answers sent last, at once: those of one decision. Two decisions can have the same time. */
export const lastSent = <T extends { decision: string }>(answers: readonly T[]) =>
  answers.filter(({ decision }) => decision === answers.at(-1)?.decision);

/** The later of two lists, by its last decision. At one time the order of the daemon says it, when it `told` both. */
export function latest<T extends { decision: string; at: string }>(told: readonly T[], mine: readonly T[]) {
  const [its, own] = [lastSent(told), lastSent(mine)];
  if (!its.length || its[0].decision === own[0]?.decision) return own;
  const after = !own.length || moment(its[0]) > moment(own[0]) || told.some(({ decision }) => decision === own[0].decision);
  return after ? its : own;
}

/** What became of answers sent at once, as their receipt tells it: each agent once, in the same order. */
const recipientsOf = (answers: readonly Answered[]): Receipt['recipients'] =>
  answers
    .flatMap(({ thread, asker, state }) => (thread && state ? { thread, label: asker ?? undefined, state } : []))
    .sort((a, b) => (a.thread < b.thread ? -1 : 1))
    .filter(({ thread }, i, all) => thread !== all[i - 1]?.thread);

/**
 * One page of the Chief's conversation in the order it was lived: its turns, and between them what the owner
 * answered to the agents. `mine` holds the answers of this window, `until` is when the first turn of the next
 * page was sent: each exchange shows once, by its id, on one page. What this window knows of an answer goes
 * before the copy of the daemon, which has a cut text: nothing changes when it comes. A turn that is `cleared`
 * hides what came before it, and still says where the page starts.
 */
export function weave(
  { turns, more, answers = [] }: Pick<Page, 'turns' | 'more' | 'answers'>,
  mine: readonly Given[] = [],
  until = Infinity,
  cleared: Cleared = { seq: 0, at: 0 },
): Lived[] {
  const hidden = turns.filter(({ seq }) => seq <= cleared.seq).at(-1);
  const from = (hidden ?? (more ? turns[0] : undefined))?.sent ?? 0;
  const isNew = (one: { at: string; decision: string }) =>
    moment(one) > cleared.at || (moment(one) === cleared.at && cleared.decisions?.includes(one.decision) === false);
  const shows = (one: { at: string; decision: string }) => isNew(one) && moment(one) >= from && moment(one) < until;
  const told = answers.filter(shows);
  /** The copies of all that was sent with this answer: by its decision, since two decisions can have the same time. */
  const copies = ({ decision }: { decision: string }) => told.filter((copy) => copy.decision === decision);
  const known = mine.filter((one) => shows(one) && (one.question !== null || !copies(one).length));
  const rest = [...known, ...told.filter(({ id }) => !known.some((one) => one.id === id))]
    /** Those keep the order of their decision: they come in it, from this window and from the daemon. */
    .sort((a, b) => moment(a) - moment(b))
    .map((one, i, all): Told => {
      if (all[i + 1]?.decision === one.decision) return { ...one, recipients: null };
      const receipt = mine.find((given) => given.receipt && given.decision === one.decision)?.receipt;
      return { ...one, recipients: receipt?.recipients ?? recipientsOf(copies(one)) };
    });
  const page: Lived[] = [];
  for (const turn of turns) {
    if (turn.seq <= cleared.seq) continue;
    while (rest.length && moment(rest[0]) < turn.sent) page.push({ answer: rest.shift()! });
    page.push({ turn });
  }
  return [...page, ...rest.map((answer) => ({ answer }))];
}

/** What the conversation shows: the exchanges, and what the Chief told by itself. */
export type Said = Lived | { told: Telling[] };

const time = (item: Said) =>
  'turn' in item ? item.turn.sent : moment('answer' in item ? item.answer : item.told[item.told.length - 1]);

/**
 * What the Chief told goes at its time among the exchanges, and under all that showed when it `came`, by its
 * rank: nothing drawn moves for news that a late board brings. News one after the other share a message.
 */
export function among(
  lived: readonly Lived[],
  messages: readonly Telling[],
  came: ReadonlyMap<number, number> = new Map(),
): Said[] {
  const page: Said[] = [...lived];
  for (const message of messages) {
    const at = Math.max(moment(message), came.get(message.nth) ?? 0);
    let i = page.length;
    while (i && time(page[i - 1]) > at) i--;
    const last = page[i - 1];
    if (last && 'told' in last && !message.opening && !last.told[0].opening) last.told.push(message);
    else page.splice(i, 0, { told: [message] });
  }
  return page;
}
