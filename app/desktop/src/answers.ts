import type { Page, Turn } from './dialogue';

/** What this session keeps of an answer the owner gave. */
type Given = { id: string; at: string };

/**
 * One page of the Chief's conversation in the order it was lived: its turns, and what the owner
 * answered to the agents between them. `until` is when the first turn of the next page was sent, so
 * an answer shows on one page only. The turns up to `cleared` are hidden, and still say where the page starts.
 */
export function weave<T extends Given = never>(
  { turns, more }: Pick<Page, 'turns' | 'more'>,
  mine: readonly T[] = [],
  until = Infinity,
  cleared = 0,
) {
  const time = (answer: Given) => Date.parse(answer.at);
  const from = (more && turns[0]?.sent) || -Infinity;
  const rest = mine
    .filter((answer) => time(answer) >= from && time(answer) < until)
    .sort((a, b) => time(a) - time(b));
  const page: ({ turn: Turn } | { answer: T })[] = [];
  for (const turn of turns) {
    if (turn.seq <= cleared) continue;
    while (rest.length && time(rest[0]) < turn.sent) page.push({ answer: rest.shift()! });
    page.push({ turn });
  }
  return [...page, ...rest.map((answer) => ({ answer }))];
}
