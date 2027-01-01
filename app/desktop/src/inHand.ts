import type { Tone } from '#components/status-label';
import type { Space } from './desktop.ts';
import { line } from './factory.ts';
import { worksIn, type Day, type Mine, type Work } from './works.ts';

/** What tells a work from another one. A reading can lack any of the three. */
type Refs = Pick<Work, 'order' | 'thread' | 'pr'>;

/**
 * The page of a work that its owner opened last. The work says of which order, agent or pull request it is: an order can
 * take another pull request.
 */
export type Page = { to: 'order' } | { to: 'agent' } | { to: 'pull'; space: 'personal' | 'reviews' };

/** A work in hand. Its place along the top is the one where it was opened, whatever happens in it. */
export interface Tab extends Refs {
  id: string;
  name: string;
  /** How far its order was at the last reading that had it. */
  at?: number;
  page: Page;
}
export type Tabs = readonly Tab[];

/** Where the owner is: a view, for itself or for the work in hand that it shows. */
export interface Stand {
  space: Space;
  tab?: string;
  /** The project shown when `space === 'project'`. */
  project?: string;
  /** The project filter active when `space === 'finished'`. */
  finished?: string | null;
  /** Opened from phone « Échange » over this page: returning restores it. */
  exchange?: boolean;
}

/** The view that has a page. */
export const spaceOf = (page: Page): Space => (page.to === 'order' ? 'order' : page.to === 'agent' ? 'agent' : page.space);

/** The page of a work in a view: the one that its owner left there, else the one that tells it there. */
export function pageIn({ page, order, pr }: Tab, space: Space): Page {
  if (spaceOf(page) === space) return page;
  if (space === 'order' && order) return { to: 'order' };
  if ((space === 'personal' || space === 'reviews') && pr) return { to: 'pull', space };
  return { to: 'agent' };
}

/** Its pull request, as this view names it. */
export const targetIn = (space: Space, { pr }: Refs) => pr?.replace(/^\w+/, space);

const bare = ({ order, thread }: Refs) => !order && !thread;

/** The one of the same work, by what tells it best. Two agents of one PR are two works. */
export function same<T extends Refs>(all: readonly T[], one: Refs): T | undefined {
  const { order, thread, pr } = one;
  return (
    (order && all.find((other) => other.order === order)) ||
    (thread && all.find((other) => other.thread === thread && !(order && other.order))) ||
    (pr && all.find((other) => other.pr === pr && (bare(one) || bare(other)))) ||
    undefined
  );
}

/**
 * One work has one tab. Two can turn out to be the same, once an order takes the pull request of the other: the one that
 * its owner reads stays, else the first, where it is.
 */
function single(tabs: Tabs, read?: string): Tabs {
  const kept: Tab[] = [];
  for (const tab of tabs) {
    const twin = same(kept, tab);
    if (twin && tab.id !== read) continue;
    if (twin) kept.splice(kept.indexOf(twin), 1);
    kept.push(tab);
  }
  return kept;
}

/** Takes a work in hand, after the others, or opens another page of one that is there. */
export function open(tabs: Tabs, { order, thread, pr, name, at, page }: Omit<Tab, 'id'>): { tabs: Tabs; id: string } {
  const had = same(tabs, { order, thread, pr });
  if (had) {
    const now = { ...had, order: order ?? had.order, thread: thread ?? had.thread, pr: pr ?? had.pr, name, at: at ?? had.at, page };
    return { tabs: single(tabs.map((tab) => (tab === had ? now : tab)), had.id), id: had.id };
  }
  let id = order ? `order:${order}` : thread ? `thread:${thread}` : `pr:${pr}`;
  while (tabs.some((tab) => tab.id === id)) id += '+';
  return { tabs: [...tabs, { id, order, thread, pr, name, at, page }], id };
}

/** One that its owner closed, and where it stood. */
export interface Closed {
  tab: Tab;
  at: number;
}

/** Puts it back where it was, unless its work was opened again since. */
export const restore = (tabs: Tabs, { tab, at }: Closed): Tabs => (same(tabs, tab) ? tabs : [...tabs.slice(0, at), tab, ...tabs.slice(at)]);

/**
 * The same tabs with what this reading knows of their works. One that it does not have keeps what was known. While the
 * orders are not read, an agent does not give its name to the order that it works for. `read` is the one that its owner
 * reads.
 */
export function fresh(tabs: Tabs, works: readonly Work[], unread = false, read?: string): Tabs {
  const all = tabs.map((tab) => {
    const work = unread && tab.order ? undefined : same(works, tab);
    if (!work) return tab;
    const { order = tab.order, thread = tab.thread, pr = tab.pr, at = tab.at } = work;
    const fallback = work.pr && tab.pr === work.pr && work.name.toLowerCase() === work.pr.slice(work.pr.indexOf(':') + 1);
    const name = fallback ? tab.name : work.name;
    const known = tab.name === name && tab.order === order && tab.thread === thread && tab.pr === pr && tab.at === at;
    return known ? tab : { ...tab, name, order, thread, pr, at };
  });
  const now = single(all, read);
  return now.length === tabs.length && now.every((tab, i) => tab === tabs[i]) ? tabs : now;
}

const text = (value: unknown) => (typeof value === 'string' && value ? value : undefined);

/** A page that its work does not have is none. */
function pageOf(value: unknown, { order, thread, pr }: Refs): Page | undefined {
  const { to, space } = Object(value) as Record<string, unknown>;
  if (to === 'agent' && thread) return { to };
  if ((to === 'order' || to === 'factory') && order) return { to: 'order' };
  if (to === 'pull' && pr && (space === 'personal' || space === 'reviews')) return { to, space };
}
const isStep = (at: unknown): at is number => Number.isInteger(at) && (at as number) >= 0 && (at as number) <= line.length;

/** What is kept on this device. A tab that cannot be read is left out, and no other one with it. */
export function readTabs(record: string | null): Tabs {
  let list: unknown;
  try {
    list = JSON.parse(record ?? '');
  } catch {}
  if (!Array.isArray(list)) return [];
  const tabs = new Map<string, Tab>();
  for (const one of list) {
    const { id, name, order, thread, pr, at, page } = Object(one) as Record<string, unknown>;
    const refs: Refs = Object.fromEntries(Object.entries({ order, thread, pr }).filter(([, value]) => text(value)));
    const [own, says, shows] = [text(id), text(name), pageOf(page, refs)];
    if (!own || !says || !shows || tabs.has(own)) continue;
    tabs.set(own, { id: own, ...refs, name: says, ...(isStep(at) && { at }), page: shows });
  }
  return [...tabs.values()];
}

/** Nothing of the session of an agent: a tab finds it again by its thread. */
export const writeTabs = (tabs: Tabs) =>
  tabs.length ? JSON.stringify(tabs.map(({ id, order, thread, pr, name, at, page }) => ({ id, order, thread, pr, name, at, page }))) : null;

/** What a tab says of its work. */
export interface Told {
  work?: Work;
  /** Two or three words. */
  word: string;
  /** The same in a sentence. */
  says: string;
  mark: Tone;
  at?: number;
  waits: boolean;
}

/** The hour of the last reading, once nothing is read any more: « de 10:31 », « à 10:31 ». */
export interface Late {
  of: string;
  at: string;
}

/** What a tab says of a work that this reading does not have. */
const lacks: Record<'reading' | 'failed' | 'starts' | 'merged' | 'reviewed' | 'followed' | 'lost', Pick<Told, 'word' | 'says' | 'mark'>> = {
  reading: { word: 'lecture…', says: 'Son état arrive.', mark: 'resting' },
  failed: { word: 'État inconnu', says: 'Les ordres n’ont pas pu être lus.', mark: 'resting' },
  starts: { word: 'Démarre', says: 'Son ordre vient de partir.', mark: 'running' },
  merged: { word: 'Fusionné', says: 'Sa PR est fusionnée. Le dernier relevé ne l’a plus.', mark: 'success' },
  reviewed: { word: 'Relue', says: 'Sa relecture n’attend plus.', mark: 'resting' },
  followed: { word: 'Suivie', says: 'Personne ne te demande plus de la relire.', mark: 'resting' },
  lost: { word: 'Introuvable', says: 'Ce travail n’est plus dans le dernier relevé.', mark: 'resting' },
};

/**
 * What waited still does, with the hour when it was seen. What went on can be anywhere by now. An order that is not read
 * yet is not lost, and its agent does not speak for it.
 */
export function told(
  tab: Tab,
  day: Day,
  {
    orders,
    late,
    stale,
    launched,
    unknown,
    followed,
    requestsUnavailable,
    requestsPartial,
    remembered,
    shown,
    drafted,
  }: {
    orders?: 'reading' | 'failed';
    late?: Late;
    /** The same for what the orders say, which are read apart. */
    stale?: Late;
    /** The pull requests that Fleet follows for review, whether or not somebody asks for one still, and whether its review came to its end. */
    followed?: ReadonlyMap<string, boolean>;
    /** GitHub review requests could not be read in this snapshot. */
    requestsUnavailable?: boolean;
    /** GitHub review requests were truncated in this snapshot (`requestsMore > 0`). */
    requestsPartial?: boolean;
    /** Last known tab word per tab id, kept when review requests are unavailable. */
    remembered?: ReadonlyMap<string, string>;
    /** The orders that its owner launched since the window opened, and the one that its page could not read. */
    launched?: ReadonlySet<string>;
    unknown?: string;
    /** The tab that shows: its page reads its order by itself. */
    shown?: string;
    /** Whether the field of this agent holds words that were not sent. */
    drafted?: (thread: string, work?: Work) => boolean;
  } = {},
): Told {
  const unread = tab.order ? orders : undefined;
  const work = unread === 'reading' ? undefined : same(worksIn(day), tab);
  if (!work) {
    const met = !tab.order || tab.at !== undefined || tab.order === unknown;
    const isReview = bare(tab) && tab.page.to === 'pull' && tab.page.space === 'reviews';
    if (isReview && requestsUnavailable) {
      return {
        word: remembered?.get(tab.id) ?? 'Demandes indisponibles',
        says: 'Les demandes de review n’ont pas pu être lues.',
        mark: 'warning',
        at: tab.at,
        waits: false,
      };
    }
    const read = isReview ? followed?.get(tab.pr!) : undefined;
    if (isReview && read === undefined && requestsPartial) {
      return {
        word: remembered?.get(tab.id) ?? 'Liste partielle',
        says: 'La liste des demandes de review est partielle.',
        mark: 'resting',
        at: tab.at,
        waits: false,
      };
    }
    const why = unread ?? (tab.at === line.length ? 'merged' : read !== undefined ? (read ? 'reviewed' : 'followed') : met ? 'lost' : launched?.has(tab.order!) ? 'starts' : tab.id === shown ? 'reading' : 'lost');
    return { ...lacks[why], at: tab.at, waits: false };
  }
  const { word, says, mark, at = tab.at } = work;
  const waits = (day.waits as readonly Work[]).includes(work);
  const now = { work, word, says, mark, at, waits };
  const hour = (work.order && stale) || late;
  if (day.aside.includes(work)) return now;
  if (!hour) return !waits && word !== 'À renvoyer' && tab.id !== shown && work.thread && drafted?.(work.thread, work) ? { ...now, word: 'Brouillon', says: 'Ton message n’est pas encore envoyé.' } : now;
  if (!waits) return { ...now, word: `état ${hour.of}`, mark: 'resting' };
  const seen = /^Prêt/.test(word) ? `Prêt ${hour.at}` : /^À /.test(word) ? `${word}, vu ${hour.at}` : `${word} ${hour.at}`;
  return { ...now, word: seen };
}

type Waits = Refs & Pick<Work, 'key'>;
/** What waited at the last reading, and what of it calls: it began to wait since its owner looked. */
export interface Calls {
  waits: readonly Waits[];
  /** The turn of each one, in the order in which they began. It keeps it whatever becomes of its key. */
  calls: ReadonlyMap<string, number>;
  /** How many turns were given. */
  given: number;
}
/** A work that calls, with its turn. */
export type Called = Mine & { turn: number };
const listed = (waits: readonly Waits[]) => JSON.stringify(waits.map(({ key, order, thread, pr }) => [key, order, thread, pr]));

/**
 * The first reading calls for nothing: its owner has just opened the window on it. `seen` says what they look at now. A
 * work has another key once an order or an agent follows it: it waited already.
 */
export function calling(was: Calls | undefined, waits: readonly Waits[], seen: (key: string) => boolean): Calls {
  if (!was) return { waits, calls: new Map(), given: 0 };
  let { given } = was;
  const calls = waits
    .flatMap((work) => {
      const had = was.waits.find(({ key }) => key === work.key) ?? same(was.waits, work);
      const turn = had ? was.calls.get(had.key) : ++given;
      return turn && !seen(work.key) ? [[work.key, turn] as const] : [];
    })
    .sort(([, a], [, b]) => a - b);
  const alike = calls.length === was.calls.size && listed(was.waits) === listed(waits);
  return alike ? was : { waits, calls: new Map(calls), given };
}

/** Its owner has opened this work, or puts it off: it calls again once it has stopped waiting, and begins anew. */
export function hushed(now: Calls, key: string): Calls {
  return now.calls.has(key) ? { ...now, calls: new Map([...now.calls].filter(([one]) => one !== key)) } : now;
}

/** In pixels at the usual size of the text: the day, a work, the number of the others, and the button of a new one, which does not grow. */
const rooms = { day: 96, work: 150, others: 74, more: 46 };

/**
 * The works that a bar under a finger shows, whole places only. The others are behind their number, which takes no room
 * when all of them show. `page` is one that is no work: it has a place of its own. `more` is the button of a new one.
 */
export function fitting({ width, scale, count, at, page, more }: {
  width: number;
  /** The size of the text over its usual one. */
  scale: number;
  count: number;
  /** The open one, or none. */
  at: number;
  page: boolean;
  more: boolean;
}): { from: number; to: number } {
  const room = width - rooms.day * scale - (more ? rooms.more : 0);
  const own = Number(page);
  const whole = Math.floor(room / (rooms.work * scale)) >= count + own;
  const places = whole ? count + own : Math.floor((room - rooms.others * scale) / (rooms.work * scale));
  const shown = Math.min(count, Math.max(page || scale > 1.3 ? 0 : 1, places - own));
  const last = at < 0 ? count - 1 : at;
  const from = shown ? Math.max(0, last - shown + 1) : count;
  return { from, to: from + shown };
}
