import type { Tone } from '#components/status-label';
import { standing, type AgentExactRef, type ObservedAgent } from './agents.ts';
import { threadOf } from './beside.ts';
import type { Question, VerificationItem } from './board.ts';
import { isFinished, listedPull, memberPull, pullKey, type Member, type Reading } from './desktop.ts';
import { isHalted, isMine, isPaused as isOrderPaused, outageOf, sinceOf, type Improving, type OrderRow, type Outage } from './factory.ts';
import { memberState, pullState } from './facts.ts';
import { briefly, flowOf, leftOf, stateOf } from './flow.ts';
import { capital, point, pullHeading, shortName, wholeName } from './names.ts';
import { watchdog } from './question.ts';
import { assess, grouped } from './reviewState.ts';
import { asks, kindOf } from './subjects.ts';
import { inWords, some, type Waiting } from './waiting.ts';

/** What the owner does of a work, in the order of the day. The last one is named after what passes between people about a PR. */
export const gestures = { answer: 'Répondre', merge: 'Fusionner', free: 'Débloquer', read: 'Relectures' } as const;
export type Gesture = keyof typeof gestures;

/** What a work opens: the page that this window has of it, or what it asks, answered from the day. */
export type Leads =
  | { to: 'order'; id: string }
  | { to: 'agent'; ref: AgentExactRef | null }
  | { to: 'pull'; space: 'personal' | 'reviews'; target: string }
  | { to: 'request'; item: Waiting };

/** An order, its agent and its PR are one work. So is an agent without an order, or a PR that no agent follows. */
export interface Work {
  /** The same as long as the work lives: its thread, which an order shares with its agent, else its PR, else what it asks. */
  key: string;
  name: string;
  /** Its whole name, for the tooltip. */
  whole?: string;
  project?: string;
  /** The number of its PR. */
  pull?: number;
  /** Its PR. Another reading can give it without who follows it, or ask its review: the work then has another key. */
  pr?: string;
  /** The id of its order, and the thread of its agent. */
  order?: string;
  thread?: string;
  /** How far its order is: the step where it stands, one past the last once it is merged. */
  at?: number;
  mark: Tone;
  /** Why it waits, in a sentence. What it is at, in two or three words, when it goes on alone. */
  says: string;
  /** What happens in it, in two or three words, for its tab. */
  word: string;
  /** Put aside by its owner, independent of any wording change such as unsent corrections. */
  suspended?: boolean;
  leads: Leads;
}

/** One that starts again by itself once Fleet does. */
export interface Halted extends Work {
  /** Its owner paused Fleet. Else Fleet's own command is gone. */
  paused: boolean;
}

/** One that waits for its owner. */
export interface Mine extends Work {
  gesture: Gesture;
  /** What its button says, when it is the first one of the day. */
  act: string;
  /** Since when, when something dates it. */
  since?: number;
  /** The one that Fleet gives to a question: 0 when its deadline is near, 1 when it blocks an agent. */
  priority?: number | null;
  /** The keys of all that its agent asks. */
  asks: readonly string[];
}

export interface Day {
  /** What waits for the owner, by gesture, what Fleet puts first then the longest wait. What nothing dates comes after. */
  waits: Mine[];
  /** What goes on without them. */
  going: Work[];
  halted: Halted[];
  /** What is over, or put aside by its owner. The day has no row for it: only who still has it in hand reads it. */
  aside: Work[];
  outage?: Outage;
}

/** Every work of a day, those that ask something first. */
export const worksIn = ({ waits, going, halted, aside }: Omit<Day, 'outage'>): Work[] => [...waits, ...going, ...halted, ...aside];

interface Read {
  corrections?: ReadonlyMap<string, number>;
  board: Reading;
  agents: readonly ObservedAgent[];
  waits: readonly Waiting[];
  /** The open ones: a daemon closes an order as it is merged. */
  orders: readonly OrderRow[];
  /** The last closed ones, for who still has one in hand. */
  past?: readonly OrderRow[];
  /** Started rule-improvement agents whose work or open PR still needs follow-up. */
  improving?: readonly Improving[];
}

/** What a group of the GitHub PR overview asks, once the daemon says that nobody else sees to it. */
const ofPull: Partial<Record<string, { gesture: Gesture; act: string; word: string }>> = {
  merge: { gesture: 'merge', act: 'Lire et fusionner', word: 'Prêt à fusionner' },
  feedback: { gesture: 'read', act: 'Lire le retour', word: 'Un retour' },
  announce: { gesture: 'read', act: 'Voir la PR', word: 'À faire relire' },
  blocked: { gesture: 'free', act: 'Voir ce qui bloque', word: 'Bloqué' },
};
const ofState = {
  Répondre: { gesture: 'answer', act: 'Répondre' },
  Fusionner: { gesture: 'merge', act: 'Lire et fusionner' },
  Trancher: { gesture: 'merge', act: 'Lire et trancher' },
  Débloquer: { gesture: 'free', act: 'Voir ce qui bloque' },
} as const;

const isPaused = (order: OrderRow) => isMine(order) && isOrderPaused(order);
/** The question that it waits for, by its id. */
export const questionOf = ({ action }: OrderRow) => /^answer its question: `fleet context --question ([^`]+)`/.exec(action)?.[1];
/** The ids of some questions, with the ones that a group holds. An older daemon gives none. */
const idsOf = (questions: readonly Question[]) => new Set<string | undefined>(questions.flatMap(({ id, members = [] }) => (id ? [id, ...members] : members)));

/** Whether a waiting request belongs to an order, even when the reading omits its agent. */
export function requestBelongsToOrder(
  order: OrderRow,
  one: Waiting,
  missions: Reading['desktop']['missions'],
): boolean {
  const thread = order.threadId ?? threadOf(`${order.project}/${order.slug}`, missions) ?? undefined;
  if (thread && one.thread === thread) return true;
  if (!one.question) return false;
  const qid = questionOf(order);
  if (qid && idsOf([one.question]).has(qid)) return true;
  const from = watchdog(one.question.text)?.thread ?? one.question.asker;
  return !!from && (from === thread || from === `${order.project}/${order.slug}`);
}

/**
 * The waiting questions that an order's sheet carries inline for its owner to answer.
 * Single source of truth shared by the day (`dayOf`), the project page, and the order sheet.
 */
export function sheetQuestionsOf(
  order: OrderRow,
  board: Reading,
  waits: readonly Waiting[],
  kept?: string,
): Waiting[] {
  if (order.closedAt !== null || !board.desktop.decisions) return [];
  const { missions } = board.desktop;
  return waits.filter(
    (one) =>
      !!one.question?.id &&
      (one.question.actionable || one.question.id === kept) &&
      requestBelongsToOrder(order, one, missions),
  );
}

/** Whether it waits for its owner in its terminal, whatever else this reading says of it. */
export const inTerminal = ({ word }: Work) => word === callsFor('blocked');

/** What a sentence says first. What tells how, by whom or since when stays in the sentence. */
const brief = (says: string) => says.replace(/(?: ·|,| (?:avec|depuis|jusqu|par|sur)(?![\p{L}])).*$/su, '');
/** An agent that holds its terminal, or asks something that the reading leaves out. */
const callsFor = (state?: string) => (state === 'blocked' ? 'Au terminal' : 'Une question');

/** Why an order waits: its state in a sentence, then what its merge goes without. */
function reason(order: OrderRow): string {
  const { act, now } = stateOf(order, 'Son agent');
  const left = act === 'Fusionner' && briefly(leftOf(order));
  return left ? `${now} ${left}.` : now;
}

const checked: Record<VerificationItem['kind'], (n: number) => string> = {
  proposal: (n) => (n > 1 ? capital(`${inWords(n)} accords`) : 'Un accord'),
  blocked: () => callsFor('blocked'),
  trust: () => 'Un accès',
  unknown: () => 'À vérifier',
};

/** What an agent asks, the first request at length. One row is one work, however much its agent asks. */
function asking([first, ...others]: readonly Waiting[]) {
  const { question, check } = first;
  const answers = !!question || check?.kind === 'proposal';
  const words = capital(asks(first));
  const more = others.length === 1 ? 'Une autre demande suit.' : `${capital(inWords(others.length))} autres demandes suivent.`;
  const at = Date.parse(question?.createdAt ?? '');
  const same = 1 + others.filter((one) => !!one.question === !!question && one.check?.kind === check?.kind).length;
  return {
    ...ofState[answers ? 'Répondre' : 'Débloquer'],
    mark: 'attention' as const,
    says: others.length ? `${words}${/[?!…]$/.test(words) ? '' : point(words)} ${more}` : words,
    word: question ? capital(some(same, 'question')) : checked[check!.kind](same),
    since: Number.isFinite(at) ? at : undefined,
    priority: question?.priority,
    asks: [first, ...others].map(({ key }) => key),
    leads: { to: 'request', item: first },
  } as const;
}

/** A PR, whether the owner opened it or reads it. */
const prOf = (pr: { repo: string; number: number }) => pullKey('personal', pr);

const rowOf = (space: 'personal' | 'reviews', pr: { repo: string; number: number; title?: string }) => ({
  name: pr.title ? capital(pullHeading(pr.title).subject) : `${pr.repo}#${pr.number}`,
  whole: pr.title,
  project: pr.repo.slice(pr.repo.lastIndexOf('/') + 1),
  pull: pr.number,
  pr: prOf(pr),
  leads: { to: 'pull', space, target: pullKey(space, pr) } as const,
});

/** The PR of an order. */
function pullOf({ pr }: OrderRow) {
  const repo = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/pull\/\d+/i.exec(pr?.url ?? '')?.[1];
  return repo ? { repo, number: pr!.number } : undefined;
}

/** Every work of the reading, once. */
export function dayOf({ corrections, board, agents, waits, orders, past = [], improving = [] }: Read): Day {
  const { missions } = board.desktop;
  const members = new Map<string, Member>(missions.flatMap((mission) => mission.members.map((member) => [member.id, member] as const)));
  const day: Day = { waits: [], going: [], halted: [], aside: [], outage: outageOf([...orders]) };

  /** The thread of an order. An older daemon does not say it: it has the name of its order, when the reading has it. */
  const threadOfOrder = ({ id, threadId, project, slug }: OrderRow) => threadId ?? threadOf(`${project}/${slug}`, missions) ?? `order:${id}`;
  /**
   * The thread that a request comes from. A check names its agent: by its terminal, else by the only one of that name.
   * A long reading leaves out the agent that asks, and not its order, which has its thread, its name or its question.
   */
  function threadFrom(one: Waiting): string | undefined {
    const { thread, check } = one;
    if (thread) return thread;
    const named = check ? [...members.values()].filter(({ id, slug, project, session, pane, remote }) =>
      !remote && (check.kind === 'blocked' && check.id ? check.id === session : !!check.agent && [id, slug, `${project}/${slug}`, pane?.agent].includes(check.agent))) : [];
    if (named.length) return named.length === 1 ? named[0].id : undefined;
    const from = check?.agent;
    const order = orders.find(
      (order) => requestBelongsToOrder(order, one, missions) || (!!from && [threadOfOrder(order), `${order.project}/${order.slug}`].includes(from)),
    );
    return order && threadOfOrder(order);
  }
  const asked = new Map<string, Waiting[]>();
  for (const one of waits) {
    const from = threadFrom(one);
    if (from) asked.set(from, [...(asked.get(from) ?? []), one]);
  }
  /** The questions that the reading still has, and who asks them. One that no longer waits here has got its answer. */
  const { items } = board.needsYou.questions;
  const known = idsOf(items);
  const read = new Set(items.map(({ text, asker }) => watchdog(text)?.thread ?? threadOf(asker, missions)));
  const open = new Map(waits.flatMap(({ question }) => (question ? [...idsOf([question])].map((id) => [id, question] as const) : [])));
  // A group names the first agent that asks. The others are of the same mission: they have their answer once all its questions do.
  for (const { decisions, members } of missions)
    if (decisions.length && decisions.every((id) => known.has(id) && !open.has(id)))
      for (const { id, base } of members) if (base === 'Answer question') read.add(id);
  /** An agent that waits for its owner, when the reading leaves out what it asks. */
  const calling = ({ pane, remote }: Member) =>
    ({ ...ofState[pane?.state === 'blocked' ? 'Débloquer' : 'Répondre'], mark: 'attention', word: remote && pane?.state === 'blocked' ? 'Bloqué ailleurs' : callsFor(pane?.state), asks: [] } as const);
  /** The reviews that colleagues ask of the owner, and tracked reviews with an alert. The agent or the order that has such a PR is one work with it, from its start to its end. */
  const assessedReviews = grouped(board).map(assess);
  const reviewAlerts = new Map(
    assessedReviews
      .filter((item) => item.causes.length > 0)
      .map((item) => [pullKey('reviews', item.group), item] as const),
  );
  const reviews = new Map((board.prs?.requests ?? []).map((pr) => {
    const key = pullKey('reviews', pr);
    const alert = reviewAlerts.get(key);
    const failed = alert ? alert.observationFailed || alert.current.some((r) => r.failed) : false;
    const baseSays = pr.author ? `${pr.author} te demande une relecture.` : 'On te demande une relecture.';
    const says = alert ? `${baseSays} · ${alert.causes.join(' · ')}` : baseSays;
    return [
      key,
      {
        ...rowOf('reviews', pr),
        key: `pull:${key}`,
        gesture: 'read',
        act: 'Relire la PR',
        mark: failed ? 'destructive' : 'attention',
        says,
        word: failed ? 'Échec' : 'À relire',
        asks: [],
      },
    ] as const;
  }));

  const threads = new Set<string>();
  const pulls = new Set([...reviews.values()].map(({ pr }) => pr));
  /** What an agent asks, once: what is left at the end belongs to no work of the reading. */
  const take = (thread: string) => {
    const requests = asked.get(thread) ?? [];
    asked.delete(thread);
    return requests;
  };
  /** The review that is asked of the PR of a row, once. */
  const reviewOf = (pull?: Parameters<typeof pullKey>[1] | null) => {
    const key = pull ? pullKey('reviews', pull) : '';
    const review = reviews.get(key);
    reviews.delete(key);
    return review;
  };
  const alone = waits.filter((one) => !threadFrom(one));

  for (const order of orders) {
    const { id, project, slug, pr } = order;
    const thread = threadOfOrder(order);
    const agent = members.get(thread);
    threads.add(thread);
    // Its agent can have the PR before it. When it has another one, that one is another work.
    const its = pullOf(order) ?? (agent && memberPull(agent));
    if (its) pulls.add(prOf(its));
    const review = reviewOf(its);
    const { word, mark, act, quiet, now } = stateOf(order, 'Son agent', agent);
    const work = {
      key: thread, name: order.title || slug, project, pull: pr?.number, pr: its ? prOf(its) : undefined,
      order: id, thread: thread.startsWith('order:') ? undefined : thread, at: flowOf(order).at, word, leads: { to: 'order', id } as const,
    };
    const requests = take(thread);
    const own = isMine(order) && act;
    const calls = agent && kindOf(agent, board) === 'wait';
    const question = own === 'Répondre' ? questionOf(order) : undefined;
    /** It has its answer, or the Chief looks at it first: the daemon then says of the agent that it waits for a decision. */
    const settled = question && !open.has(question) &&
      (known.has(question) ? 'Ta réponse est partie' : agent && !calls && memberState(agent, board).text);
    const inline = !!requests[0] && sheetQuestionsOf(order, board, waits).includes(requests[0]);
    // Its page tells better than its terminal what blocks its agent.
    if (requests.some(({ check }) => check?.kind !== 'blocked'))
      day.waits.push({ ...work, ...asking(requests), ...(inline && { leads: work.leads }) });
    else if (!review && (isHalted(order) || isPaused(order))) day.halted.push({ ...work, mark: 'muted', says: word, paused: isPaused(order) });
    else if (own && !settled)
      day.waits.push({ ...work, ...ofState[own], mark, says: reason(order), since: sinceOf(order), priority: open.get(question)?.priority, asks: requests.map(({ key }) => key) });
    else if (requests.length) day.waits.push({ ...work, ...asking(requests) });
    // Whatever becomes of the order, a colleague waits for its owner.
    else if (review) day.waits.push({ ...work, ...review, key: work.key, name: work.name, whole: undefined });
    else if (settled) day.going.push({ ...work, mark: 'running', says: settled, word: known.has(question) ? 'Reprend' : settled });
    else if (calls && !read.has(thread)) day.waits.push({ ...work, ...calling(agent), says: memberState(agent, board).text });
    else if (quiet) day.waits.push({ ...work, ...ofState.Débloquer, mark, says: now, since: Date.parse(quiet), asks: [] });
    // Its owner put it aside: it neither waits for them nor goes on.
    else day[typeof order.suspended === 'string' ? 'aside' : 'going'].push({
      ...work,
      mark,
      says: word,
      ...(typeof order.suspended === 'string' && { suspended: true }),
    });
  }

  const improvingByThread = new Map(improving.map((each) => [each.member.id, each] as const));
  const waitOnImproved = (each: Improving, fallbackRow?: Pick<Work, 'key' | 'name' | 'whole' | 'project' | 'pull' | 'pr' | 'thread' | 'leads'>, pull?: { repo: string; number: number } | null) => {
    const { one, member } = each;
    threads.add(member.id);
    const its = pull ?? memberPull(member);
    if (its) pulls.add(prOf(its));
    const listed = listedPull(its, board);
    const review = reviewOf(its);
    const base = fallbackRow ?? {
      key: member.id,
      name: one.title,
      project: one.target,
      pull: its?.number ?? member.pr?.number,
      pr: its ? prOf(its) : undefined,
      thread: member.id,
      leads: { to: 'agent' as const, ref: null },
    };
    const toPull = its ? { leads: { to: 'pull' as const, space: 'personal' as const, target: pullKey('personal', its) } } : {};
    const work = { ...base, name: one.title, project: one.target, pull: its?.number ?? member.pr?.number, pr: its ? prOf(its) : base.pr, ...toPull };
    const own = listed ? ofPull[listed.group] : { gesture: 'merge' as const, act: member.pr ? `Ouvrir #${member.pr.number}` : 'Voir la PR', word: 'PR ouverte' };
    const says = listed ? pullState(listed.row.fact, board) : memberState(member, board).text;
    if (review) day.waits.push({ ...review, thread: member.id });
    else if (own) day.waits.push({ ...work, ...own, mark: own.gesture === 'free' ? 'destructive' : 'attention', says, asks: [] });
    else day.going.push({ ...work, mark: 'resting', says, word: brief(says) });
  };

  for (const item of agents) {
    const member = item.thread && members.get(item.thread.member);
    if (!member || threads.has(member.id)) continue;
    // Merged, its work is over, whatever becomes of it.
    const merged = member.pr?.state === 'MERGED';
    const failed = member.state === 'failed' && !merged;
    const improved = improvingByThread.get(member.id);
    const row = {
      key: member.id,
      // As what it asks is known by: its terminal can have another name.
      name: shortName(member.id, board),
      whole: wholeName(member.id, board),
      project: item.project ?? undefined,
      pull: item.pull?.number,
      pr: item.pull ? prOf(item.pull) : undefined,
      thread: member.id,
      leads: { to: 'agent', ref: item.exactRef } as const,
    };
    const over = () => {
      const { text } = memberState(member, board);
      day.aside.push({ ...row, mark: merged ? 'success' : 'muted', says: text, word: merged ? 'Fusionné' : brief(text) });
    };
    if (isFinished(member) && !failed) {
      if (improved && member.pr?.state === 'OPEN') {
        waitOnImproved(improved, row, item.pull);
        continue;
      }
      over();
      continue;
    }
    threads.add(member.id);
    if (item.pull) pulls.add(prOf(item.pull));
    const listed = listedPull(item.pull, board);
    const review = reviewOf(item.pull);
    const work = review ? { ...review, thread: member.id } : row;
    const toRead = listed ? { leads: rowOf('personal', listed.row).leads } : {};
    const requests = take(member.id);
    const kind = kindOf(member, board);
    const works = member.pane?.state === 'working';
    // It is done once its PR is approved. The GitHub PR overview knows what still holds the merge.
    const own = listed
      ? ((listed.row.forYou || (improved && kind === 'done')) && !works ? ofPull[listed.group] : undefined)
      : kind === 'done'
        ? ofPull.merge
        : undefined;
    const holds = kind === 'done' && listed && listed.group !== 'merge';
    // Its terminal says nothing any more: its thread tells why.
    const says = holds ? pullState(listed.row.fact, board) : kind === 'quiet' ? memberState(member, board).text : standing(item);
    const word = brief(says);
    if (requests.length) day.waits.push({ ...work, ...asking(requests) });
    else if (review) day.waits.push({ ...review, thread: member.id });
    else if (read.has(member.id)) day.going.push({ ...work, mark: 'running', says: 'Ta réponse est partie', word: 'Reprend' });
    else if (kind === 'wait') day.waits.push({ ...work, ...calling(member), says });
    // Red checks wake an agent, unless it gives no sign any more.
    else if (kind === 'quiet' || failed || (kind === 'fail' && member.activity?.stalled)) {
      const last = member.activity?.stalled ? Date.parse(member.activity.at ?? '') : NaN;
      // The end of its line says since when.
      const silent = Number.isFinite(last) ? { says: says.replace(/ depuis \d+ (min|h)$/, ''), since: last } : { says };
      day.waits.push({ ...work, ...ofState.Débloquer, mark: kind === 'fail' ? 'destructive' : 'attention', ...silent, word, asks: [] });
    } else if (merged) over();
    else if (own) day.waits.push({ ...work, ...toRead, ...own, mark: own.gesture === 'free' ? 'destructive' : 'attention', says, asks: [] });
    else day.going.push({ ...work, mark: works || kind === 'work' ? 'running' : 'resting', says, word });
  }

  for (const each of improving) {
    if (threads.has(each.member.id) || each.member.pr?.state !== 'OPEN') continue;
    waitOnImproved(each);
  }

  for (const { key: group, items } of board.prs?.groups ?? [])
    for (const pr of items) {
      const teller = /^Order (.+) says when it may ship$/.exec(pr.fact)?.[1];
      if (pulls.has(prOf(pr)) || orders.some(({ id }) => id === teller)) continue;
      pulls.add(prOf(pr));
      const says = pullState(pr.fact, board);
      const work = { ...rowOf('personal', pr), key: `pull:${prOf(pr)}`, says, word: brief(says) };
      const own = pr.forYou ? ofPull[group] : undefined;
      if (own) day.waits.push({ ...work, ...own, mark: own.gesture === 'free' ? 'destructive' : 'attention', asks: [] });
      else day.going.push({ ...work, mark: 'resting' });
    }
  day.waits.push(...reviews.values());

  // What no work of the reading asks: an effect without an agent, a folder to trust, an agent that has left.
  for (const one of [...alone, ...[...asked.values()].flat()]) {
    const { key, name, whole, line } = one;
    const request = asking([one]);
    day.waits.push({ key: `ask:${key}`, name: name ?? line, whole, ...request, says: name ? request.says : '' });
  }

  for (const order of past) {
    const { id, project, slug, title, pr } = order;
    const [thread, its] = [threadOfOrder(order), pullOf(order)];
    const { word, mark } = stateOf(order, 'Son agent');
    day.aside.push({
      key: `order:${id}`, name: title || slug, project, pull: pr?.number, pr: its && prOf(its),
      order: id, thread: thread.startsWith('order:') ? undefined : thread, at: flowOf(order).at, mark, says: word, word, leads: { to: 'order', id },
    });
  }

  if (corrections?.size) {
    for (const work of worksIn(day)) {
      const n = work.pr && corrections.get(work.pr);
      /** What its agent asks comes first: the answer is what it waits for. */
      if (!n || ('gesture' in work && work.gesture === 'answer')) continue;
      work.word = 'À renvoyer';
      work.says = n === 1 ? '1 correction non envoyée' : `${n} corrections non envoyées`;
      if ('gesture' in work && 'act' in work && work.gesture === 'merge') work.act = 'Relire les corrections';
    }
  }
  if (reviewAlerts.size) {
    const appendAlert = (work: Work) => {
      if (!work.pr || work.key.startsWith('pull:reviews:')) return undefined;
      const alert = reviewAlerts.get(work.pr.replace(/^personal:/, 'reviews:'));
      if (!alert) return undefined;
      const note = alert.causes.join(' · ');
      if (!work.says.includes(note)) work.says = work.says ? `${work.says} · ${note}` : note;
      return alert;
    };
    for (const work of [...day.waits, ...day.halted]) appendAlert(work);
    day.going = day.going.filter((work) => {
      const alert = appendAlert(work);
      if (!alert) return true;
      const failed = alert.observationFailed || alert.current.some((r) => r.failed);
      day.waits.push({
        ...work,
        gesture: 'read',
        act: 'Voir la PR',
        mark: failed ? 'destructive' : 'attention',
        asks: [],
      });
      return false;
    });
  }
  const turns = Object.keys(gestures);
  const since = ({ since }: Mine) => since ?? Number.MAX_SAFE_INTEGER;
  day.waits.sort((a, b) => turns.indexOf(a.gesture) - turns.indexOf(b.gesture) || (a.priority ?? 2) - (b.priority ?? 2) || since(a) - since(b));
  return day;
}

/**
 * What the machine of a reading works on, in one group: its orders, its agents and what it asks. A PR that none of its
 * agents follows any more runs nowhere. A blocked agent that no work has and a repository to trust are no works: its
 * page lists them apart.
 */
export function onMachine({ waits, going, halted, aside }: Day, agents: readonly ObservedAgent[]): Day {
  const followed = new Set(agents.flatMap(({ pull, finished }) => (pull && !finished ? [prOf(pull)] : [])));
  const here = ({ key, pr, leads }: Work) => {
    if (key.startsWith('pull:')) return !!pr && followed.has(pr);
    const kind = key.startsWith('ask:') && leads.to === 'request' && leads.item.check?.kind;
    return kind !== 'blocked' && kind !== 'trust';
  };
  return { waits: [], going: [...waits, ...going, ...halted].filter(here), halted: [], aside };
}

/** A row under a hand. `left` once its work has gone from where it stands. */
export type Kept<T extends Work> = T & { left?: boolean };
export interface Held extends Day {
  waits: Kept<Mine>[];
  going: Kept<Work>[];
  halted: Kept<Halted>[];
  /** The one that was there, as it is now, `left` once Fleet's command is back. One that comes where none was is not here. */
  outage?: Outage & { left?: boolean };
  /** How many works wait since, that have no row yet and do not stand open. */
  more: number;
  /** Every work that waits or goes on and is none of these rows. */
  came: Work[];
}

/**
 * The list while a hand is on it: every row keeps its place, so that the one which is pressed is the one that was aimed
 * at. Its words are the ones of now, where it had some, and the rows that have not left, with `more` and the work of the
 * request that stands `open`, are all that waits.
 */
export function holding(drawn: Day, now: Day, open = ''): Held {
  const rows = [...drawn.waits, ...drawn.going, ...drawn.halted];
  const works = new Set(worksIn(now));
  /** What became of each row: the work of the same order, else of the same key, else one of the same PR that has no row. */
  const become = new Map<string, Work>();
  for (const id of ['order', 'key', 'pr'] as const)
    for (const row of rows) {
      const work = row[id] && !become.has(row.key) && [...works].find((work) => work[id] === row[id]);
      if (!work) continue;
      become.set(row.key, work);
      works.delete(work);
    }
  const keep = <T extends Work>(rows: readonly T[], still: readonly T[], over: string): Kept<T>[] =>
    rows.map((row) => {
      const work = become.get(row.key);
      const here = still.find((one) => one === work);
      if (here) return { ...here, key: row.key, ...('gesture' in row && { gesture: row.gesture }) };
      const { name, whole, project, pull, pr, order, at, mark, says, word, leads } = work ?? { ...row, mark: 'resting', says: over };
      return { ...row, name, whole, project, pull, pr, order, at, mark, says: row.says && says, word, leads, left: true };
    });
  return {
    waits: keep(drawn.waits, now.waits, 'N’attend plus'),
    going: keep(drawn.going, now.going, 'Terminé'),
    halted: keep(drawn.halted, now.halted, 'Reparti'),
    aside: now.aside,
    outage: drawn.outage && (now.outage ?? { ...drawn.outage, left: true }),
    more: now.waits.filter((work) => !work.asks.includes(open) && !drawn.waits.some(({ key }) => become.get(key) === work)).length,
    came: [...works].filter((work) => !now.aside.includes(work)),
  };
}

export const worksOf = (n: number) => (n === 1 ? 'un travail' : `${inWords(n)} travaux`);

/**
 * « Neuf travaux t’attendent, dont trois questions ». Its numbers are the ones of the rows under it. An act to allow is
 * answered too, and is no question. A reading that lacks a part of the day only says so of itself.
 */
export function titleOf({ waits, outage }: Pick<Day, 'waits' | 'outage'>, whole = true, atLeast = false): string {
  const n = waits.length;
  const questions = waits.filter(({ gesture, leads }) => gesture === 'answer' && !(leads.to === 'request' && leads.item.check)).length;
  const prefix = atLeast ? 'au moins ' : '';
  if (outage) return n ? `Une panne et ${prefix}${worksOf(n)} t’attendent` : 'Une panne t’attend';
  if (!n) return `Rien ne t’attend${whole ? '' : ' dans ce relevé'}`;
  const wait = n > 1 ? 't’attendent' : 't’attend';
  if (questions === n) return capital(`${prefix}${some(n, 'question')} ${wait}`);
  return capital(`${prefix}${worksOf(n)} ${wait}${questions ? `, dont ${some(questions, 'question')}` : ''}`);
}

/** « Sept autres avancent sans toi », when some do. */
export function aloneOf({ waits, going }: Pick<Day, 'waits' | 'going'>): string | undefined {
  const n = going.length;
  if (!n) return;
  const goes = n > 1 ? 'avancent' : 'avance';
  return capital(waits.length ? `${inWords(n)} ${n > 1 ? 'autres' : 'autre'} ${goes} sans toi` : `${worksOf(n)} ${goes} sans toi`);
}

/** Why nothing of these goes on, and what makes them start again: each cause has its own way out. Under a hand, some have since. */
export function haltOf(works: readonly Kept<Halted>[]): string {
  if (!works.length) return '';
  const still = works.filter(({ left }) => !left);
  if (!still.length) return `${capital(worksOf(works.length))} ${works.length > 1 ? 'sont repartis' : 'est reparti'}.`;
  const says = (n: number, who: string, waits: string, it: string) =>
    n ? [`${capital(who)} ${n > 1 ? 'attendent' : 'attend'} ${waits} et ${n > 1 ? 'repartiront seuls' : 'repartira seul'} avec ${it}.`] : [];
  const paused = still.filter((work) => work.paused).length;
  const held = still.length - paused;
  const others = paused > 1 ? `${inWords(paused)} autres` : 'un autre';
  return [
    ...says(held, worksOf(held), 'la commande de Fleet', 'elle'),
    ...says(paused, held ? others : worksOf(paused), 'que tu reprennes Fleet', 'lui'),
  ].join(' ');
}
