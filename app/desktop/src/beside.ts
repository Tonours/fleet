import type { Prompt } from './decisions';
import type { Member } from './desktop';

/** What the first column asks now. */
export interface Asking {
  id: string;
  /** What is answered at once: several questions can be linked. */
  decision?: string;
  /** The one that asks. Undefined while the decision is being read, null when no thread is known. */
  thread?: string | null;
  /** The project/slug label of who asks, used to disambiguate colliding thread ids across missions. */
  asker?: string | null;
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
  request: (Pick<Asking, 'id' | 'decision' | 'thread' | 'asker' | 'text'> & { exact?: string | null }) | null;
  /**
   * What the owner answered last, at once, here or in a terminal: several questions can be linked.
   * Undefined while it is being read.
   */
  answered: readonly { id: string; thread: string | null; asker?: string | null; exact?: string | null }[] | undefined;
  /** Failures first. Null while it is being read, empty when it cannot be. */
  moved: readonly string[] | null;
  /** « Tous les sujets », in their order. */
  every: readonly string[];
  /** Optional exact subject keys aligned with `every`, used when bare thread ids collide. */
  exact?: readonly string[];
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
  /** Disambiguates colliding thread ids across missions when known. */
  asker?: string | null;
  /** Exact subject key when chosen from `every` or `moved`, so colliding thread ids still open. */
  exact?: string | null;
  /** Its number. Two questions of one subject have a page each: no reason stays beside the next question. */
  page: number;
}

/** A check has nothing to read beside it. A decision has once it is read, or as soon as the board gives its words. */
const readable = (request: Known['request']) => !!request && (!!request.thread || request.text !== undefined);

/** The board gives a group the label of one agent. Its decision, once read, can start with the question of another. */
const another = (was: Pick<AtRest, 'thread' | 'asker' | 'exact'> | null | undefined, request: Known['request']) =>
  !!was?.thread &&
  !!request?.thread &&
  (request.thread !== was.thread ||
    (!!was.exact && !!request.exact && request.exact !== was.exact) ||
    (!!was.asker && !!request.asker && request.asker !== was.asker));

/** The page of a request: its words, and its subject as soon as its decision says who asks. */
export function turn(was: AtRest | null, visit: number, request: Known['request']): AtRest | null {
  if (!request || !readable(request)) return was;
  const { id, thread, asker, exact } = request;
  if (was?.shown === id && !another(was, request))
    return {
      ...was,
      visit,
      request: id,
      thread: was.thread ?? thread,
      ...(was.asker || asker ? { asker: was.asker ?? asker } : {}),
      ...(was.exact || exact ? { exact: was.exact ?? exact } : {}),
    };
  return {
    visit,
    request: id,
    shown: id,
    thread,
    ...(asker ? { asker } : {}),
    ...(exact ? { exact } : {}),
    page: (was?.page ?? 0) + 1,
  };
}

/**
 * The subject at rest after this reading: the same object when nothing chose it again. A visit starts when
 * the app opens and when the owner is back. News never change what the owner reads: a request that arrives
 * turns no page, not even the one of its agent. One that takes the place of another does, and so does an answer.
 * A page with a question that has its answer takes the next one of its agent: no reason stays beside another question.
 */
export function follow(was: AtRest | null, visit: number, { request, answered, moved, every, exact }: Known): AtRest | null {
  const id = request?.id ?? null;
  /** Another choice would only pass: who asks, or who got the last answer, is still being read. */
  const unread = answered === undefined || (!readable(request) && request?.thread === undefined && !!request);
  /** Once a decision is read, its id gives way to the one of its question. */
  const same = was?.request === id || (!!was?.request && was.request === request?.decision);
  const got =
    answered?.filter(({ thread, exact: exactKey }) =>
      exactKey
        ? Boolean(exact?.includes(exactKey))
        : Boolean(thread && (exact ? every.filter((id) => id === thread).length === 1 : every.includes(thread))),
    ) ?? [];
  const sameSubject = (thread: string | null | undefined, asker: string | null | undefined, exactKey?: string | null) =>
    was?.thread === thread &&
    (was?.exact && exactKey
      ? was.exact === exactKey
      : was?.exact
        ? !exact
        : !was?.asker || !asker || was.asker === asker);
  const show = (thread: string | null, asker?: string | null, exactKey?: string | null): AtRest => {
    if (sameSubject(thread, asker, exactKey)) {
      const nextAsker = was!.asker ?? asker;
      const nextExact = was!.exact ?? exactKey;
      return was!.visit === visit && was!.request === id && was!.asker === nextAsker && was!.exact === nextExact
        ? was!
        : {
            ...was!,
            visit,
            request: id,
            ...(nextAsker !== undefined ? { asker: nextAsker } : {}),
            ...(nextExact !== undefined ? { exact: nextExact } : {}),
          };
    }
    return {
      visit,
      request: id,
      shown: null,
      thread,
      ...(asker ? { asker } : {}),
      ...(exactKey ? { exact: exactKey } : {}),
      page: (was?.page ?? 0) + 1,
    };
  };

  if (was?.visit !== visit || (was.thread === null && was.shown === null)) {
    if (readable(request)) return turn(was, visit, request);
    if (unread) return was;
    /** The page of one that got the last answer stays, its reply comes there. */
    const last = got.find(({ thread, asker, exact: exactKey }) => sameSubject(thread, asker, exactKey)) ?? got[0];
    if (last) return show(last.thread, last.asker, last.exact);
    if (!moved) return was;
    const movedMatch = moved.find(
      (one) => (exact && exact.includes(one)) || every.filter((id) => id === one).length === 1,
    );
    if (movedMatch !== undefined) {
      const idx = exact?.includes(movedMatch) ? exact.indexOf(movedMatch) : every.indexOf(movedMatch);
      return show(every[idx] ?? movedMatch, undefined, exact?.[idx]);
    }
    return show(every[0] ?? null, undefined, exact?.[0]);
  }
  if (same || was.request === null) {
    const own = was.shown !== null &&
      ((same && was.shown === was.request) ||
        (!!request?.thread && sameSubject(request.thread, request.asker, request.exact)));
    if (own && another(was, request)) return turn(was, visit, request);
    const shown = own ? id : was.shown;
    const thread = own ? (was.thread ?? request?.thread) : was.thread;
    const asker = own ? (was.asker ?? request?.asker) : was.asker;
    const nextExact = own ? (was.exact ?? request?.exact) : was.exact;
    return was.request === id &&
      was.shown === shown &&
      was.thread === thread &&
      was.asker === asker &&
      was.exact === nextExact
      ? was
      : {
          ...was,
          request: id,
          shown,
          thread,
          ...(asker !== undefined ? { asker } : {}),
          ...(nextExact !== undefined ? { exact: nextExact } : {}),
        };
  }
  if (readable(request)) return turn(was, visit, request);
  if (unread) return was;
  const asked = got.find((one) => one.id === was.request);
  return asked ? show(asked.thread, asked.asker, asked.exact) : { ...was, request: id };
}

/**
 * The thread of a request that the board only names: its own label, when one thread alone has it. A new agent takes
 * the name of another one only once that one is resolved. One that failed keeps its name, and its question still waits.
 */
export function threadOf(asker: string | undefined, missions: readonly { members: readonly Member[] }[]) {
  const found = missions
    .flatMap(({ members }) => members)
    .filter(({ project, slug, state }) => state !== 'resolved' && `${project}/${slug}` === asker);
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
