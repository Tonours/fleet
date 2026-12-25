import type { Prompt } from './decisions';
import type { Member } from './desktop';
import type { AgentLine, AgentMessage } from './dialogue';

/** What the first column asks now. */
export interface Asking {
  id: string;
  /** What is answered at once: several questions can be linked. */
  decision?: string;
  /** The one that asks. Undefined while the decision is being read, null when no thread is known. */
  thread?: string | null;
  /** The name that the first column gives it, and its whole name for the tooltip. */
  name?: string;
  whole?: string;
  /** What is read beside the answers. The first column tells a check whole, and a report of the watchdog. */
  text?: string;
  /** The question as it is answered, once it is read. */
  question: Prompt | null;
  /** When it asked, as the board says it. */
  asked?: string;
}

/** What the app knows when it chooses the subject at rest. A subject is the id of its thread. */
export interface Known {
  request: Pick<Asking, 'id' | 'decision' | 'thread' | 'text'> | null;
  /**
   * What the owner answered last, at once, here or in a terminal: several questions can be linked.
   * Undefined while it is being read.
   */
  answered: readonly { id: string; thread: string | null }[] | undefined;
  /** Failures first. Null while it is being read, empty when it cannot be. */
  moved: readonly string[] | null;
  /** « Tous les sujets », in their order. */
  every: readonly string[];
}

/** The subject beside the conversation while the owner opened none, and what it was chosen for. */
export interface AtRest {
  visit: number;
  /** What the first column asked then. */
  request: string | null;
  /** The request whose words are on the page. */
  shown: string | null;
  /** Undefined while the decision that names it is being read. */
  thread?: string | null;
  /** Its number. Two questions of one subject have a page each: no reason stays beside the next question. */
  page: number;
  /** The key of the page that the owner had opened, and reads on. */
  key?: string;
}

/** A check has nothing to read beside it. A decision has once it is read, or as soon as the board gives its words. */
const readable = (request: Known['request']) => !!request && (!!request.thread || request.text !== undefined);

/** The page of a request: its words, and its subject as soon as its decision says who asks. */
export function turn(was: AtRest | null, visit: number, request: Known['request']): AtRest | null {
  if (!request || !readable(request)) return was;
  const { id, thread } = request;
  if (was?.shown === id) return { ...was, visit, request: id, thread: was.thread ?? thread };
  return { visit, request: id, shown: id, thread, page: (was?.page ?? 0) + 1 };
}

/**
 * The subject at rest after this reading: the same object when nothing chose it again. A visit starts when
 * the app opens and when the owner is back. News never change what the owner reads: a request that arrives
 * turns no page, not even the one of its agent. One that takes the place of another does, and so does an answer.
 * A page with a question that has its answer takes the next one of its agent: no reason stays beside another question.
 */
export function follow(was: AtRest | null, visit: number, { request, answered, moved, every }: Known): AtRest | null {
  const id = request?.id ?? null;
  /** Another choice would only pass: who asks, or who got the last answer, is still being read. */
  const unread = answered === undefined || (!readable(request) && request?.thread === undefined && !!request);
  /** Once a decision is read, its id gives way to the one of its question. */
  const same = was?.request === id || (!!was?.request && was.request === request?.decision);
  const got = answered?.filter(({ thread }) => thread && every.includes(thread)) ?? [];
  const show = (thread: string | null): AtRest =>
    was?.thread === thread
      ? was.visit === visit && was.request === id
        ? was
        : { ...was, visit, request: id }
      : { visit, request: id, shown: null, thread, page: (was?.page ?? 0) + 1 };

  if (was?.visit !== visit || (was.thread === null && was.shown === null)) {
    if (readable(request)) return turn(was, visit, request);
    if (unread) return was;
    /** The page of one that got the last answer stays, its reply comes there. */
    const last = got.find(({ thread }) => thread === was?.thread) ?? got[0];
    if (last) return show(last.thread);
    return moved ? show(moved.find((one) => every.includes(one)) ?? every[0] ?? null) : was;
  }
  if (same || was.request === null) {
    const own = was.shown !== null &&
      ((same && was.shown === was.request) || (!!request?.thread && request.thread === was.thread));
    const shown = own ? id : was.shown;
    const thread = own ? (was.thread ?? request?.thread) : was.thread;
    return was.request === id && was.shown === shown && was.thread === thread ? was : { ...was, request: id, shown, thread };
  }
  if (readable(request)) return turn(was, visit, request);
  if (unread) return was;
  const asked = got.find((one) => one.id === was.request);
  return asked ? show(asked.thread) : { ...was, request: id };
}

/** The thread of a request that the board only names: its own label, when one thread alone has it. */
export function threadOf(asker: string | undefined, missions: readonly { members: readonly Member[] }[]) {
  const found = missions.flatMap(({ members }) => members).filter(({ project, slug }) => `${project}/${slug}` === asker);
  return found.length === 1 ? found[0].id : null;
}

export type Words = { at: number; text: string };

/** The last thing that the agent said, at work or in reply to the owner. */
export function lastWords(lines: readonly AgentLine[], messages: readonly AgentMessage[]) {
  const said: Words[] = [
    ...lines.filter(({ source }) => source === 'agent').map(({ at, text }) => ({ at, text })),
    ...messages.flatMap(({ answered: at, reply: text }) => (at != null && text != null ? [{ at, text }] : [])),
  ];
  return said
    .filter(({ text }) => text.trim())
    .reduce<Words | null>((last, words) => (last && last.at > words.at ? last : words), null);
}

/** What was read stays in its place, newer words come under it. */
export const under = (said: readonly Words[], last: Words | null) =>
  last && !said.some(({ at }) => at >= last.at) ? [...said, last] : said;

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
