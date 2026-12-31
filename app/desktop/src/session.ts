/** One thing of the exchange with an agent, or of its work. */
export interface Entry {
  key: string;
  time: number;
  /** A message of the owner and its answer, what the agent says at work, its mission, a step, what it says to another agent. */
  kind: 'mine' | 'reply' | 'said' | 'brief' | 'step' | 'peer';
  body: string;
  /** Who speaks to whom, between agents. */
  source?: string;
  /** What became of a message. */
  status?: string;
  /** What it waits for as it leaves. */
  wait?: import('#components/ui/button').Wait;
  /** Until when it belongs to the present, when that is not its own time. */
  until?: number;
}

/** The last thing that the agent said at work. */
export const lastSaid = (entries: readonly Entry[]) =>
  entries.reduce<Entry | undefined>((last, one) => (one.kind === 'said' && !(last && last.time > one.time) ? one : last), undefined);

/**
 * What folds above the text that shows, and what came with it or since. A message that the agent has not received is
 * never folded, nor one that it answered since. Without a text the last message of the owner begins what shows.
 */
export function parted(entries: readonly Entry[], text?: number) {
  const from = text ?? entries.filter(({ kind }) => kind === 'mine').at(-1)?.time ?? Infinity;
  const past = (one: Entry) => (one.until ?? one.time) < from;
  return { past: entries.filter(past), since: entries.filter((one) => !past(one)) };
}

/** A silence longer than this is no work. */
const silence = 10 * 60_000;

/** How long the agent worked, from the times of what it did. `more` when it did other things before. */
export function worked(times: readonly number[], more: boolean): string {
  const total = times.reduce((sum, at, i) => {
    const gap = i && at - times[i - 1];
    return gap > 0 && gap <= silence ? sum + gap : sum;
  }, 0);
  const minutes = Math.floor(total / 60_000);
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  const said = !hours ? `${minutes} min` : rest ? `${hours} h ${String(rest).padStart(2, '0')}` : `${hours} h`;
  return `${minutes ? (more ? 'Plus de ' : '') + said : more ? 'Plus d’une minute' : 'Moins d’une minute'} de travail`;
}
