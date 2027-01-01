import type { Snapshot } from './board';
import { isIncludedMember, isListedAgent, listedPull, memberPull, type Member } from './desktop.ts';

const kinds = new Map([
  ['fix', 'Correction'],
  ['feat', 'Fonctionnalité'],
  ['docs', 'Documentation'],
  ['chore', 'Maintenance'],
  ['refactor', 'Refactorisation'],
  ['test', 'Tests'],
  ['perf', 'Performance'],
  ['ci', 'CI'],
  ['build', 'Compilation'],
  ['style', 'Style'],
]);

export function pullHeading(text: string) {
  const match = /^([a-z]+)(?:\(([^()]+)\))?(!)?:\s+(.+)$/.exec(text);
  const kind = match && kinds.get(match[1]);
  if (!match || !kind) return { subject: text };
  const context = [kind, match[2], match[3] && 'Changement incompatible'].filter(Boolean).join(' · ');
  return { subject: match[4], context };
}

export const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

/** A name with its ticket, as the details show it. Routing, drafts and receipts keep their original keys. */
export function missionTitle(name: string) {
  const match = /^((?:prd|eng|[A-Z][A-Z0-9]{1,9})-\d+)-([a-z0-9]+(?:-[a-z0-9]+)*)$/.exec(name);
  if (!match) return name;
  const [, ticket, slug] = match;
  const words = slug.replaceAll('-', ' ');
  return capital(words) + ' · ' + ticket.toUpperCase();
}

/** Keeps what `find` says of a reading for as long as the reading: a list names every agent of it, at each render. */
function once<T extends object>(find: (board: Snapshot) => T) {
  const kept = new WeakMap<Snapshot, T>();
  return (board: Snapshot) => {
    const found = kept.get(board) ?? find(board);
    kept.set(board, found);
    return found;
  };
}

const membersIn = (board: Snapshot) => (board.desktop?.missions ?? []).flatMap((mission) => mission.members);

/** The members by the names that designate them: the id of a thread, its slug, or the `project/slug` that signs a question. */
const byName = once((board) => {
  const found = new Map<string, Member[]>();
  for (const member of membersIn(board))
    for (const name of new Set([member.id, member.slug, `${member.project}/${member.slug}`]))
      found.set(name, [...(found.get(name) ?? []), member]);
  return found;
});
const membersOf = (name: string, board: Snapshot) => byName(board).get(name) ?? [];

/** Whether the reading has this thread. */
export const knows = (thread: string | null, board: Snapshot) => thread !== null && membersOf(thread, board).length > 0;

/**
 * Who an agent is, from what the daemon keeps with a question: its thread, and a slug alone. Two projects can use one
 * slug: the thread then says who, as long as the reading has it.
 */
export const whoIs = (thread: string | null, kept: string | null, board: Snapshot) =>
  knows(thread, board) && (!kept || membersOf(kept, board).length > 1) ? thread : kept;

/** An agent and those of the reading that have its slug, for `distinctNames` where one agent is named alone. */
export const twinsOf = (name: string, board: Snapshot) =>
  [name, ...membersOf(slugOf(name, board), board).map(({ id }) => id)];

/** The titles of the tickets, by their identifiers in lower case. */
const tickets = once((board) =>
  new Map((board.desktop?.missions ?? [])
    .flatMap(({ ticket }) => ticket ?? [])
    .map(({ identifier, title }) => [identifier.toLowerCase(), title])),
);
const keyOf = (ticket: string) => ticket.split('-')[0];
const keys = once((board) => new Set(['prd', 'eng', ...[...tickets(board).keys()].map(keyOf)]));

/** The agents that a list can show, by their titles in lower case: the whole name of each one, and its mission. */
const byTitle = once((board) => {
  const { missions = [], others = [], agents = [] } = board.desktop ?? {};
  const found = new Map<string, { whole: string; mission?: string }[]>();
  const add = (name: string, mission?: string) => {
    const title = titleOf(name, board).toLowerCase();
    found.set(title, [...(found.get(title) ?? []), { whole: wholeName(name, board), mission }]);
  };
  for (const { name, members } of missions) for (const { id } of members.filter(isIncludedMember)) add(id, name);
  for (const { name } of [...others, ...agents.filter(isListedAgent)]) add(name);
  return found;
});

const slugOf = (name: string, board: Snapshot) =>
  membersOf(name, board)[0]?.slug ?? name.replace(/^[\w.-]+\/(?=[a-z0-9-]+$)/, '');

/**
 * The ticket at the head of a name, and what follows it, or the title of the ticket when nothing does. As in
 * `references.ts`, a key that no ticket of the reading has is a word: « SHA-256 du binaire », « step-2 ».
 */
function ticketOf(name: string, board: Snapshot) {
  const [, id = '', rest] = /^([a-z][a-z0-9]{0,9}-\d+)(?:[ -]+(.+))?$/i.exec(name) ?? [];
  const ticket = id.toLowerCase();
  if (!keys(board).has(keyOf(ticket))) return;
  return { ticket: id.toUpperCase(), title: rest ?? tickets(board).get(ticket) };
}

/**
 * The PR behind a name that Fleet wrote itself: its title, or its number when no known PR has this name alone.
 * « phase-2-review » ends the same way, so the thread or a list has to confirm the PR. After the key of a ticket,
 * the address of the PR has to write this very name.
 */
function pullName(slug: string, members: Member[], board: Snapshot) {
  const [tail, number, kind] = /-(\d+)-(ci|conflict|review|council)$/.exec(slug) ?? [];
  if (!tail) return;
  // As `pr_slug` in `daemon/prs.rs`, which keeps the whole name within 30 characters.
  const written = (repo: string) =>
    (repo.replace(/.*\//, '').toLowerCase().replace(/[^a-z0-9]/g, '-').replace(/^-+/, '')
      .slice(0, 30 - tail.length).replace(/-+$/, '') || 'pr') + tail;
  const ticket = !!ticketOf(slug, board);
  // The GitHub overview has the last title, and forgets a PR once it is merged.
  const own = members.flatMap((member) => {
    if (member.pr?.number !== Number(number)) return [];
    const pull = memberPull(member);
    if (ticket && !(pull && written(pull.repo) === slug)) return [];
    return listedPull(pull, board)?.row ?? { repo: pull?.repo, title: member.pr.title };
  });
  const pulls = own.length
    ? own
    : [...(board.prs?.groups ?? []).flatMap((group) => group.items), ...(board.prs?.requests ?? [])]
        .filter((pr) => pr.number === Number(number) && written(pr.repo) === slug);
  // Fleet alone writes `council`.
  if (!pulls.length && (ticket || kind !== 'council')) return;
  const title = new Set(pulls.map((pr) => pr.repo)).size === 1 && pulls.find((pr) => pr.title)?.title;
  return title ? pullHeading(title).subject : 'PR ' + number;
}

/** The words of a name, without its ticket. */
function words(name: string, board: Snapshot) {
  const { ticket, title } = ticketOf(name, board) ?? {};
  const text = title ?? ticket ?? name;
  // Only a slug writes its spaces as hyphens.
  return /^[a-z0-9-]+$/.test(text) ? text.replaceAll('-', ' ') : text;
}

/** The whole name, for the tooltip of a short one: with its ticket, or the title of its PR and what Fleet wrote. */
export function wholeName(name: string, board: Snapshot): string {
  const slug = slugOf(name, board);
  const pull = pullName(slug, membersOf(name, board), board);
  if (pull) return `${capital(pull)} · ${slug}`;
  const { ticket, title } = ticketOf(slug, board) ?? {};
  return title ? `${capital(words(slug, board))} · ${ticket}` : (ticket ?? missionTitle(slug));
}

/** The most that a title shows, its « … » included. */
const most = 32;

/** The words of a name, or the title of its PR, within this length. */
function titleOf(name: string, board: Snapshot): string {
  const slug = slugOf(name, board);
  const title = capital(pullName(slug, membersOf(name, board), board) ?? words(slug, board));
  if (title.length <= most) return title;
  const end = title.lastIndexOf(' ', most - 1);
  return title.slice(0, end > 0 ? end : most - 1).replace(/[\s,;:.]+$/, '') + '…';
}

/**
 * The name of a thread, a mission or an asker, as the sentences, the lists and the bar show it: the whole one when
 * another agent reads the same. A mission can read the same as its own agents.
 */
export function shortName(name: string, board: Snapshot): string {
  const title = titleOf(name, board);
  const whole = wholeName(name, board);
  const agent = membersOf(name, board).length > 0;
  const others = (byTitle(board).get(title.toLowerCase()) ?? []).filter(({ mission }) => agent || mission !== name);
  return others.some((other) => other.whole !== whole) ? whole : title;
}

/** The point of a sentence, unless its end has one already: a short name that is cut, « 12 déc. ». */
export const point = (end: string) => (/[….]$/.test(end) ? '' : '.');

/**
 * How to name each of these threads beside the others: the short name, or the whole one, or its signature when another
 * one reads the same. The daemon can write one thread in several ways: it keeps one name.
 */
export function distinctNames(names: string[], board: Snapshot): (name: string) => string {
  /** The key of the thread, then how a question is signed: an id tells nothing to a person. */
  const thread = (name: string) => {
    const [member, ...others] = membersOf(name, board);
    return member && !others.length ? [member.id, `${member.project}/${member.slug}`] : [name, name];
  };
  const rows = new Map(names.map((name) => {
    const [key, signature] = thread(name);
    return [key, [shortName(name, board), wholeName(name, board), signature]];
  }));
  return (name) => {
    const row = rows.get(thread(name)[0]) ?? [];
    return row.find((text, i) => [...rows.values()].every((other) => other === row || other[i] !== text)) ?? shortName(name, board);
  };
}
