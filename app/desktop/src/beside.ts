import type { Prompt } from './decisions';
import type { Member } from './desktop';

/** What waits for the owner now. */
export interface Asking {
  id: string;
  /** What is answered at once: several questions can be linked. */
  decision?: string;
  /** The one that asks. Undefined while the decision is being read, null when no thread is known. */
  thread?: string | null;
  /** The project/slug label of who asks, used to disambiguate colliding thread ids across missions. */
  asker?: string | null;
  /** The name that the page gives it, and its whole name for the tooltip. */
  name?: string;
  whole?: string;
  /** What is read beside the answers. */
  text?: string;
  /** The question as it is answered, once it is read. */
  question: Prompt | null;
  /** When it asked, as the board says it. */
  asked?: string;
}

/**
 * The thread of a request that the board only names: its own label, when one thread alone has it. A new agent takes
 * the name of another one only once that one is resolved. One that failed keeps its name, and its question still waits.
 */
export function threadOf(asker: string | undefined, missions: readonly { members: readonly Member[] }[]) {
  const found = missions
    .flatMap(({ members }) => members)
    .filter(({ project, slug, state, remote }) => !remote && state !== 'resolved' && `${project}/${slug}` === asker);
  return found.length === 1 ? found[0].id : null;
}

/**
 * Changes when the subject moved. Its last tool, and its fact that tells their age, change at each
 * reading of an agent at work: they are left out, or its session would be read all day.
 */
export const movement = ({ session, state, stage, pane, activity, note, work, success, pr }: Member) =>
  JSON.stringify([
    ...[session, state, stage, pane?.state, activity?.stalled, note],
    ...[work?.phase, work?.nextStep, success?.reference, success?.revision],
    ...[pr?.number, pr?.state],
  ]);
